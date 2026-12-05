use crate::{
    geometry::*,
    icons::{self, Icon},
    paint::Canvas,
    state::{BoolSetting, HitTarget, NumericSetting, SettingsField, SettingsState, UiState, ViewMode},
    text::{TextEngine, TextId, TextStyle},
    theme::{Palette, Rgba},
    thumbs::ThumbnailCache,
    util,
};
use clipdeck_core::{
    classify,
    config::{Config, Theme},
    model::{ClipKind, ClipSummary, FilterKind, TabKind},
    store::now_ms,
};
use tiny_skia::Pixmap;

#[derive(Default)]
pub struct SnapshotScene {
    pub items: Vec<ClipSummary>,
    pub tab: TabKind,
    pub query: String,
    pub light: bool,
    pub paused: bool,
    pub confirm_clear: bool,
    pub recent_expressions: Vec<String>,
    pub settings: bool,
    pub config: Option<Config>,
}
pub fn render_snapshot(scene: &SnapshotScene, scale: f32) -> Pixmap {
    let scale = if scale.is_finite() {
        scale.clamp(0.5, 4.)
    } else {
        1.
    };
    let mut s = match &scene.config {
        Some(cfg) => {
            let mut st = UiState::new_with_config(cfg.clone(), SHADOW_MARGIN);
            st.paused = scene.paused;
            st
        }
        None => UiState::new(DEFAULT_BODY_W, DEFAULT_BODY_H, SHADOW_MARGIN, scene.paused),
    };
    let mut font = TextEngine::new();
    if scene.settings {
        s.open_settings();
        let f = s.frame();
        s.settings_height = measure_settings_height(&s.config, f.content.w, &mut font, scale);
    } else {
        s.set_tab(scene.tab);
        s.confirm_clear = scene.confirm_clear;
        if let Some(kind) = s.expression_kind() {
            if !scene.recent_expressions.is_empty() {
                s.on_recent(kind, scene.recent_expressions.clone());
            }
        }
        if !scene.query.is_empty() {
            s.insert_text(&scene.query);
        }
        s.on_items(s.list_request_id, scene.items.clone());
    }
    let f = s.frame();
    let mut image = Pixmap::new(
        (f.window_w * scale).round() as u32,
        (f.window_h * scale).round() as u32,
    )
    .unwrap_or_else(|| unreachable!("固定サイズの画像"));
    render(
        &mut image,
        &s,
        scale,
        Palette::for_dark(!scene.light),
        &mut font,
        &mut ThumbnailCache::default(),
    );
    image
}

#[derive(Default)]
pub struct Targets {
    entries: Vec<(Rect, HitTarget)>,
    pub scrollbar: Option<Rect>,
    pub active_input_rect: Option<Rect>,
}
impl Targets {
    pub fn hit(&self, x: f32, y: f32) -> Option<HitTarget> {
        self.entries
            .iter()
            .rev()
            .find(|(r, _)| r.contains(x, y))
            .map(|e| e.1)
    }
}

