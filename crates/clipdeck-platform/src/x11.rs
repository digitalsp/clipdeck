//! x11rb による X11 ネイティブバックエンド
//!
//! - クリップボード監視: XFixes の `SelectionNotify` で所有者の変化を受け取り、内容を取得する
//! - 書き込み: 不可視ウィンドウで CLIPBOARD を所有し、`SelectionRequest` に応答する
//! - 自動貼り付け: XTest で `Ctrl + V` / `Ctrl + Shift + V` を送る
//! - ショートカット: ルートウィンドウに `Super + V` を XGrabKey する
//!
//! 全ての受信は専用スレッドの `wait_for_event` で行い、ポーリングはしない

use std::collections::VecDeque;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use clipdeck_core::model::{ClipHints, NewClipInput};
use clipdeck_core::privacy::is_secret_hint;
use clipdeck_core::protocol::MAX_FRAME_SIZE;
use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::Event;
use x11rb::protocol::xfixes::{self, ConnectionExt as _, SelectionEventMask};
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ClientMessageEvent, ConnectionExt as _, CreateWindowAux, EventMask, GrabMode,
    KEY_PRESS_EVENT, KEY_RELEASE_EVENT, Keycode, Keysym, ModMask, PropMode, Property,
    SELECTION_NOTIFY_EVENT, SelectionNotifyEvent, SelectionRequestEvent, Window, WindowClass,
};
use x11rb::protocol::xtest::{self, ConnectionExt as _};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::{CURRENT_TIME, NONE};

use crate::wlroots::plan_fetch;
use crate::{
    DesktopEnv, MonitorRect, PasteRequest, PlatformBackend, PlatformError, PlatformEvent, Result,
    SelfWriteCache,
};

x11rb::atom_manager! {
    pub Atoms: AtomsCookie {
        CLIPBOARD,
        TARGETS,
        TIMESTAMP,
        INCR,
        UTF8_STRING,
        TEXT,
        TEXT_PLAIN: b"text/plain",
        TEXT_PLAIN_UTF8: b"text/plain;charset=utf-8",
        _NET_ACTIVE_WINDOW,
        _NET_WORKAREA,
        CLIPDECK_TRANSFER,
        CLIPDECK_QUIT,
    }
}

// X11 keysym（X11/keysymdef.h）
const XK_V: Keysym = 0x0076;
const XK_SHIFT_L: Keysym = 0xffe1;
const XK_SHIFT_R: Keysym = 0xffe2;
const XK_CONTROL_L: Keysym = 0xffe3;
const XK_CONTROL_R: Keysym = 0xffe4;
const XK_ALT_L: Keysym = 0xffe9;
const XK_ALT_R: Keysym = 0xffea;
const XK_SUPER_L: Keysym = 0xffeb;
const XK_SUPER_R: Keysym = 0xffec;
const XK_META_L: Keysym = 0xffe7;
const XK_META_R: Keysym = 0xffe8;
const XK_ISO_LEVEL3_SHIFT: Keysym = 0xfe03;

const RELEASE_BEFORE_PASTE: &[Keysym] = &[
    XK_SUPER_L,
    XK_SUPER_R,
    XK_ALT_L,
    XK_ALT_R,
    XK_META_L,
    XK_META_R,
    XK_SHIFT_L,
    XK_SHIFT_R,
    XK_CONTROL_L,
    XK_CONTROL_R,
    XK_ISO_LEVEL3_SHIFT,
];

/// キーボードマッピングから keysym に対応するキーコードを引く
#[derive(Debug, Clone, Default)]
pub struct KeyMap {
    min_keycode: Keycode,
    per_keycode: usize,
    keysyms: Vec<Keysym>,
}

impl KeyMap {
    pub fn new(min_keycode: Keycode, per_keycode: u8, keysyms: Vec<Keysym>) -> Self {
        Self {
            min_keycode,
            per_keycode: usize::from(per_keycode).max(1),
            keysyms,
        }
    }

    pub fn keycode(&self, keysym: Keysym) -> Option<Keycode> {
        let index = self.keysyms.iter().position(|&k| k == keysym)?;
        let offset = u8::try_from(index / self.per_keycode).ok()?;
        self.min_keycode.checked_add(offset)
    }
}

/// XTest で送るキーイベント（`true` は押下）
pub type KeyEvent = (bool, Keycode);

