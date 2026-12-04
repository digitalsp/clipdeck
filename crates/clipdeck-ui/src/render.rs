use crate::{
    geometry::*,
    icons::{self, Icon},
    paint::Canvas,
    state::{HitTarget, UiState},
    text::{TextEngine, TextId, TextStyle},
    theme::{Palette, Rgba},
    thumbs::ThumbnailCache,
    util,
};
use clipdeck_core::{
    classify,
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
}
pub fn render_snapshot(scene: &SnapshotScene, scale: f32) -> Pixmap {
    let scale = if scale.is_finite() {
        scale.clamp(0.5, 4.)
    } else {
        1.
    };
    let mut s = UiState::new(DEFAULT_BODY_W, DEFAULT_BODY_H, SHADOW_MARGIN, false);
    s.set_tab(scene.tab);
    s.insert_text(&scene.query);
    s.on_items(s.list_request_id, scene.items.clone());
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
        &mut TextEngine::new(),
        &mut ThumbnailCache::default(),
    );
    image
}

#[derive(Default)]
pub struct Targets {
    entries: Vec<(Rect, HitTarget)>,
    pub scrollbar: Option<Rect>,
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
        let style = TextStyle::new(size, size + 4.);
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
        icons::draw(
            &mut self.c,
            i,
            Rect::new(r.x + (r.w - 16.) / 2., r.center_y() - 8., 16., 16.),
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
    fn header(&mut self, s: &UiState, f: Frame) {
        let p = self.p;
        let row = f.header.inset(PAD, 7.);
        let clear_w = if s.confirm_clear { 92. } else { 28. };
        let tab_w = ((row.w - clear_w - 34.) / 5.).min(68.);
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
            if active || s.hover == Some(HitTarget::Tab(tab)) {
                self.c.round(r.inset(1., 1.), 7., p.segment_active);
            }
            let color = if active { p.accent } else { p.text_secondary };
            if tab_w >= 54. {
                self.icon(Rect::new(r.x + 2., r.y, 19., r.h), icon, color);
                self.label(
                    Rect::new(r.x + 19., r.y, r.w - 19., r.h),
                    tab.label(),
                    11.,
                    color,
                );
            } else {
                self.icon(r, icon, color);
            }
        }
        let clear = Rect::new(row.right() - clear_w, row.y, clear_w, row.h);
        self.button(
            s,
            Rect::new(clear.x - 30., row.y, 28., row.h),
            HitTarget::Pause,
            if s.paused { Icon::Resume } else { Icon::Pause },
            if s.paused { p.paused } else { p.text_secondary },
        );
        if s.confirm_clear {
            self.target(clear, HitTarget::ClearAll);
            self.c.round(clear, 8., p.danger);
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
        let field = f.search.inset(PAD, 3.);
        self.c.round(field, 8., p.field_border);
        self.c.round(field.inset(1., 1.), 7., p.field);
        self.icon(
            Rect::new(field.x + 3., field.y, 26., field.h),
            Icon::Search,
            p.text_muted,
        );
        let edit = Rect::new(field.x + 32., field.center_y() - 10., field.w - 62., 20.);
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
            self.text(edit, "検索", style, p.text_muted, TextId::of("検索"));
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
                    Rect::new(edit.x + start - offset, edit.bottom() - 1., end - start, 1.),
                    edit,
                );
                self.c.round(u, 0., p.accent);
            }
            self.clip = old;
            if !s.query.is_empty() {
                self.button(
                    s,
                    Rect::new(field.right() - 28., field.y, 26., field.h),
                    HitTarget::SearchClear,
                    Icon::Clear,
                    p.text_muted,
                );
            }
        }
        if pre.is_none_or(|v| v.cursor.is_some()) {
            self.c.round(
                Rect::new(edit.x + caret.min(edit.w - 2.), edit.y + 2., 1., 16.),
                0.,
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
        self.c.round(
            r,
            CARD_RADIUS,
            if i == s.selected {
                p.card_selected
            } else if hover {
                p.card_hover
            } else {
                p.card
            },
        );
        if i == s.selected {
            self.c
                .round(Rect::new(r.x, r.y + 9., 3., r.h - 18.), 1.5, p.accent);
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
                    self.c.round(
                        Rect::new(body.x, body.y, SWATCH, SWATCH),
                        6.,
                        Rgba {
                            r: v.r,
                            g: v.g,
                            b: v.b,
                            a: v.a,
                        },
                    );
                    body.x += 36.;
                    body.w -= 36.;
                }
            }
            ClipKind::Code => {
                self.c.round(body, 6., p.code_bg);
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
    v.c.round(f.body, BODY_RADIUS, p.body_border);
    v.c.round(f.body.inset(1., 1.), BODY_RADIUS - 1., p.body);
    v.c.round(
        Rect::new(
            f.body.x + BODY_RADIUS,
            f.body.y + 1.,
            f.body.w - 2. * BODY_RADIUS,
            1.,
        ),
        0.,
        p.body_border,
    );
    v.header(s, f);
    let c = f.content;
    let top = s.scroll.offset;
    v.clip = c;
    v.c.mask = v.c.clip(c, 0.);
    if let Some(kind) = s.expression_kind() {
        let spec = GridSpec::for_kind(kind);
        for (label, y) in [
            ("最近使用", s.grid.recent_label_top()),
            ("すべて", s.grid.all_label_top()),
        ] {
            if let Some(y) = y {
                v.text(
                    Rect::new(c.x + 5., c.y + y - top, c.w, SECTION_LABEL_H),
                    label,
                    TextStyle::new(12., 20.),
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
                let r =
                    Rect::new(c.x + col as f32 * w, c.y + y - top, w, spec.cell_h).inset(2., 2.);
                v.target(r, HitTarget::Cell(i));
                if s.selected == i || s.hover == Some(HitTarget::Cell(i)) {
                    v.c.round(r, 8., p.card_selected);
                }
                v.label(r, s.cells[i].value(), spec.font_size, p.text);
            }
        }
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
    if let Some((r, (cell, kind))) = f
        .detail
        .zip(s.cells.get(s.selected).zip(s.expression_kind()))
    {
        if let Some(entry) = cell.entry(kind) {
            v.label(r, entry.ja, 12., p.text_secondary);
        }
    }
    v.c.round(
        Rect::new(f.footer.x + PAD, f.footer.y, f.footer.w - 2. * PAD, 1.),
        0.,
        p.divider,
    );
    v.label(
        f.footer,
        "↑ ↓  選択        Enter  貼り付け        Esc  閉じる",
        11.,
        p.text_muted,
    );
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
}