struct Painter<'a> {
    c: Canvas<'a>,
    font: &'a mut TextEngine,
    p: Palette,
    clip: Rect,
    hits: Targets,
}
fn intersect(a: Rect, b: Rect) -> Rect {
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    Rect::new(
        x,
        y,
        (a.right().min(b.right()) - x).max(0.),
        (a.bottom().min(b.bottom()) - y).max(0.),
    )
}
impl Painter<'_> {
    fn target(&mut self, r: Rect, h: HitTarget) {
        self.hits.entries.push((intersect(self.clip, r), h));
    }
    fn text(&mut self, r: Rect, t: &str, style: TextStyle, color: Rgba, id: TextId) {
        if !r.intersects(&self.clip) {
            return;
        }
        let clip = intersect(r, self.clip);
        let s = self.c.scale;
        self.font.draw(
            &mut self.c.image.as_mut(),
            id,
            t,
            style,
            Some(r.w * s),
            s,
            r.x * s,
            r.y * s,
            color,
            Rect::new(clip.x * s, clip.y * s, clip.w * s, clip.h * s),
        );
    }
    fn label(&mut self, r: Rect, t: &str, size: f32, color: Rgba) {
        self.label_styled(r, t, TextStyle::new(size, size + 4.), color);
    }
    fn label_styled(&mut self, r: Rect, t: &str, style: TextStyle, color: Rgba) {
        let (w, h) = self
            .font
            .measure(TextId::of(t), t, style, None, self.c.scale);
        let x = ((r.w - w / self.c.scale) / 2.).max(0.);
        self.text(
            Rect::new(r.x + x, r.center_y() - h / self.c.scale / 2., r.w - x, r.h),
            t,
            style,
            color,
            TextId::of(t),
        );
    }
    fn icon(&mut self, r: Rect, i: Icon, color: Rgba) {
        self.icon_sized(r, i, 16., color);
    }
    fn icon_sized(&mut self, r: Rect, i: Icon, size: f32, color: Rgba) {
        icons::draw(
            &mut self.c,
            i,
            Rect::new(
                r.x + (r.w - size) / 2.,
                r.center_y() - size / 2.,
                size,
                size,
            ),
            color,
        );
    }
    fn button(&mut self, s: &UiState, r: Rect, h: HitTarget, i: Icon, color: Rgba) {
        self.target(r, h);
        if s.hover == Some(h) {
            self.c.round(r, 6., self.p.button_hover);
        }
        self.icon(r, i, color);
    }
    fn drag_bar(&mut self, s: &UiState, f: Frame) {
        self.target(f.drag_bar, HitTarget::WindowDrag);
        let pill = Rect::new(
            f.drag_bar.x + (f.drag_bar.w - 36.) / 2.,
            f.drag_bar.center_y() - 2.,
            36.,
            4.,
        );
        let color = if s.hover == Some(HitTarget::WindowDrag) {
            self.p.text_secondary
        } else {
            self.p.text_muted.with_alpha(120)
        };
        self.c.round(pill, 2., color);
    }
    fn settings_header(&mut self, s: &UiState, f: Frame) {
        let p = self.p;
        let row = f.header.inset(PAD, 7.);
        let back = Rect::new(row.x, row.center_y() - 14., 28., 28.);
        self.button(s, back, HitTarget::SettingsBack, Icon::Back, p.text_secondary);
        let title = "設定";
        let style = TextStyle::new(14., 20.).bold();
        let (_, lh) = self
            .font
            .measure(TextId::of(title), title, style, None, self.c.scale);
        let lh = lh / self.c.scale;
        self.text(
            Rect::new(
                back.right() + 8.,
                row.center_y() - lh / 2.,
                (row.right() - back.right() - 8.).max(0.),
                lh + 2.,
            ),
            title,
            style,
            p.text,
            TextId::of(title),
        );
        self.c.round(
            Rect::new(f.header.x + PAD, f.header.bottom(), f.header.w - 2. * PAD, 1.),
            0.,
            p.divider,
        );
    }
    fn header(&mut self, s: &UiState, f: Frame) {
        let p = self.p;
        let row = f.header.inset(PAD, 7.);
        let settings_w = 28.;
        let clear_w = if s.confirm_clear { 88. } else { 28. };
        let pause_w = if s.paused && !s.confirm_clear { 66. } else { 28. };
        let tab_w = ((row.w - clear_w - pause_w - settings_w - 14.) / 5.).min(68.);
        self.c
            .round(Rect::new(row.x, row.y, tab_w * 5., row.h), 8., p.segment);
        for (i, (tab, icon)) in TabKind::ALL
            .into_iter()
            .zip([
                Icon::History,
                Icon::Pin,
                Icon::Emoji,
                Icon::Face,
                Icon::Symbol,
            ])
            .enumerate()
        {
            let r = Rect::new(row.x + i as f32 * tab_w, row.y, tab_w, row.h);
            let active = tab == s.tab;
            self.target(r, HitTarget::Tab(tab));
            if active {
                self.c.round(r.inset(1.5, 1.5), 6.5, p.segment_active);
            } else if s.hover == Some(HitTarget::Tab(tab)) {
                self.c.round(r.inset(1.5, 1.5), 6.5, p.button_hover);
            }
            let color = if active { p.accent } else { p.text_secondary };
            if tab_w >= 54. {
                let label = tab.label();
                let style = if active {
                    TextStyle::new(11.5, 15.5).bold()
                } else {
                    TextStyle::new(11.5, 15.5)
                };
                let (lw, lh) = self
                    .font
                    .measure(TextId::of(label), label, style, None, self.c.scale);
                let lw = lw / self.c.scale;
                let lh = lh / self.c.scale;
                let icon_sz = 13.5;
                let gap = 3.5;
                let start_x = r.x + ((r.w - (icon_sz + gap + lw)) / 2.).max(3.);
                self.icon_sized(Rect::new(start_x, r.y, icon_sz, r.h), icon, icon_sz, color);
                self.text(
                    Rect::new(
                        start_x + icon_sz + gap,
                        r.center_y() - lh / 2.,
                        (r.right() - (start_x + icon_sz + gap)).max(0.),
                        r.h,
                    ),
                    label,
                    style,
                    color,
                    TextId::of(label),
                );
            } else {
                self.icon_sized(r, icon, 15., color);
            }
        }
        let settings_r = Rect::new(row.right() - settings_w, row.y, settings_w, row.h);
        let clear = Rect::new(settings_r.x - clear_w - 4., row.y, clear_w, row.h);
        let pause_r = Rect::new(clear.x - pause_w - 4., row.y, pause_w, row.h);
        if s.paused && !s.confirm_clear {
            self.target(pause_r, HitTarget::Pause);
            self.c.round(pause_r, 7., p.paused_bg);
            self.c
                .round_stroke(pause_r, 7., 1., p.paused.with_alpha(130));
            let label = "停止中";
            let style = TextStyle::new(11., 15.).bold();
            let (lw, lh) = self
                .font
                .measure(TextId::of(label), label, style, None, self.c.scale);
            let lw = lw / self.c.scale;
            let lh = lh / self.c.scale;
            let start_x = pause_r.x + ((pause_r.w - (12. + 3. + lw)) / 2.).max(3.);
            self.icon_sized(
                Rect::new(start_x, pause_r.y, 12., pause_r.h),
                Icon::Resume,
                12.,
                p.paused,
            );
            self.text(
                Rect::new(start_x + 15., pause_r.center_y() - lh / 2., lw + 2., lh),
                label,
                style,
                p.paused,
                TextId::of(label),
            );
        } else {
            self.button(
                s,
                pause_r,
                HitTarget::Pause,
                if s.paused { Icon::Resume } else { Icon::Pause },
                if s.paused { p.paused } else { p.text_secondary },
            );
        }
        if s.confirm_clear {
            self.target(clear, HitTarget::ClearAll);
            self.c.round(clear, 7., p.danger);
            self.label(clear, "未ピンを削除", 11., p.body);
        } else {
            self.button(
                s,
                clear,
                HitTarget::ClearAll,
                Icon::ClearAll,
                p.text_secondary,
            );
        }
        self.button(
            s,
            settings_r,
            HitTarget::OpenSettings,
            Icon::Settings,
            p.text_secondary,
        );
        let field = f.search.inset(PAD, 3.);
        self.c.round(field, 8., p.field);
        self.c.round_stroke(
            field,
            8.,
            1.,
            if s.query.is_empty() && s.preedit.is_none() {
                p.field_border
            } else {
                p.accent_border
            },
        );
        self.icon_sized(
            Rect::new(field.x + 5., field.y, 24., field.h),
            Icon::Search,
            15.,
            p.text_muted,
        );
        let right_reserve = if s.query.is_empty() { 12. } else { 68. };
        let edit = Rect::new(
            field.x + 32.,
            field.center_y() - 10.,
            (field.w - 32. - right_reserve).max(40.),
            20.,
        );
        let pre = s.preedit.as_ref();
        let value = format!("{}{}", s.query, pre.map_or("", |v| v.text.as_str()));
        let style = TextStyle::new(14., 20.);
        let scale = self.c.scale;
        let (start, end, caret) =
            self.font
                .with_layout(TextId::of(&value), &value, style, None, scale, |l| {
                    (
                        l.x_at_byte(s.query.len()) / scale,
                        l.width / scale,
                        l.x_at_byte(s.query.len() + pre.and_then(|v| v.cursor).map_or(0, |v| v.0))
                            / scale,
                    )
                });
        if value.is_empty() {
            // キャレットとプレースホルダ文字が重ならないよう余白を取る
            self.text(
                Rect::new(edit.x + 5., edit.y, (edit.w - 5.).max(0.), edit.h),
                "検索",
                style,
                p.text_muted,
                TextId::of("検索"),
            );
        } else {
            let old = self.clip;
            self.clip = intersect(edit, old);
            let offset = (caret - edit.w + 2.).max(0.);
            self.text(
                Rect::new(edit.x - offset, edit.y, end + 2., edit.h),
                &value,
                style,
                p.text,
                TextId::of(&value),
            );
            if pre.is_some() {
                let u = intersect(
                    Rect::new(
                        edit.x + start - offset,
                        edit.bottom() - 1.5,
                        end - start,
                        1.5,
                    ),
                    edit,
                );
                self.c.round(u, 0., p.accent);
            }
            self.clip = old;
            if !s.query.is_empty() {
                let count = if s.is_list_tab() {
                    s.items.len()
                } else {
                    s.cells.len()
                };
                let count_label = format!("{count}件");
                self.label(
                    Rect::new(field.right() - 64., field.y, 34., field.h),
                    &count_label,
                    11.,
                    p.text_muted,
                );
                self.button(
                    s,
                    Rect::new(field.right() - 28., field.y + 3., 24., field.h - 6.),
                    HitTarget::SearchClear,
                    Icon::Clear,
                    p.text_muted,
                );
            }
        }
        if pre.is_none_or(|v| v.cursor.is_some()) {
            self.c.round(
                Rect::new(edit.x + caret.min(edit.w - 2.), edit.y + 2., 1.5, 16.),
                0.75,
                p.accent,
            );
        }
        if let Some(fr) = f.filter {
            let mut x = fr.x + PAD;
            for filter in FilterKind::ALL {
                let label = filter.label();
                let w = self
                    .font
                    .measure(
                        TextId::of(label),
                        label,
                        TextStyle::new(12., 16.),
                        None,
                        scale,
                    )
                    .0
                    / scale
                    + 22.;
                let r = Rect::new(x, fr.y + 3., w, fr.h - 5.);
                let active = filter == s.filter;
                self.c.round(r, 12., if active { p.accent } else { p.pill });
                self.label(
                    r,
                    label,
                    12.,
                    if active {
                        p.accent_text
                    } else {
                        p.text_secondary
                    },
                );
                self.target(r, HitTarget::Filter(filter));
                x += w + 5.;
            }
        }
    }
    fn card(&mut self, s: &UiState, i: usize, r: Rect, cache: &mut ThumbnailCache, now: i64) {
        let p = self.p;
        let item = &s.items[i];
        let b = s.boxes[i];
        let hover = s.hover.and_then(HitTarget::item_index) == Some(i);
        self.target(r, HitTarget::Item(i));
        let selected = i == s.selected;
        self.c.round(
            r,
            CARD_RADIUS,
            if selected {
                p.card_selected
            } else if hover {
                p.card_hover
            } else {
                p.card
            },
        );
        if selected {
            self.c.round_stroke(r, CARD_RADIUS, 1.25, p.accent_border);
        } else {
            self.c.round_stroke(r, CARD_RADIUS, 1., p.card_border);
        }
        let mut body = Rect::new(
            r.x + CARD_PAD_X,
            r.y + CARD_PAD_TOP,
            card_text_width(r.w),
            r.h - CARD_META_H - CARD_PAD_TOP - CARD_PAD_BOTTOM - CARD_META_GAP,
        );
        let mut style = TextStyle::new(TEXT_SIZE, TEXT_LINE).lines(b.lines);
        let mut preview = item.preview_text.as_str();
        let files;
        match item.kind {
            ClipKind::Color => {
                if let Some(v) = item.color {
                    let swatch = Rect::new(body.x, body.y, SWATCH, SWATCH);
                    self.c.round(
                        swatch,
                        6.,
                        Rgba {
                            r: v.r,
                            g: v.g,
                            b: v.b,
                            a: v.a,
                        },
                    );
                    self.c.round_stroke(swatch, 6., 1., p.field_border);
                    body.x += 38.;
                    body.w -= 38.;
                    body.y += ((SWATCH - TEXT_LINE) / 2.).max(0.);
                }
            }
            ClipKind::Code => {
                self.c.round(body, 6., p.code_bg);
                self.c.round_stroke(body, 6., 1., p.card_border);
                body = body.inset(CODE_PAD, CODE_PAD);
                style = TextStyle::new(CODE_SIZE, CODE_LINE).mono().lines(b.lines);
            }
            ClipKind::Url => {
                let domain = classify::url_domain(preview).unwrap_or("リンク");
                self.icon(Rect::new(body.x, body.y, 18., 20.), Icon::Link, p.accent);
                self.text(
                    Rect::new(body.x + 23., body.y, body.w - 23., 20.),
                    domain,
                    TextStyle::new(13., 20.).bold(),
                    p.accent,
                    TextId::of(domain),
                );
                body.y += URL_HEAD_H + URL_HEAD_GAP;
            }
            ClipKind::FileUris => {
                files = file_names(item).join("\n");
                preview = &files;
                self.icon(Rect::new(body.x, body.y, 18., 20.), Icon::File, p.accent);
                body.x += 24.;
                body.w -= 24.;
            }
            ClipKind::Image => {
                if let Some((w, h)) = b.thumb {
                    let thumb_rect = Rect::new(body.x, body.y, w, h);
                    if let Some(pix) = item.thumb_path.as_deref().and_then(|path| cache.get(path))
                    {
                        self.c.thumbnail(thumb_rect, pix);
                    } else {
                        self.c.round(thumb_rect, 6., p.code_bg);
                    }
                }
                preview = "";
            }
            _ => {}
        }
        self.text(
            body,
            preview,
            style,
            p.text,
            TextId::Clip {
                id: item.id.0,
                updated_at: item.updated_at,
                part: 0,
            },
        );
        if i < 9 {
            let pill = Rect::new(r.right() - 28., r.y + 8., 20., 20.);
            self.c.round(pill, 6., p.pill);
            self.label(pill, &(i + 1).to_string(), 11., p.text_secondary);
        }
        let mut meta = Vec::with_capacity(5);
        if item.kind == ClipKind::RichText {
            meta.push("HTML".to_owned());
        }
        meta.push(util::size_label(item));
        if item.kind == ClipKind::Image && item.image_width.zip(item.image_height).is_some() {
            meta.push(util::format_bytes(item.byte_size));
        }
        if let Some(app) = item.source_app.as_deref().and_then(util::display_app_name) {
            meta.push(app);
        }
        meta.push(util::relative_time(now, item.updated_at));
        let line = meta.join(" · ");
        let y = r.bottom() - CARD_PAD_BOTTOM - CARD_META_H;
        let actions = hover || s.selected == i;
        self.text(
            Rect::new(
                r.x + CARD_PAD_X,
                y + 3.,
                r.w - if actions { 100. } else { 40. },
                18.,
            ),
            &line,
            TextStyle::new(SMALL_SIZE, 16.),
            p.text_secondary,
            TextId::of(&line),
        );
        let pin = if item.pinned { Icon::Pinned } else { Icon::Pin };
        let pin_color = if item.pinned { p.pin } else { p.text_secondary };
        if actions {
            for (j, (hit, icon, col)) in [
                (HitTarget::ItemPin(i), pin, pin_color),
                (HitTarget::ItemPlain(i), Icon::Plain, p.text_secondary),
                (HitTarget::ItemDelete(i), Icon::Trash, p.danger),
            ]
            .into_iter()
            .enumerate()
            {
                self.button(
                    s,
                    Rect::new(r.right() - 80. + j as f32 * 25., y, 24., 23.),
                    hit,
                    icon,
                    col,
                );
            }
        } else if item.pinned {
            self.icon(Rect::new(r.right() - 32., y, 24., 23.), pin, pin_color);
        }
    }
    fn empty_state(&mut self, s: &UiState, c: Rect) {
        let p = self.p;
        let cy = c.y + c.h * 0.42;
        let (icon, label, show_clear) = if !s.query.is_empty() {
            (Icon::Search, "一致する項目なし", true)
        } else if s.tab == TabKind::Pinned {
            (Icon::Pin, "ピン留めなし", false)
        } else {
            (Icon::History, "履歴なし", false)
        };
        let badge = Rect::new(c.x + (c.w - 40.) / 2., cy - 36., 40., 40.);
        self.c.round(badge, 12., p.pill);
        self.icon_sized(badge, icon, 18., p.text_muted);
        self.label(
            Rect::new(c.x, cy + 12., c.w, 20.),
            label,
            13.,
            p.text_secondary,
        );
        if show_clear {
            let btn = Rect::new(c.x + (c.w - 108.) / 2., cy + 40., 108., 28.);
            self.target(btn, HitTarget::SearchClear);
            self.c.round(
                btn,
                7.,
                if s.hover == Some(HitTarget::SearchClear) {
                    p.button_hover
                } else {
                    p.pill
                },
            );
            self.c.round_stroke(btn, 7., 1., p.divider);
            self.label(btn, "検索をクリア", 11.5, p.text);
        }
    }
}
const SETTINGS_TITLE_H: f32 = 22.0;
const SETTINGS_ROW_H: f32 = 40.0;
const SETTINGS_CARD_PAD_X: f32 = 12.0;
const SETTINGS_CARD_PAD_Y: f32 = 4.0;
const SETTINGS_SECTION_GAP: f32 = 14.0;
const SETTINGS_CHIP_H: f32 = 24.0;
const SETTINGS_CHIP_GAP: f32 = 6.0;
const SETTINGS_INPUT_H: f32 = 32.0;
const SETTINGS_ADD_W: f32 = 56.0;
const SETTINGS_RESET_W: f32 = 144.0;
const SETTINGS_RESET_H: f32 = 34.0;

