//! テキストのシェーピング・レイアウトキャッシュ・グリフ描画

use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use cosmic_text::{
    Attrs, Buffer, Ellipsize, EllipsizeHeightLimit, Family, FontSystem, Metrics, Shaping,
    SwashCache, SwashContent, Weight, Wrap,
};
use tiny_skia::PixmapMut;

use crate::geometry::Rect;
use crate::theme::Rgba;

/// レイアウトキャッシュの上限。超えたら最も古く使われたものから捨てる
const LAYOUT_CACHE_MAX: usize = 384;

const SANS_CANDIDATES: &[&str] = &[
    "Noto Sans CJK JP",
    "BIZ UDPGothic",
    "IBM Plex Sans JP",
    "IPAexGothic",
    "IPAGothic",
    "VL PGothic",
    "TakaoPGothic",
    "Noto Sans",
    "Ubuntu Sans",
];
const MONO_CANDIDATES: &[&str] = &[
    "Moralerspace Neon HWJPDOC",
    "Noto Sans Mono CJK JP",
    "DejaVu Sans Mono",
    "Noto Sans Mono",
];
const EMOJI_CANDIDATES: &[&str] = &["Noto Color Emoji", "Apple Color Emoji", "Twemoji Mozilla"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FontKind {
    Sans,
    Mono,
    Emoji,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextStyle {
    pub size: f32,
    pub line_height: f32,
    pub bold: bool,
    pub font: FontKind,
    /// 折り返す最大行数。超えた分は省略記号にする。1 なら折り返さない
    pub max_lines: u32,
}

impl TextStyle {
    pub const fn new(size: f32, line_height: f32) -> Self {
        Self {
            size,
            line_height,
            bold: false,
            font: FontKind::Sans,
            max_lines: 1,
        }
    }

    pub const fn bold(mut self) -> Self {
        self.bold = true;
        self
    }

    pub const fn mono(mut self) -> Self {
        self.font = FontKind::Mono;
        self
    }

    pub const fn emoji(mut self) -> Self {
        self.font = FontKind::Emoji;
        self
    }

    pub const fn lines(mut self, max_lines: u32) -> Self {
        self.max_lines = max_lines;
        self
    }
}

/// レイアウトを再利用するための識別子
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TextId {
    /// 履歴項目のテキスト。内容が変わると `updated_at` が変わる
    Clip { id: i64, updated_at: i64, part: u8 },
    /// それ以外のテキストは内容のハッシュで識別する
    Hash(u64),
}

impl TextId {
    pub fn of(text: &str) -> Self {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        text.hash(&mut hasher);
        Self::Hash(hasher.finish())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct LayoutKey {
    id: TextId,
    /// 折り返し幅（物理ピクセル）。折り返さない場合は 0
    width: u32,
    size_milli: u32,
    line_milli: u32,
    bold: bool,
    font: FontKind,
    max_lines: u32,
}

/// シェーピング済みのテキスト
pub struct TextLayout {
    buffer: Buffer,
    /// 物理ピクセルでの幅と高さ
    pub width: f32,
    pub height: f32,
    last_used: u64,
}

impl TextLayout {
    /// 先頭から `byte` までの幅（物理ピクセル）。IME の下線やキャレット位置に使う
    pub fn x_at_byte(&self, byte: usize) -> f32 {
        let mut x = 0.0;
        for run in self.buffer.layout_runs() {
            for glyph in run.glyphs {
                if glyph.start >= byte {
                    return glyph.x;
                }
                x = glyph.x + glyph.w;
            }
        }
        x
    }
}

pub struct TextEngine {
    fonts: FontSystem,
    swash: SwashCache,
    sans: Option<String>,
    mono: Option<String>,
    emoji: Option<String>,
    layouts: HashMap<LayoutKey, TextLayout>,
    clock: u64,
}

fn pick_family(db: &cosmic_text::fontdb::Database, candidates: &[&str]) -> Option<String> {
    candidates
        .iter()
        .find(|name| {
            db.faces()
                .any(|face| face.families.iter().any(|(family, _)| family == *name))
        })
        .map(|name| (*name).to_owned())
}

impl TextEngine {
    pub fn new() -> Self {
        let mut db = cosmic_text::fontdb::Database::new();
        db.load_system_fonts();
        let sans = pick_family(&db, SANS_CANDIDATES);
        let mono = pick_family(&db, MONO_CANDIDATES);
        let emoji = pick_family(&db, EMOJI_CANDIDATES);
        if let Some(name) = &sans {
            db.set_sans_serif_family(name);
        }
        if let Some(name) = &mono {
            db.set_monospace_family(name);
        }
        // cosmic-text の Unix フォールバックは "ja-JP" ではなく "ja" のみ日本語として扱うため "ja" を渡す
        let fonts = FontSystem::new_with_locale_and_db("ja".to_owned(), db);
        Self {
            fonts,
            swash: SwashCache::new(),
            sans,
            mono,
            emoji,
            layouts: HashMap::new(),
            clock: 0,
        }
    }

    fn family(&self, font: FontKind) -> Family<'_> {
        match font {
            FontKind::Sans => self.sans.as_deref().map_or(Family::SansSerif, Family::Name),
            FontKind::Mono => self.mono.as_deref().map_or(Family::Monospace, Family::Name),
            FontKind::Emoji => self.emoji.as_deref().map_or(Family::SansSerif, Family::Name),
        }
    }

    /// テキストをレイアウトする（キャッシュがあれば再利用する）
    ///
    /// `width` は物理ピクセルの折り返し幅、`scale` は表示倍率
    pub fn layout(
        &mut self,
        id: TextId,
        text: &str,
        style: TextStyle,
        width: Option<f32>,
        scale: f32,
    ) -> &TextLayout {
        let key = LayoutKey {
            id,
            width: width.map_or(0, |w| w.max(1.0).round() as u32),
            size_milli: (style.size * scale * 1000.0).round() as u32,
            line_milli: (style.line_height * scale * 1000.0).round() as u32,
            bold: style.bold,
            font: style.font,
            max_lines: style.max_lines,
        };
        self.clock += 1;
        let clock = self.clock;
        if !self.layouts.contains_key(&key) {
            if self.layouts.len() >= LAYOUT_CACHE_MAX {
                self.evict();
            }
            let layout = self.shape(text, style, key.width, scale, clock);
            self.layouts.insert(key, layout);
        }
        let layout = self
            .layouts
            .get_mut(&key)
            .unwrap_or_else(|| unreachable!("直前に挿入したレイアウト"));
        layout.last_used = clock;
        layout
    }

    /// 非表示時にレイアウトキャッシュを軽量な件数まで縮小する
    pub fn trim_for_hide(&mut self) {
        const HIDE_KEEP: usize = 64;
        if self.layouts.len() <= HIDE_KEEP {
            return;
        }
        let mut ages: Vec<u64> = self.layouts.values().map(|l| l.last_used).collect();
        ages.sort_unstable();
        let cutoff = ages[ages.len() - HIDE_KEEP];
        self.layouts.retain(|_, l| l.last_used >= cutoff);
        self.layouts.shrink_to(HIDE_KEEP * 2);
    }

    /// 古い方から 1/4 を捨てる
    fn evict(&mut self) {
        let mut ages: Vec<u64> = self.layouts.values().map(|l| l.last_used).collect();
        ages.sort_unstable();
        let cutoff = ages[ages.len() / 4];
        self.layouts.retain(|_, l| l.last_used > cutoff);
    }

    fn shape(
        &mut self,
        text: &str,
        style: TextStyle,
        width: u32,
        scale: f32,
        clock: u64,
    ) -> TextLayout {
        let metrics = Metrics::new(style.size * scale, style.line_height * scale);
        let mut buffer = Buffer::new(&mut self.fonts, metrics);
        let wrap_width = (width > 0).then_some(width as f32);
        buffer.set_size(wrap_width, None);
        if style.max_lines > 1 {
            buffer.set_wrap(Wrap::WordOrGlyph);
        } else {
            buffer.set_wrap(Wrap::None);
        }
        if wrap_width.is_some() {
            buffer.set_ellipsize(Ellipsize::End(EllipsizeHeightLimit::Lines(
                style.max_lines.max(1) as usize,
            )));
        }
        // Noto Sans CJK JP には SemiBold(600) がなく、指定するとウェイト一致の明朝体へ
        // フォールバックするため BOLD(700) を使う
        let weight = if style.bold {
            Weight::BOLD
        } else {
            Weight::NORMAL
        };
        let family = self.family(style.font);
        let attrs = Attrs::new().family(family).weight(weight);
        // 1 行表示では改行を空白にして、先頭行だけが見える状態を避ける
        let flattened;
        let text = if style.max_lines <= 1 && text.contains('\n') {
            flattened = text.replace(['\r', '\n'], " ");
            flattened.as_str()
        } else {
            text
        };
        buffer.set_text(text, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.fonts, false);

        let mut w: f32 = 0.0;
        let mut lines = 0usize;
        for run in buffer.layout_runs() {
            w = w.max(run.line_w);
            lines += 1;
        }
        let max_lines = style.max_lines.max(1) as usize;
        let height = lines.clamp(1, max_lines) as f32 * style.line_height * scale;
        TextLayout {
            buffer,
            width: w,
            height,
            last_used: clock,
        }
    }

    /// レイアウト済みテキストの物理サイズを返す
    pub fn measure(
        &mut self,
        id: TextId,
        text: &str,
        style: TextStyle,
        width: Option<f32>,
        scale: f32,
    ) -> (f32, f32) {
        let layout = self.layout(id, text, style, width, scale);
        (layout.width, layout.height)
    }

    /// テキストを描画する。`x`, `y` は行ボックス左上の物理座標、`clip` の外は描かない
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        pixmap: &mut PixmapMut<'_>,
        id: TextId,
        text: &str,
        style: TextStyle,
        width: Option<f32>,
        scale: f32,
        x: f32,
        y: f32,
        color: Rgba,
        clip: Rect,
    ) -> (f32, f32) {
        // レイアウトとグリフキャッシュを同時に借用するため、一時的にキャッシュから取り出す
        self.layout(id, text, style, width, scale);
        let key = LayoutKey {
            id,
            width: width.map_or(0, |w| w.max(1.0).round() as u32),
            size_milli: (style.size * scale * 1000.0).round() as u32,
            line_milli: (style.line_height * scale * 1000.0).round() as u32,
            bold: style.bold,
            font: style.font,
            max_lines: style.max_lines,
        };
        let Some(layout) = self.layouts.remove(&key) else {
            return (0.0, 0.0);
        };
        let size = (layout.width, layout.height);
        self.draw_buffer(pixmap, &layout.buffer, x, y, color, clip);
        self.layouts.insert(key, layout);
        size
    }

    /// キャレット位置などを求めるため、レイアウトを借りて処理する
    pub fn with_layout<R>(
        &mut self,
        id: TextId,
        text: &str,
        style: TextStyle,
        width: Option<f32>,
        scale: f32,
        f: impl FnOnce(&TextLayout) -> R,
    ) -> R {
        f(self.layout(id, text, style, width, scale))
    }

    fn draw_buffer(
        &mut self,
        pixmap: &mut PixmapMut<'_>,
        buffer: &Buffer,
        x: f32,
        y: f32,
        color: Rgba,
        clip: Rect,
    ) {
        let pw = pixmap.width() as i32;
        let ph = pixmap.height() as i32;
        let clip_x0 = (clip.x.floor() as i32).max(0);
        let clip_y0 = (clip.y.floor() as i32).max(0);
        let clip_x1 = (clip.right().ceil() as i32).min(pw);
        let clip_y1 = (clip.bottom().ceil() as i32).min(ph);
        if clip_x0 >= clip_x1 || clip_y0 >= clip_y1 {
            return;
        }
        let pixels = pixmap.data_mut();
        for run in buffer.layout_runs() {
            for glyph in run.glyphs {
                let physical = glyph.physical((x, y + run.line_y), 1.0);
                let Some(image) = self.swash.get_image(&mut self.fonts, physical.cache_key) else {
                    continue;
                };
                let gx = physical.x + image.placement.left;
                let gy = physical.y - image.placement.top;
                let gw = image.placement.width as i32;
                let gh = image.placement.height as i32;
                let x0 = gx.max(clip_x0);
                let y0 = gy.max(clip_y0);
                let x1 = (gx + gw).min(clip_x1);
                let y1 = (gy + gh).min(clip_y1);
                if x0 >= x1 || y0 >= y1 {
                    continue;
                }
                for py in y0..y1 {
                    let row = (py - gy) as usize * gw as usize;
                    let dst_row = py as usize * pw as usize;
                    for px in x0..x1 {
                        let src = row + (px - gx) as usize;
                        let dst = (dst_row + px as usize) * 4;
                        let Some(out) = pixels.get_mut(dst..dst + 4) else {
                            continue;
                        };
                        match image.content {
                            SwashContent::Mask => {
                                let cov = image.data.get(src).copied().unwrap_or(0);
                                if cov == 0 {
                                    continue;
                                }
                                blend_coverage(out, color, [cov; 3]);
                            }
                            SwashContent::SubpixelMask => {
                                let Some(c) = image.data.get(src * 4..src * 4 + 4) else {
                                    continue;
                                };
                                if c[0] == 0 && c[1] == 0 && c[2] == 0 {
                                    continue;
                                }
                                blend_coverage(out, color, [c[0], c[1], c[2]]);
                            }
                            SwashContent::Color => {
                                let Some(c) = image.data.get(src * 4..src * 4 + 4) else {
                                    continue;
                                };
                                if c[3] == 0 {
                                    continue;
                                }
                                blend_straight(out, [c[0], c[1], c[2]], mul8(c[3], color.a));
                            }
                        }
                    }
                }
            }
        }
    }
}

#[inline]
fn mul8(a: u8, b: u8) -> u8 {
    // (a * b + 127) / 255 と全入力で一致しつつ整数除算を避ける
    let t = u16::from(a) * u16::from(b) + 128;
    ((t + (t >> 8)) >> 8) as u8
}

/// 乗算済みアルファの画素へ、ストレートアルファの色を重ねる
#[inline]
fn blend_straight(dst: &mut [u8], rgb: [u8; 3], alpha: u8) {
    if alpha == 0 {
        return;
    }
    let inv = 255 - alpha;
    for i in 0..3 {
        dst[i] = mul8(rgb[i], alpha).saturating_add(mul8(dst[i], inv));
    }
    dst[3] = alpha.saturating_add(mul8(dst[3], inv));
}

/// チャンネルごとの被覆率で文字色を重ねる
#[inline]
fn blend_coverage(dst: &mut [u8], color: Rgba, coverage: [u8; 3]) {
    let rgb = [color.r, color.g, color.b];
    let mut max_a = 0u8;
    for i in 0..3 {
        let a = mul8(coverage[i], color.a);
        max_a = max_a.max(a);
        if a == 0 {
            continue;
        }
        dst[i] = mul8(rgb[i], a).saturating_add(mul8(dst[i], 255 - a));
    }
    if max_a > 0 {
        dst[3] = max_a.saturating_add(mul8(dst[3], 255 - max_a));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn straight_alpha_blend_over_opaque_background() {
        let mut px = [0u8, 0, 0, 255];
        blend_straight(&mut px, [255, 0, 0], 128);
        assert_eq!(px, [128, 0, 0, 255]);
        let mut px = [10u8, 20, 30, 255];
        blend_straight(&mut px, [255, 255, 255], 0);
        assert_eq!(px, [10, 20, 30, 255]);
    }

    #[test]
    fn coverage_blend_keeps_premultiplied_invariant() {
        let mut px = [0u8, 0, 0, 0];
        blend_coverage(&mut px, Rgba::hex(0xFF_80_00), [255, 128, 0]);
        assert!(px[0] <= px[3] && px[1] <= px[3] && px[2] <= px[3]);
        assert_eq!(px[3], 255);
    }

    #[test]
    fn text_ids_hash_content() {
        assert_eq!(TextId::of("a"), TextId::of("a"));
        assert_ne!(TextId::of("a"), TextId::of("b"));
    }

    #[test]
    fn japanese_text_uses_gothic_jp_font_without_serif_or_sc_fallback() {
        let mut engine = TextEngine::new();
        let has_noto_jp = engine.sans.as_deref() == Some("Noto Sans CJK JP");
        let styles = [
            TextStyle::new(14.0, 20.0),
            TextStyle::new(14.0, 20.0).bold(),
            TextStyle::new(13.0, 18.0).mono(),
            TextStyle::new(13.0, 18.0).mono().bold(),
        ];
        let sample = "履歴を直前に貼り付ける ClipDeck 123";
        for (idx, style) in styles.into_iter().enumerate() {
            let layout = engine.layout(TextId::Hash(idx as u64 + 1), sample, style, None, 1.0);
            let font_ids: Vec<_> = layout
                .buffer
                .layout_runs()
                .flat_map(|run| run.glyphs.iter().map(|g| g.font_id))
                .collect();
            assert!(!font_ids.is_empty());
            for font_id in font_ids {
                let face = engine.fonts.db().face(font_id).unwrap();
                let families: Vec<&str> = face.families.iter().map(|(f, _)| f.as_str()).collect();
                for name in &families {
                    assert!(
                        !name.contains("Serif") && !name.contains("Mincho"),
                        "明朝体が選ばれました: style={style:?}, families={families:?}"
                    );
                    assert!(
                        !name.contains("CJK SC")
                            && !name.contains("CJK TC")
                            && !name.contains("CJK HK")
                            && !name.contains("CJK KR"),
                        "日本語以外の CJK フォントが選ばれました: style={style:?}, families={families:?}"
                    );
                }
                if has_noto_jp && style.font == FontKind::Sans {
                    assert!(
                        families.contains(&"Noto Sans CJK JP"),
                        "Noto Sans CJK JP が選ばれませんでした: style={style:?}, families={families:?}"
                    );
                }
            }
        }
    }
}
