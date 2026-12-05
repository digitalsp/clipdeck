//! ポップアップの状態と入力への応答
//!
//! winit に依存しない形で持ち、キー操作やクリックの結果を [`Effect`] の列として返す

use clipdeck_core::config::{Config, Theme};
use clipdeck_core::expressions::{self, ExpressionEntry};
use clipdeck_core::model::{ClipId, ClipSummary, ExpressionKind, FilterKind, TabKind};

use crate::UiRequest;
use crate::geometry::{Frame, GridLayout, GridSpec, ItemBox, layout_items};

/// 一覧を一度に取得する最大件数
pub const LIST_LIMIT: u32 = 1000;
/// 「最近使用」を取得する件数
pub const RECENT_LIMIT: u32 = 16;
/// 1 ノッチのホイールで動かす距離（論理ピクセル）
const WHEEL_LINE_PX: f32 = 52.0;
/// コンテンツ末尾の余白
const CONTENT_TAIL: f32 = 6.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Enter,
    Escape,
    Backspace,
    Delete,
    Tab,
    /// `Alt + 数字` 判定用の数字キー（1〜9）
    Digit(u8),
    /// Ctrl と組み合わせる英字キー（小文字）
    Letter(char),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NumericSetting {
    MaxHistory,
    MaxItemSizeMib,
    PopupWidth,
    PopupHeight,
}