/// 貼り付け用のキーイベント列を作る
///
/// `Super + V` や `Alt + 数字` から呼ばれた直後は修飾キーが物理的に押されたままのことがあり、
/// そのまま送ると `Super + Ctrl + V` などになるため、押されている修飾キーを先に解放する
pub fn paste_key_sequence(
    keymap: &KeyMap,
    is_pressed: impl Fn(Keycode) -> bool,
    terminal: bool,
) -> Option<Vec<KeyEvent>> {
    let ctrl = keymap.keycode(XK_CONTROL_L)?;
    let v = keymap.keycode(XK_V)?;
    let shift = if terminal {
        Some(keymap.keycode(XK_SHIFT_L)?)
    } else {
        None
    };
    let mut events = Vec::with_capacity(16);
    for &keysym in RELEASE_BEFORE_PASTE {
        if let Some(code) = keymap.keycode(keysym) {
            if is_pressed(code) && !events.contains(&(false, code)) {
                events.push((false, code));
            }
        }
    }
    events.push((true, ctrl));
    if let Some(shift) = shift {
        events.push((true, shift));
    }
    events.push((true, v));
    events.push((false, v));
    if let Some(shift) = shift {
        events.push((false, shift));
    }
    events.push((false, ctrl));
    Some(events)
}

/// `QueryKeymap` のビットマップでキーが押されているか
pub fn keymap_bit(keys: &[u8; 32], code: Keycode) -> bool {
    keys[usize::from(code / 8)] & (1 << (code % 8)) != 0
}

/// NumLock（Mod2）と CapsLock（Lock）の状態に関わらず反応するよう、組み合わせを全て登録する
pub fn grab_modifier_combos() -> [ModMask; 4] {
    let base = ModMask::M4;
    [
        base,
        base | ModMask::LOCK,
        base | ModMask::M2,
        base | ModMask::LOCK | ModMask::M2,
    ]
}

/// `WM_CLASS`（"instance\0class\0"）からクラス名を取り出す。無ければインスタンス名
pub fn parse_wm_class(bytes: &[u8]) -> Option<String> {
    let mut parts = bytes
        .split(|&b| b == 0)
        .filter(|p| !p.is_empty())
        .map(|p| String::from_utf8_lossy(p).into_owned());
    let instance = parts.next()?;
    Some(parts.next().unwrap_or(instance))
}

