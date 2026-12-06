//! GNOME Shell 拡張（`clipdeck@digitalsp.github.io`）と Unix ソケットで通信するバックエンド
//!
//! 拡張は再読み込みや GNOME Shell の再起動のたびに接続し直すため、接続は常に最新の 1 本だけを
//! 有効とし、新しい接続が来たら古い接続を閉じる。各接続の受信は専用スレッドのブロッキング
//! 読み取りで行い、ポーリングはしない

use std::io::BufReader;
use std::net::Shutdown;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use clipdeck_core::model::{ClipHints, NewClipInput};
use clipdeck_core::protocol::{
    self, BridgeToDaemon, DaemonToBridge, FrameReader, decode_base64, encode_base64, write_frame,
};

use crate::{
    DesktopEnv, PasteRequest, PlatformBackend, PlatformError, PlatformEvent, Result, SelfWriteCache,
};

pub struct GnomeBridgeBackend {
    socket_path: PathBuf,
    shared: Arc<Shared>,
    accept_thread: Option<JoinHandle<()>>,
}

struct Peer {
    generation: u64,
    stream: UnixStream,
}

#[derive(Default)]
struct Shared {
    /// 書き込みはフレームが混ざらないよう必ずこのロックを通す
    peer: Mutex<Option<Peer>>,
    self_writes: Mutex<SelfWriteCache>,
    last_focused_app: Mutex<Option<String>>,
    generation: AtomicU64,
    shutting_down: AtomicBool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // 保持している値は単純な状態だけなので、別スレッドのパニック後もそのまま使い続ける
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    /// 現在の接続に送る。`generation` を指定した場合は、その接続がまだ有効なときだけ送る
    fn send(&self, message: &DaemonToBridge, generation: Option<u64>) -> Result<()> {
        let mut peer = lock(&self.peer);
        let Some(current) = peer.as_mut() else {
            return Err(PlatformError::BridgeNotConnected);
        };
        if generation.is_some_and(|g| g != current.generation) {
            return Err(PlatformError::BridgeNotConnected);
        }
        if let Err(err) = write_frame(&mut current.stream, message) {
            let _ = current.stream.shutdown(Shutdown::Both);
            *peer = None;
            return Err(err.into());
        }
        Ok(())
    }
}

impl GnomeBridgeBackend {
    /// `$XDG_RUNTIME_DIR/clipdeck-bridge.sock` で待ち受けるバックエンド
    pub fn new() -> Self {
        Self::with_socket_path(protocol::bridge_socket_path())
    }

    pub fn with_socket_path(socket_path: PathBuf) -> Self {
        Self {
            socket_path,
            shared: Arc::new(Shared::default()),
            accept_thread: None,
        }
    }

    pub fn socket_path(&self) -> &Path {
        &self.socket_path
    }

    pub fn is_connected(&self) -> bool {
        lock(&self.shared.peer).is_some()
    }

    pub fn shutdown(&mut self) {
        let Some(handle) = self.accept_thread.take() else {
            return;
        };
        self.shared.shutting_down.store(true, Ordering::SeqCst);
        if let Some(peer) = lock(&self.shared.peer).take() {
            let _ = peer.stream.shutdown(Shutdown::Both);
        }
        // accept() で待機中のスレッドを起こす。ソケットファイルが外部から消されていると
        // 起こせないため、その場合は join せずにスレッドを切り離す
        if UnixStream::connect(&self.socket_path).is_ok() {
            let _ = handle.join();
        }
        let _ = std::fs::remove_file(&self.socket_path);
    }
}

impl Default for GnomeBridgeBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for GnomeBridgeBackend {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl PlatformBackend for GnomeBridgeBackend {
    fn env(&self) -> DesktopEnv {
        DesktopEnv::GnomeWayland
    }

    fn start(&mut self, events: Sender<PlatformEvent>) -> Result<()> {
        if self.accept_thread.is_some() {
            return Ok(());
        }
        let listener = protocol::bind_private_socket(&self.socket_path)?;
        let shared = Arc::clone(&self.shared);
        let handle = std::thread::Builder::new()
            .name("clipdeck-bridge-accept".into())
            .spawn(move || accept_loop(&listener, &shared, &events))
            .map_err(|e| PlatformError::io("ブリッジの待ち受けスレッドを起動できません", e))?;
        self.accept_thread = Some(handle);
        Ok(())
    }

