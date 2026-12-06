//! デーモン・GNOME Shell 拡張・UI 間の IPC プロトコル
//!
//! フレームは 1 行 1 JSON の改行区切りとする
//!
//! 長さプレフィックスを採らないのは、GNOME Shell 拡張（GJS）側で
//! `Gio.DataInputStream.read_line_async` をそのまま使えるため
//!
//! JSON 文字列内の改行は `\n` にエスケープされるので、生の改行がフレーム境界と衝突することはない

use std::io::{BufRead, ErrorKind, Write};
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::error::{Error, IoContext, Result};
use crate::model::{ClipId, ClipSummary, ExpressionKind, FilterKind};
use crate::paths;

/// 1 フレームの最大サイズ（区切りの改行を除く）
pub const MAX_FRAME_SIZE: usize = 32 * 1024 * 1024;
/// 読み取りバッファの容量がこれを超えたら、次の読み取り前に解放する
///
/// 大きな画像を 1 回受信しただけで、常駐プロセスが数十 MB の空きバッファを抱え続けないようにする
const READ_BUF_RETAIN_LIMIT: usize = 256 * 1024;

pub const DAEMON_SOCKET_NAME: &str = "clipdeck.sock";
pub const BRIDGE_SOCKET_NAME: &str = "clipdeck-bridge.sock";

/// モニタのワークエリア（論理ピクセル）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MonitorRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl MonitorRect {
    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub const fn right(&self) -> i32 {
        self.x.saturating_add(self.width)
    }

    pub const fn bottom(&self) -> i32 {
        self.y.saturating_add(self.height)
    }

    pub const fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
}