/// `_NET_WORKAREA` の先頭（現在のデスクトップ 0）を使う。無ければ画面全体
pub fn parse_workarea(values: &[u32], screen_width: u16, screen_height: u16) -> MonitorRect {
    let to_i32 = |v: u32| i32::try_from(v).unwrap_or(i32::MAX);
    match values {
        [x, y, w, h, ..] if *w > 0 && *h > 0 => {
            MonitorRect::new(to_i32(*x), to_i32(*y), to_i32(*w), to_i32(*h))
        }
        _ => MonitorRect::new(0, 0, i32::from(screen_width), i32::from(screen_height)),
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// CLIPBOARD を所有している間に提供するデータ
#[derive(Debug, Clone, Default)]
struct OwnedSelection {
    entries: Vec<(Atom, Arc<Vec<u8>>)>,
}

impl OwnedSelection {
    fn get(&self, target: Atom) -> Option<&Arc<Vec<u8>>> {
        self.entries
            .iter()
            .find(|(a, _)| *a == target)
            .map(|(_, d)| d)
    }
}

struct Inner {
    conn: RustConnection,
    root: Window,
    window: Window,
    screen_width: u16,
    screen_height: u16,
    atoms: Atoms,
    keymap: KeyMap,
    owned: Mutex<OwnedSelection>,
    previous_window: Mutex<Option<Window>>,
    self_writes: Mutex<SelfWriteCache>,
}

pub struct X11Backend {
    inner: Arc<Inner>,
    thread: Option<JoinHandle<()>>,
    events: Option<Sender<PlatformEvent>>,
}

impl X11Backend {
    /// `$DISPLAY` の X サーバーへ接続する
    pub fn connect() -> Result<Self> {
        let (conn, screen_num) = x11rb::connect(None)?;
        for name in [xfixes::X11_EXTENSION_NAME, xtest::X11_EXTENSION_NAME] {
            if conn.extension_information(name)?.is_none() {
                return Err(PlatformError::X11ExtensionMissing(name));
            }
        }
        // XFixes はバージョンを通知するまで他のリクエストを受け付けない
        conn.xfixes_query_version(5, 0)?.reply()?;
        let screen = conn
            .setup()
            .roots
            .get(screen_num)
            .ok_or(PlatformError::Unsupported("X11 スクリーン"))?;
        let (root, screen_width, screen_height) =
            (screen.root, screen.width_in_pixels, screen.height_in_pixels);
        let atoms = Atoms::new(&conn)?.reply()?;
        let window = conn.generate_id()?;
        conn.create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            window,
            root,
            -10,
            -10,
            1,
            1,
            0,
            WindowClass::INPUT_OUTPUT,
            x11rb::COPY_FROM_PARENT,
            &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE),
        )?;
        let setup = conn.setup();
        let (min, max) = (setup.min_keycode, setup.max_keycode);
        let mapping = conn
            .get_keyboard_mapping(min, max.saturating_sub(min).saturating_add(1))?
            .reply()?;
        let keymap = KeyMap::new(min, mapping.keysyms_per_keycode, mapping.keysyms);
        conn.flush()?;
        Ok(Self {
            inner: Arc::new(Inner {
                conn,
                root,
                window,
                screen_width,
                screen_height,
                atoms,
                keymap,
                previous_window: Mutex::default(),
                owned: Mutex::new(OwnedSelection::default()),
                self_writes: Mutex::new(SelfWriteCache::default()),
            }),
            thread: None,
            events: None,
        })
    }

    fn grab_hotkey(&self) -> Result<()> {
        let inner = &self.inner;
        let v = inner
            .keymap
            .keycode(XK_V)
            .ok_or(PlatformError::Unsupported("V キー"))?;
        for modifiers in grab_modifier_combos() {
            inner
                .conn
                .grab_key(
                    false,
                    inner.root,
                    modifiers,
                    v,
                    GrabMode::ASYNC,
                    GrabMode::ASYNC,
                )?
                .check()?;
        }
        Ok(())
    }

    fn send_paste_keys(&self, terminal: bool) -> Result<()> {
        let inner = &self.inner;
        let pressed = inner.conn.query_keymap()?.reply()?.keys;
        let sequence =
            paste_key_sequence(&inner.keymap, |code| keymap_bit(&pressed, code), terminal)
                .ok_or(PlatformError::Unsupported("Ctrl / V キー"))?;
        for (press, code) in sequence {
            let kind = if press {
                KEY_PRESS_EVENT
            } else {
                KEY_RELEASE_EVENT
            };
            inner
                .conn
                .xtest_fake_input(kind, code, CURRENT_TIME, inner.root, 0, 0, 0)?;
        }
        inner.conn.flush()?;
        Ok(())
    }

    fn take_ownership(&self, request: &PasteRequest) -> Result<()> {
        let inner = &self.inner;
        let atoms = &inner.atoms;
        let data = Arc::new(request.data.clone());
        let mime = inner
            .conn
            .intern_atom(false, request.mime_type.as_bytes())?
            .reply()?
            .atom;
        let mut entries = vec![(mime, Arc::clone(&data))];
        let text = match (&request.plain_text, is_text_mime(&request.mime_type)) {
            (Some(text), _) => Some(Arc::new(text.clone().into_bytes())),
            (None, true) => Some(Arc::clone(&data)),
            (None, false) => None,
        };
        if let Some(text) = text {
            for atom in [
                atoms.UTF8_STRING,
                atoms.TEXT_PLAIN_UTF8,
                atoms.TEXT_PLAIN,
                atoms.TEXT,
                AtomEnum::STRING.into(),
            ] {
                if atom != mime {
                    entries.push((atom, Arc::clone(&text)));
                }
            }
        }
        *lock(&inner.owned) = OwnedSelection { entries };
        inner
            .conn
            .set_selection_owner(inner.window, atoms.CLIPBOARD, CURRENT_TIME)?;
        let owner = inner
            .conn
            .get_selection_owner(atoms.CLIPBOARD)?
            .reply()?
            .owner;
        if owner != inner.window {
            return Err(PlatformError::Unsupported("CLIPBOARD の所有"));
        }
        Ok(())
    }
}

fn is_text_mime(mime: &str) -> bool {
    mime.get(..10)
        .is_some_and(|p| p.eq_ignore_ascii_case("text/plain"))
}

impl Drop for X11Backend {
    fn drop(&mut self) {
        let inner = &self.inner;
        if let Some(handle) = self.thread.take() {
            let quit =
                ClientMessageEvent::new(32, inner.window, inner.atoms.CLIPDECK_QUIT, [0u32; 5]);
            let sent = inner
                .conn
                .send_event(false, inner.window, EventMask::NO_EVENT, quit)
                .is_ok()
                && inner.conn.flush().is_ok();
            if sent {
                let _ = handle.join();
            }
        }
        let _ = inner.conn.destroy_window(inner.window);
        let _ = inner.conn.flush();
    }
}

impl PlatformBackend for X11Backend {
    fn env(&self) -> DesktopEnv {
        DesktopEnv::X11
    }

