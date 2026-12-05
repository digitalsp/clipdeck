//! 論理ピクセル単位のレイアウト

use clipdeck_core::classify;
use clipdeck_core::model::{ClipKind, ClipSummary, ExpressionKind, TabKind};

use crate::util::estimate_wrapped_lines;

pub const DEFAULT_BODY_W: f32 = 430.0;
pub const DEFAULT_BODY_H: f32 = 580.0;
/// 透過できる環境で本体の外側に確保する影の余白
pub const SHADOW_MARGIN: f32 = 12.0;
pub const BODY_RADIUS: f32 = 14.0;

pub const PAD: f32 = 10.0;
pub const DRAG_BAR_H: f32 = 16.0;
pub const HEADER_H: f32 = 44.0;
pub const SEARCH_H: f32 = 40.0;
pub const FILTER_H: f32 = 28.0;
pub const FOOTER_H: f32 = 26.0;

pub const CARD_GAP: f32 = 6.0;
pub const CARD_RADIUS: f32 = 10.0;
pub const CARD_PAD_X: f32 = 12.0;
pub const CARD_PAD_TOP: f32 = 10.0;
pub const CARD_META_GAP: f32 = 7.0;
pub const CARD_META_H: f32 = 22.0;
pub const CARD_PAD_BOTTOM: f32 = 7.0;
/// 右上の番号ピルのために本文の右側を空ける幅
pub const NUMBER_PILL_SPACE: f32 = 24.0;

pub const TEXT_SIZE: f32 = 13.5;
pub const TEXT_LINE: f32 = 20.0;
pub const CODE_SIZE: f32 = 12.5;
pub const CODE_LINE: f32 = 18.0;
pub const CODE_PAD: f32 = 8.0;
pub const SMALL_SIZE: f32 = 11.5;
pub const SWATCH: f32 = 28.0;
pub const THUMB_MAX_H: f32 = 112.0;
pub const URL_HEAD_H: f32 = 20.0;
pub const URL_HEAD_GAP: f32 = 6.0;

pub const PREVIEW_MAX_LINES: u32 = 3;
pub const URL_MAX_LINES: u32 = 2;
pub const SECTION_LABEL_H: f32 = 24.0;
pub const SECTION_GAP: f32 = 8.0;
pub const SYMBOL_DETAIL_H: f32 = 28.0;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }

    pub fn intersects(&self, other: &Self) -> bool {
        self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }

    pub fn inset(&self, dx: f32, dy: f32) -> Self {
        Self::new(
            self.x + dx,
            self.y + dy,
            (self.w - 2.0 * dx).max(0.0),
            (self.h - 2.0 * dy).max(0.0),
        )
    }

    pub fn center_y(&self) -> f32 {
        self.y + self.h / 2.0
    }
}

/// ウィンドウ内の各領域（論理ピクセル、ウィンドウ左上が原点）
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub window_w: f32,
    pub window_h: f32,
    pub body: Rect,
    pub drag_bar: Rect,
    pub header: Rect,
    pub search: Rect,
    pub filter: Option<Rect>,
    /// スクロールする領域
    pub content: Rect,
    /// 記号タブで選択中の記号の名称を出す領域
    pub detail: Option<Rect>,
    pub footer: Rect,
}

impl Frame {
    pub fn new(body_w: f32, body_h: f32, margin: f32, tab: TabKind) -> Self {
        let body = Rect::new(margin, margin, body_w, body_h);
        let drag_bar = Rect::new(body.x, body.y, body.w, DRAG_BAR_H);
        let header = Rect::new(body.x, drag_bar.bottom(), body.w, HEADER_H);
        let search = Rect::new(body.x, header.bottom(), body.w, SEARCH_H);
        let filter =
            (tab == TabKind::History).then(|| Rect::new(body.x, search.bottom(), body.w, FILTER_H));
        let content_top = filter.map_or(search.bottom(), |f| f.bottom()) + 4.0;
        let footer = Rect::new(body.x, body.bottom() - FOOTER_H, body.w, FOOTER_H);
        let detail = (tab == TabKind::Symbols).then(|| {
            Rect::new(
                body.x + PAD,
                footer.y - SYMBOL_DETAIL_H,
                body.w - 2.0 * PAD,
                SYMBOL_DETAIL_H,
            )
        });
        let content_bottom = detail.map_or(footer.y, |d| d.y);
        let content = Rect::new(
            body.x + PAD,
            content_top,
            body.w - 2.0 * PAD,
            (content_bottom - content_top).max(0.0),
        );
        Self {
            window_w: body_w + 2.0 * margin,
            window_h: body_h + 2.0 * margin,
            body,
            drag_bar,
            header,
            search,
            filter,
            content,
            detail,
            footer,
        }
    }

