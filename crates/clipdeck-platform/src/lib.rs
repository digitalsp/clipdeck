//! デスクトップ環境ごとのクリップボード監視・書き込み・自動貼り付けの実装
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

pub mod gnome_bridge;
pub mod wlroots;
pub mod x11;

use std::collections::VecDeque;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use clipdeck_core::model::NewClipInput;
pub use clipdeck_core::protocol::MonitorRect;
use thiserror::Error;

pub type Result<T, E = PlatformError> = std::result::Result<T, E>;

#[derive(Debug, Error)]
pub enum PlatformError {
    #[error(transparent)]
    Core(#[from] clipdeck_core::Error),

    #[error("{context}: {source}")]
    Io {
        context: String,
        #[source]
        source: std::io::Error,
    },

    #[error("X11 サーバーに接続できません: {0}")]
    X11Connect(#[from] x11rb::errors::ConnectError),

    #[error("X11 との通信に失敗しました: {0}")]
    X11Connection(#[from] x11rb::errors::ConnectionError),

    #[error("X11 のリクエストが失敗しました: {0}")]
    X11Reply(#[from] x11rb::errors::ReplyError),

    #[error("X11 の ID を確保できません: {0}")]
    X11Id(#[from] x11rb::errors::ReplyOrIdError),

    #[error("X11 拡張 {0} が利用できません")]
    X11ExtensionMissing(&'static str),

    #[error("コマンド {0} が見つかりません。パッケージをインストールしてください")]
    ToolMissing(&'static str),

    #[error("コマンド {command} が失敗しました: {detail}")]
    CommandFailed { command: String, detail: String },

    #[error("GNOME Shell 拡張が接続されていません")]
    BridgeNotConnected,

    #[error("この環境では {0} を利用できません")]
    Unsupported(&'static str),
}

impl PlatformError {
    pub fn io(context: impl Into<String>, source: std::io::Error) -> Self {
        Self::Io {
            context: context.into(),
            source,
        }
    }
}

// ---------------------------------------------------------------------------
// デスクトップ環境の判定
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DesktopEnv {
    GnomeWayland,
    WlrootsWayland,
    KdeWayland,
    X11,
    Unknown,
}

impl DesktopEnv {
    pub fn detect() -> Self {
        let var = |name| std::env::var(name).ok();
        Self::detect_from(
            var("XDG_CURRENT_DESKTOP").as_deref(),
            var("XDG_SESSION_TYPE").as_deref(),
            var("WAYLAND_DISPLAY").as_deref(),
            var("DISPLAY").as_deref(),
        )
    }

    /// 環境変数の値から判定する
    ///
    /// Wayland セッション内でも XWayland 用に `DISPLAY` が設定されるため、
    /// `WAYLAND_DISPLAY` か `XDG_SESSION_TYPE=wayland` を X11 より優先する
    pub fn detect_from(
        current_desktop: Option<&str>,
        session_type: Option<&str>,
        wayland_display: Option<&str>,
        display: Option<&str>,
    ) -> Self {
        let non_empty = |v: Option<&str>| v.is_some_and(|s| !s.trim().is_empty());
        let wayland = non_empty(wayland_display)
            || session_type.is_some_and(|s| s.eq_ignore_ascii_case("wayland"));
        // XDG_CURRENT_DESKTOP は "ubuntu:GNOME" のようにコロン区切りで複数並ぶ
        let desktop_is = |name: &str| {
            current_desktop.is_some_and(|d| {
                d.split(':')
                    .any(|part| part.trim().eq_ignore_ascii_case(name))
            })
        };
        if wayland {
            if desktop_is("GNOME") || desktop_is("GNOME-Classic") {
                Self::GnomeWayland
            } else if desktop_is("KDE") {
                Self::KdeWayland
            } else {
                Self::WlrootsWayland
            }
        } else if non_empty(display) {
            Self::X11
        } else {
            Self::Unknown
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::GnomeWayland => "gnome-wayland",
            Self::WlrootsWayland => "wlroots-wayland",
            Self::KdeWayland => "kde-wayland",
            Self::X11 => "x11",
            Self::Unknown => "unknown",
        }
    }
}

// ---------------------------------------------------------------------------
// ポップアップ配置
// ---------------------------------------------------------------------------

/// ポップアップ左上の座標（ワークエリアと同じ論理ピクセル座標系）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PopupPlacement {
    pub x: i32,
    pub y: i32,
}

impl PopupPlacement {
    /// 物理ピクセル座標へ変換する
    pub fn to_physical(self, scale: f64) -> (i32, i32) {
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        (
            (f64::from(self.x) * scale).round() as i32,
            (f64::from(self.y) * scale).round() as i32,
        )
    }
}

/// ポインタとポップアップの間隔（論理ピクセル）
pub const POPUP_POINTER_GAP: i32 = 8;

/// ポインタの右下にポップアップを置き、はみ出す場合は左・上へ反転し、
/// 反転してもはみ出す場合はワークエリア内に収める
///
/// 全ての値は同じ論理ピクセル座標系で渡す。HiDPI 環境では GNOME Shell / X11 から得た
/// 物理座標を倍率で割ってから渡し、結果を [`PopupPlacement::to_physical`] で戻す
pub fn compute_popup_position(
    pointer_x: i32,
    pointer_y: i32,
    popup_w: i32,
    popup_h: i32,
    workarea: MonitorRect,
) -> PopupPlacement {
    PopupPlacement {
        x: place_axis(pointer_x, popup_w.max(0), workarea.x, workarea.right()),
        y: place_axis(pointer_y, popup_h.max(0), workarea.y, workarea.bottom()),
    }
}

fn place_axis(pointer: i32, size: i32, start: i32, end: i32) -> i32 {
    let after = pointer.saturating_add(POPUP_POINTER_GAP);
    let before = pointer
        .saturating_sub(POPUP_POINTER_GAP)
        .saturating_sub(size);
    let pos = if after.saturating_add(size) <= end {
        after
    } else if before >= start {
        before
    } else {
        after
    };
    // ワークエリアより大きい場合は先頭を揃え、ヘッダーと検索欄を見えるようにする
    pos.min(end.saturating_sub(size)).max(start)
}

// ---------------------------------------------------------------------------
// バックエンド共通
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum PlatformEvent {
    ClipboardChanged(NewClipInput),
    TogglePopup {
        pointer_x: i32,
        pointer_y: i32,
        monitor: MonitorRect,
        scale: f64,
        focused_app: Option<String>,
    },
    PopupWindowReady,
    BridgeConnected,
    BridgeDisconnected,
    /// 監視スレッドが継続できないエラー
    BackendFailed(String),
}

/// クリップボードへ書き込んで貼り付けるための要求
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasteRequest {
    pub mime_type: String,
    pub data: Vec<u8>,
    /// テキスト系 MIME を併せて提供する場合のプレーンテキスト
    pub plain_text: Option<String>,
    /// `Ctrl + Shift + V` を送る
    pub use_terminal_paste: bool,
    /// クリップボードへの書き込みだけを行う
    pub copy_only: bool,
}

impl PasteRequest {
    pub fn text(text: impl Into<String>) -> Self {
        let text = text.into();
        Self {
            mime_type: "text/plain;charset=utf-8".to_owned(),
            data: text.clone().into_bytes(),
            plain_text: Some(text),
            use_terminal_paste: false,
            copy_only: false,
        }
    }
}

pub trait PlatformBackend: Send {
    fn env(&self) -> DesktopEnv;

    /// 監視を開始し、イベントを `events` へ送る。監視は専用スレッドでイベント駆動に行う
    fn start(&mut self, events: Sender<PlatformEvent>) -> Result<()>;

    /// クリップボードへ書き込み、`copy_only` でなければ直前のウィンドウへ貼り付ける
    fn paste(&self, request: &PasteRequest) -> Result<()>;

    /// 現在アクティブなウィンドウの `wm_class` / `app_id`
    fn active_app(&self) -> Option<String>;

    /// 貼り付けずにポップアップを閉じたとき、直前のウィンドウへフォーカスを戻す
    ///
    /// ポップアップを閉じるだけでフォーカスが戻る環境では何もしない
    fn restore_focus(&self) -> Result<()> {
        Ok(())
    }

    /// CLI からの開閉要求を受けたとき、ポップアップの表示位置と直前のウィンドウの取得を環境に依頼する
    ///
    /// 結果は [`PlatformEvent::TogglePopup`] として届く。デーモン自身が位置を決められる環境では何もしない
    fn request_toggle(&self) -> Result<()> {
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// 自己書き込み抑止
// ---------------------------------------------------------------------------

/// 自分が書き込んだ内容のハッシュを短時間だけ覚え、その変更通知を履歴へ再登録しないようにする
///
/// 期限切れの判定は問い合わせ時に行い、タイマーは使わない
#[derive(Debug)]
pub struct SelfWriteCache {
    entries: VecDeque<(blake3::Hash, Instant)>,
    ttl: Duration,
    capacity: usize,
}

impl Default for SelfWriteCache {
    fn default() -> Self {
        Self::new(Duration::from_secs(3), 8)
    }
}

impl SelfWriteCache {
    pub fn new(ttl: Duration, capacity: usize) -> Self {
        Self {
            entries: VecDeque::with_capacity(capacity),
            ttl,
            capacity: capacity.max(1),
        }
    }

    pub fn remember(&mut self, bytes: &[u8]) {
        self.remember_at(bytes, Instant::now());
    }

    pub fn remember_at(&mut self, bytes: &[u8], now: Instant) {
        self.expire(now);
        if self.entries.len() == self.capacity {
            self.entries.pop_front();
        }
        self.entries.push_back((blake3::hash(bytes), now));
    }

    /// 書き込んだ要求のうち、変更通知で返ってくる可能性のある表現を全て覚える
    pub fn remember_request(&mut self, request: &PasteRequest) {
        let now = Instant::now();
        self.remember_at(&request.data, now);
        if let Some(text) = &request.plain_text {
            self.remember_at(text.as_bytes(), now);
        }
    }

    pub fn is_self_write(&mut self, bytes: &[u8]) -> bool {
        self.is_self_write_at(bytes, Instant::now())
    }

    pub fn is_self_write_at(&mut self, bytes: &[u8], now: Instant) -> bool {
        self.expire(now);
        let hash = blake3::hash(bytes);
        self.entries.iter().any(|(h, _)| *h == hash)
    }

    /// 取り込み候補が自己書き込みか（画像・本文・HTML のいずれかで照合）
    pub fn is_self_write_input(&mut self, input: &NewClipInput) -> bool {
        let now = Instant::now();
        input
            .data
            .as_deref()
            .is_some_and(|d| self.is_self_write_at(d, now))
            || input
                .text
                .as_deref()
                .is_some_and(|t| self.is_self_write_at(t.as_bytes(), now))
            || input
                .html
                .as_deref()
                .is_some_and(|h| self.is_self_write_at(h.as_bytes(), now))
    }

    fn expire(&mut self, now: Instant) {
        while let Some(&(_, at)) = self.entries.front() {
            if now.saturating_duration_since(at) >= self.ttl {
                self.entries.pop_front();
            } else {
                break;
            }
        }
    }
}

/// `PATH` から実行ファイルを探す（他者書き込み可能なディレクトリは PATH ハイジャック防止のため除外する）
pub(crate) fn find_in_path(name: &str) -> Option<std::path::PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .filter(|dir| {
            std::fs::metadata(dir)
                .is_ok_and(|m| m.is_dir() && (m.permissions().mode() & 0o002 == 0))
        })
        .map(|dir| dir.join(name))
        .find(|candidate| {
            std::fs::metadata(candidate)
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NoopBackend;

    impl PlatformBackend for NoopBackend {
        fn env(&self) -> DesktopEnv {
            DesktopEnv::Unknown
        }

        fn start(&mut self, _events: Sender<PlatformEvent>) -> Result<()> {
            Ok(())
        }

        fn paste(&self, _request: &PasteRequest) -> Result<()> {
            Ok(())
        }

        fn active_app(&self) -> Option<String> {
            None
        }
    }

    #[test]
    fn focus_and_toggle_hooks_default_to_no_op() {
        let backend = NoopBackend;
        assert!(backend.restore_focus().is_ok());
        assert!(backend.request_toggle().is_ok());
    }

    #[test]
    fn detects_desktop_environments() {
        let d = DesktopEnv::detect_from;
        assert_eq!(
            d(
                Some("ubuntu:GNOME"),
                Some("wayland"),
                Some("wayland-0"),
                Some(":0")
            ),
            DesktopEnv::GnomeWayland
        );
        assert_eq!(
            d(Some("GNOME"), Some("x11"), None, Some(":0")),
            DesktopEnv::X11
        );
        assert_eq!(
            d(Some("KDE"), Some("wayland"), Some("wayland-0"), None),
            DesktopEnv::KdeWayland
        );
        for desktop in ["Hyprland", "sway", "niri", "river", "wlroots"] {
            assert_eq!(
                d(Some(desktop), None, Some("wayland-1"), None),
                DesktopEnv::WlrootsWayland,
                "{desktop}"
            );
        }
        assert_eq!(
            d(None, Some("wayland"), None, None),
            DesktopEnv::WlrootsWayland
        );
        assert_eq!(
            d(Some("XFCE"), Some("x11"), Some(""), Some(":1")),
            DesktopEnv::X11
        );
        assert_eq!(d(None, None, None, None), DesktopEnv::Unknown);
        assert_eq!(DesktopEnv::GnomeWayland.name(), "gnome-wayland");
    }

    const AREA: MonitorRect = MonitorRect::new(0, 32, 1920, 1048);

    #[test]
    fn popup_goes_below_right_of_pointer_when_it_fits() {
        let p = compute_popup_position(100, 200, 420, 580, AREA);
        assert_eq!(p, PopupPlacement { x: 108, y: 208 });
    }

    #[test]
    fn popup_flips_near_right_and_bottom_edges() {
        let p = compute_popup_position(1900, 1000, 420, 580, AREA);
        assert_eq!(
            p,
            PopupPlacement {
                x: 1900 - 8 - 420,
                y: 1000 - 8 - 580
            }
        );
    }

    #[test]
    fn popup_is_clamped_when_neither_side_fits() {
        // 縦方向は上下どちらにも収まらないので、ワークエリア下端に揃える
        let area = MonitorRect::new(0, 0, 1000, 700);
        let p = compute_popup_position(500, 400, 420, 580, area);
        assert_eq!(p.y, 700 - 580);
        assert!(p.x >= 0 && p.x + 420 <= 1000);
    }

    #[test]
    fn popup_avoids_top_panel_when_pointer_is_on_it() {
        let p = compute_popup_position(50, 5, 420, 580, AREA);
        assert_eq!(p.y, 32);
        assert!(p.y >= AREA.y);
    }

    #[test]
    fn popup_larger_than_workarea_aligns_to_start() {
        let area = MonitorRect::new(100, 50, 300, 400);
        let p = compute_popup_position(200, 200, 420, 580, area);
        assert_eq!(p, PopupPlacement { x: 100, y: 50 });
    }

    #[test]
    fn popup_on_secondary_monitor_with_negative_origin() {
        let area = MonitorRect::new(-1280, 0, 1280, 1024);
        let p = compute_popup_position(-10, 1000, 420, 580, area);
        assert!(p.x >= -1280 && p.x + 420 <= 0, "{p:?}");
        assert!(p.y + 580 <= 1024);
    }

    #[test]
    fn hidpi_conversion_rounds_to_physical_pixels() {
        let p = PopupPlacement { x: 101, y: 51 };
        assert_eq!(p.to_physical(2.0), (202, 102));
        assert_eq!(p.to_physical(1.25), (126, 64));
        assert_eq!(p.to_physical(0.0), (101, 51));
        assert_eq!(p.to_physical(f64::NAN), (101, 51));
    }

    #[test]
    fn self_write_cache_expires_and_is_bounded() {
        let mut cache = SelfWriteCache::new(Duration::from_millis(100), 2);
        let t0 = Instant::now();
        cache.remember_at(b"a", t0);
        assert!(cache.is_self_write_at(b"a", t0 + Duration::from_millis(50)));
        assert!(!cache.is_self_write_at(b"b", t0));
        assert!(!cache.is_self_write_at(b"a", t0 + Duration::from_millis(100)));

        cache.remember_at(b"1", t0);
        cache.remember_at(b"2", t0);
        cache.remember_at(b"3", t0);
        assert!(!cache.is_self_write_at(b"1", t0));
        assert!(cache.is_self_write_at(b"3", t0));
    }

    #[test]
    fn self_write_cache_matches_request_representations() {
        let mut cache = SelfWriteCache::default();
        let mut request = PasteRequest::text("plain");
        request.mime_type = "text/html".into();
        request.data = b"<b>plain</b>".to_vec();
        cache.remember_request(&request);
        assert!(cache.is_self_write_input(&NewClipInput::text("plain")));
        assert!(
            cache.is_self_write_input(&NewClipInput::image("image/png", b"<b>plain</b>".to_vec()))
        );
        assert!(cache.is_self_write_input(&NewClipInput {
            mime_type: "text/html".into(),
            html: Some("<b>plain</b>".into()),
            ..NewClipInput::default()
        }));
        assert!(!cache.is_self_write_input(&NewClipInput::text("other")));
    }

    #[test]
    fn find_in_path_locates_sh() {
        assert!(find_in_path("sh").is_some());
        assert!(find_in_path("definitely-not-a-real-command-xyz").is_none());
    }
}