    fn start(&mut self, events: Sender<PlatformEvent>) -> Result<()> {
        if self.thread.is_some() {
            return Ok(());
        }
        let inner = &self.inner;
        inner.conn.xfixes_select_selection_input(
            inner.window,
            inner.atoms.CLIPBOARD,
            SelectionEventMask::SET_SELECTION_OWNER
                | SelectionEventMask::SELECTION_WINDOW_DESTROY
                | SelectionEventMask::SELECTION_CLIENT_CLOSE,
        )?;
        self.grab_hotkey()?;
        inner.conn.flush()?;
        self.events = Some(events.clone());
        let inner = Arc::clone(&self.inner);
        let handle = std::thread::Builder::new()
            .name("clipdeck-x11".into())
            .spawn(move || event_loop(&inner, &events))
            .map_err(|e| PlatformError::io("X11 イベントスレッドを起動できません", e))?;
        self.thread = Some(handle);
        Ok(())
    }

    fn paste(&self, request: &PasteRequest) -> Result<()> {
        lock(&self.inner.self_writes).remember_request(request);
        self.take_ownership(request)?;
        self.inner.conn.flush()?;
        if !request.copy_only {
            self.send_paste_keys(request.use_terminal_paste)?;
        }
        Ok(())
    }

    fn request_toggle(&self) -> Result<()> {
        let pos = self.inner.conn.query_pointer(self.inner.root)?.reply()?;
        let event = toggle_event(&self.inner, pos.root_x, pos.root_y)?;
        self.events
            .as_ref()
            .ok_or(PlatformError::Unsupported("X11 イベントの通知先"))?
            .send(event)
            .map_err(|_| PlatformError::Unsupported("X11 イベントの通知先"))?;
        Ok(())
    }

    fn restore_focus(&self) -> Result<()> {
        let inner = &self.inner;
        if let Some(window) = *lock(&inner.previous_window) {
            let activate = ClientMessageEvent::new(
                32,
                window,
                inner.atoms._NET_ACTIVE_WINDOW,
                [2, CURRENT_TIME, 0, 0, 0],
            );
            inner.conn.send_event(
                false,
                inner.root,
                EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                activate,
            )?;
            inner
                .conn
                .set_input_focus(
                    x11rb::protocol::xproto::InputFocus::PARENT,
                    window,
                    CURRENT_TIME,
                )?
                .check()?;
            inner.conn.flush()?;
        }
        Ok(())
    }

    fn active_app(&self) -> Option<String> {
        active_app(&self.inner).ok().flatten()
    }
}

fn active_window(inner: &Inner) -> Result<Option<Window>> {
    let reply = inner
        .conn
        .get_property(
            false,
            inner.root,
            inner.atoms._NET_ACTIVE_WINDOW,
            AtomEnum::WINDOW,
            0,
            1,
        )?
        .reply()?;
    Ok(reply
        .value32()
        .and_then(|mut v| v.next())
        .filter(|&w| w != NONE))
}

fn active_app(inner: &Inner) -> Result<Option<String>> {
    let Some(window) = active_window(inner)? else {
        return Ok(None);
    };
    window_class(inner, window)
}
fn window_class(inner: &Inner, window: Window) -> Result<Option<String>> {
    let class = inner
        .conn
        .get_property(false, window, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 256)?
        .reply()?;
    Ok(parse_wm_class(&class.value))
}

fn toggle_event(inner: &Inner, x: i16, y: i16) -> Result<PlatformEvent> {
    let win = active_window(inner)?;
    let focused_app = win.map(|w| window_class(inner, w)).transpose()?.flatten();
    if focused_app.as_deref() != Some("clipdeck") {
        *lock(&inner.previous_window) = win;
    }
    Ok(PlatformEvent::TogglePopup {
        pointer_x: i32::from(x),
        pointer_y: i32::from(y),
        monitor: workarea(inner),
        scale: 1.,
        focused_app,
    })
}

fn workarea(inner: &Inner) -> MonitorRect {
    let values: Vec<u32> = inner
        .conn
        .get_property(
            false,
            inner.root,
            inner.atoms._NET_WORKAREA,
            AtomEnum::CARDINAL,
            0,
            4,
        )
        .ok()
        .and_then(|cookie| cookie.reply().ok())
        .and_then(|reply| reply.value32().map(Iterator::collect))
        .unwrap_or_default();
    parse_workarea(&values, inner.screen_width, inner.screen_height)
}

/// 他アプリが所有するクリップボードの取得状態
#[derive(Debug, Default)]
struct Fetch {
    /// 次に要求するターゲット（アトムと名前）
    pending: VecDeque<(Atom, String)>,
    current: Option<(Atom, String)>,
    /// INCR 転送中のデータ
    incr: Option<Vec<u8>>,
    types: Vec<String>,
    hint: Option<String>,
    text: Option<String>,
    text_mime: String,
    html: Option<String>,
    image: Option<(String, Vec<u8>)>,
    source_app: Option<String>,
    timestamp: u32,
}