    pub fn new_settings(body_w: f32, body_h: f32, margin: f32) -> Self {
        let body = Rect::new(margin, margin, body_w, body_h);
        let drag_bar = Rect::new(body.x, body.y, body.w, DRAG_BAR_H);
        let header = Rect::new(body.x, drag_bar.bottom(), body.w, HEADER_H);
        let search = Rect::new(body.x, header.bottom(), body.w, 0.0);
        let footer = Rect::new(body.x, body.bottom() - FOOTER_H, body.w, FOOTER_H);
        let content_top = header.bottom() + 4.0;
        let content = Rect::new(
            body.x + PAD,
            content_top,
            body.w - 2.0 * PAD,
            (footer.y - content_top).max(0.0),
        );
        Self {
            window_w: body_w + 2.0 * margin,
            window_h: body_h + 2.0 * margin,
            body,
            drag_bar,
            header,
            search,
            filter: None,
            content,
            detail: None,
            footer,
        }
    }
}

/// カードの縦方向の配置（コンテンツ領域の先頭からの距離）
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ItemBox {
    pub top: f32,
    pub height: f32,
    /// 本文の行数（テキスト・コード・URL・ファイル一覧）
    pub lines: u32,
    /// サムネイルの表示サイズ
    pub thumb: Option<(f32, f32)>,
}

/// 本文テキストに使える幅
pub fn card_text_width(card_w: f32) -> f32 {
    (card_w - 2.0 * CARD_PAD_X - NUMBER_PILL_SPACE).max(40.0)
}

/// サムネイルの表示サイズ。元画像より拡大せず、幅と最大高さに収める
pub fn thumb_size(item: &ClipSummary, max_w: f32) -> Option<(f32, f32)> {
    let (w, h) = (item.image_width? as f32, item.image_height? as f32);
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let scale = (max_w / w).min(THUMB_MAX_H / h).min(1.0);
    Some(((w * scale).max(1.0), (h * scale).max(1.0)))
}

pub fn file_names(item: &ClipSummary) -> Vec<String> {
    let names = classify::file_uri_names(&item.preview_text);
    if names.is_empty() {
        item.preview_text.lines().map(str::to_owned).collect()
    } else {
        names
    }
}

/// カード本文の高さと行数
fn card_body(item: &ClipSummary, card_w: f32) -> (f32, u32, Option<(f32, f32)>) {
    let text_w = card_text_width(card_w);
    match item.kind {
        ClipKind::PlainText | ClipKind::RichText => {
            let lines =
                estimate_wrapped_lines(&item.preview_text, text_w / TEXT_SIZE, PREVIEW_MAX_LINES);
            (lines as f32 * TEXT_LINE, lines, None)
        }
        ClipKind::Code => {
            let lines = (item.preview_text.lines().count() as u32).clamp(1, PREVIEW_MAX_LINES);
            (lines as f32 * CODE_LINE + 2.0 * CODE_PAD, lines, None)
        }
        ClipKind::Url => {
            let lines =
                estimate_wrapped_lines(&item.preview_text, text_w / TEXT_SIZE, URL_MAX_LINES);
            (
                URL_HEAD_H + URL_HEAD_GAP + lines as f32 * TEXT_LINE,
                lines,
                None,
            )
        }
        ClipKind::Color => (SWATCH, 1, None),
        ClipKind::Image => {
            let thumb = thumb_size(item, text_w);
            let h = thumb.map_or(40.0, |(_, h)| h.max(24.0));
            (h, 1, thumb)
        }
        ClipKind::FileUris => {
            let lines = (file_names(item).len() as u32).clamp(1, PREVIEW_MAX_LINES);
            (lines as f32 * TEXT_LINE, lines, None)
        }
    }
}

/// 全カードの位置を求める。戻り値の 2 番目は全体の高さ
pub fn layout_items(items: &[ClipSummary], card_w: f32) -> (Vec<ItemBox>, f32) {
    let mut top = 0.0;
    let boxes = items
        .iter()
        .map(|item| {
            let (body, lines, thumb) = card_body(item, card_w);
            let height = CARD_PAD_TOP + body + CARD_META_GAP + CARD_META_H + CARD_PAD_BOTTOM;
            let b = ItemBox {
                top,
                height,
                lines,
                thumb,
            };
            top += height + CARD_GAP;
            b
        })
        .collect();
    (boxes, (top - CARD_GAP).max(0.0))
}

/// 表現タブのグリッド設定
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridSpec {
    pub cols: usize,
    pub cell_h: f32,
    pub font_size: f32,
    /// 「最近使用」に出す最大件数
    pub recent_max: usize,
}

