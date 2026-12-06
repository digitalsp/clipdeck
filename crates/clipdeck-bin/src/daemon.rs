use crate::Result;
use clipdeck_core::{
    config::{Config, SensitivePolicy},
    model::{ClipId, ClipKind, ClipSummary, ExpressionKind, FilterKind, NewClipInput},
    privacy::{self, IgnoreReason},
    protocol::{
        self, ClientToDaemon as Request, DaemonStatus, DaemonToClient as Reply, FrameReader,
    },
    store::{Store, now_ms},
};
use clipdeck_platform::{
    DesktopEnv, PasteRequest, PlatformBackend, PlatformEvent, gnome_bridge::GnomeBridgeBackend,
    wlroots::WlrootsBackend, x11::X11Backend,
};
use clipdeck_ui::{Anchor, ShowRequest, Ui, UiCommand, UiHandle, UiOptions, UiRequest};
use signal_hook::{
    consts::{SIGINT, SIGTERM},
    iterator::Signals,
};
use std::{
    io::BufReader,
    os::unix::net::{UnixListener, UnixStream},
    sync::mpsc::{self, Sender},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

const MAX_EPHEMERAL_ITEMS: usize = 16;

fn zeroize_bytes(bytes: &mut [u8]) {
    bytes.fill(0);
    std::hint::black_box(bytes);
}

fn zeroize_string(s: &mut String) {
    let mut raw = std::mem::take(s).into_bytes();
    zeroize_bytes(&mut raw);
}

/// ディスクへ書かずに保護メモリ内でのみ一時保持する機密候補項目
struct EphemeralItem {
    id: ClipId,
    input: NewClipInput,
    created_at: i64,
    expires_at: Instant,
    use_count: u32,
}

impl Drop for EphemeralItem {
    fn drop(&mut self) {
        if let Some(t) = self.input.text.as_mut() {
            zeroize_string(t);
        }
        if let Some(h) = self.input.html.as_mut() {
            zeroize_string(h);
        }
        if let Some(d) = self.input.data.as_mut() {
            zeroize_bytes(d);
        }
    }
}

impl EphemeralItem {
    fn summary(&self, now: Instant) -> ClipSummary {
        let remaining = self.expires_at.saturating_duration_since(now).as_secs();
        let text = self.input.text.as_deref().unwrap_or_default();
        let char_count = text.chars().count() as u32;
        let line_count = text.lines().count().max(1) as u32;
        ClipSummary {
            id: self.id,
            kind: ClipKind::PlainText,
            preview_text: format!(
                "🔒 機密候補（残り {remaining} 秒・メモリのみ）— Enter で貼付 / Ctrl+P で永続化"
            ),
            char_count,
            line_count,
            byte_size: text.len() as u64,
            mime_type: self.input.mime_type.clone(),
            source_app: self.input.source_app.clone(),
            color: None,
            image_width: None,
            image_height: None,
            thumb_path: None,
            pinned: false,
            created_at: self.created_at,
            updated_at: self.created_at,
            use_count: self.use_count,
        }
    }
}

enum Event {
    Client(Request, Sender<Reply>),
    Platform(PlatformEvent),
    Ui(UiRequest),
    Stop,
}
enum PendingShow {
    Toggle,
    OpenSettings,
}
struct Worker {
    store: Store,
    config: Config,
    backend: Option<Box<dyn PlatformBackend>>,
    ui: Option<UiHandle>,
    connected: bool,
    paused: bool,
    focus: Option<String>,
    pending_show: Option<PendingShow>,
    ephemeral: Vec<EphemeralItem>,
    next_ephemeral_id: i64,
}
impl Worker {
    fn notify(&self, c: UiCommand) {
        if let Some(ui) = &self.ui {
            ui.send(c);
        }
    }
    fn request_show(&mut self, pending: PendingShow) -> Result<()> {
        if self.ui.is_none() {
            return Err("ヘッドレスモードではポップアップを開けません".into());
        }
        let env = self.backend()?.env();
        if matches!(env, DesktopEnv::GnomeWayland | DesktopEnv::X11) {
            self.pending_show = Some(pending);
            if let Err(e) = self.backend()?.request_toggle() {
                self.pending_show = None;
                return Err(e.into());
            }
        } else {
            self.focus = self.backend()?.active_app();
            let cmd = match pending {
                PendingShow::Toggle => UiCommand::Toggle(ShowRequest::default()),
                PendingShow::OpenSettings => UiCommand::OpenSettings(ShowRequest::default()),
            };
            self.notify(cmd);
        }
        Ok(())
    }
    fn update_config(&mut self, config: Config) -> Result<Config> {
        let config = config.sanitized();
        config.save(&Config::default_path()?)?;
        self.config = config.clone();
        self.store.prune_history(self.config.max_history)?;
        self.notify(UiCommand::ConfigUpdated(config.clone()));
        self.notify(UiCommand::RefreshItems);
        Ok(config)
    }
    fn backend(&self) -> Result<&dyn PlatformBackend> {
        self.backend
            .as_deref()
            .ok_or_else(|| "デスクトップに接続していません".into())
    }
    fn paste(&self, mut p: PasteRequest) -> Result<()> {
        let backend = self.backend()?;
        let app = backend
            .active_app()
            .filter(|app| !app.eq_ignore_ascii_case("clipdeck"))
            .or_else(|| self.focus.clone());
        p.use_terminal_paste =
            app.is_some_and(|app| privacy::is_terminal_with(&app, &self.config.extra_terminals));
        backend.paste(&p)?;
        Ok(())
    }
    fn expression(
        &mut self,
        text: String,
        kind: Option<ExpressionKind>,
        copy_only: bool,
    ) -> Result<()> {
        let mut request = PasteRequest::text(&text);
        request.copy_only = copy_only;
        self.paste(request)?;
        if let Some(kind) = kind {
            self.store.record_expression_use(kind, &text)?;
        }
        Ok(())
    }
    fn purge_expired_ephemeral(&mut self) {
        let now = Instant::now();
        self.ephemeral.retain(|item| item.expires_at > now);
    }
    fn store_ephemeral(&mut self, input: NewClipInput) {
        self.purge_expired_ephemeral();
        let ttl = Duration::from_secs(u64::from(self.config.sensitive_ttl_secs));
        let now = Instant::now();
        if let Some(existing) = self
            .ephemeral
            .iter_mut()
            .find(|item| item.input.text == input.text)
        {
            existing.expires_at = now + ttl;
            existing.created_at = now_ms();
            existing.use_count = existing.use_count.saturating_add(1);
            return;
        }
        let id = ClipId(self.next_ephemeral_id);
        self.next_ephemeral_id = self.next_ephemeral_id.saturating_sub(1);
        if self.ephemeral.len() >= MAX_EPHEMERAL_ITEMS {
            self.ephemeral.remove(0);
        }
        self.ephemeral.push(EphemeralItem {
            id,
            input,
            created_at: now_ms(),
            expires_at: now + ttl,
            use_count: 1,
        });
    }
    fn list_items(
        &mut self,
        query: &str,
        filter: FilterKind,
        pinned_only: bool,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<ClipSummary>> {
        self.purge_expired_ephemeral();
        let mut items = Vec::new();
        if !pinned_only
            && offset == 0
            && query.trim().is_empty()
            && matches!(filter, FilterKind::All | FilterKind::Text)
        {
            let now = Instant::now();
            for entry in self.ephemeral.iter().rev() {
                if items.len() >= limit as usize {
                    break;
                }
                items.push(entry.summary(now));
            }
        }
        let remaining = limit.saturating_sub(items.len() as u32);
        if remaining > 0 {
            items.extend(
                self.store
                    .list_summaries(query, filter, pinned_only, remaining, offset)?,
            );
        }
        Ok(items)
    }
    fn capture(&mut self, mut input: NewClipInput) -> Result<()> {
        let size = input.data.as_ref().map_or(0, Vec::len)
            + input.text.as_ref().map_or(0, String::len)
            + input.html.as_ref().map_or(0, String::len);
        if self.paused
            || size as u64 > self.config.max_item_bytes()
            || (!self.config.store_images && input.is_image())
        {
            return Ok(());
        }
        if let Some(reason) = privacy::ignore_reason(&input, &self.config.excluded_apps) {
            if reason == IgnoreReason::SensitivePattern {
                match self.config.sensitive_policy {
                    SensitivePolicy::Ignore => return Ok(()),
                    SensitivePolicy::Ephemeral => {
                        self.store_ephemeral(input);
                        self.notify(UiCommand::RefreshItems);
                        return Ok(());
                    }
                    SensitivePolicy::Allow => {}
                }
            } else {
                return Ok(());
            }
        }
        if input.text.as_deref().is_none_or(str::is_empty) {
            if let Some(html) = &input.html {
                let plain = clipdeck_core::classify::strip_html_to_plain_text(html);
                if !plain.is_empty() {
                    input.text = Some(plain);
                }
            }
        }
        self.store.insert(&input)?;
        self.store.prune_history(self.config.max_history)?;
        self.notify(UiCommand::RefreshItems);
        Ok(())
    }
    fn handle_client(&mut self, r: Request) -> Result<Reply> {
        let allowed_without_cli_read = matches!(
            r,
            Request::Status
                | Request::Toggle
                | Request::OpenSettings
                | Request::SetPaused { .. }
        );
        if !allowed_without_cli_read && !self.config.allow_cli_read {
            return Err(
                "セキュリティ設定により外部 CLI からの履歴参照・操作は無効です（config.toml で allow_cli_read = true にすると有効化できます）"
                    .into(),
            );
        }
        self.handle(r)
    }
    fn handle(&mut self, r: Request) -> Result<Reply> {
        let result = match r {
            Request::Status => {
                self.purge_expired_ephemeral();
                return Ok(Reply::Status(DaemonStatus {
                    paused: self.paused,
                    backend: self
                        .backend
                        .as_ref()
                        .map_or("headless", |b| b.env().name())
                        .into(),
                    item_count: self.store.count()? + self.ephemeral.len() as u64,
                    bridge_connected: self.connected,
                }));
            }
            Request::Toggle => {
                self.request_show(PendingShow::Toggle)?;
                return Ok(Reply::Ok);
            }
            Request::OpenSettings => {
                self.request_show(PendingShow::OpenSettings)?;
                return Ok(Reply::Ok);
            }
            Request::GetConfig => {
                return Ok(Reply::Config {
                    config: self.config.clone(),
                });
            }
            Request::UpdateConfig { config } => {
                let config = self.update_config(config)?;
                return Ok(Reply::Config { config });
            }
            Request::List {
                query,
                filter,
                pinned_only,
                limit,
                offset,
            } => {
                return Ok(Reply::Items {
                    items: self.list_items(&query, filter, pinned_only, limit, offset)?,
                });
            }
            Request::RecentExpressions { kind, limit } => {
                return Ok(Reply::RecentExpressions {
                    values: self.store.recent_expressions(kind, limit)?,
                });
            }
            Request::SetPaused { paused } => {
                self.paused = paused;
                self.notify(UiCommand::Paused(paused));
                return Ok(Reply::Ok);
            }
            Request::ClearUnpinned => {
                let ephemeral_removed = self.ephemeral.len() as u64;
                self.ephemeral.clear();
                Reply::Cleared {
                    removed: self
                        .store
                        .clear_unpinned_with_checkpoint(self.config.wal_checkpoint_on_clear)?
                        + ephemeral_removed,
                }
            }
            Request::Delete { id } => {
                self.purge_expired_ephemeral();
                if id.0 < 0 {
                    let before = self.ephemeral.len();
                    self.ephemeral.retain(|item| item.id != id);
                    if self.ephemeral.len() == before {
                        return Err("一時保持項目は既に期限切れまたは削除済みです".into());
                    }
                } else {
                    self.store.delete_item(id)?;
                }
                Reply::Deleted { id }
            }
            Request::TogglePin { id } => {
                self.purge_expired_ephemeral();
                if id.0 < 0 {
                    let Some(pos) = self.ephemeral.iter().position(|item| item.id == id) else {
                        return Err("一時保持項目は既に期限切れです".into());
                    };
                    let entry = self.ephemeral.remove(pos);
                    let inserted = self.store.insert(&entry.input)?;
                    let pinned = self.store.toggle_pin(inserted.id)?;
                    self.store.prune_history(self.config.max_history)?;
                    Reply::PinChanged {
                        id: inserted.id,
                        pinned,
                    }
                } else {
                    let pinned = self.store.toggle_pin(id)?;
                    self.store.prune_history(self.config.max_history)?;
                    Reply::PinChanged { id, pinned }
                }
            }
            Request::PasteText {
                text,
                expression_kind,
            } => {
                self.expression(text, expression_kind, false)?;
                return Ok(Reply::Ok);
            }
            Request::PasteItem {
                id,
                plain_text,
                copy_only,
                trim,
            } => {
                self.purge_expired_ephemeral();
                if id.0 < 0 {
                    let Some(entry) = self.ephemeral.iter_mut().find(|item| item.id == id) else {
                        return Err("一時保持項目は既に期限切れです".into());
                    };
                    let text = entry
                        .input
                        .text
                        .as_deref()
                        .ok_or("この項目にはテキストがありません")?;
                    let mut p = PasteRequest::text(if trim { text.trim() } else { text });
                    p.copy_only = copy_only;
                    entry.use_count = entry.use_count.saturating_add(1);
                    self.paste(p)?;
                    return Ok(Reply::Ok);
                }
                let item = self.store.load_payload(id)?;
                let mut p = if plain_text || trim {
                    let t = item
                        .plain_text()
                        .ok_or("この項目にはテキストがありません")?;
                    PasteRequest::text(if trim { t.trim() } else { t })
                } else {
                    let (mime_type, data) =
                        if let Some(html) = item.html.filter(|_| item.kind != ClipKind::FileUris) {
                            ("text/html".into(), html.into_bytes())
                        } else if let Some(data) = item.data {
                            (item.mime_type, data)
                        } else {
                            (
                                item.mime_type,
                                item.text.as_deref().unwrap_or_default().as_bytes().to_vec(),
                            )
                        };
                    PasteRequest {
                        mime_type,
                        data,
                        plain_text: item.text,
                        use_terminal_paste: false,
                        copy_only,
                    }
                };
                p.copy_only = copy_only;
                self.paste(p)?;
                self.store.mark_used(id)?;
                return Ok(Reply::Ok);
            }
        };
        self.notify(UiCommand::RefreshItems);
        Ok(result)
    }
    fn ui_request(&mut self, r: UiRequest) -> Result<()> {
        if matches!(
            &r,
            UiRequest::PasteItem {
                copy_only: false,
                ..
            } | UiRequest::PasteText {
                copy_only: false,
                ..
            }
        ) {
            let backend = self.backend()?;
            if backend.env() == DesktopEnv::X11 {
                backend.restore_focus()?;
            }
        }
        let request = match r {
            UiRequest::List {
                request_id,
                query,
                filter,
                pinned_only,
                limit,
            } => {
                let items = self.list_items(&query, filter, pinned_only, limit, 0)?;
                self.notify(UiCommand::Items { request_id, items });
                return Ok(());
            }
            UiRequest::RecentExpressions { kind, limit } => {
                self.notify(UiCommand::RecentExpressions {
                    kind,
                    values: self.store.recent_expressions(kind, limit)?,
                });
                return Ok(());
            }
            UiRequest::PasteItem {
                id,
                plain_text,
                copy_only,
            } => Request::PasteItem {
                id,
                plain_text,
                copy_only,
                trim: false,
            },
            UiRequest::PasteText {
                text,
                expression_kind,
                copy_only,
            } => return self.expression(text, expression_kind, copy_only),
            UiRequest::TogglePin(id) => Request::TogglePin { id },
            UiRequest::Delete(id) => Request::Delete { id },
            UiRequest::ClearUnpinned => Request::ClearUnpinned,
            UiRequest::SetPaused(paused) => Request::SetPaused { paused },
            UiRequest::UpdateConfig(config) => {
                self.update_config(config)?;
                return Ok(());
            }
            UiRequest::Closed { restore_focus } => {
                if restore_focus {
                    self.backend()?.restore_focus()?;
                }
                return Ok(());
            }
        };
        self.handle(request)?;
        Ok(())
    }
    fn platform(&mut self, event: PlatformEvent) -> Result<()> {
        match event {
            PlatformEvent::ClipboardChanged(input) => self.capture(input)?,
            PlatformEvent::TogglePopup {
                pointer_x,
                pointer_y,
                monitor,
                focused_app,
                ..
            } => {
                self.focus = focused_app;
                let show = ShowRequest {
                    anchor: Some(Anchor {
                        pointer_x,
                        pointer_y,
                        workarea: monitor,
                    }),
                };
                let cmd = match self.pending_show.take() {
                    Some(PendingShow::OpenSettings) => UiCommand::OpenSettings(show),
                    Some(PendingShow::Toggle) | None => UiCommand::Toggle(show),
                };
                self.notify(cmd);
            }
            PlatformEvent::BridgeConnected => self.connected = true,
            PlatformEvent::BridgeDisconnected => self.connected = false,
            PlatformEvent::BackendFailed(message) => return Err(message.into()),
            PlatformEvent::PopupWindowReady => {}
        }
        Ok(())
    }
}
fn client(mut stream: UnixStream, events: &Sender<Event>) -> Result<()> {
    protocol::verify_peer(&stream, protocol::PeerPolicy::SameExecutable)?;
    stream.set_read_timeout(Some(Duration::from_secs(15)))?;
    stream.set_write_timeout(Some(Duration::from_secs(15)))?;
    if let Some(r) = FrameReader::new(BufReader::new(&stream)).read_frame()? {
        let (tx, rx) = mpsc::channel();
        events.send(Event::Client(r, tx))?;
        protocol::write_frame(&mut stream, &rx.recv()?)?;
    }
    Ok(())
}
const MAX_CONCURRENT_IPC: usize = 32;

struct ActiveGuard(Arc<AtomicUsize>);
impl Drop for ActiveGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

fn listen(socket: UnixListener, events: Sender<Event>, stopped: Arc<AtomicBool>) {
    let active = Arc::new(AtomicUsize::new(0));
    for stream in socket.incoming() {
        if stopped.load(Ordering::Acquire) {
            break;
        }
        let Ok(stream) = stream else { break };
        let prev = active.fetch_add(1, Ordering::AcqRel);
        if prev >= MAX_CONCURRENT_IPC {
            active.fetch_sub(1, Ordering::AcqRel);
            continue;
        }
        let guard = ActiveGuard(Arc::clone(&active));
        let tx = events.clone();
        if let Err(e) = thread::Builder::new()
            .name("clipdeck-ipc".into())
            .spawn(move || {
                let _guard = guard;
                if let Err(e) = client(stream, &tx) {
                    eprintln!("IPC: {e}");
                }
            })
        {
            eprintln!("IPC スレッドを起動できません: {e}");
        }
    }
}
struct SocketFile(std::path::PathBuf);
impl Drop for SocketFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}
fn work(
    config: Config,
    ui: Option<UiHandle>,
    events: Sender<Event>,
    rx: mpsc::Receiver<Event>,
) -> Result<()> {
    if let Err(e) = clipdeck_core::paths::harden_process() {
        eprintln!("プロセス保護設定に失敗しました: {e}");
    }
    let path = protocol::daemon_socket_path();
    let listener = protocol::bind_private_socket(&path)?;
    let socket_file = SocketFile(path);
    let mut backend: Option<Box<dyn PlatformBackend>> = match DesktopEnv::detect() {
        DesktopEnv::GnomeWayland => Some(Box::new(GnomeBridgeBackend::new())),
        DesktopEnv::KdeWayland | DesktopEnv::WlrootsWayland => {
            Some(Box::new(WlrootsBackend::new()))
        }
        DesktopEnv::X11 => Some(Box::new(X11Backend::connect()?)),
        DesktopEnv::Unknown if ui.is_none() => None,
        _ => return Err("デスクトップ環境を判定できません".into()),
    };
    let mut store = Store::open_default()?;
    if config.clear_unpinned_on_boot {
        store.clear_unpinned_with_checkpoint(config.wal_checkpoint_on_clear)?;
    }
    store.prune_history(config.max_history)?;
    store.prune_orphaned_blobs()?;
    if let Some(b) = &mut backend {
        let (tx, rx) = mpsc::channel();
        b.start(tx)?;
        let tx = events.clone();
        thread::spawn(move || {
            for e in rx {
                if tx.send(Event::Platform(e)).is_err() {
                    break;
                }
            }
        });
    }
    let stopped = Arc::new(AtomicBool::new(false));
    let stop_accept = stopped.clone();
    let accept = thread::spawn(move || listen(listener, events, stop_accept));
    let mut w = Worker {
        store,
        paused: config.start_paused,
        config,
        ui,
        backend,
        connected: false,
        focus: None,
        pending_show: None,
        ephemeral: Vec::new(),
        next_ephemeral_id: -1,
    };
    for event in rx {
        let result = match event {
            Event::Stop => break,
            Event::Ui(r) => w.ui_request(r),
            Event::Platform(e) => w.platform(e),
            Event::Client(r, reply) => {
                let res = w.handle_client(r).unwrap_or_else(|e| Reply::Error {
                    message: e.to_string(),
                });
                let _ = reply.send(res);
                Ok(())
            }
        };
        if let Err(e) = result {
            eprintln!("clipdeck: {e}");
        }
    }
    stopped.store(true, Ordering::Release);
    if UnixStream::connect(&socket_file.0).is_ok() {
        accept
            .join()
            .map_err(|_| "IPC の待ち受けが異常終了しました")?;
    }
    Ok(())
}
pub fn run(headless: bool) -> Result<()> {
    let config = Config::load_default()?.sanitized();
    let options = UiOptions {
        config: config.clone(),
    };
    let ui = if headless { None } else { Some(Ui::new()?) };
    let handle = ui.as_ref().map(Ui::handle);
    let (tx, rx) = mpsc::channel();
    let mut signals = Signals::new([SIGINT, SIGTERM])?;
    let stop = tx.clone();
    thread::spawn(move || {
        if signals.forever().next().is_some() {
            let _ = stop.send(Event::Stop);
        }
    });
    let events = tx.clone();
    let worker = thread::spawn(move || {
        let result = work(config, handle.clone(), events, rx);
        if let Some(ui) = handle {
            ui.send(UiCommand::Quit);
        }
        result
    });
    let ui_result = if let Some(ui) = ui {
        let send = tx.clone();
        let result = ui.run(
            options,
            Box::new(move |r| {
                let _ = send.send(Event::Ui(r));
            }),
        );
        let _ = tx.send(Event::Stop);
        result
    } else {
        Ok(())
    };
    worker
        .join()
        .map_err(|_| "デーモンスレッドが異常終了しました")??;
    ui_result?;
    Ok(())
}