enum Step {
    Continue,
    Done(Box<NewClipInput>),
    Abort,
}

fn event_loop(inner: &Inner, events: &Sender<PlatformEvent>) {
    let mut fetch: Option<Fetch> = None;
    loop {
        let event = match inner.conn.wait_for_event() {
            Ok(event) => event,
            Err(err) => {
                let _ = events.send(PlatformEvent::BackendFailed(format!(
                    "X11 接続が切断されました: {err}"
                )));
                return;
            }
        };
        let result = match event {
            Event::ClientMessage(ev) if ev.type_ == inner.atoms.CLIPDECK_QUIT => return,
            Event::XfixesSelectionNotify(ev) if ev.selection == inner.atoms.CLIPBOARD => {
                if ev.owner == inner.window || ev.owner == NONE {
                    fetch = None;
                    Ok(())
                } else {
                    let mut next = Fetch {
                        source_app: active_app(inner).ok().flatten(),
                        timestamp: ev.selection_timestamp,
                        ..Fetch::default()
                    };
                    let targets = (inner.atoms.TARGETS, "TARGETS".to_owned());
                    let requested = request_target(inner, &mut next, targets);
                    fetch = Some(next);
                    requested
                }
            }
            Event::SelectionNotify(ev) if ev.requestor == inner.window => {
                on_selection_notify(inner, &mut fetch, ev.property, events)
            }
            Event::PropertyNotify(ev)
                if ev.window == inner.window
                    && ev.atom == inner.atoms.CLIPDECK_TRANSFER
                    && ev.state == Property::NEW_VALUE =>
            {
                on_incr_chunk(inner, &mut fetch, events)
            }
            Event::SelectionRequest(ev) => respond_selection_request(inner, &ev),
            Event::SelectionClear(ev) if ev.selection == inner.atoms.CLIPBOARD => {
                *lock(&inner.owned) = OwnedSelection::default();
                Ok(())
            }
            Event::KeyPress(ev) => {
                let Ok(toggle) = toggle_event(inner, ev.root_x, ev.root_y) else {
                    continue;
                };
                if events.send(toggle).is_err() {
                    return;
                }
                Ok(())
            }
            _ => Ok(()),
        };
        if result.is_err() {
            // 1 回の取得や応答の失敗で監視を止めず、次の所有者変更から再開する
            fetch = None;
        }
    }
}

fn request_target(inner: &Inner, fetch: &mut Fetch, target: (Atom, String)) -> Result<()> {
    inner
        .conn
        .delete_property(inner.window, inner.atoms.CLIPDECK_TRANSFER)?;
    inner.conn.convert_selection(
        inner.window,
        inner.atoms.CLIPBOARD,
        target.0,
        inner.atoms.CLIPDECK_TRANSFER,
        fetch.timestamp,
    )?;
    inner.conn.flush()?;
    fetch.current = Some(target);
    Ok(())
}

fn on_selection_notify(
    inner: &Inner,
    slot: &mut Option<Fetch>,
    property: Atom,
    events: &Sender<PlatformEvent>,
) -> Result<()> {
    let Some(fetch) = slot.as_mut() else {
        return Ok(());
    };
    if property == NONE {
        // パスワードマネージャの秘匿ヒント取得に失敗した場合は安全側（取り込み中止）に倒す
        let is_password_hint = fetch.current.as_ref().is_some_and(|(_, name)| {
            name.eq_ignore_ascii_case(clipdeck_core::privacy::PASSWORD_MANAGER_HINT_MIME)
        });
        if is_password_hint {
            *slot = None;
            return Ok(());
        }
        // 所有者がこのターゲットを変換できなかった
        return advance(inner, slot, Vec::new(), events);
    }
    let reply = inner
        .conn
        .get_property(true, inner.window, property, AtomEnum::ANY, 0, u32::MAX / 4)?
        .reply()?;
    if reply.type_ == inner.atoms.INCR {
        // 削除済みなので、以降は PropertyNotify(NEW_VALUE) で断片が届く
        fetch.incr = Some(Vec::new());
        return Ok(());
    }
    let is_targets = fetch
        .current
        .as_ref()
        .is_some_and(|(a, _)| *a == inner.atoms.TARGETS);
    if is_targets {
        let atoms: Vec<Atom> = reply.value32().map(Iterator::collect).unwrap_or_default();
        return plan_targets(inner, slot, &atoms, events);
    }
    advance(inner, slot, reply.value, events)
}