impl GridSpec {
    pub const fn for_kind(kind: ExpressionKind) -> Self {
        match kind {
            ExpressionKind::Emoji => Self {
                cols: 8,
                cell_h: 48.0,
                font_size: 25.0,
                recent_max: 8,
            },
            ExpressionKind::Kaomoji => Self {
                cols: 2,
                cell_h: 42.0,
                font_size: 14.0,
                recent_max: 4,
            },
            ExpressionKind::Symbol => Self {
                cols: 7,
                cell_h: 50.0,
                font_size: 21.0,
                recent_max: 7,
            },
        }
    }
}

/// 「最近使用」と全件の 2 区画を持つグリッドの配置
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GridLayout {
    pub cols: usize,
    pub cell_h: f32,
    pub recent_count: usize,
    pub total: usize,
    /// 見た目上の各行に含まれるセルの範囲
    pub rows: Vec<std::ops::Range<usize>>,
    /// 各行の上端（コンテンツ先頭から）
    pub row_tops: Vec<f32>,
    pub height: f32,
}

impl GridLayout {
    pub fn new(spec: GridSpec, recent_count: usize, total: usize) -> Self {
        let cols = spec.cols.max(1);
        let mut rows = Vec::new();
        let mut row_tops = Vec::new();
        let mut y = 0.0;
        if recent_count > 0 {
            y += SECTION_LABEL_H;
            let mut start = 0;
            while start < recent_count {
                let end = (start + cols).min(recent_count);
                rows.push(start..end);
                row_tops.push(y);
                y += spec.cell_h;
                start = end;
            }
            y += SECTION_GAP;
            if total > recent_count {
                y += SECTION_LABEL_H;
            }
        }
        let mut start = recent_count;
        while start < total {
            let end = (start + cols).min(total);
            rows.push(start..end);
            row_tops.push(y);
            y += spec.cell_h;
            start = end;
        }
        Self {
            cols,
            cell_h: spec.cell_h,
            recent_count,
            total,
            rows,
            row_tops,
            height: y,
        }
    }

    pub fn row_of(&self, index: usize) -> Option<usize> {
        self.rows.iter().position(|r| r.contains(&index))
    }

    /// セルの位置（コンテンツ先頭からの座標、幅は `content_w` を列数で割る）
    pub fn cell_rect(&self, index: usize, content_w: f32) -> Option<Rect> {
        let row = self.row_of(index)?;
        let range = &self.rows[row];
        let col = index - range.start;
        let cell_w = content_w / self.cols as f32;
        Some(Rect::new(
            col as f32 * cell_w,
            self.row_tops[row],
            cell_w,
            self.cell_h,
        ))
    }

    /// 上下の行で、同じ列に最も近いセルへ移動する
    pub fn vertical_neighbor(&self, index: usize, down: bool) -> usize {
        let Some(row) = self.row_of(index) else {
            return index;
        };
        let target = if down {
            row + 1
        } else if let Some(r) = row.checked_sub(1) {
            r
        } else {
            return index;
        };
        let Some(range) = self.rows.get(target) else {
            return index;
        };
        let col = index - self.rows[row].start;
        (range.start + col).min(range.end - 1)
    }

    /// 「最近使用」の見出し位置（区画がなければ `None`）
    pub fn recent_label_top(&self) -> Option<f32> {
        (self.recent_count > 0).then_some(0.0)
    }