fn layout_chips(
    items: &[String],
    max_w: f32,
    font: &mut TextEngine,
    scale: f32,
) -> (Vec<Rect>, f32) {
    if items.is_empty() {
        return (Vec::new(), 0.0);
    }
    let style = TextStyle::new(11.5, 16.0);
    let mut rects = Vec::with_capacity(items.len());
    let mut x = 0.0f32;
    let mut y = 0.0f32;
    for item in items {
        let tw = font
            .measure(TextId::of(item), item, style, None, scale)
            .0
            / scale;
        let w = (10.0 + tw + 22.0).min(max_w);
        if x > 0.0 && x + w > max_w {
            x = 0.0;
            y += SETTINGS_CHIP_H + SETTINGS_CHIP_GAP;
        }
        rects.push(Rect::new(x, y, w, SETTINGS_CHIP_H));
        x += w + SETTINGS_CHIP_GAP;
    }
    (rects, y + SETTINGS_CHIP_H)
}

fn chip_card_height(chips_h: f32) -> f32 {
    10.0 + if chips_h > 0.0 { chips_h + 8.0 } else { 0.0 } + SETTINGS_INPUT_H + 10.0
}

pub fn measure_settings_height(
    config: &Config,
    content_w: f32,
    font: &mut TextEngine,
    scale: f32,
) -> f32 {
    let inner_w = (content_w - 2.0 * SETTINGS_CARD_PAD_X).max(40.0);
    let mut y = 4.0;
    y += SETTINGS_TITLE_H + 3.0 * SETTINGS_ROW_H + 2.0 * SETTINGS_CARD_PAD_Y + SETTINGS_SECTION_GAP;
    y += SETTINGS_TITLE_H + 5.0 * SETTINGS_ROW_H + 2.0 * SETTINGS_CARD_PAD_Y + SETTINGS_SECTION_GAP;
    let (_, excl_h) = layout_chips(&config.excluded_apps, inner_w, font, scale);
    y += SETTINGS_TITLE_H + chip_card_height(excl_h) + SETTINGS_SECTION_GAP;
    let (_, term_h) = layout_chips(&config.extra_terminals, inner_w, font, scale);
    y += SETTINGS_TITLE_H + chip_card_height(term_h) + 16.0;
    y += SETTINGS_RESET_H + 6.0;
    y
}