// ---------------------------------------------------------------------------
// GNOME Shell 拡張 <-> デーモン
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BridgeToDaemon {
    FocusChanged {
        focused_app: Option<String>,
    },
    ClipboardChanged {
        /// 主となる MIME タイプ
        mime_type: String,
        /// コピー元が提供した全 MIME タイプ
        #[serde(default)]
        mime_types: Vec<String>,
        #[serde(default)]
        text: Option<String>,
        #[serde(default)]
        html: Option<String>,
        /// 画像などのバイナリ（Base64）
        #[serde(default)]
        data_base64: Option<String>,
        #[serde(default)]
        source_app: Option<String>,
        #[serde(default)]
        password_manager_hint: Option<String>,
    },
    TogglePopup {
        pointer_x: i32,
        pointer_y: i32,
        monitor_rect: MonitorRect,
        scale: f64,
        #[serde(default)]
        focused_app: Option<String>,
    },
    PopupWindowReady,
    Ping,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DaemonToBridge {
    PasteCommand {
        mime_type: String,
        data_base64: String,
        plain_text_base64: Option<String>,
        use_terminal_paste: bool,
        copy_only: bool,
    },
    /// `Esc` などで貼り付けずにポップアップを閉じたとき、直前のウィンドウへフォーカスを戻させる
    RestoreFocus,
    /// CLI からの開閉要求を受けたとき、拡張に直前のウィンドウを記録させ、
    /// ポインタとモニタの座標を [`BridgeToDaemon::TogglePopup`] で返させる
    PreparePopup,
    Pong,
    Ack,
}

// ---------------------------------------------------------------------------
// UI / CLI <-> デーモン
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientToDaemon {
    Toggle,
    List {
        #[serde(default)]
        query: String,
        #[serde(default)]
        filter: FilterKind,
        #[serde(default)]
        pinned_only: bool,
        limit: u32,
        #[serde(default)]
        offset: u32,
    },
    PasteItem {
        id: ClipId,
        #[serde(default)]
        plain_text: bool,
        #[serde(default)]
        copy_only: bool,
        #[serde(default)]
        trim: bool,
    },
    PasteText {
        text: String,
        /// 絵文字・顔文字・記号を貼り付けた場合、その種類の使用履歴に記録する
        #[serde(default)]
        expression_kind: Option<ExpressionKind>,
    },
    RecentExpressions {
        kind: ExpressionKind,
        limit: u32,
    },
    TogglePin {
        id: ClipId,
    },
    Delete {
        id: ClipId,
    },
    ClearUnpinned,
    SetPaused {
        paused: bool,
    },
    Status,
    OpenSettings,
    GetConfig,
    UpdateConfig {
        config: crate::config::Config,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DaemonToClient {
    Items { items: Vec<ClipSummary> },
    PinChanged { id: ClipId, pinned: bool },
    Deleted { id: ClipId },
    Cleared { removed: u64 },
    RecentExpressions { values: Vec<String> },
    Status(DaemonStatus),
    Config { config: crate::config::Config },
    Ok,
    Error { message: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonStatus {
    pub paused: bool,
    pub backend: String,
    pub item_count: u64,
    pub bridge_connected: bool,
}

// ---------------------------------------------------------------------------
// フレーミング
// ---------------------------------------------------------------------------

/// メッセージを 1 フレームとして書き込み、flush する
pub fn write_frame<W: Write, T: Serialize>(writer: &mut W, message: &T) -> Result<()> {
    let mut buf = serde_json::to_vec(message)?;
    if buf.len() > MAX_FRAME_SIZE {
        return Err(Error::FrameTooLarge {
            size: buf.len(),
            max: MAX_FRAME_SIZE,
        });
    }
    buf.push(b'\n');
    writer
        .write_all(&buf)
        .and_then(|()| writer.flush())
        .map_err(map_disconnect)
}

fn map_disconnect(err: std::io::Error) -> Error {
    match err.kind() {
        ErrorKind::BrokenPipe | ErrorKind::ConnectionReset | ErrorKind::UnexpectedEof => {
            Error::Disconnected
        }
        _ => Error::io("ソケットの入出力に失敗しました", err),
    }
}

/// 改行区切りフレームの読み取り器
///
/// 相手が改行を送らずに巨大なデータを流しても、バッファは [`MAX_FRAME_SIZE`] を超えて伸びない
pub struct FrameReader<R> {
    inner: R,
    buf: Vec<u8>,
    max: usize,
}

impl<R: BufRead> FrameReader<R> {
    pub fn new(inner: R) -> Self {
        Self::with_limit(inner, MAX_FRAME_SIZE)
    }

    pub fn with_limit(inner: R, max: usize) -> Self {
        Self {
            inner,
            buf: Vec::new(),
            max,
        }
    }

    /// 次のフレームの生バイトを返す。相手が正常に切断した場合は `None`
    ///
    /// 上限超過のエラーを返した後は、残りを読み捨てずに接続を閉じることを前提とする
    pub fn read_raw(&mut self) -> Result<Option<&[u8]>> {
        if self.fill_next_frame()? {
            Ok(Some(&self.buf))
        } else {
            Ok(None)
        }
    }

    /// `self.buf` に次のフレームを読み込み、フレームがあれば `true` を返す
    fn fill_next_frame(&mut self) -> Result<bool> {
        self.release_large_buffer();
        self.buf.clear();
        loop {
            let available = match self.inner.fill_buf() {
                Ok(bytes) => bytes,
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(err) => return Err(map_disconnect(err)),
            };
            if available.is_empty() {
                if self.buf.iter().all(u8::is_ascii_whitespace) {
                    return Ok(false);
                }
                return Err(Error::Disconnected);
            }
            let (chunk, found) = match available.iter().position(|&b| b == b'\n') {
                Some(pos) => (&available[..pos], Some(pos + 1)),
                None => (available, None),
            };
            if self.buf.len() + chunk.len() > self.max {
                return Err(Error::FrameTooLarge {
                    size: self.buf.len() + chunk.len(),
                    max: self.max,
                });
            }
            self.buf.extend_from_slice(chunk);
            let consumed = found.unwrap_or(chunk.len());
            self.inner.consume(consumed);
            if found.is_some() {
                if self.buf.iter().all(u8::is_ascii_whitespace) {
                    self.buf.clear();
                    continue;
                }
                return Ok(true);
            }
        }
    }

    pub fn read_frame<T: DeserializeOwned>(&mut self) -> Result<Option<T>> {
        let message = match self.read_raw()? {
            Some(bytes) => serde_json::from_slice(bytes).map(Some),
            None => Ok(None),
        };
        self.release_large_buffer();
        Ok(message?)
    }

    fn release_large_buffer(&mut self) {
        if self.buf.capacity() > READ_BUF_RETAIN_LIMIT {
            self.buf = Vec::new();
        }
    }

    pub fn get_ref(&self) -> &R {
        &self.inner
    }
}

pub fn encode_base64(data: &[u8]) -> String {
    BASE64.encode(data)
}

pub fn decode_base64(text: &str) -> Result<Vec<u8>> {
    BASE64
        .decode(text.trim())
        .map_err(|err| Error::InvalidInput(format!("Base64 を復号できません: {err}")))
}

// ---------------------------------------------------------------------------
// ソケット
// ---------------------------------------------------------------------------

pub fn daemon_socket_path() -> PathBuf {
    paths::runtime_dir().join(DAEMON_SOCKET_NAME)
}

pub fn bridge_socket_path() -> PathBuf {
    paths::runtime_dir().join(BRIDGE_SOCKET_NAME)
}

/// 所有者だけが接続できる（`0600`）Unix ソケットで待ち受ける
///
/// 既存のソケットに接続できる場合は別のインスタンスが動作中とみなしてエラーにし、
/// 接続できない場合は前回の異常終了で残ったものとして削除する
pub fn bind_private_socket(path: &Path) -> Result<UnixListener> {
    if let Some(dir) = path.parent() {
        paths::ensure_private_dir(dir)?;
    }
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_socket() => {
            if UnixStream::connect(path).is_ok() {
                return Err(Error::io(
                    format!("{} は別のプロセスが使用中です", path.display()),
                    std::io::Error::from(ErrorKind::AddrInUse),
                ));
            }
            std::fs::remove_file(path)
                .io_context(|| format!("古いソケット {} を削除できません", path.display()))?;
        }
        Ok(_) => {
            return Err(Error::io(
                format!("{} はソケット以外のファイルです", path.display()),
                std::io::Error::from(ErrorKind::AlreadyExists),
            ));
        }
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(err) => {
            return Err(Error::io(
                format!("{} を確認できません", path.display()),
                err,
            ));
        }
    }
    let listener = UnixListener::bind(path)
        .io_context(|| format!("{} で待ち受けできません", path.display()))?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
        .io_context(|| format!("{} の権限を設定できません", path.display()))?;
    Ok(listener)
}

/// Unix ソケット接続元プロセスの許可ポリシー
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeerPolicy {
    /// 自身と同一の実行バイナリ（`clipdeck` CLI / UI）のみ許可
    SameExecutable,
    /// GNOME Shell（`gnome-shell`）または同一実行バイナリのみ許可
    GnomeShell,
}

fn strip_deleted_suffix(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    match raw.strip_suffix(" (deleted)") {
        Some(stripped) => PathBuf::from(stripped),
        None => path.to_path_buf(),
    }
}

/// `SO_PEERCRED` と `/proc/<pid>/exe` で接続元プロセスを検証し、同一ユーザーの他プロセスによる
/// 履歴ダンプやブリッジ乗っ取りを防ぐ
pub fn verify_peer(stream: &UnixStream, policy: PeerPolicy) -> Result<()> {
    let cred = rustix::net::sockopt::socket_peercred(stream).map_err(|err| {
        Error::io(
            "接続元プロセスの認証情報（SO_PEERCRED）を取得できません",
            std::io::Error::from_raw_os_error(err.raw_os_error()),
        )
    })?;
    let my_uid = rustix::process::geteuid();
    if cred.uid != my_uid {
        return Err(Error::io(
            "接続元ユーザーの UID が一致しません",
            std::io::Error::from(ErrorKind::PermissionDenied),
        ));
    }
    if std::env::var_os("CLIPDECK_TEST_ALLOW_PEER_EXE").is_some_and(|v| v == "1") {
        return Ok(());
    }
    let peer_pid = cred.pid.as_raw_nonzero().get();
    let peer_exe = std::fs::read_link(format!("/proc/{peer_pid}/exe")).map_err(|err| {
        Error::io(
            format!("接続元プロセス（PID {peer_pid}）の実行パスを確認できません"),
            err,
        )
    })?;
    let self_exe = std::fs::read_link("/proc/self/exe")
        .io_context(|| "自プロセスの実行パスを確認できません".to_owned())?;
    let peer_norm = strip_deleted_suffix(&peer_exe);
    let self_norm = strip_deleted_suffix(&self_exe);
    let allowed = match policy {
        PeerPolicy::SameExecutable => peer_norm == self_norm,
        PeerPolicy::GnomeShell => {
            peer_norm == self_norm
                || peer_norm
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|name| name == "gnome-shell")
        }
    };
    if !allowed {
        return Err(Error::io(
            "許可されていないプロセスからの IPC 接続を拒否しました",
            std::io::Error::from(ErrorKind::PermissionDenied),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::{BufReader, Cursor, Read};

    use super::*;
    use crate::model::ClipKind;

    fn round_trip<T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug>(msg: &T) {
        let mut buf = Vec::new();
        write_frame(&mut buf, msg).unwrap();
        assert_eq!(buf.last(), Some(&b'\n'));
        assert_eq!(buf.iter().filter(|&&b| b == b'\n').count(), 1);
        let mut reader = FrameReader::new(Cursor::new(buf));
        let decoded: T = reader.read_frame().unwrap().unwrap();
        assert_eq!(&decoded, msg);
        assert!(reader.read_frame::<T>().unwrap().is_none());
    }

    #[test]
    fn bridge_messages_round_trip() {
        round_trip(&BridgeToDaemon::ClipboardChanged {
            mime_type: "text/plain".into(),
            mime_types: vec!["text/plain".into(), "text/html".into()],
            text: Some("複数行\nテキスト".into()),
            html: Some("<b>x</b>".into()),
            data_base64: None,
            source_app: Some("firefox".into()),
            password_manager_hint: None,
        });
        round_trip(&BridgeToDaemon::TogglePopup {
            pointer_x: 100,
            pointer_y: -20,
            monitor_rect: MonitorRect::new(0, 32, 1920, 1048),
            scale: 2.0,
            focused_app: Some("kitty".into()),
        });
        round_trip(&BridgeToDaemon::PopupWindowReady);
        round_trip(&BridgeToDaemon::Ping);
        round_trip(&DaemonToBridge::PasteCommand {
            mime_type: "image/png".into(),
            data_base64: encode_base64(&[0, 1, 2]),
            plain_text_base64: None,
            use_terminal_paste: true,
            copy_only: false,
        });
        round_trip(&DaemonToBridge::RestoreFocus);
        round_trip(&DaemonToBridge::PreparePopup);
        round_trip(&DaemonToBridge::Pong);
        round_trip(&DaemonToBridge::Ack);
    }

    #[test]
    fn client_messages_round_trip() {
        for msg in [
            ClientToDaemon::Toggle,
            ClientToDaemon::List {
                query: "検索".into(),
                filter: FilterKind::LinkOrCode,
                pinned_only: true,
                limit: 50,
                offset: 10,
            },
            ClientToDaemon::PasteItem {
                id: ClipId(3),
                plain_text: true,
                copy_only: false,
                trim: true,
            },
            ClientToDaemon::PasteText {
                text: "😀".into(),
                expression_kind: Some(ExpressionKind::Emoji),
            },
            ClientToDaemon::PasteText {
                text: "plain".into(),
                expression_kind: None,
            },
            ClientToDaemon::RecentExpressions {
                kind: ExpressionKind::Kaomoji,
                limit: 24,
            },
            ClientToDaemon::TogglePin { id: ClipId(1) },
            ClientToDaemon::Delete { id: ClipId(2) },
            ClientToDaemon::ClearUnpinned,
            ClientToDaemon::SetPaused { paused: true },
            ClientToDaemon::Status,
            ClientToDaemon::OpenSettings,
            ClientToDaemon::GetConfig,
            ClientToDaemon::UpdateConfig {
                config: crate::config::Config {
                    max_history: 200,
                    theme: crate::config::Theme::Light,
                    excluded_apps: vec!["keepassxc".into()],
                    ..crate::config::Config::default()
                },
            },
        ] {
            round_trip(&msg);
        }
        round_trip(&DaemonToClient::Items {
            items: vec![ClipSummary {
                id: ClipId(1),
                kind: ClipKind::Url,
                preview_text: "https://example.com".into(),
                char_count: 19,
                line_count: 1,
                byte_size: 19,
                mime_type: "text/plain".into(),
                source_app: None,
                color: None,
                image_width: None,
                image_height: None,
                thumb_path: None,
                pinned: false,
                created_at: 1,
                updated_at: 2,
                use_count: 1,
            }],
        });
        round_trip(&DaemonToClient::Status(DaemonStatus {
            paused: false,
            backend: "gnome".into(),
            item_count: 3,
            bridge_connected: true,
        }));
        round_trip(&DaemonToClient::RecentExpressions {
            values: vec!["😀".into(), "🎉".into()],
        });
        round_trip(&DaemonToClient::Error {
            message: "x".into(),
        });
        round_trip(&DaemonToClient::Config {
            config: crate::config::Config {
                popup_width: 480,
                extra_terminals: vec!["wezterm".into()],
                ..crate::config::Config::default()
            },
        });
    }

    #[test]
    fn new_message_wire_formats() {
        let mut buf = Vec::new();
        write_frame(&mut buf, &DaemonToBridge::RestoreFocus).unwrap();
        write_frame(&mut buf, &DaemonToBridge::PreparePopup).unwrap();
        assert_eq!(
            buf,
            b"{\"type\":\"restore_focus\"}\n{\"type\":\"prepare_popup\"}\n"
        );

        // expression_kind を省略した既存形式も受け付ける
        let parsed: ClientToDaemon =
            serde_json::from_str(r#"{"type":"paste_text","text":"x"}"#).unwrap();
        assert_eq!(
            parsed,
            ClientToDaemon::PasteText {
                text: "x".into(),
                expression_kind: None,
            }
        );
        let parsed: ClientToDaemon =
            serde_json::from_str(r#"{"type":"recent_expressions","kind":"symbol","limit":8}"#)
                .unwrap();
        assert_eq!(
            parsed,
            ClientToDaemon::RecentExpressions {
                kind: ExpressionKind::Symbol,
                limit: 8,
            }
        );
    }

    #[test]
    fn reader_releases_buffer_after_large_frame() {
        let big = BridgeToDaemon::ClipboardChanged {
            mime_type: "text/plain".into(),
            mime_types: vec![],
            text: Some("x".repeat(512 * 1024)),
            html: None,
            data_base64: None,
            source_app: None,
            password_manager_hint: None,
        };
        let mut data = Vec::new();
        write_frame(&mut data, &big).unwrap();
        write_frame(&mut data, &BridgeToDaemon::Ping).unwrap();
        let mut reader = FrameReader::new(Cursor::new(data));

        assert_eq!(reader.read_frame().unwrap(), Some(big));
        assert!(reader.buf.capacity() <= READ_BUF_RETAIN_LIMIT);
        assert_eq!(reader.read_frame().unwrap(), Some(BridgeToDaemon::Ping));
    }

    #[test]
    fn reader_releases_buffer_from_read_raw_on_next_read() {
        let mut data = vec![b'a'; 512 * 1024];
        data.extend_from_slice(b"\n{\"type\":\"ping\"}\n");
        let mut reader = FrameReader::new(Cursor::new(data));
        assert_eq!(
            reader.read_raw().unwrap().map(<[u8]>::len),
            Some(512 * 1024)
        );
        assert!(reader.buf.capacity() >= 512 * 1024);
        assert_eq!(reader.read_frame().unwrap(), Some(BridgeToDaemon::Ping));
        assert!(reader.buf.capacity() <= READ_BUF_RETAIN_LIMIT);
    }

    #[test]
    fn reader_keeps_small_buffer_for_reuse() {
        let mut data = Vec::new();
        write_frame(&mut data, &BridgeToDaemon::Ping).unwrap();
        let mut reader = FrameReader::new(Cursor::new(data));
        reader.read_frame::<BridgeToDaemon>().unwrap();
        assert!(reader.buf.capacity() > 0);
    }

    #[test]
    fn wire_format_is_tagged_snake_case() {
        let mut buf = Vec::new();
        write_frame(&mut buf, &ClientToDaemon::TogglePin { id: ClipId(7) }).unwrap();
        assert_eq!(buf, b"{\"type\":\"toggle_pin\",\"id\":7}\n");

        let parsed: BridgeToDaemon = serde_json::from_str(
            r#"{"type":"clipboard_changed","mime_type":"text/plain","text":"a"}"#,
        )
        .unwrap();
        assert!(matches!(
            parsed,
            BridgeToDaemon::ClipboardChanged { text: Some(_), .. }
        ));
    }

    #[test]
    fn reader_handles_multiple_and_blank_frames() {
        let data = b"\n{\"type\":\"ping\"}\n\r\n{\"type\":\"popup_window_ready\"}\n".to_vec();
        let mut reader = FrameReader::new(BufReader::with_capacity(4, Cursor::new(data)));
        assert_eq!(reader.read_frame().unwrap(), Some(BridgeToDaemon::Ping));
        assert_eq!(
            reader.read_frame().unwrap(),
            Some(BridgeToDaemon::PopupWindowReady)
        );
        assert_eq!(reader.read_frame::<BridgeToDaemon>().unwrap(), None);
    }

    #[test]
    fn reader_rejects_oversized_frame_without_buffering_it() {
        let data = vec![b'a'; 1024];
        let mut reader =
            FrameReader::with_limit(BufReader::with_capacity(64, Cursor::new(data)), 100);
        let err = reader.read_raw().unwrap_err();
        assert!(matches!(err, Error::FrameTooLarge { max: 100, .. }));
        assert!(reader.buf.capacity() <= 200);
    }

    #[test]
    fn reader_reports_truncated_frame() {
        let mut reader = FrameReader::new(Cursor::new(b"{\"type\":\"pi".to_vec()));
        assert!(matches!(reader.read_raw(), Err(Error::Disconnected)));
    }

    #[test]
    fn reader_reports_invalid_json() {
        let mut reader = FrameReader::new(Cursor::new(b"not json\n".to_vec()));
        assert!(matches!(
            reader.read_frame::<BridgeToDaemon>(),
            Err(Error::Json(_))
        ));
    }

    #[test]
    fn base64_helpers() {
        let data = [0u8, 255, 10, 13];
        assert_eq!(decode_base64(&encode_base64(&data)).unwrap(), data);
        assert!(decode_base64("@@@").is_err());
    }

    #[test]
    fn monitor_rect_edges() {
        let rect = MonitorRect::new(10, 20, 100, 50);
        assert_eq!(rect.right(), 110);
        assert_eq!(rect.bottom(), 70);
        assert!(rect.contains(10, 20));
        assert!(!rect.contains(110, 20));
    }

    #[test]
    fn private_socket_is_0600_and_replaces_stale_socket() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("run/test.sock");
        let listener = bind_private_socket(&path).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let dir_mode = std::fs::metadata(path.parent().unwrap())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(dir_mode, 0o700);

        // 動作中のソケットは奪わない
        assert!(bind_private_socket(&path).is_err());

        drop(listener);
        let listener = bind_private_socket(&path).unwrap();

        let mut client = UnixStream::connect(&path).unwrap();
        let (mut server, _) = listener.accept().unwrap();
        verify_peer(&server, PeerPolicy::SameExecutable).unwrap();
        verify_peer(&server, PeerPolicy::GnomeShell).unwrap();
        write_frame(&mut client, &ClientToDaemon::Status).unwrap();
        drop(client);
        let mut raw = Vec::new();
        server.read_to_end(&mut raw).unwrap();
        assert_eq!(raw, b"{\"type\":\"status\"}\n");
    }

    #[test]
    fn non_socket_file_is_not_removed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("regular");
        std::fs::write(&path, "keep").unwrap();
        assert!(bind_private_socket(&path).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "keep");
    }

    #[test]
    fn socket_paths_use_expected_names() {
        assert!(daemon_socket_path().ends_with(DAEMON_SOCKET_NAME));
        assert!(bridge_socket_path().ends_with(BRIDGE_SOCKET_NAME));
    }
}