fn on_incr_chunk(
    inner: &Inner,
    slot: &mut Option<Fetch>,
    events: &Sender<PlatformEvent>,
) -> Result<()> {
    let Some(fetch) = slot.as_mut() else {
        return Ok(());
    };
    let Some(buffer) = fetch.incr.as_mut() else {
        return Ok(());
    };
    let reply = inner
        .conn
        .get_property(
            true,
            inner.window,
            inner.atoms.CLIPDECK_TRANSFER,
            AtomEnum::ANY,
            0,
            u32::MAX / 4,
        )?
        .reply()?;
    if !reply.value.is_empty() {
        if buffer.len() + reply.value.len() > MAX_FRAME_SIZE {
            *slot = None;
            return Ok(());
        }
        buffer.extend_from_slice(&reply.value);
        return Ok(());
    }
    // 長さ 0 の断片が INCR 転送の終端
    let data = fetch.incr.take().unwrap_or_default();
    advance(inner, slot, data, events)
}

const MAX_TARGETS_ATOMS: usize = 256;

fn plan_targets(
    inner: &Inner,
    slot: &mut Option<Fetch>,
    targets: &[Atom],
    events: &Sender<PlatformEvent>,
) -> Result<()> {
    let Some(fetch) = slot.as_mut() else {
        return Ok(());
    };
    let capped = &targets[..targets.len().min(MAX_TARGETS_ATOMS)];
    let mut named = Vec::with_capacity(capped.len());
    for &atom in capped {
        let name = inner.conn.get_atom_name(atom)?.reply()?.name;
        named.push((atom, String::from_utf8_lossy(&name).into_owned()));
    }
    fetch.types = named.iter().map(|(_, n)| n.clone()).collect();
    let plan = plan_fetch(&fetch.types);
    let find = |name: &str| {
        named
            .iter()
            .find(|(_, n)| n.eq_ignore_ascii_case(name))
            .cloned()
    };
    if plan.password_hint {
        fetch
            .pending
            .extend(find(clipdeck_core::privacy::PASSWORD_MANAGER_HINT_MIME));
    }
    if let Some(image) = &plan.image {
        fetch.pending.extend(find(image));
    } else {
        if plan.uri_list {
            fetch.pending.extend(find("text/uri-list"));
        } else if let Some(text) = &plan.text {
            fetch.pending.extend(find(text));
        }
        if plan.html {
            fetch.pending.extend(find("text/html"));
        }
    }
    fetch.current = None;
    next_or_finish(inner, slot, events)
}

/// 現在のターゲットのデータを記録し、次のターゲットを要求するか結果を通知する
fn advance(
    inner: &Inner,
    slot: &mut Option<Fetch>,
    data: Vec<u8>,
    events: &Sender<PlatformEvent>,
) -> Result<()> {
    let Some(fetch) = slot.as_mut() else {
        return Ok(());
    };
    if let Some((_, name)) = fetch.current.take() {
        match store_target(fetch, &name, data) {
            Step::Abort => {
                *slot = None;
                return Ok(());
            }
            Step::Continue | Step::Done(_) => {}
        }
    }
    next_or_finish(inner, slot, events)
}

fn next_or_finish(
    inner: &Inner,
    slot: &mut Option<Fetch>,
    events: &Sender<PlatformEvent>,
) -> Result<()> {
    let Some(fetch) = slot.as_mut() else {
        return Ok(());
    };
    if let Some(target) = fetch.pending.pop_front() {
        return request_target(inner, fetch, target);
    }
    let Some(mut fetch) = slot.take() else {
        return Ok(());
    };
    let source_app = fetch
        .source_app
        .take()
        .or_else(|| active_app(inner).ok().flatten());
    if let Step::Done(input) = finish(fetch) {
        if lock(&inner.self_writes).is_self_write_input(&input) {
            return Ok(());
        }
        let input = NewClipInput {
            source_app,
            ..*input
        };
        let _ = events.send(PlatformEvent::ClipboardChanged(input));
    }
    Ok(())
}

fn store_target(fetch: &mut Fetch, name: &str, data: Vec<u8>) -> Step {
    if name.eq_ignore_ascii_case(clipdeck_core::privacy::PASSWORD_MANAGER_HINT_MIME) {
        let value = String::from_utf8_lossy(&data).into_owned();
        if is_secret_hint(&value) {
            return Step::Abort;
        }
        fetch.hint = Some(value);
    } else if name.eq_ignore_ascii_case("text/html") {
        fetch.html = Some(String::from_utf8_lossy(&data).into_owned()).filter(|h| !h.is_empty());
    } else if clipdeck_core::model::is_image_mime(name) {
        if !data.is_empty() {
            fetch.image = Some((name.to_owned(), data));
        }
    } else {
        fetch.text_mime = if name.eq_ignore_ascii_case("text/uri-list") {
            "text/uri-list".to_owned()
        } else {
            "text/plain;charset=utf-8".to_owned()
        };
        fetch.text = Some(String::from_utf8_lossy(&data).into_owned());
    }
    Step::Continue
}

