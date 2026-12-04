//! ClipDeck のポップアップ UI
//!
//! `winit` のイベントループを常駐させ、ポップアップを表示している間だけウィンドウ・描画面・
//! ピクセルバッファを保持する。フォントやテキストレイアウト、サムネイルのキャッシュは
//! イベントループ側に残し、2 回目以降の表示を速くする
//!
//! UI スレッドはデータベースや IPC を直接扱わない。データの取得や貼り付けは [`UiRequest`] として
//! 呼び出し側へ渡し、結果は [`UiHandle`] 経由の [`UiCommand`] で受け取る
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

mod app;
mod geometry;
mod icons;
mod paint;
mod render;
mod state;
mod text;
mod theme;
mod thumbs;
mod util;

use clipdeck_core::config::Theme;
use clipdeck_core::model::{ClipId, ClipSummary, ExpressionKind, FilterKind};
use clipdeck_core::protocol::MonitorRect;
use winit::event_loop::{EventLoop, EventLoopProxy};

#[doc(hidden)]
pub use render::{SnapshotScene, render_snapshot};

/// UI の起動に失敗したときのエラー
#[derive(Debug)]
pub struct UiError(String);

impl std::fmt::Display for UiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for UiError {}

/// ポップアップを出す位置の手がかり
///
/// ポインタとワークエリアはバックエンドから届いた座標系（GNOME はステージ座標、X11 は
/// ルートウィンドウの物理ピクセル）のまま渡す。位置を指定できるのは X11 だけで、
/// Wayland では GNOME Shell 拡張がウィンドウを配置する
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ShowRequest {
    pub anchor: Option<Anchor>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Anchor {
    pub pointer_x: i32,
    pub pointer_y: i32,
    pub workarea: MonitorRect,
}

/// デーモンから UI へ送る通知
#[derive(Debug)]
pub enum UiCommand {
    Show(ShowRequest),
    Toggle(ShowRequest),
    /// 貼り付けずに閉じる（直前のウィンドウへフォーカスを戻す）
    Hide,
    /// 履歴が変わったので、表示中なら一覧を取り直す
    RefreshItems,
    /// [`UiRequest::List`] への応答
    Items {
        request_id: u64,
        items: Vec<ClipSummary>,
    },
    /// [`UiRequest::RecentExpressions`] への応答
    RecentExpressions {
        kind: ExpressionKind,
        values: Vec<String>,
    },
    Paused(bool),
    Quit,
    #[doc(hidden)]
    Internal(InternalEvent),
}

/// UI 内部のバックグラウンド処理から届くイベント
#[doc(hidden)]
#[derive(Debug)]
pub struct InternalEvent(pub(crate) app::Internal);

/// UI からデーモンへの要求
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiRequest {
    List {
        request_id: u64,
        query: String,
        filter: FilterKind,
        pinned_only: bool,
        limit: u32,
    },
    RecentExpressions {
        kind: ExpressionKind,
        limit: u32,
    },
    PasteItem {
        id: ClipId,
        plain_text: bool,
        copy_only: bool,
    },
    PasteText {
        text: String,
        expression_kind: Option<ExpressionKind>,
        copy_only: bool,
    },
    TogglePin(ClipId),
    Delete(ClipId),
    ClearUnpinned,
    SetPaused(bool),
    /// 貼り付け以外の理由でポップアップを閉じた
    Closed {
        restore_focus: bool,
    },
}

/// 起動時に決まる UI の設定
#[derive(Debug, Clone, PartialEq)]
pub struct UiOptions {
    pub theme: Theme,
    /// 本体の論理サイズ（影の余白を除く）
    pub body_width: u32,
    pub body_height: u32,
    pub start_paused: bool,
}

impl Default for UiOptions {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            body_width: geometry::DEFAULT_BODY_W as u32,
            body_height: geometry::DEFAULT_BODY_H as u32,
            start_paused: false,
        }
    }
}

/// 別スレッドから UI へ通知を送るためのハンドル
#[derive(Clone)]
pub struct UiHandle {
    proxy: EventLoopProxy<UiCommand>,
}

impl UiHandle {
    /// イベントループが終了していれば `false`
    pub fn send(&self, command: UiCommand) -> bool {
        self.proxy.send_event(command).is_ok()
    }
}

/// メインスレッドで動かす UI
pub struct Ui {
    event_loop: EventLoop<UiCommand>,
}

impl Ui {
    /// イベントループを作る。メインスレッドから呼ぶ必要がある
    pub fn new() -> Result<Self, UiError> {
        let event_loop = EventLoop::<UiCommand>::with_user_event()
            .build()
            .map_err(|e| UiError(format!("イベントループを作成できません: {e}")))?;
        Ok(Self { event_loop })
    }

    pub fn handle(&self) -> UiHandle {
        UiHandle {
            proxy: self.event_loop.create_proxy(),
        }
    }

    /// [`UiCommand::Quit`] を受け取るまでイベントループを回す
    pub fn run(
        self,
        options: UiOptions,
        requests: Box<dyn FnMut(UiRequest)>,
    ) -> Result<(), UiError> {
        let proxy = self.event_loop.create_proxy();
        let mut app = app::App::new(options, requests, proxy);
        self.event_loop
            .run_app(&mut app)
            .map_err(|e| UiError(format!("イベントループが異常終了しました: {e}")))
    }
}