    /// 全件区画の見出し位置（「最近使用」がない場合は見出しを出さない）
    pub fn all_label_top(&self) -> Option<f32> {
        if self.recent_count == 0 || self.total <= self.recent_count {
            return None;
        }
        self.row_tops
            .get(self.row_of(self.recent_count)?)
            .map(|top| top - SECTION_LABEL_H)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use clipdeck_core::model::ClipId;

    use super::*;

    fn item(kind: ClipKind, preview: &str) -> ClipSummary {
        ClipSummary {
            id: ClipId(1),
            kind,
            preview_text: preview.into(),
            char_count: 1,
            line_count: 1,
            byte_size: 1,
            mime_type: "text/plain".into(),
            source_app: None,
            color: None,
            image_width: None,
            image_height: None,
            thumb_path: None::<PathBuf>,
            pinned: false,
            created_at: 0,
            updated_at: 0,
            use_count: 0,
        }
    }

    #[test]
    fn history_frame_stacks_regions_without_overlap() {
        let f = Frame::new(430.0, 580.0, 12.0, TabKind::History);
        assert_eq!(f.window_w, 454.0);
        assert_eq!(f.window_h, 604.0);
        let filter = f.filter.unwrap();
        assert_eq!(f.drag_bar.y, f.body.y);
        assert_eq!(f.drag_bar.h, DRAG_BAR_H);
        assert_eq!(f.header.y, f.drag_bar.bottom());
        assert_eq!(f.search.y, f.header.bottom());
        assert_eq!(filter.y, f.search.bottom());
        assert!(f.content.y >= filter.bottom());
        assert_eq!(f.content.bottom(), f.footer.y);
        assert_eq!(f.footer.bottom(), f.body.bottom());
        assert!(f.detail.is_none());
    }

    #[test]
    fn settings_frame_omits_search_filter_and_detail() {
        let f = Frame::new_settings(420.0, 580.0, 12.0);
        assert_eq!(f.drag_bar.y, f.body.y);
        assert_eq!(f.header.y, f.drag_bar.bottom());
        assert_eq!(f.search.y, f.header.bottom());
        assert_eq!(f.search.h, 0.0);
        assert!(f.filter.is_none());
        assert!(f.detail.is_none());
        assert_eq!(f.content.y, f.header.bottom() + 4.0);
        assert_eq!(f.content.bottom(), f.footer.y);
        assert_eq!(f.footer.bottom(), f.body.bottom());
    }

    #[test]
    fn symbol_frame_reserves_detail_row() {
        let f = Frame::new(430.0, 580.0, 0.0, TabKind::Symbols);
        let detail = f.detail.unwrap();
        assert!(f.filter.is_none());
        assert_eq!(f.content.bottom(), detail.y);
        assert_eq!(detail.bottom(), f.footer.y);
    }

    #[test]
    fn card_heights_follow_content_kind() {
        let mut image = item(ClipKind::Image, "");
        image.image_width = Some(1920);
        image.image_height = Some(1080);
        let mut tiny = item(ClipKind::Image, "");
        tiny.image_width = Some(16);
        tiny.image_height = Some(16);
        let items = [
            item(ClipKind::PlainText, "one line"),
            item(ClipKind::PlainText, "a\nb\nc\nd"),
            item(ClipKind::Code, "fn main() {}\n}"),
            image,
            tiny,
        ];
        let (boxes, total) = layout_items(&items, 410.0);
        assert_eq!(boxes[0].lines, 1);
        assert_eq!(boxes[1].lines, 3);
        assert!(boxes[1].height > boxes[0].height);
        assert_eq!(boxes[2].lines, 2);
        let (w, h) = boxes[3].thumb.unwrap();
        assert!((h - THUMB_MAX_H).abs() < 0.01);
        assert!((w / h - 1920.0 / 1080.0).abs() < 0.01);
        assert_eq!(boxes[4].thumb, Some((16.0, 16.0)));
        assert_eq!(boxes[1].top, boxes[0].height + CARD_GAP);
        let last = boxes.last().unwrap();
        assert!((total - (last.top + last.height)).abs() < 0.01);
    }

    #[test]
    fn grid_rows_include_recent_section() {
        let spec = GridSpec::for_kind(ExpressionKind::Emoji);
        let grid = GridLayout::new(spec, 3, 3 + 20);
        assert_eq!(grid.rows[0], 0..3);
        assert_eq!(grid.rows[1], 3..11);
        assert_eq!(grid.rows.last().unwrap(), &(19..23));
        assert_eq!(grid.recent_label_top(), Some(0.0));
        let all_top = grid.all_label_top().unwrap();
        assert!(all_top > grid.row_tops[0]);
        assert_eq!(grid.row_tops[1], all_top + SECTION_LABEL_H);

        // 上下移動は同じ列か、行が短ければ末尾へ
        assert_eq!(grid.vertical_neighbor(10, false), 2);
        assert_eq!(grid.vertical_neighbor(1, true), 4);
        assert_eq!(grid.vertical_neighbor(1, false), 1);
        assert_eq!(grid.vertical_neighbor(18, true), 22);
        assert_eq!(grid.vertical_neighbor(22, true), 22);

        let r = grid.cell_rect(4, 400.0).unwrap();
        assert_eq!(r.x, 50.0);
        assert_eq!(r.w, 50.0);
        assert_eq!(r.y, grid.row_tops[1]);
    }

    #[test]
    fn grid_without_recent_has_no_labels() {
        let grid = GridLayout::new(GridSpec::for_kind(ExpressionKind::Kaomoji), 0, 5);
        assert_eq!(grid.rows, vec![0..2, 2..4, 4..5]);
        assert_eq!(grid.row_tops[0], 0.0);
        assert_eq!(grid.recent_label_top(), None);
        assert_eq!(grid.all_label_top(), None);
        assert_eq!(grid.height, 3.0 * grid.cell_h);
    }
}