    fn paste(&self, request: &PasteRequest) -> Result<()> {
        lock(&self.shared.self_writes).remember_request(request);
        let message = DaemonToBridge::PasteCommand {
            mime_type: request.mime_type.clone(),
            data_base64: encode_base64(&request.data),
            plain_text_base64: request
                .plain_text
                .as_deref()
                // 同じ本文を二度 Base64 化すると大きなテキストがフレームの上限を超える
                .filter(|t| {
                    request.data.len() <= protocol::MAX_FRAME_SIZE / 3
                        || t.as_bytes() != request.data
                })
                .map(|t| encode_base64(t.as_bytes())),
            use_terminal_paste: request.use_terminal_paste,
            copy_only: request.copy_only,
        };
        self.shared.send(&message, None)
    }

    fn active_app(&self) -> Option<String> {
        lock(&self.shared.last_focused_app).clone()
    }

    fn restore_focus(&self) -> Result<()> {
        self.shared.send(&DaemonToBridge::RestoreFocus, None)
    }

    fn request_toggle(&self) -> Result<()> {
        self.shared.send(&DaemonToBridge::PreparePopup, None)
    }
}

fn accept_loop(listener: &UnixListener, shared: &Arc<Shared>, events: &Sender<PlatformEvent>) {
    for stream in listener.incoming() {
        if shared.shutting_down.load(Ordering::SeqCst) {
            break;
        }
        let Ok(stream) = stream else { continue };
        if clipdeck_core::protocol::verify_peer(
            &stream,
            clipdeck_core::protocol::PeerPolicy::GnomeShell,
        )
        .is_err()
        {
            continue;
        }
        if stream
            .set_write_timeout(Some(std::time::Duration::from_secs(5)))
            .is_err()
        {
            continue;
        }
        let Ok(reader) = stream.try_clone() else {
            continue;
        };
        let generation = shared.generation.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some(old) = lock(&shared.peer).replace(Peer { generation, stream }) {
            // 古い接続の受信スレッドを終了させる
            let _ = old.stream.shutdown(Shutdown::Both);
        }
        if events.send(PlatformEvent::BridgeConnected).is_err() {
            break;
        }
        let thread_shared = Arc::clone(shared);
        let thread_events = events.clone();
        let spawned = std::thread::Builder::new()
            .name("clipdeck-bridge-conn".into())
            .spawn(move || connection_loop(reader, generation, &thread_shared, &thread_events));
        if spawned.is_err() {
            // 受信できない接続を残すと拡張側が応答待ちのままになるため閉じる
            if let Some(peer) = lock(&shared.peer).take() {
                let _ = peer.stream.shutdown(Shutdown::Both);
            }
            let _ = events.send(PlatformEvent::BridgeDisconnected);
        }
    }
}

fn connection_loop(
    stream: UnixStream,
    generation: u64,
    shared: &Shared,
    events: &Sender<PlatformEvent>,
) {
    let mut reader = FrameReader::new(BufReader::new(stream));
    loop {
        match reader.read_frame::<BridgeToDaemon>() {
            Ok(Some(message)) => {
                if !handle_message(message, generation, shared, events) {
                    break;
                }
            }
            // JSON として壊れていてもフレーム境界は保たれているので、その 1 件だけ捨てる
            Err(clipdeck_core::Error::Json(_)) => {}
            Ok(None) | Err(_) => break,
        }
    }
    let mut peer = lock(&shared.peer);
    if peer.as_ref().is_some_and(|p| p.generation == generation) {
        *peer = None;
        drop(peer);
        let _ = events.send(PlatformEvent::BridgeDisconnected);
    }
}

/// 受信メッセージを処理する。イベントの送り先が無くなったら `false`
fn handle_message(
    message: BridgeToDaemon,
    generation: u64,
    shared: &Shared,
    events: &Sender<PlatformEvent>,
) -> bool {
    let event = match message {
        BridgeToDaemon::FocusChanged { focused_app } => {
            *lock(&shared.last_focused_app) = focused_app;
            return true;
        }
        BridgeToDaemon::Ping => {
            let _ = shared.send(&DaemonToBridge::Pong, Some(generation));
            return true;
        }
        BridgeToDaemon::PopupWindowReady => PlatformEvent::PopupWindowReady,
        BridgeToDaemon::TogglePopup {
            pointer_x,
            pointer_y,
            monitor_rect,
            scale,
            focused_app,
        } => {
            lock(&shared.last_focused_app).clone_from(&focused_app);
            PlatformEvent::TogglePopup {
                pointer_x,
                pointer_y,
                monitor: monitor_rect,
                scale,
                focused_app,
            }
        }
        BridgeToDaemon::ClipboardChanged {
            mime_type,
            mime_types,
            text,
            html,
            data_base64,
            source_app,
            password_manager_hint,
        } => {
            let data = match data_base64.as_deref().map(decode_base64).transpose() {
                Ok(data) => data,
                Err(_) => return true,
            };
            let input = NewClipInput {
                mime_type,
                text,
                html,
                data,
                source_app,
                hints: ClipHints {
                    offered_mime_types: mime_types,
                    password_manager_hint,
                },
            };
            if lock(&shared.self_writes).is_self_write_input(&input) {
                return true;
            }
            PlatformEvent::ClipboardChanged(input)
        }
    };
    events.send(event).is_ok()
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::sync::mpsc::{self, Receiver};
    use std::time::Duration;

    use clipdeck_core::protocol::MonitorRect;

    use super::*;

    const TIMEOUT: Duration = Duration::from_secs(5);

    // フィールドは宣言順に破棄されるため、ソケットを含む一時ディレクトリを最後に置く
    struct Harness {
        backend: GnomeBridgeBackend,
        events: Receiver<PlatformEvent>,
        _dir: tempfile::TempDir,
    }

    fn harness() -> Harness {
        let dir = tempfile::tempdir().unwrap();
        let mut backend = GnomeBridgeBackend::with_socket_path(dir.path().join("bridge.sock"));
        let (tx, rx) = mpsc::channel();
        backend.start(tx).unwrap();
        Harness {
            _dir: dir,
            backend,
            events: rx,
        }
    }

    struct Client {
        writer: UnixStream,
        reader: FrameReader<BufReader<UnixStream>>,
    }

    impl Client {
        fn connect(h: &Harness) -> Self {
            let writer = UnixStream::connect(h.backend.socket_path()).unwrap();
            writer.set_read_timeout(Some(TIMEOUT)).unwrap();
            let reader = FrameReader::new(BufReader::new(writer.try_clone().unwrap()));
            assert_eq!(next(h), PlatformEvent::BridgeConnected);
            Self { writer, reader }
        }

        fn send(&mut self, msg: &BridgeToDaemon) {
            write_frame(&mut self.writer, msg).unwrap();
        }

        fn recv(&mut self) -> Option<DaemonToBridge> {
            self.reader.read_frame().unwrap()
        }
    }

    fn next(h: &Harness) -> PlatformEvent {
        h.events.recv_timeout(TIMEOUT).unwrap()
    }

    fn text_change(text: &str) -> BridgeToDaemon {
        BridgeToDaemon::ClipboardChanged {
            mime_type: "text/plain".into(),
            mime_types: vec!["text/plain".into()],
            text: Some(text.into()),
            html: None,
            data_base64: None,
            source_app: Some("firefox".into()),
            password_manager_hint: None,
        }
    }

    #[test]
    fn socket_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let h = harness();
        let mode = std::fs::metadata(h.backend.socket_path())
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn forwards_clipboard_and_popup_events() {
        let h = harness();
        let mut client = Client::connect(&h);
        client.send(&text_change("こんにちは"));
        match next(&h) {
            PlatformEvent::ClipboardChanged(input) => {
                assert_eq!(input.text.as_deref(), Some("こんにちは"));
                assert_eq!(input.source_app.as_deref(), Some("firefox"));
                assert_eq!(input.hints.offered_mime_types, vec!["text/plain"]);
            }
            other => panic!("{other:?}"),
        }

        client.send(&BridgeToDaemon::ClipboardChanged {
            mime_type: "image/png".into(),
            mime_types: vec!["image/png".into()],
            text: None,
            html: None,
            data_base64: Some(encode_base64(&[1, 2, 3])),
            source_app: None,
            password_manager_hint: None,
        });
        match next(&h) {
            PlatformEvent::ClipboardChanged(input) => {
                assert_eq!(input.data.as_deref(), Some(&[1u8, 2, 3][..]));
            }
            other => panic!("{other:?}"),
        }

        client.send(&BridgeToDaemon::TogglePopup {
            pointer_x: 10,
            pointer_y: 20,
            monitor_rect: MonitorRect::new(0, 0, 1920, 1080),
            scale: 2.0,
            focused_app: Some("kitty".into()),
        });
        assert!(matches!(next(&h), PlatformEvent::TogglePopup { scale, .. } if scale == 2.0));
        assert_eq!(h.backend.active_app().as_deref(), Some("kitty"));

        client.send(&BridgeToDaemon::PopupWindowReady);
        assert_eq!(next(&h), PlatformEvent::PopupWindowReady);
    }

    #[test]
    fn answers_ping_with_pong() {
        let h = harness();
        let mut client = Client::connect(&h);
        client.send(&BridgeToDaemon::Ping);
        assert_eq!(client.recv(), Some(DaemonToBridge::Pong));
    }

    #[test]
    fn paste_sends_command_and_suppresses_echo() {
        let h = harness();
        let mut client = Client::connect(&h);
        let mut request = PasteRequest::text("貼り付け");
        request.use_terminal_paste = true;
        h.backend.paste(&request).unwrap();
        match client.recv() {
            Some(DaemonToBridge::PasteCommand {
                mime_type,
                data_base64,
                plain_text_base64,
                use_terminal_paste,
                copy_only,
            }) => {
                assert_eq!(mime_type, "text/plain;charset=utf-8");
                assert_eq!(decode_base64(&data_base64).unwrap(), "貼り付け".as_bytes());
                assert!(plain_text_base64.is_some());
                assert!(use_terminal_paste);
                assert!(!copy_only);
            }
            other => panic!("{other:?}"),
        }

        // 自分が書き込んだ内容の変更通知は捨て、続く別内容だけが届く
        client.send(&text_change("貼り付け"));
        client.send(&text_change("別の内容"));
        match next(&h) {
            PlatformEvent::ClipboardChanged(input) => {
                assert_eq!(input.text.as_deref(), Some("別の内容"));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn paste_without_connection_fails() {
        let h = harness();
        assert!(matches!(
            h.backend.paste(&PasteRequest::text("x")),
            Err(PlatformError::BridgeNotConnected)
        ));
    }

    #[test]
    fn restore_focus_and_request_toggle_send_commands() {
        let h = harness();
        let mut client = Client::connect(&h);
        h.backend.restore_focus().unwrap();
        assert_eq!(client.recv(), Some(DaemonToBridge::RestoreFocus));

        h.backend.request_toggle().unwrap();
        assert_eq!(client.recv(), Some(DaemonToBridge::PreparePopup));
        // 拡張は座標を添えた TogglePopup で応答する
        client.send(&BridgeToDaemon::TogglePopup {
            pointer_x: 5,
            pointer_y: 6,
            monitor_rect: MonitorRect::new(0, 0, 1280, 720),
            scale: 1.0,
            focused_app: Some("gedit".into()),
        });
        assert!(matches!(
            next(&h),
            PlatformEvent::TogglePopup {
                pointer_x: 5,
                pointer_y: 6,
                ..
            }
        ));
        assert_eq!(h.backend.active_app().as_deref(), Some("gedit"));
    }

    #[test]
    fn restore_focus_and_request_toggle_without_connection_fail() {
        let h = harness();
        assert!(matches!(
            h.backend.restore_focus(),
            Err(PlatformError::BridgeNotConnected)
        ));
        assert!(matches!(
            h.backend.request_toggle(),
            Err(PlatformError::BridgeNotConnected)
        ));
    }

    #[test]
    fn malformed_frames_are_skipped() {
        let h = harness();
        let mut client = Client::connect(&h);
        client.writer.write_all(b"{broken json}\n").unwrap();
        client.send(&BridgeToDaemon::ClipboardChanged {
            mime_type: "image/png".into(),
            mime_types: vec![],
            text: None,
            html: None,
            data_base64: Some("@@not base64@@".into()),
            source_app: None,
            password_manager_hint: None,
        });
        client.send(&text_change("after"));
        assert!(
            matches!(next(&h), PlatformEvent::ClipboardChanged(i) if i.text.as_deref() == Some("after"))
        );
    }

    #[test]
    fn reconnect_replaces_old_connection() {
        let h = harness();
        let mut first = Client::connect(&h);
        let mut second = Client::connect(&h);

        // 古い接続はサーバー側で閉じられる
        assert_eq!(
            first.reader.read_frame::<DaemonToBridge>().ok().flatten(),
            None
        );
        assert!(h.backend.is_connected());

        h.backend.paste(&PasteRequest::text("to second")).unwrap();
        assert!(matches!(
            second.recv(),
            Some(DaemonToBridge::PasteCommand { .. })
        ));

        // 古い接続の終了で切断イベントは出ない（新しい接続が有効なため）
        second.send(&text_change("still alive"));
        assert!(matches!(next(&h), PlatformEvent::ClipboardChanged(_)));
    }

    #[test]
    fn disconnect_is_reported_and_reconnect_works() {
        let h = harness();
        let client = Client::connect(&h);
        drop(client);
        assert_eq!(next(&h), PlatformEvent::BridgeDisconnected);
        assert!(!h.backend.is_connected());

        let mut again = Client::connect(&h);
        again.send(&BridgeToDaemon::Ping);
        assert_eq!(again.recv(), Some(DaemonToBridge::Pong));
    }

    #[test]
    fn shutdown_removes_socket_and_closes_peer() {
        let mut h = harness();
        let mut client = Client::connect(&h);
        let path = h.backend.socket_path().to_path_buf();
        h.backend.shutdown();
        assert!(!path.exists());
        assert_eq!(
            client.reader.read_frame::<DaemonToBridge>().ok().flatten(),
            None
        );
    }
}