impl Painter<'_> {
    fn settings_section_card(&mut self, c: Rect, y: &mut f32, title: &str, card_h: f32) -> Rect {
        let p = self.p;
        self.text(
            Rect::new(c.x + 4., *y, c.w - 4., SETTINGS_TITLE_H),
            title,
            TextStyle::new(11.5, 18.).bold(),
            p.text_secondary,
            TextId::of(title),
        );
        *y += SETTINGS_TITLE_H;
        let card = Rect::new(c.x, *y, c.w, card_h);
        self.c.round(card, CARD_RADIUS, p.card);
        self.c.round_stroke(card, CARD_RADIUS, 1., p.card_border);
        *y += card_h + SETTINGS_SECTION_GAP;
        card
    }

    fn settings_row_label(&mut self, row: Rect, label: &str, divider: bool) {
        let p = self.p;
        if divider {
            self.c.round(
                Rect::new(
                    row.x + SETTINGS_CARD_PAD_X,
                    row.y,
                    row.w - 2. * SETTINGS_CARD_PAD_X,
                    1.,
                ),
                0.,
                p.divider,
            );
        }
        let style = TextStyle::new(13., 18.);
        let (_, lh) = self
            .font
            .measure(TextId::of(label), label, style, None, self.c.scale);
        let lh = lh / self.c.scale;
        self.text(
            Rect::new(
                row.x + SETTINGS_CARD_PAD_X,
                row.center_y() - lh / 2.,
                (row.w - 2. * SETTINGS_CARD_PAD_X).max(0.),
                lh + 2.,
            ),
            label,
            style,
            p.text,
            TextId::of(label),
        );
    }

    fn settings_theme_row(&mut self, s: &UiState, row: Rect, current: Theme) {
        let p = self.p;
        self.settings_row_label(row, "テーマ", false);
        let seg_w = 186.;
        let seg_h = 28.;
        let seg = Rect::new(
            row.right() - SETTINGS_CARD_PAD_X - seg_w,
            row.center_y() - seg_h / 2.,
            seg_w,
            seg_h,
        );
        self.c.round(seg, 7., p.segment);
        let item_w = seg.w / 3.;
        for (i, (theme, label)) in [
            (Theme::System, "システム"),
            (Theme::Light, "ライト"),
            (Theme::Dark, "ダーク"),
        ]
        .into_iter()
        .enumerate()
        {
            let r = Rect::new(seg.x + i as f32 * item_w, seg.y, item_w, seg.h);
            let active = theme == current;
            let hit = HitTarget::SettingsTheme(theme);
            self.target(r, hit);
            if active {
                self.c.round(r.inset(1.5, 1.5), 5.5, p.segment_active);
            } else if s.hover == Some(hit) {
                self.c.round(r.inset(1.5, 1.5), 5.5, p.button_hover);
            }
            let style = if active {
                TextStyle::new(11.5, 15.5).bold()
            } else {
                TextStyle::new(11.5, 15.5)
            };
            let color = if active { p.accent } else { p.text_secondary };
            self.label_styled(r, label, style, color);
        }
    }

    fn settings_stepper_row(
        &mut self,
        s: &UiState,
        row: Rect,
        label: &str,
        value_text: &str,
        field: NumericSetting,
        divider: bool,
    ) {
        let p = self.p;
        self.settings_row_label(row, label, divider);
        let btn_sz = 26.;
        let val_w = 76.;
        let total_w = btn_sz * 2. + val_w;
        let x0 = row.right() - SETTINGS_CARD_PAD_X - total_w;
        let by = row.center_y() - btn_sz / 2.;

        for (bx, delta, icon) in [
            (x0, -1, Icon::Minus),
            (x0 + btn_sz + val_w, 1, Icon::Plus),
        ] {
            let btn = Rect::new(bx, by, btn_sz, btn_sz);
            let hit = HitTarget::SettingsStep { field, delta };
            self.target(btn, hit);
            self.c.round(
                btn,
                6.,
                if s.hover == Some(hit) {
                    p.button_hover
                } else {
                    p.pill
                },
            );
            self.c.round_stroke(btn, 6., 1., p.divider);
            self.icon_sized(btn, icon, 13., p.text);
        }

        let val_r = Rect::new(x0 + btn_sz, row.y, val_w, row.h);
        self.label(val_r, value_text, 12.5, p.text);
    }

    fn settings_toggle_row(
        &mut self,
        s: &UiState,
        row: Rect,
        label: &str,
        on: bool,
        field: BoolSetting,
        divider: bool,
    ) {
        let p = self.p;
        self.settings_row_label(row, label, divider);
        let sw_w = 38.;
        let sw_h = 22.;
        let sw = Rect::new(
            row.right() - SETTINGS_CARD_PAD_X - sw_w,
            row.center_y() - sw_h / 2.,
            sw_w,
            sw_h,
        );
        let hit = HitTarget::SettingsToggle(field);
        self.target(sw, hit);
        if on {
            self.c.round(sw, sw_h / 2., p.accent);
        } else {
            self.c.round(sw, sw_h / 2., p.segment);
            self.c.round_stroke(
                sw,
                sw_h / 2.,
                1.,
                if s.hover == Some(hit) {
                    p.accent_border
                } else {
                    p.field_border
                },
            );
        }
        let knob_sz = 16.;
        let knob_x = if on {
            sw.right() - knob_sz - 3.
        } else {
            sw.x + 3.
        };
        let knob = Rect::new(knob_x, sw.center_y() - knob_sz / 2., knob_sz, knob_sz);
        self.c.round(
            knob,
            knob_sz / 2.,
            if on { p.accent_text } else { p.text_muted },
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn settings_chip_section(
        &mut self,
        s: &UiState,
        st: &SettingsState,
        c: Rect,
        y: &mut f32,
        title: &str,
        items: &[String],
        field: SettingsField,
    ) {
        let p = self.p;
        let inner_w = (c.w - 2. * SETTINGS_CARD_PAD_X).max(40.);
        let scale = self.c.scale;
        let (chips, chips_h) = layout_chips(items, inner_w, self.font, scale);
        let card_h = chip_card_height(chips_h);
        let card = self.settings_section_card(c, y, title, card_h);
        let x0 = card.x + SETTINGS_CARD_PAD_X;
        let mut cy = card.y + 10.;
        let chip_style = TextStyle::new(11.5, 16.);

        for (index, (item, rel)) in items.iter().zip(chips).enumerate() {
            let chip = Rect::new(x0 + rel.x, cy + rel.y, rel.w, rel.h);
            self.c.round(chip, 12., p.pill);
            self.c.round_stroke(chip, 12., 1., p.divider);
            let text_w = (chip.w - 10. - 20.).max(8.);
            let (_, lh) = self
                .font
                .measure(TextId::of(item), item, chip_style, None, scale);
            let lh = lh / scale;
            self.text(
                Rect::new(chip.x + 10., chip.center_y() - lh / 2., text_w, lh + 2.),
                item,
                chip_style,
                p.text,
                TextId::of(item),
            );
            let close_r = Rect::new(chip.right() - 20., chip.y + 2., 18., chip.h - 4.);
            let remove_hit = HitTarget::SettingsRemoveChip { field, index };
            self.target(close_r, remove_hit);
            let close_color = if s.hover == Some(remove_hit) {
                self.c.round(close_r, 9., p.button_hover);
                p.danger
            } else {
                p.text_muted
            };
            self.icon_sized(close_r, Icon::Clear, 10., close_color);
        }
        if chips_h > 0. {
            cy += chips_h + 8.;
        }

        let input_w = (inner_w - SETTINGS_ADD_W - 8.).max(60.);
        let input_r = Rect::new(x0, cy, input_w, SETTINGS_INPUT_H);
        let focused = st.active_input == Some(field);
        self.target(input_r, HitTarget::SettingsInput(field));
        self.c.round(input_r, 7., p.field);
        self.c.round_stroke(
            input_r,
            7.,
            1.,
            if focused {
                p.accent_border
            } else {
                p.field_border
            },
        );

        let draft = st.draft(field);
        let pre = if focused { s.preedit.as_ref() } else { None };
        let value = format!("{draft}{}", pre.map_or("", |v| v.text.as_str()));
        let edit = Rect::new(
            input_r.x + 10.,
            input_r.center_y() - 9.,
            (input_r.w - 20.).max(20.),
            18.,
        );
        let style = TextStyle::new(12.5, 18.);
        let (start, end, caret) =
            self.font
                .with_layout(TextId::of(&value), &value, style, None, scale, |l| {
                    (
                        l.x_at_byte(draft.len()) / scale,
                        l.width / scale,
                        l.x_at_byte(draft.len() + pre.and_then(|v| v.cursor).map_or(0, |v| v.0))
                            / scale,
                    )
                });
        if value.is_empty() {
            self.text(
                Rect::new(edit.x + 4., edit.y, (edit.w - 4.).max(0.), edit.h),
                "アプリ名",
                style,
                p.text_muted,
                TextId::of("アプリ名"),
            );
        } else {
            let old = self.clip;
            self.clip = intersect(edit, old);
            let offset = (caret - edit.w + 2.).max(0.);
            self.text(
                Rect::new(edit.x - offset, edit.y, end + 2., edit.h),
                &value,
                style,
                p.text,
                TextId::of(&value),
            );
            if pre.is_some() {
                let u = intersect(
                    Rect::new(
                        edit.x + start - offset,
                        edit.bottom() - 1.5,
                        end - start,
                        1.5,
                    ),
                    edit,
                );
                self.c.round(u, 0., p.accent);
            }
            self.clip = old;
        }
        if focused {
            if edit.intersects(&c) {
                let caret_x = edit.x + caret.min(edit.w - 2.);
                self.hits.active_input_rect = Some(intersect(
                    Rect::new(caret_x, edit.y, 2., edit.h),
                    c,
                ));
            }
            if pre.is_none_or(|v| v.cursor.is_some()) {
                self.c.round(
                    Rect::new(edit.x + caret.min(edit.w - 2.), edit.y + 1., 1.5, 16.),
                    0.75,
                    p.accent,
                );
            }
        }

        let add_r = Rect::new(input_r.right() + 8., cy, SETTINGS_ADD_W, SETTINGS_INPUT_H);
        let add_hit = HitTarget::SettingsAddChip(field);
        self.target(add_r, add_hit);
        let has_draft = !draft.trim().is_empty();
        if has_draft {
            self.c.round(add_r, 7., p.accent);
            self.label_styled(add_r, "追加", TextStyle::new(12., 16.).bold(), p.accent_text);
        } else {
            self.c.round(
                add_r,
                7.,
                if s.hover == Some(add_hit) {
                    p.button_hover
                } else {
                    p.pill
                },
            );
            self.c.round_stroke(add_r, 7., 1., p.divider);
            self.label(add_r, "追加", 12., p.text_secondary);
        }
    }

    fn settings_content(&mut self, s: &UiState, st: &SettingsState, c: Rect) {
        let p = self.p;
        let cfg = &s.config;
        let mut y = c.y - s.scroll.offset + 4.;

        let disp_h = 3. * SETTINGS_ROW_H + 2. * SETTINGS_CARD_PAD_Y;
        let disp = self.settings_section_card(c, &mut y, "表示", disp_h);
        let r0 = Rect::new(disp.x, disp.y + SETTINGS_CARD_PAD_Y, disp.w, SETTINGS_ROW_H);
        let r1 = Rect::new(disp.x, r0.bottom(), disp.w, SETTINGS_ROW_H);
        let r2 = Rect::new(disp.x, r1.bottom(), disp.w, SETTINGS_ROW_H);
        self.settings_theme_row(s, r0, cfg.theme);
        self.settings_stepper_row(
            s,
            r1,
            "幅",
            &format!("{} px", cfg.popup_width),
            NumericSetting::PopupWidth,
            true,
        );
        self.settings_stepper_row(
            s,
            r2,
            "高さ",
            &format!("{} px", cfg.popup_height),
            NumericSetting::PopupHeight,
            true,
        );

        let hist_h = 5. * SETTINGS_ROW_H + 2. * SETTINGS_CARD_PAD_Y;
        let hist = self.settings_section_card(c, &mut y, "履歴", hist_h);
        let hr0 = Rect::new(hist.x, hist.y + SETTINGS_CARD_PAD_Y, hist.w, SETTINGS_ROW_H);
        let hr1 = Rect::new(hist.x, hr0.bottom(), hist.w, SETTINGS_ROW_H);
        let hr2 = Rect::new(hist.x, hr1.bottom(), hist.w, SETTINGS_ROW_H);
        let hr3 = Rect::new(hist.x, hr2.bottom(), hist.w, SETTINGS_ROW_H);
        let hr4 = Rect::new(hist.x, hr3.bottom(), hist.w, SETTINGS_ROW_H);
        self.settings_stepper_row(
            s,
            hr0,
            "最大保存件数",
            &format!("{} 件", cfg.max_history),
            NumericSetting::MaxHistory,
            false,
        );
        self.settings_stepper_row(
            s,
            hr1,
            "最大サイズ",
            &format!("{} MiB", cfg.max_item_size_mib),
            NumericSetting::MaxItemSizeMib,
            true,
        );
        self.settings_toggle_row(
            s,
            hr2,
            "画像を保存",
            cfg.store_images,
            BoolSetting::StoreImages,
            true,
        );
        self.settings_toggle_row(
            s,
            hr3,
            "起動時に一時停止",
            cfg.start_paused,
            BoolSetting::StartPaused,
            true,
        );
        self.settings_toggle_row(
            s,
            hr4,
            "起動時に未ピンを削除",
            cfg.clear_unpinned_on_boot,
            BoolSetting::ClearUnpinnedOnBoot,
            true,
        );

        self.settings_chip_section(
            s,
            st,
            c,
            &mut y,
            "除外アプリ",
            &cfg.excluded_apps,
            SettingsField::ExcludedApp,
        );
        self.settings_chip_section(
            s,
            st,
            c,
            &mut y,
            "端末アプリ",
            &cfg.extra_terminals,
            SettingsField::ExtraTerminal,
        );

        // 下部アクションの位置は最後のセクションギャップ(14.0)との差(+2.0)で 16.0 の余白を取る
        y += 2.;
        let reset_r = Rect::new(
            c.x + (c.w - SETTINGS_RESET_W) / 2.,
            y,
            SETTINGS_RESET_W,
            SETTINGS_RESET_H,
        );
        self.target(reset_r, HitTarget::SettingsReset);
        if st.confirm_reset {
            self.c.round(reset_r, 8., p.danger);
            self.label_styled(
                reset_r,
                "本当に戻す",
                TextStyle::new(12.5, 16.).bold(),
                p.body,
            );
        } else {
            self.c.round(
                reset_r,
                8.,
                if s.hover == Some(HitTarget::SettingsReset) {
                    p.button_hover
                } else {
                    p.pill
                },
            );
            self.c.round_stroke(reset_r, 8., 1., p.divider);
            self.label(reset_r, "既定に戻す", 12.5, p.text);
        }
    }

    fn footer_hints(&mut self, r: Rect, s: &UiState) {
        let p = self.p;
        let hints: &[(&str, &str)] = match &s.mode {
            ViewMode::Settings(st) if st.active_input.is_some() => {
                &[("Enter", "追加"), ("Esc", "入力解除")]
            }
            ViewMode::Settings(_) => &[("Esc", "戻る")],
            ViewMode::Browser if s.is_list_tab() => &[
                ("Enter", "貼付"),
                ("Shift+Enter", "プレーン"),
                ("Alt+1-9", "即貼付"),
                ("Esc", "閉じる"),
            ],
            ViewMode::Browser => &[
                ("↑↓←→", "移動"),
                ("Enter", "貼付"),
                ("Ctrl+C", "コピー"),
                ("Esc", "閉じる"),
            ],
        };
        let key_style = TextStyle::new(10., 14.);
        let label_style = TextStyle::new(10.5, 14.);
        let scale = self.c.scale;
        let mut widths = [(0.0f32, 0.0f32); 4];
        let mut total = 0.0f32;
        for (idx, (k, l)) in hints.iter().enumerate() {
            let kw = self
                .font
                .measure(TextId::of(k), k, key_style, None, scale)
                .0
                / scale
                + 10.;
            let lw = self
                .font
                .measure(TextId::of(l), l, label_style, None, scale)
                .0
                / scale;
            widths[idx] = (kw, lw);
            total += kw + 4. + lw;
            if idx + 1 < hints.len() {
                total += 12.;
            }
        }
        let mut x = r.x + ((r.w - total) / 2.).max(PAD);
        for (idx, (k, l)) in hints.iter().enumerate() {
            let (kw, lw) = widths[idx];
            let cap = Rect::new(x, r.center_y() - 8.5, kw, 17.);
            self.c.round(cap, 4., p.pill);
            self.c.round_stroke(cap, 4., 1., p.divider);
            self.label(cap, k, 10., p.text_secondary);
            x += kw + 4.;
            self.text(
                Rect::new(x, r.center_y() - 7., lw + 2., 15.),
                l,
                label_style,
                p.text_muted,
                TextId::of(l),
            );
            x += lw + 12.;
        }
    }
}
pub fn render(
    image: &mut Pixmap,
    s: &UiState,
    scale: f32,
    p: Palette,
    font: &mut TextEngine,
    cache: &mut ThumbnailCache,
) -> Targets {
    image.fill(tiny_skia::Color::TRANSPARENT);
    let f = s.frame();
    let mut v = Painter {
        c: Canvas {
            image,
            scale,
            mask: None,
        },
        font,
        p,
        clip: f.body,
        hits: Targets::default(),
    };
    v.c.shadow(f.body, BODY_RADIUS, p.shadow);
    v.c.round(f.body, BODY_RADIUS, p.body);
    v.c.round_stroke(f.body, BODY_RADIUS, 1., p.body_border);
    v.drag_bar(s, f);
    v.target(f.header, HitTarget::WindowDrag);
    if s.is_settings() {
        v.settings_header(s, f);
    } else {
        v.header(s, f);
    }
    let c = f.content;
    let top = s.scroll.offset;
    v.clip = c;
    v.c.mask = v.c.clip(c, 0.);
    if let ViewMode::Settings(st) = &s.mode {
        v.settings_content(s, st, c);
    } else if let Some(kind) = s.expression_kind() {
        if s.cells.is_empty() {
            v.empty_state(s, c);
        } else {
            let spec = GridSpec::for_kind(kind);
            for (label, y) in [
                ("最近使用", s.grid.recent_label_top()),
                ("すべて", s.grid.all_label_top()),
            ] {
                if let Some(y) = y {
                    v.text(
                        Rect::new(c.x + 5., c.y + y - top, c.w, SECTION_LABEL_H),
                        label,
                        TextStyle::new(11.5, 20.).bold(),
                        p.text_secondary,
                        TextId::of(label),
                    );
                }
            }
            for (row, &y) in s
                .grid
                .row_tops
                .iter()
                .enumerate()
                .skip_while(|(_, y)| **y + s.grid.cell_h <= top)
                .take_while(|(_, y)| **y < top + c.h)
            {
                for (col, i) in s.grid.rows[row].clone().enumerate() {
                    let w = c.w / spec.cols as f32;
                    let r = Rect::new(c.x + col as f32 * w, c.y + y - top, w, spec.cell_h)
                        .inset(2., 2.);
                    v.target(r, HitTarget::Cell(i));
                    if s.selected == i {
                        v.c.round(r, 8., p.card_selected);
                        v.c.round_stroke(r, 8., 1.25, p.accent_border);
                    } else if s.hover == Some(HitTarget::Cell(i)) {
                        v.c.round(r, 8., p.card_hover);
                    }
                    let cell_style = if kind == clipdeck_core::model::ExpressionKind::Emoji {
                        TextStyle::new(spec.font_size, spec.font_size + 4.).emoji()
                    } else {
                        TextStyle::new(spec.font_size, spec.font_size + 4.)
                    };
                    v.label_styled(r, s.cells[i].value(), cell_style, p.text);
                }
            }
        }
    } else if s.items.is_empty() {
        v.empty_state(s, c);
    } else {
        let now = now_ms();
        let start = s.boxes.partition_point(|b| b.top + b.height <= top);
        for (i, b) in s
            .boxes
            .iter()
            .enumerate()
            .skip(start)
            .take_while(|(_, b)| b.top < c.h + top)
        {
            v.card(
                s,
                i,
                Rect::new(c.x, c.y + b.top - top, c.w, b.height),
                cache,
                now,
            );
        }
    }
    v.c.mask = None;
    v.clip = f.body;
    if s.max_scroll() > 0. {
        let h = (c.h * c.h / (c.h + s.max_scroll())).max(20.);
        let r = Rect::new(
            c.right() + 2.,
            c.y + (c.h - h) * top / s.max_scroll(),
            4.,
            h,
        );
        v.c.round(r, 2., p.scrollbar);
        v.hits.scrollbar = Some(r);
    }
    if !s.is_settings() {
        if let Some((r, (cell, kind))) = f
            .detail
            .zip(s.cells.get(s.selected).zip(s.expression_kind()))
        {
            if let Some(entry) = cell.entry(kind) {
                v.label(r, entry.ja, 12., p.text_secondary);
            }
        }
    }
    v.c.round(
        Rect::new(f.footer.x + PAD, f.footer.y, f.footer.w - 2. * PAD, 1.),
        0.,
        p.divider,
    );
    v.target(f.footer, HitTarget::WindowDrag);
    v.footer_hints(f.footer, s);
    v.hits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidpi_snapshot_keeps_shadow_margin_and_expression_highlight() {
        let scene = SnapshotScene {
            tab: TabKind::Emoji,
            light: true,
            ..Default::default()
        };
        let pix = render_snapshot(&scene, 2.);
        assert_eq!((pix.width(), pix.height()), (908, 1208));
        assert_eq!(pix.pixel(0, 0).unwrap().alpha(), 0);
        let frame = Frame::new(
            DEFAULT_BODY_W,
            DEFAULT_BODY_H,
            SHADOW_MARGIN,
            TabKind::Emoji,
        );
        let x = ((frame.content.x + 8.) * 2.) as u32;
        let y = ((frame.content.y + 8.) * 2.) as u32;
        let color = pix.pixel(x, y).unwrap().demultiply();
        let expected = Palette::LIGHT.card_selected;
        assert_eq!(
            (color.red(), color.green(), color.blue()),
            (expected.r, expected.g, expected.b)
        );
    }

    #[test]
    fn settings_snapshot_and_drag_targets_render_cleanly() {
        let cfg = Config {
            excluded_apps: vec!["org.keepassxc.KeePassXC".into()],
            extra_terminals: vec!["kitty".into()],
            ..Config::default()
        };
        let scene = SnapshotScene {
            settings: true,
            config: Some(cfg.clone()),
            ..Default::default()
        };
        let pix = render_snapshot(&scene, 2.);
        assert_eq!(
            (pix.width(), pix.height()),
            (
                ((cfg.popup_width as f32 + 2. * SHADOW_MARGIN) * 2.) as u32,
                ((cfg.popup_height as f32 + 2. * SHADOW_MARGIN) * 2.) as u32
            )
        );

        let mut s = UiState::new_with_config(cfg, SHADOW_MARGIN);
        s.open_settings();
        s.click(HitTarget::SettingsInput(SettingsField::ExcludedApp));
        let mut font = TextEngine::new();
        let f = s.frame();
        s.settings_height = measure_settings_height(&s.config, f.content.w, &mut font, 1.);
        let mut img = Pixmap::new(f.window_w as u32, f.window_h as u32).unwrap();
        let targets = render(
            &mut img,
            &s,
            1.,
            Palette::DARK,
            &mut font,
            &mut ThumbnailCache::default(),
        );
        assert_eq!(
            targets.hit(f.drag_bar.x + 10., f.drag_bar.center_y()),
            Some(HitTarget::WindowDrag)
        );
        assert_eq!(
            targets.hit(f.header.x + PAD + 14., f.header.center_y()),
            Some(HitTarget::SettingsBack)
        );
        assert_eq!(
            targets.hit(f.header.right() - 20., f.header.center_y()),
            Some(HitTarget::WindowDrag)
        );
        assert!(targets.active_input_rect.is_some());
    }
}