impl NumericSetting {
    pub const fn step(self) -> i32 {
        match self {
            Self::MaxHistory => 50,
            Self::MaxItemSizeMib => 4,
            Self::PopupWidth | Self::PopupHeight => 20,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoolSetting {
    StoreImages,
    StartPaused,
    ClearUnpinnedOnBoot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsField {
    ExcludedApp,
    ExtraTerminal,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SettingsState {
    pub active_input: Option<SettingsField>,
    pub excluded_draft: String,
    pub terminal_draft: String,
    pub confirm_reset: bool,
}

impl SettingsState {
    pub fn draft(&self, field: SettingsField) -> &str {
        match field {
            SettingsField::ExcludedApp => &self.excluded_draft,
            SettingsField::ExtraTerminal => &self.terminal_draft,
        }
    }

    pub fn draft_mut(&mut self, field: SettingsField) -> &mut String {
        match field {
            SettingsField::ExcludedApp => &mut self.excluded_draft,
            SettingsField::ExtraTerminal => &mut self.terminal_draft,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ViewMode {
    #[default]
    Browser,
    Settings(SettingsState),
}

/// クリック・ホバーの対象
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitTarget {
    WindowDrag,
    OpenSettings,
    SettingsBack,
    SettingsTheme(Theme),
    SettingsStep { field: NumericSetting, delta: i32 },
    SettingsToggle(BoolSetting),
    SettingsInput(SettingsField),
    SettingsAddChip(SettingsField),
    SettingsRemoveChip { field: SettingsField, index: usize },
    SettingsReset,
    Tab(TabKind),
    Pause,
    ClearAll,
    SearchClear,
    Filter(FilterKind),
    Item(usize),
    ItemPin(usize),
    ItemPlain(usize),
    ItemDelete(usize),
    Cell(usize),
}

impl HitTarget {
    /// カードとその上のボタンを同じカードとして扱うための番号
    pub fn item_index(self) -> Option<usize> {
        match self {
            Self::Item(i) | Self::ItemPin(i) | Self::ItemPlain(i) | Self::ItemDelete(i) => Some(i),
            _ => None,
        }
    }
}

/// 状態変更に伴ってアプリ側で行う処理
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    Request(UiRequest),
    /// ポップアップを閉じる。`restore_focus` なら直前のウィンドウへフォーカスを戻させる
    Hide {
        restore_focus: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cell {
    Entry(&'static ExpressionEntry),
    Recent(String),
}

impl Cell {
    pub fn value(&self) -> &str {
        match self {
            Self::Entry(entry) => entry.value,
            Self::Recent(value) => value,
        }
    }

    /// 名称を表示するための項目
    pub fn entry(&self, kind: ExpressionKind) -> Option<&'static ExpressionEntry> {
        match self {
            Self::Entry(entry) => Some(entry),
            Self::Recent(value) => expressions::entries(kind).iter().find(|e| e.value == value),
        }
    }
}

/// IME の変換中文字列
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preedit {
    pub text: String,
    /// 変換中文字列内のカーソル（バイト位置）
    pub cursor: Option<(usize, usize)>,
}

/// スクロール位置と慣性
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Scroll {
    pub offset: f32,
    pub target: f32,
    /// タッチパッドから指を離した後の速度（論理ピクセル毎秒）
    pub velocity: f32,
}

impl Scroll {
    pub fn is_animating(&self) -> bool {
        self.velocity != 0.0 || (self.offset - self.target).abs() > 0.0
    }

    /// 経過時間ぶん進める。まだ動いていれば `true`
    pub fn step(&mut self, dt: f32, max: f32) -> bool {
        let dt = dt.clamp(0.0, 0.05);
        if self.velocity != 0.0 {
            self.offset = (self.offset + self.velocity * dt).clamp(0.0, max);
            self.velocity *= (-4.5 * dt).exp();
            self.target = self.offset;
            let at_edge = self.offset <= 0.0 || self.offset >= max;
            if self.velocity.abs() < 15.0 || at_edge {
                self.velocity = 0.0;
            }
        } else if self.offset != self.target {
            let diff = self.target - self.offset;
            if diff.abs() < 0.5 {
                self.offset = self.target;
            } else {
                self.offset += diff * (1.0 - (-18.0 * dt).exp());
            }
        }
        self.is_animating()
    }

    pub fn clamp(&mut self, max: f32) {
        self.offset = self.offset.clamp(0.0, max);
        self.target = self.target.clamp(0.0, max);
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

#[derive(Debug)]
pub struct UiState {
    pub body_w: f32,
    pub body_h: f32,
    pub margin: f32,
    pub mode: ViewMode,
    pub config: Config,
    pub settings_height: f32,
    pub tab: TabKind,
    pub filter: FilterKind,
    pub query: String,
    pub preedit: Option<Preedit>,
    pub items: Vec<ClipSummary>,
    pub boxes: Vec<ItemBox>,
    pub items_height: f32,
    pub list_request_id: u64,
    pub cells: Vec<Cell>,
    pub grid: GridLayout,
    recent: [Vec<String>; 3],
    pub selected: usize,
    pub scroll: Scroll,
    pub paused: bool,
    /// 「すべて削除」を一度押し、確認待ちになっている
    pub confirm_clear: bool,
    pub hover: Option<HitTarget>,
}

const fn recent_slot(kind: ExpressionKind) -> usize {
    match kind {
        ExpressionKind::Emoji => 0,
        ExpressionKind::Kaomoji => 1,
        ExpressionKind::Symbol => 2,
    }
}

impl UiState {
    pub fn new_with_config(config: Config, margin: f32) -> Self {
        let config = config.sanitized();
        let mut state = Self::new(
            config.popup_width as f32,
            config.popup_height as f32,
            margin,
            config.start_paused,
        );
        state.config = config;
        state
    }

    pub fn new(body_w: f32, body_h: f32, margin: f32, paused: bool) -> Self {
        Self {
            body_w,
            body_h,
            margin,
            mode: ViewMode::Browser,
            config: Config {
                popup_width: body_w.round().max(1.0) as u32,
                popup_height: body_h.round().max(1.0) as u32,
                start_paused: paused,
                ..Config::default()
            }
            .sanitized(),
            settings_height: 0.0,
            tab: TabKind::History,
            filter: FilterKind::All,
            query: String::new(),
            preedit: None,
            items: Vec::new(),
            boxes: Vec::new(),
            items_height: 0.0,
            list_request_id: 0,
            cells: Vec::new(),
            grid: GridLayout::default(),
            recent: Default::default(),
            selected: 0,
            scroll: Scroll::default(),
            paused,
            confirm_clear: false,
            hover: None,
        }
    }

    pub fn frame(&self) -> Frame {
        match &self.mode {
            ViewMode::Browser => Frame::new(self.body_w, self.body_h, self.margin, self.tab),
            ViewMode::Settings(_) => Frame::new_settings(self.body_w, self.body_h, self.margin),
        }
    }

    pub fn is_settings(&self) -> bool {
        matches!(self.mode, ViewMode::Settings(_))
    }

    pub fn settings(&self) -> Option<&SettingsState> {
        match &self.mode {
            ViewMode::Settings(st) => Some(st),
            ViewMode::Browser => None,
        }
    }

    pub fn settings_active_input(&self) -> Option<SettingsField> {
        self.settings().and_then(|st| st.active_input)
    }

    pub fn expression_kind(&self) -> Option<ExpressionKind> {
        self.tab.expression_kind()
    }

    pub fn is_list_tab(&self) -> bool {
        self.expression_kind().is_none()
    }

    /// 選択できる項目の数
    pub fn len(&self) -> usize {
        if self.is_list_tab() {
            self.items.len()
        } else {
            self.cells.len()
        }
    }

    pub fn content_height(&self) -> f32 {
        let body = match &self.mode {
            ViewMode::Settings(_) => self.settings_height,
            ViewMode::Browser if self.is_list_tab() => self.items_height,
            ViewMode::Browser => self.grid.height,
        };
        body + CONTENT_TAIL
    }

    pub fn max_scroll(&self) -> f32 {
        (self.content_height() - self.frame().content.h).max(0.0)
    }

    pub fn recent(&self, kind: ExpressionKind) -> &[String] {
        &self.recent[recent_slot(kind)]
    }

    /// 表示のたびに検索・選択・スクロールを初期化し、最新の一覧を要求する
    pub fn on_show(&mut self) -> Vec<Effect> {
        self.mode = ViewMode::Browser;
        if self.tab != TabKind::History || self.filter != FilterKind::All || !self.query.is_empty()
        {
            self.items.clear();
            self.relayout_items();
        }
        self.tab = TabKind::History;
        self.filter = FilterKind::All;
        self.query.clear();
        self.preedit = None;
        self.selected = 0;
        self.scroll.reset();
        self.confirm_clear = false;
        self.hover = None;
        vec![self.request_list()]
    }

    pub fn open_settings(&mut self) {
        self.mode = ViewMode::Settings(SettingsState::default());
        self.preedit = None;
        self.scroll.reset();
        self.confirm_clear = false;
        self.hover = None;
    }

    pub fn on_show_settings(&mut self) {
        self.open_settings();
    }

    pub fn close_settings(&mut self) -> Vec<Effect> {
        self.mode = ViewMode::Browser;
        self.preedit = None;
        self.scroll.reset();
        self.hover = None;
        self.relayout_items();
        if self.is_list_tab() {
            vec![self.request_list()]
        } else {
            Vec::new()
        }
    }

    pub fn on_config_updated(&mut self, config: Config) {
        let config = config.sanitized();
        let width_changed = (self.body_w - config.popup_width as f32).abs() > f32::EPSILON;
        self.body_w = config.popup_width as f32;
        self.body_h = config.popup_height as f32;
        self.config = config;
        if width_changed {
            self.relayout_items();
        }
        let max = self.max_scroll();
        self.scroll.clamp(max);
    }

    fn commit_config(&mut self) -> Vec<Effect> {
        self.config = self.config.sanitized();
        self.body_w = self.config.popup_width as f32;
        self.body_h = self.config.popup_height as f32;
        self.relayout_items();
        vec![Effect::Request(UiRequest::UpdateConfig(self.config.clone()))]
    }

    fn settings_list(&self, field: SettingsField) -> &[String] {
        match field {
            SettingsField::ExcludedApp => &self.config.excluded_apps,
            SettingsField::ExtraTerminal => &self.config.extra_terminals,
        }
    }

    fn settings_list_mut(&mut self, field: SettingsField) -> &mut Vec<String> {
        match field {
            SettingsField::ExcludedApp => &mut self.config.excluded_apps,
            SettingsField::ExtraTerminal => &mut self.config.extra_terminals,
        }
    }

    fn add_settings_chip(&mut self, field: SettingsField) -> Vec<Effect> {
        let trimmed = match &mut self.mode {
            ViewMode::Settings(st) => {
                let draft = st.draft_mut(field);
                let trimmed = draft.trim().to_owned();
                draft.clear();
                trimmed
            }
            ViewMode::Browser => return Vec::new(),
        };
        if trimmed.is_empty() || self.settings_list(field).iter().any(|s| s == &trimmed) {
            return Vec::new();
        }
        self.settings_list_mut(field).push(trimmed);
        self.commit_config()
    }

    fn step_numeric_setting(&mut self, field: NumericSetting, delta: i32) -> Vec<Effect> {
        let step = i64::from(delta).saturating_mul(i64::from(field.step()));
        let target = match field {
            NumericSetting::MaxHistory => &mut self.config.max_history,
            NumericSetting::MaxItemSizeMib => &mut self.config.max_item_size_mib,
            NumericSetting::PopupWidth => &mut self.config.popup_width,
            NumericSetting::PopupHeight => &mut self.config.popup_height,
        };
        let next = (i64::from(*target) + step).clamp(0, i64::from(u32::MAX)) as u32;
        *target = next;
        self.commit_config()
    }

    fn toggle_bool_setting(&mut self, field: BoolSetting) -> Vec<Effect> {
        let target = match field {
            BoolSetting::StoreImages => &mut self.config.store_images,
            BoolSetting::StartPaused => &mut self.config.start_paused,
            BoolSetting::ClearUnpinnedOnBoot => &mut self.config.clear_unpinned_on_boot,
        };
        *target = !*target;
        self.commit_config()
    }

    /// 現在の検索条件で一覧を要求する
    pub fn request_list(&mut self) -> Effect {
        self.list_request_id = self.list_request_id.wrapping_add(1);
        Effect::Request(UiRequest::List {
            request_id: self.list_request_id,
            query: self.query.trim().to_owned(),
            filter: if self.tab == TabKind::History {
                self.filter
            } else {
                FilterKind::All
            },
            pinned_only: self.tab == TabKind::Pinned,
            limit: LIST_LIMIT,
        })
    }

    /// 一覧の応答を反映する。古い要求への応答は捨てる
    pub fn on_items(&mut self, request_id: u64, items: Vec<ClipSummary>) -> bool {
        if request_id != self.list_request_id {
            return false;
        }
        let selected_id = self.selected_id();
        self.items = items;
        self.relayout_items();
        if let Some(id) = selected_id {
            if let Some(index) = self.items.iter().position(|i| i.id == id) {
                self.selected = index;
            }
        }
        self.clamp_selection();
        true
    }

    pub fn on_recent(&mut self, kind: ExpressionKind, values: Vec<String>) {
        self.recent[recent_slot(kind)] = values;
        if self.expression_kind() == Some(kind) {
            self.rebuild_cells();
        }
    }

    fn relayout_items(&mut self) {
        let card_w = self.frame().content.w;
        let (boxes, height) = layout_items(&self.items, card_w);
        self.boxes = boxes;
        self.items_height = height;
        let max = self.max_scroll();
        self.scroll.clamp(max);
    }

    fn rebuild_cells(&mut self) {
        let Some(kind) = self.expression_kind() else {
            return;
        };
        let spec = GridSpec::for_kind(kind);
        let mut cells: Vec<Cell> = Vec::new();
        if self.query.trim().is_empty() {
            cells.extend(
                self.recent(kind)
                    .iter()
                    .take(spec.recent_max)
                    .map(|v| Cell::Recent(v.clone())),
            );
        }
        let recent_count = cells.len();
        cells.extend(
            expressions::search(expressions::entries(kind), self.query.trim())
                .into_iter()
                .map(Cell::Entry),
        );
        self.grid = GridLayout::new(spec, recent_count, cells.len());
        self.cells = cells;
        self.clamp_selection();
        let max = self.max_scroll();
        self.scroll.clamp(max);
    }

    fn clamp_selection(&mut self) {
        self.selected = self.selected.min(self.len().saturating_sub(1));
    }

    pub fn set_tab(&mut self, tab: TabKind) -> Vec<Effect> {
        if tab == self.tab {
            return Vec::new();
        }
        self.tab = tab;
        self.selected = 0;
        self.scroll.reset();
        self.hover = None;
        match tab.expression_kind() {
            Some(kind) => {
                self.rebuild_cells();
                vec![Effect::Request(UiRequest::RecentExpressions {
                    kind,
                    limit: RECENT_LIMIT,
                })]
            }
            None => {
                // 前のタブの一覧を出さないよう、応答が届くまで空にする
                self.items.clear();
                self.relayout_items();
                vec![self.request_list()]
            }
        }
    }

    pub fn set_filter(&mut self, filter: FilterKind) -> Vec<Effect> {
        if self.tab != TabKind::History || filter == self.filter {
            return Vec::new();
        }
        self.filter = filter;
        self.selected = 0;
        self.scroll.reset();
        vec![self.request_list()]
    }

    fn on_query_changed(&mut self) -> Vec<Effect> {
        self.selected = 0;
        self.scroll.reset();
        if self.is_list_tab() {
            vec![self.request_list()]
        } else {
            self.rebuild_cells();
            Vec::new()
        }
    }

    pub fn insert_text(&mut self, text: &str) -> Vec<Effect> {
        let text: String = text.chars().filter(|c| !c.is_control()).collect();
        if text.is_empty() {
            return Vec::new();
        }
        if let ViewMode::Settings(st) = &mut self.mode {
            st.confirm_reset = false;
            if let Some(field) = st.active_input {
                st.draft_mut(field).push_str(&text);
            }
            return Vec::new();
        }
        self.confirm_clear = false;
        self.query.push_str(&text);
        self.on_query_changed()
    }

    pub fn clear_query(&mut self) -> Vec<Effect> {
        if self.query.is_empty() {
            return Vec::new();
        }
        self.query.clear();
        self.on_query_changed()
    }

    pub fn set_preedit(&mut self, text: String, cursor: Option<(usize, usize)>) {
        self.preedit = (!text.is_empty()).then_some(Preedit { text, cursor });
    }

    /// 選択位置を移動する。グリッドでは `dx` が列、`dy` が行の移動量
    pub fn move_selection(&mut self, dx: isize, dy: isize) {
        let len = self.len();
        if len == 0 {
            return;
        }
        if self.is_list_tab() {
            let next = self.selected.saturating_add_signed(dy + dx);
            self.selected = next.min(len - 1);
        } else {
            let mut index = self.selected.saturating_add_signed(dx).min(len - 1);
            for _ in 0..dy.unsigned_abs() {
                index = self.grid.vertical_neighbor(index, dy > 0);
            }
            self.selected = index;
        }
        self.ensure_visible(self.selected);
    }

    /// 項目の縦位置（コンテンツ先頭から）
    fn item_span(&self, index: usize) -> Option<(f32, f32)> {
        if self.is_list_tab() {
            self.boxes.get(index).map(|b| (b.top, b.height))
        } else {
            let content_w = self.frame().content.w;
            self.grid.cell_rect(index, content_w).map(|r| (r.y, r.h))
        }
    }

    /// 項目が見えるようにスクロール目標を動かす
    pub fn ensure_visible(&mut self, index: usize) {
        let Some((top, height)) = self.item_span(index) else {
            return;
        };
        let view = self.frame().content.h;
        let margin = 6.0;
        let mut target = self.scroll.target;
        if index == 0 {
            target = 0.0;
        } else if top - margin < target {
            target = top - margin;
        } else if top + height + margin > target + view {
            target = top + height + margin - view;
        }
        self.scroll.velocity = 0.0;
        self.scroll.target = target.clamp(0.0, self.max_scroll());
    }

    /// ホイール 1 ノッチ単位の入力
    pub fn scroll_lines(&mut self, lines: f32) {
        self.scroll.velocity = 0.0;
        let max = self.max_scroll();
        self.scroll.target = (self.scroll.target - lines * WHEEL_LINE_PX).clamp(0.0, max);
    }

    /// タッチパッドなどのピクセル単位の入力。`velocity` は指を離したときの初速
    pub fn scroll_pixels(&mut self, dy: f32) {
        let max = self.max_scroll();
        self.scroll.velocity = 0.0;
        self.scroll.offset = (self.scroll.offset - dy).clamp(0.0, max);
        self.scroll.target = self.scroll.offset;
    }

    pub fn fling(&mut self, velocity: f32) {
        if velocity.abs() > 60.0 && self.max_scroll() > 0.0 {
            self.scroll.velocity = -velocity;
        }
    }

    pub fn key(&mut self, key: Key, mods: Mods) -> Vec<Effect> {
        if self.preedit.is_some() {
            // 変換中のキーは IME が使う
            return Vec::new();
        }
        if let ViewMode::Settings(st) = &mut self.mode {
            st.confirm_reset = false;
            if let Some(field) = st.active_input {
                return match key {
                    Key::Backspace => {
                        st.draft_mut(field).pop();
                        Vec::new()
                    }
                    Key::Enter => self.add_settings_chip(field),
                    Key::Escape => {
                        st.active_input = None;
                        Vec::new()
                    }
                    _ => Vec::new(),
                };
            }
            return match key {
                Key::Escape => self.close_settings(),
                Key::Up => {
                    self.scroll_lines(1.0);
                    Vec::new()
                }
                Key::Down => {
                    self.scroll_lines(-1.0);
                    Vec::new()
                }
                _ => Vec::new(),
            };
        }
        if key != Key::Tab || mods.ctrl {
            // タブ切替以外の操作で削除の確認を取り消す
            self.confirm_clear = false;
        }
        match key {
            Key::Tab if mods.ctrl => {
                let tab = if mods.shift {
                    self.tab.prev()
                } else {
                    self.tab.next()
                };
                self.set_tab(tab)
            }
            Key::Tab => {
                let next = if mods.shift {
                    self.filter.next().next().next()
                } else {
                    self.filter.next()
                };
                self.set_filter(next)
            }
            Key::Up => {
                self.move_selection(0, -1);
                Vec::new()
            }
            Key::Down => {
                self.move_selection(0, 1);
                Vec::new()
            }
            Key::Letter('k') if mods.ctrl => {
                self.move_selection(0, -1);
                Vec::new()
            }
            Key::Letter('j') if mods.ctrl => {
                self.move_selection(0, 1);
                Vec::new()
            }
            Key::Left if !self.is_list_tab() => {
                self.move_selection(-1, 0);
                Vec::new()
            }
            Key::Right if !self.is_list_tab() => {
                self.move_selection(1, 0);
                Vec::new()
            }
            Key::Enter => self.activate(self.selected, mods.shift, false),
            Key::Letter('c') if mods.ctrl => self.activate(self.selected, false, true),
            Key::Letter('p') if mods.ctrl => self.toggle_pin(self.selected),
            Key::Digit(n @ 1..=9) if mods.alt => {
                self.activate(usize::from(n - 1), mods.shift, false)
            }
            Key::Delete => self.delete(self.selected),
            Key::Escape => {
                if self.query.is_empty() {
                    vec![Effect::Hide {
                        restore_focus: true,
                    }]
                } else {
                    self.clear_query()
                }
            }
            Key::Backspace => {
                if self.query.pop().is_some() {
                    self.on_query_changed()
                } else {
                    Vec::new()
                }
            }
            _ => Vec::new(),
        }
    }

    pub fn click(&mut self, target: HitTarget) -> Vec<Effect> {
        if target != HitTarget::ClearAll {
            self.confirm_clear = false;
        }
        if let ViewMode::Settings(st) = &mut self.mode {
            if target != HitTarget::SettingsReset {
                st.confirm_reset = false;
            }
            return match target {
                HitTarget::WindowDrag => Vec::new(),
                HitTarget::SettingsBack => self.close_settings(),
                HitTarget::SettingsTheme(theme) => {
                    self.config.theme = theme;
                    self.commit_config()
                }
                HitTarget::SettingsStep { field, delta } => self.step_numeric_setting(field, delta),
                HitTarget::SettingsToggle(field) => self.toggle_bool_setting(field),
                HitTarget::SettingsInput(field) => {
                    st.active_input = Some(field);
                    self.preedit = None;
                    Vec::new()
                }
                HitTarget::SettingsAddChip(field) => self.add_settings_chip(field),
                HitTarget::SettingsRemoveChip { field, index } => {
                    let list = self.settings_list_mut(field);
                    if index < list.len() {
                        list.remove(index);
                        self.commit_config()
                    } else {
                        Vec::new()
                    }
                }
                HitTarget::SettingsReset => {
                    if !st.confirm_reset {
                        st.confirm_reset = true;
                        Vec::new()
                    } else {
                        st.confirm_reset = false;
                        st.active_input = None;
                        self.config = Config::default();
                        self.commit_config()
                    }
                }
                _ => Vec::new(),
            };
        }
        match target {
            HitTarget::WindowDrag => Vec::new(),
            HitTarget::OpenSettings => {
                self.open_settings();
                Vec::new()
            }
            HitTarget::Tab(tab) => self.set_tab(tab),
            HitTarget::Filter(filter) => self.set_filter(filter),
            HitTarget::Pause => {
                self.paused = !self.paused;
                vec![Effect::Request(UiRequest::SetPaused(self.paused))]
            }
            HitTarget::ClearAll => self.clear_all(),
            HitTarget::SearchClear => self.clear_query(),
            HitTarget::Item(i) | HitTarget::Cell(i) => self.activate(i, false, false),
            HitTarget::ItemPlain(i) => self.activate(i, true, false),
            HitTarget::ItemPin(i) => self.toggle_pin(i),
            HitTarget::ItemDelete(i) => self.delete(i),
            HitTarget::SettingsBack
            | HitTarget::SettingsTheme(_)
            | HitTarget::SettingsStep { .. }
            | HitTarget::SettingsToggle(_)
            | HitTarget::SettingsInput(_)
            | HitTarget::SettingsAddChip(_)
            | HitTarget::SettingsRemoveChip { .. }
            | HitTarget::SettingsReset => Vec::new(),
        }
    }

    /// 項目を貼り付ける（`copy_only` ならクリップボードへのコピーだけ行う）
    pub fn activate(&mut self, index: usize, plain_text: bool, copy_only: bool) -> Vec<Effect> {
        let request = if let Some(kind) = self.expression_kind() {
            let Some(cell) = self.cells.get(index) else {
                return Vec::new();
            };
            UiRequest::PasteText {
                text: cell.value().to_owned(),
                expression_kind: Some(kind),
                copy_only,
            }
        } else {
            let Some(item) = self.items.get(index) else {
                return Vec::new();
            };
            UiRequest::PasteItem {
                id: item.id,
                plain_text,
                copy_only,
            }
        };
        // 貼り付ける場合はブリッジが貼り付け先へフォーカスを戻すため、閉じるときには戻さない
        vec![
            Effect::Hide {
                restore_focus: copy_only,
            },
            Effect::Request(request),
        ]
    }

    pub fn toggle_pin(&mut self, index: usize) -> Vec<Effect> {
        if !self.is_list_tab() {
            return Vec::new();
        }
        let Some(item) = self.items.get_mut(index) else {
            return Vec::new();
        };
        item.pinned = !item.pinned;
        let id = item.id;
        if self.tab == TabKind::Pinned && !item.pinned {
            self.remove_item(index);
        }
        vec![Effect::Request(UiRequest::TogglePin(id))]
    }

    pub fn delete(&mut self, index: usize) -> Vec<Effect> {
        if !self.is_list_tab() {
            return Vec::new();
        }
        let Some(id) = self.items.get(index).map(|i| i.id) else {
            return Vec::new();
        };
        self.remove_item(index);
        vec![Effect::Request(UiRequest::Delete(id))]
    }

    fn remove_item(&mut self, index: usize) {
        self.items.remove(index);
        self.relayout_items();
        self.clamp_selection();
        self.hover = None;
    }

    /// 1 回目は確認状態にし、2 回目でピン留め以外を削除する
    pub fn clear_all(&mut self) -> Vec<Effect> {
        if !self.confirm_clear {
            self.confirm_clear = true;
            return Vec::new();
        }
        self.confirm_clear = false;
        if self.is_list_tab() {
            self.items.retain(|i| i.pinned);
            self.relayout_items();
            self.selected = 0;
        }
        vec![Effect::Request(UiRequest::ClearUnpinned)]
    }

    pub fn selected_id(&self) -> Option<ClipId> {
        self.is_list_tab()
            .then(|| self.items.get(self.selected).map(|i| i.id))
            .flatten()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use clipdeck_core::model::ClipKind;

    use super::*;

    fn item(id: i64, pinned: bool) -> ClipSummary {
        ClipSummary {
            id: ClipId(id),
            kind: ClipKind::PlainText,
            preview_text: format!("item {id}"),
            char_count: 6,
            line_count: 1,
            byte_size: 6,
            mime_type: "text/plain".into(),
            source_app: None,
            color: None,
            image_width: None,
            image_height: None,
            thumb_path: None::<PathBuf>,
            pinned,
            created_at: 0,
            updated_at: 0,
            use_count: 0,
        }
    }

    fn loaded(n: i64) -> UiState {
        let mut state = UiState::new(430.0, 580.0, 0.0, false);
        state.on_show();
        let id = state.list_request_id;
        assert!(state.on_items(id, (1..=n).map(|i| item(i, i == 2)).collect()));
        state
    }

    fn requests(effects: &[Effect]) -> Vec<&UiRequest> {
        effects
            .iter()
            .filter_map(|e| match e {
                Effect::Request(r) => Some(r),
                Effect::Hide { .. } => None,
            })
            .collect()
    }

    const NONE: Mods = Mods {
        ctrl: false,
        shift: false,
        alt: false,
    };
    const CTRL: Mods = Mods {
        ctrl: true,
        shift: false,
        alt: false,
    };

    #[test]
    fn show_requests_history_list() {
        let mut state = UiState::new(430.0, 580.0, 0.0, false);
        state.query = "old".into();
        let effects = state.on_show();
        assert_eq!(
            effects,
            vec![Effect::Request(UiRequest::List {
                request_id: 1,
                query: String::new(),
                filter: FilterKind::All,
                pinned_only: false,
                limit: LIST_LIMIT,
            })]
        );
    }

    #[test]
    fn stale_list_responses_are_ignored() {
        let mut state = loaded(3);
        let old = state.list_request_id;
        state.insert_text("x");
        assert!(!state.on_items(old, vec![item(9, false)]));
        assert_eq!(state.items.len(), 3);
    }

    #[test]
    fn typing_filters_and_escape_clears_then_hides() {
        let mut state = loaded(3);
        let effects = state.insert_text("ab");
        assert!(matches!(
            requests(&effects)[..],
            [UiRequest::List { query, .. }] if query == "ab"
        ));
        state.key(Key::Backspace, NONE);
        assert_eq!(state.query, "a");
        let effects = state.key(Key::Escape, NONE);
        assert_eq!(state.query, "");
        assert_eq!(requests(&effects).len(), 1);
        assert_eq!(
            state.key(Key::Escape, NONE),
            vec![Effect::Hide {
                restore_focus: true
            }]
        );
    }

    #[test]
    fn control_characters_are_not_inserted() {
        let mut state = loaded(1);
        assert!(state.insert_text("\u{7f}\r").is_empty());
        assert!(state.query.is_empty());
    }

    #[test]
    fn keyboard_navigation_is_clamped() {
        let mut state = loaded(3);
        state.key(Key::Up, NONE);
        assert_eq!(state.selected, 0);
        state.key(Key::Down, NONE);
        state.key(Key::Letter('j'), CTRL);
        state.key(Key::Down, NONE);
        assert_eq!(state.selected, 2);
        state.key(Key::Letter('k'), CTRL);
        assert_eq!(state.selected, 1);
    }

    #[test]
    fn enter_pastes_and_hides_without_restoring_focus() {
        let mut state = loaded(3);
        state.key(Key::Down, NONE);
        let effects = state.key(
            Key::Enter,
            Mods {
                shift: true,
                ..NONE
            },
        );
        assert_eq!(
            effects,
            vec![
                Effect::Hide {
                    restore_focus: false
                },
                Effect::Request(UiRequest::PasteItem {
                    id: ClipId(2),
                    plain_text: true,
                    copy_only: false,
                }),
            ]
        );
        let effects = state.key(Key::Letter('c'), CTRL);
        assert_eq!(
            effects[0],
            Effect::Hide {
                restore_focus: true
            }
        );
    }

    #[test]
    fn alt_digits_paste_top_items() {
        let mut state = loaded(3);
        let alt = Mods { alt: true, ..NONE };
        let effects = state.key(Key::Digit(3), alt);
        assert!(matches!(
            requests(&effects)[..],
            [UiRequest::PasteItem { id: ClipId(3), .. }]
        ));
        assert!(state.key(Key::Digit(9), alt).is_empty());
        assert!(state.key(Key::Digit(1), NONE).is_empty());
    }

    #[test]
    fn pin_and_delete_update_list_optimistically() {
        let mut state = loaded(3);
        let effects = state.key(Key::Letter('p'), CTRL);
        assert_eq!(
            effects,
            vec![Effect::Request(UiRequest::TogglePin(ClipId(1)))]
        );
        assert!(state.items[0].pinned);
        state.selected = 2;
        let effects = state.key(Key::Delete, NONE);
        assert_eq!(effects, vec![Effect::Request(UiRequest::Delete(ClipId(3)))]);
        assert_eq!(state.items.len(), 2);
        assert_eq!(state.selected, 1);
        assert_eq!(state.boxes.len(), 2);
    }

    #[test]
    fn unpinning_in_pinned_tab_removes_card() {
        let mut state = loaded(3);
        state.set_tab(TabKind::Pinned);
        let id = state.list_request_id;
        state.on_items(id, vec![item(2, true)]);
        state.click(HitTarget::ItemPin(0));
        assert!(state.items.is_empty());
    }

    #[test]
    fn clear_all_requires_confirmation() {
        let mut state = loaded(3);
        assert!(state.click(HitTarget::ClearAll).is_empty());
        assert!(state.confirm_clear);
        // 別の操作で確認は取り消される
        state.key(Key::Down, NONE);
        assert!(!state.confirm_clear);
        state.click(HitTarget::ClearAll);
        let effects = state.click(HitTarget::ClearAll);
        assert_eq!(effects, vec![Effect::Request(UiRequest::ClearUnpinned)]);
        assert_eq!(state.items.len(), 1);
        assert!(state.items[0].pinned);
    }

    #[test]
    fn tabs_cycle_and_filters_apply_only_to_history() {
        let mut state = loaded(3);
        let effects = state.key(Key::Tab, NONE);
        assert!(matches!(
            requests(&effects)[..],
            [UiRequest::List {
                filter: FilterKind::Text,
                ..
            }]
        ));
        let effects = state.key(
            Key::Tab,
            Mods {
                shift: true,
                ..NONE
            },
        );
        assert_eq!(state.filter, FilterKind::All);
        assert_eq!(requests(&effects).len(), 1);

        let effects = state.key(Key::Tab, CTRL);
        assert_eq!(state.tab, TabKind::Pinned);
        assert!(matches!(
            requests(&effects)[..],
            [UiRequest::List {
                pinned_only: true,
                filter: FilterKind::All,
                ..
            }]
        ));
        assert!(state.key(Key::Tab, NONE).is_empty());
        let effects = state.key(Key::Tab, CTRL);
        assert_eq!(state.tab, TabKind::Emoji);
        assert_eq!(
            effects,
            vec![Effect::Request(UiRequest::RecentExpressions {
                kind: ExpressionKind::Emoji,
                limit: RECENT_LIMIT,
            })]
        );
        assert!(!state.cells.is_empty());
        state.key(
            Key::Tab,
            Mods {
                ctrl: true,
                shift: true,
                alt: false,
            },
        );
        assert_eq!(state.tab, TabKind::Pinned);
    }

    #[test]
    fn emoji_grid_shows_recent_row_and_navigates_in_two_dimensions() {
        let mut state = loaded(1);
        state.set_tab(TabKind::Emoji);
        state.on_recent(ExpressionKind::Emoji, vec!["🎉".into(), "😀".into()]);
        assert_eq!(state.cells[0], Cell::Recent("🎉".into()));
        assert_eq!(state.grid.recent_count, 2);
        state.key(Key::Right, NONE);
        assert_eq!(state.selected, 1);
        state.key(Key::Down, NONE);
        assert_eq!(state.selected, 3);
        state.key(Key::Left, NONE);
        assert_eq!(state.selected, 2);
        state.key(Key::Up, NONE);
        assert_eq!(state.selected, 0);

        let effects = state.key(Key::Enter, NONE);
        assert_eq!(
            effects,
            vec![
                Effect::Hide {
                    restore_focus: false
                },
                Effect::Request(UiRequest::PasteText {
                    text: "🎉".into(),
                    expression_kind: Some(ExpressionKind::Emoji),
                    copy_only: false,
                }),
            ]
        );

        // 検索中は「最近使用」を出さず、一致した項目だけにする
        state.insert_text("ねこ");
        assert_eq!(state.grid.recent_count, 0);
        assert!(state.cells.iter().all(|c| matches!(c, Cell::Entry(_))));
        assert!(state.len() > 0);
    }

    #[test]
    fn preedit_blocks_navigation_keys() {
        let mut state = loaded(3);
        state.set_preedit("にほ".into(), Some((6, 6)));
        assert!(state.key(Key::Enter, NONE).is_empty());
        assert!(state.key(Key::Escape, NONE).is_empty());
        state.set_preedit(String::new(), None);
        assert!(state.preedit.is_none());
        assert_eq!(state.key(Key::Enter, NONE).len(), 2);
    }

    #[test]
    fn selection_scrolls_into_view() {
        let mut state = loaded(40);
        for _ in 0..30 {
            state.key(Key::Down, NONE);
        }
        assert!(state.scroll.target > 0.0);
        let (top, h) = state.item_span(30).unwrap();
        let view = state.frame().content.h;
        assert!(top + h <= state.scroll.target + view);
        state.selected = 1;
        state.move_selection(0, -1);
        assert_eq!(state.scroll.target, 0.0);
    }

    #[test]
    fn scroll_animation_converges_and_stops() {
        let mut scroll = Scroll {
            offset: 0.0,
            target: 200.0,
            velocity: 0.0,
        };
        let mut frames = 0;
        while scroll.step(1.0 / 120.0, 500.0) {
            frames += 1;
            assert!(frames < 400, "収束しない");
        }
        assert_eq!(scroll.offset, 200.0);

        let mut fling = Scroll {
            offset: 100.0,
            target: 100.0,
            velocity: 1500.0,
        };
        let mut frames = 0;
        while fling.step(1.0 / 120.0, 10_000.0) {
            frames += 1;
            assert!(frames < 2000, "慣性が止まらない");
        }
        assert!(fling.offset > 100.0);
        assert_eq!(fling.velocity, 0.0);
    }

    #[test]
    fn refresh_keeps_selected_item() {
        let mut state = loaded(3);
        state.selected = 1;
        state.request_list();
        let id = state.list_request_id;
        state.on_items(id, vec![item(9, false), item(1, false), item(2, true)]);
        assert_eq!(state.selected, 2);
        assert_eq!(state.selected_id(), Some(ClipId(2)));
    }

    #[test]
    fn settings_updates_config_and_resizes_immediately() {
        let mut state = UiState::new_with_config(Config::default(), 12.0);
        state.click(HitTarget::OpenSettings);
        assert!(state.is_settings());
        assert!(state.frame().filter.is_none());

        let effects = state.click(HitTarget::SettingsTheme(Theme::Light));
        assert_eq!(state.config.theme, Theme::Light);
        assert!(matches!(
            requests(&effects)[..],
            [UiRequest::UpdateConfig(cfg)] if cfg.theme == Theme::Light
        ));

        let effects = state.click(HitTarget::SettingsStep {
            field: NumericSetting::PopupWidth,
            delta: 1,
        });
        assert_eq!(state.config.popup_width, 440);
        assert_eq!(state.body_w, 440.0);
        assert!(matches!(
            requests(&effects)[..],
            [UiRequest::UpdateConfig(cfg)] if cfg.popup_width == 440
        ));

        state.click(HitTarget::SettingsStep {
            field: NumericSetting::MaxHistory,
            delta: -1,
        });
        assert_eq!(state.config.max_history, 450);

        state.click(HitTarget::SettingsStep {
            field: NumericSetting::MaxItemSizeMib,
            delta: 1,
        });
        assert_eq!(state.config.max_item_size_mib, 36);

        state.click(HitTarget::SettingsToggle(BoolSetting::StoreImages));
        assert!(!state.config.store_images);
    }

    #[test]
    fn settings_app_chip_input_and_escape_flow() {
        let mut state = UiState::new_with_config(Config::default(), 0.0);
        state.on_show_settings();
        state.settings_height = 800.0;
        assert!(state.is_settings());

        // 入力欄が未選択のときは Up/Down でスクロール、Escape で閉じる
        state.key(Key::Down, NONE);
        assert!(state.scroll.target > 0.0);

        state.click(HitTarget::SettingsInput(SettingsField::ExcludedApp));
        state.insert_text("  1password ");
        assert_eq!(state.settings().unwrap().excluded_draft, "  1password ");
        state.insert_text("x");
        state.key(Key::Backspace, NONE);

        let effects = state.key(Key::Enter, NONE);
        assert_eq!(state.config.excluded_apps, vec!["1password"]);
        assert!(state.settings().unwrap().excluded_draft.is_empty());
        assert!(matches!(
            requests(&effects)[..],
            [UiRequest::UpdateConfig(cfg)] if cfg.excluded_apps == vec!["1password"]
        ));

        // 重複追加は無視する
        state.insert_text("1password");
        assert!(state.key(Key::Enter, NONE).is_empty());

        // ボタンで追加・削除できる
        state.click(HitTarget::SettingsInput(SettingsField::ExtraTerminal));
        state.insert_text("wezterm");
        let effects = state.click(HitTarget::SettingsAddChip(SettingsField::ExtraTerminal));
        assert_eq!(state.config.extra_terminals, vec!["wezterm"]);
        assert_eq!(requests(&effects).len(), 1);

        let effects = state.click(HitTarget::SettingsRemoveChip {
            field: SettingsField::ExcludedApp,
            index: 0,
        });
        assert!(state.config.excluded_apps.is_empty());
        assert_eq!(requests(&effects).len(), 1);

        // 入力中は 1 回目の Escape でフォーカス解除、2 回目で設定を閉じる
        state.key(Key::Escape, NONE);
        assert!(state.is_settings());
        assert!(state.settings_active_input().is_none());
        let effects = state.key(Key::Escape, NONE);
        assert!(!state.is_settings());
        assert_eq!(requests(&effects).len(), 1);
    }

    #[test]
    fn settings_reset_requires_confirmation() {
        let mut state = UiState::new_with_config(
            Config {
                max_history: 200,
                theme: Theme::Dark,
                ..Config::default()
            },
            0.0,
        );
        state.open_settings();
        assert!(state.click(HitTarget::SettingsReset).is_empty());
        assert!(state.settings().unwrap().confirm_reset);

        // 別操作で確認状態が解除される
        state.click(HitTarget::SettingsToggle(BoolSetting::StoreImages));
        assert!(!state.settings().unwrap().confirm_reset);

        assert!(state.click(HitTarget::SettingsReset).is_empty());
        let effects = state.click(HitTarget::SettingsReset);
        assert_eq!(state.config, Config::default());
        assert!(!state.settings().unwrap().confirm_reset);
        assert!(matches!(
            requests(&effects)[..],
            [UiRequest::UpdateConfig(cfg)] if *cfg == Config::default()
        ));
    }
}