fn finish(fetch: Fetch) -> Step {
    let hints = ClipHints {
        offered_mime_types: fetch.types,
        password_manager_hint: fetch.hint,
    };
    if let Some((mime_type, data)) = fetch.image {
        return Step::Done(Box::new(NewClipInput {
            mime_type,
            data: Some(data),
            hints,
            ..NewClipInput::default()
        }));
    }
    match fetch.text {
        Some(text) if !text.trim().is_empty() => Step::Done(Box::new(NewClipInput {
            mime_type: fetch.text_mime,
            text: Some(text),
            html: fetch.html,
            hints,
            ..NewClipInput::default()
        })),
        _ => Step::Abort,
    }
}

fn respond_selection_request(inner: &Inner, ev: &SelectionRequestEvent) -> Result<()> {
    let atoms = &inner.atoms;
    // ICCCM 以前のクライアントは property に NONE を指定するため、ターゲットを代わりに使う
    let property = if ev.property == NONE {
        ev.target
    } else {
        ev.property
    };
    let mut reply_property = NONE;
    if ev.selection == atoms.CLIPBOARD && ev.owner == inner.window {
        let owned = lock(&inner.owned).clone();
        if ev.target == atoms.TARGETS {
            let mut list: Vec<Atom> = vec![atoms.TARGETS, atoms.TIMESTAMP];
            list.extend(owned.entries.iter().map(|(a, _)| *a));
            inner.conn.change_property32(
                PropMode::REPLACE,
                ev.requestor,
                property,
                AtomEnum::ATOM,
                &list,
            )?;
            reply_property = property;
        } else if let Some(data) = owned.get(ev.target) {
            // 1 リクエストに収まらないデータは INCR 送信が必要になるため、ここでは拒否する
            let limit = inner.conn.maximum_request_bytes().saturating_sub(64);
            if data.len() <= limit {
                inner.conn.change_property8(
                    PropMode::REPLACE,
                    ev.requestor,
                    property,
                    ev.target,
                    data,
                )?;
                reply_property = property;
            }
        }
    }
    let notify = SelectionNotifyEvent {
        response_type: SELECTION_NOTIFY_EVENT,
        sequence: 0,
        time: ev.time,
        requestor: ev.requestor,
        selection: ev.selection,
        target: ev.target,
        property: reply_property,
    };
    inner
        .conn
        .send_event(false, ev.requestor, EventMask::NO_EVENT, notify)?;
    inner.conn.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keymap() -> KeyMap {
        // キーコード 8 から順に 2 個ずつ keysym を持つ簡易マッピング
        KeyMap::new(
            8,
            2,
            vec![
                XK_CONTROL_L,
                0, // 8
                XK_SHIFT_L,
                0, // 9
                XK_V,
                0x0056, // 10 (v / V)
                XK_SUPER_L,
                0, // 11
                XK_ALT_L,
                XK_META_L, // 12
            ],
        )
    }

    #[test]
    fn keymap_lookup() {
        let map = keymap();
        assert_eq!(map.keycode(XK_CONTROL_L), Some(8));
        assert_eq!(map.keycode(XK_V), Some(10));
        assert_eq!(map.keycode(0x0056), Some(10));
        assert_eq!(map.keycode(XK_META_L), Some(12));
        assert_eq!(map.keycode(0x1234), None);
        assert_eq!(KeyMap::default().keycode(XK_V), None);
    }

    #[test]
    fn paste_sequence_without_held_modifiers() {
        let seq = paste_key_sequence(&keymap(), |_| false, false).unwrap();
        assert_eq!(seq, vec![(true, 8), (true, 10), (false, 10), (false, 8)]);
    }

    #[test]
    fn terminal_paste_adds_shift() {
        let seq = paste_key_sequence(&keymap(), |_| false, true).unwrap();
        assert_eq!(
            seq,
            vec![
                (true, 8),
                (true, 9),
                (true, 10),
                (false, 10),
                (false, 9),
                (false, 8)
            ]
        );
    }

    #[test]
    fn held_modifiers_are_released_first_once() {
        // Super と Alt（Meta と同じキーコード）が押されたまま
        let seq = paste_key_sequence(&keymap(), |code| code == 11 || code == 12, false).unwrap();
        assert_eq!(&seq[..2], &[(false, 11), (false, 12)]);
        assert_eq!(seq.iter().filter(|e| **e == (false, 12)).count(), 1);
        assert_eq!(&seq[2..], &[(true, 8), (true, 10), (false, 10), (false, 8)]);
    }

    #[test]
    fn paste_sequence_requires_ctrl_and_v() {
        let map = KeyMap::new(8, 1, vec![XK_CONTROL_L]);
        assert!(paste_key_sequence(&map, |_| false, false).is_none());
    }

    #[test]
    fn keymap_bits() {
        let mut keys = [0u8; 32];
        keys[1] = 0b0000_0100; // keycode 10
        assert!(keymap_bit(&keys, 10));
        assert!(!keymap_bit(&keys, 9));
        keys[31] = 0x80;
        assert!(keymap_bit(&keys, 255));
    }

    #[test]
    fn grab_combos_cover_lock_states() {
        let combos = grab_modifier_combos();
        assert!(combos.iter().all(|m| m.contains(ModMask::M4)));
        assert!(combos.contains(&(ModMask::M4 | ModMask::M2)));
        assert!(combos.contains(&(ModMask::M4 | ModMask::LOCK)));
        assert_eq!(combos.len(), 4);
    }

    #[test]
    fn wm_class_parsing() {
        assert_eq!(
            parse_wm_class(b"gnome-terminal-server\0Gnome-terminal\0").as_deref(),
            Some("Gnome-terminal")
        );
        assert_eq!(parse_wm_class(b"xterm\0").as_deref(), Some("xterm"));
        assert_eq!(parse_wm_class(b""), None);
        assert_eq!(parse_wm_class(b"\0\0"), None);
    }

    #[test]
    fn workarea_parsing() {
        assert_eq!(
            parse_workarea(&[0, 27, 1920, 1053, 0, 0, 1920, 1080], 1920, 1080),
            MonitorRect::new(0, 27, 1920, 1053)
        );
        assert_eq!(
            parse_workarea(&[], 1280, 800),
            MonitorRect::new(0, 0, 1280, 800)
        );
        assert_eq!(
            parse_workarea(&[0, 0, 0, 0], 1280, 800),
            MonitorRect::new(0, 0, 1280, 800)
        );
    }

    #[test]
    fn fetch_result_assembly() {
        let mut fetch = Fetch {
            types: vec!["UTF8_STRING".into(), "text/html".into()],
            ..Fetch::default()
        };
        assert!(matches!(
            store_target(&mut fetch, "UTF8_STRING", b"hi".to_vec()),
            Step::Continue
        ));
        store_target(&mut fetch, "text/html", b"<i>hi</i>".to_vec());
        let Step::Done(input) = finish(fetch) else {
            panic!("expected text input");
        };
        assert_eq!(input.text.as_deref(), Some("hi"));
        assert_eq!(input.html.as_deref(), Some("<i>hi</i>"));
        assert_eq!(input.mime_type, "text/plain;charset=utf-8");
        assert_eq!(input.hints.offered_mime_types.len(), 2);
    }

    #[test]
    fn fetch_prefers_image_and_handles_uri_list() {
        let mut fetch = Fetch::default();
        store_target(&mut fetch, "image/png", vec![1, 2]);
        let Step::Done(input) = finish(fetch) else {
            panic!("expected image input");
        };
        assert_eq!(input.mime_type, "image/png");

        let mut fetch = Fetch::default();
        store_target(&mut fetch, "text/uri-list", b"file:///a".to_vec());
        let Step::Done(input) = finish(fetch) else {
            panic!("expected uri list");
        };
        assert_eq!(input.mime_type, "text/uri-list");
    }

    #[test]
    fn secret_hint_aborts_and_empty_text_is_dropped() {
        let mut fetch = Fetch::default();
        assert!(matches!(
            store_target(&mut fetch, "x-kde-passwordManagerHint", b"secret".to_vec()),
            Step::Abort
        ));
        let mut fetch = Fetch::default();
        store_target(&mut fetch, "UTF8_STRING", b"  \n".to_vec());
        assert!(matches!(finish(fetch), Step::Abort));
    }

    #[test]
    fn text_mime_detection() {
        assert!(is_text_mime("text/plain;charset=utf-8"));
        assert!(is_text_mime("TEXT/PLAIN"));
        assert!(!is_text_mime("text/html"));
        assert!(!is_text_mime("image/png"));
    }

    #[test]
    fn owned_selection_lookup() {
        let data = Arc::new(vec![1u8]);
        let owned = OwnedSelection {
            entries: vec![(5, Arc::clone(&data))],
        };
        assert_eq!(owned.get(5).map(|d| d.len()), Some(1));
        assert!(owned.get(6).is_none());
    }
}
