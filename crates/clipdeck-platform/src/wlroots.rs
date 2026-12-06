//! wlroots 系（Hyprland / Sway / Niri など）と KDE Plasma 向けのバックエンド
//!
//! `zwlr_data_control_manager_v1` を直接扱わずに wl-clipboard（`wl-paste` / `wl-copy`）を使うのは、
//! Wayland クライアント実装を同梱するとビルド時間と依存が増える一方、wl-clipboard は
//! 主要ディストリビューションで標準的に入手でき、`--watch` でイベント駆動の監視ができるため

use std::ffi::OsStr;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use clipdeck_core::model::{ClipHints, NewClipInput, is_image_mime};
use clipdeck_core::privacy::{PASSWORD_MANAGER_HINT_MIME, is_secret_hint};
use clipdeck_core::protocol::MAX_FRAME_SIZE;
use serde_json::Value;

use crate::{
    DesktopEnv, PasteRequest, PlatformBackend, PlatformError, PlatformEvent, Result,
    SelfWriteCache, find_in_path,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compositor {
    Hyprland,
    Sway,
    Niri,
    Kde,
    Other,
}

impl Compositor {
    pub fn detect() -> Self {
        let has = |name| std::env::var_os(name).is_some_and(|v| !v.is_empty());
        Self::detect_from(
            std::env::var("XDG_CURRENT_DESKTOP").ok().as_deref(),
            has("HYPRLAND_INSTANCE_SIGNATURE"),
            has("SWAYSOCK"),
            has("NIRI_SOCKET"),
        )
    }

    pub fn detect_from(
        current_desktop: Option<&str>,
        hyprland_signature: bool,
        sway_socket: bool,
        niri_socket: bool,
    ) -> Self {
        let desktop_is = |name: &str| {
            current_desktop
                .is_some_and(|d| d.split(':').any(|p| p.trim().eq_ignore_ascii_case(name)))
        };
        if hyprland_signature || desktop_is("Hyprland") {
            Self::Hyprland
        } else if sway_socket || desktop_is("sway") {
            Self::Sway
        } else if niri_socket || desktop_is("niri") {
            Self::Niri
        } else if desktop_is("KDE") {
            Self::Kde
        } else {
            Self::Other
        }
    }
}

/// 仮想キー入力に使うツール
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyTool {
    Wtype,
    Ydotool,
}

impl KeyTool {
    pub const fn program(self) -> &'static str {
        match self {
            Self::Wtype => "wtype",
            Self::Ydotool => "ydotool",
        }
    }

    /// 利用可能なツールを選ぶ
    ///
    /// KWin は `zwp_virtual_keyboard_v1` を一般クライアントに公開しないため、
    /// KDE では uinput を使う ydotool を優先する
    pub fn choose(compositor: Compositor, has: impl Fn(&str) -> bool) -> Option<Self> {
        let order: &[Self] = if compositor == Compositor::Kde {
            &[Self::Ydotool, Self::Wtype]
        } else {
            &[Self::Wtype, Self::Ydotool]
        };
        order.iter().copied().find(|tool| has(tool.program()))
    }

    /// `Ctrl + V`（端末では `Ctrl + Shift + V`）を送る引数
    pub fn paste_args(self, terminal: bool) -> Vec<&'static str> {
        match self {
            // wtype は独自の仮想キーボードを作るため、物理キーボードの修飾キー状態とは独立している
            Self::Wtype if terminal => vec![
                "-M", "ctrl", "-M", "shift", "-k", "v", "-m", "shift", "-m", "ctrl",
            ],
            Self::Wtype => vec!["-M", "ctrl", "-k", "v", "-m", "ctrl"],
            // ydotool は uinput 経由で物理キーボードと状態が合成されるため、Alt（Alt + 数字での
            // 貼り付け）や Super が押されたまま扱われないよう、先に解放イベントを送る
            // キーコードは linux/input-event-codes.h: 56/100=Alt, 125/126=Meta, 29=Ctrl, 42=Shift, 47=V
            Self::Ydotool if terminal => vec![
                "key", "56:0", "100:0", "125:0", "126:0", "29:1", "42:1", "47:1", "47:0", "42:0",
                "29:0",
            ],
            Self::Ydotool => vec![
                "key", "56:0", "100:0", "125:0", "126:0", "29:1", "47:1", "47:0", "29:0",
            ],
        }
    }
}

/// `wl-paste --watch` から通知されるクリップボードの状態
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchState {
    Data,
    /// パスワードマネージャなどが機密データであることを示した
    Sensitive,
    Cleared,
}

/// `CLIPBOARD_STATE` の値を解釈する。wl-clipboard 2.2 未満は値を設定しないため空行は `Data`
pub fn parse_watch_state(line: &str) -> WatchState {
    match line.trim() {
        "sensitive" => WatchState::Sensitive,
        "nil" | "clear" => WatchState::Cleared,
        _ => WatchState::Data,
    }
}

const TEXT_MIMES: &[&str] = &[
    "text/plain;charset=utf-8",
    "UTF8_STRING",
    "text/plain",
    "STRING",
    "TEXT",
];
const IMAGE_MIMES: &[&str] = &["image/png", "image/jpeg", "image/webp", "image/bmp"];

/// どの MIME タイプを取得するか
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FetchPlan {
    pub image: Option<String>,
    pub text: Option<String>,
    pub html: bool,
    pub uri_list: bool,
    pub password_hint: bool,
}

pub fn plan_fetch(types: &[String]) -> FetchPlan {
    let has = |mime: &str| types.iter().any(|t| t.eq_ignore_ascii_case(mime));
    let pick = |candidates: &[&str]| candidates.iter().find(|c| has(c)).map(|c| (*c).to_owned());
    let image = pick(IMAGE_MIMES).or_else(|| types.iter().find(|t| is_image_mime(t)).cloned());
    FetchPlan {
        image,
        text: pick(TEXT_MIMES),
        html: has("text/html"),
        uri_list: has("text/uri-list"),
        password_hint: has(PASSWORD_MANAGER_HINT_MIME),
    }
}

pub fn parse_hyprctl_active_window(json: &str) -> Option<String> {
    let value: Value = serde_json::from_str(json).ok()?;
    non_empty_str(&value, "class").or_else(|| non_empty_str(&value, "initialClass"))
}

pub fn parse_niri_focused_window(json: &str) -> Option<String> {
    let value: Value = serde_json::from_str(json).ok()?;
    non_empty_str(&value, "app_id")
}

/// `swaymsg -t get_tree` の出力からフォーカス中のウィンドウを探す
pub fn parse_sway_tree(json: &str) -> Option<String> {
    let root: Value = serde_json::from_str(json).ok()?;
    // 再帰ではなく明示的なスタックで辿り、深いツリーでもスタックを使い切らないようにする
    let mut stack = vec![&root];
    while let Some(node) = stack.pop() {
        if node.get("focused").and_then(Value::as_bool) == Some(true) {
            return non_empty_str(node, "app_id").or_else(|| {
                node.get("window_properties")
                    .and_then(|p| non_empty_str(p, "class"))
            });
        }
        for key in ["nodes", "floating_nodes"] {
            if let Some(children) = node.get(key).and_then(Value::as_array) {
                stack.extend(children.iter());
            }
        }
    }
    None
}

fn non_empty_str(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// 外部コマンドのパス。テストで差し替えられるようにしている
#[derive(Debug, Clone)]
pub struct Tools {
    pub wl_paste: PathBuf,
    pub wl_copy: PathBuf,
}

impl Default for Tools {
    fn default() -> Self {
        Self {
            wl_paste: "wl-paste".into(),
            wl_copy: "wl-copy".into(),
        }
    }
}

pub struct WlrootsBackend {
    compositor: Compositor,
    tools: Tools,
    key_tool: Option<KeyTool>,
    self_writes: Arc<Mutex<SelfWriteCache>>,
    watcher: Mutex<Option<Child>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl WlrootsBackend {
    pub fn new() -> Self {
        let compositor = Compositor::detect();
        let key_tool = KeyTool::choose(compositor, |p| find_in_path(p).is_some());
        Self::with_tools(compositor, Tools::default(), key_tool)
    }

    pub fn with_tools(compositor: Compositor, tools: Tools, key_tool: Option<KeyTool>) -> Self {
        Self {
            compositor,
            tools,
            key_tool,
            self_writes: Arc::new(Mutex::new(SelfWriteCache::default())),
            watcher: Mutex::new(None),
        }
    }

    pub fn compositor(&self) -> Compositor {
        self.compositor
    }

    fn write_clipboard(&self, request: &PasteRequest) -> Result<()> {
        if !is_safe_mime_type(&request.mime_type) {
            return Err(PlatformError::CommandFailed {
                command: "wl-copy".into(),
                detail: format!("不正な MIME タイプです: {}", request.mime_type),
            });
        }
        let mut child = Command::new(&self.tools.wl_copy)
            .arg("--type")
            .arg(&request.mime_type)
            .stdin(Stdio::piped())
            // wl-copy はバックグラウンドへ fork して所有し続けるため、出力を親に繋がない
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| spawn_error("wl-copy", e))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(&request.data)
                .map_err(|e| PlatformError::io("wl-copy へ書き込めません", e))?;
        }
        let status = child
            .wait()
            .map_err(|e| PlatformError::io("wl-copy の終了を待てません", e))?;
        if !status.success() {
            return Err(PlatformError::CommandFailed {
                command: "wl-copy".into(),
                detail: status.to_string(),
            });
        }
        Ok(())
    }

    fn send_paste_keys(&self, terminal: bool) -> Result<()> {
        let tool = self
            .key_tool
            .ok_or(PlatformError::ToolMissing("wtype / ydotool"))?;
        run_capture(
            tool.program(),
            OsStr::new(tool.program()),
            &tool.paste_args(terminal),
        )?;
        Ok(())
    }
}

impl Default for WlrootsBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for WlrootsBackend {
    fn drop(&mut self) {
        if let Some(mut child) = lock(&self.watcher).take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl PlatformBackend for WlrootsBackend {
    fn env(&self) -> DesktopEnv {
        if self.compositor == Compositor::Kde {
            DesktopEnv::KdeWayland
        } else {
            DesktopEnv::WlrootsWayland
        }
    }

    fn start(&mut self, events: Sender<PlatformEvent>) -> Result<()> {
        let mut watcher = lock(&self.watcher);
        if watcher.is_some() {
            return Ok(());
        }
        let mut child = Command::new(&self.tools.wl_paste)
            .args(["--watch", "/bin/sh", "-c", "echo \"${CLIPBOARD_STATE:-data}\""])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| spawn_error("wl-paste", e))?;
        let Some(stdout) = child.stdout.take() else {
            let _ = child.kill();
            return Err(PlatformError::Unsupported("wl-paste の標準出力"));
        };
        let tools = self.tools.clone();
        let compositor = self.compositor;
        let self_writes = Arc::clone(&self.self_writes);
        std::thread::Builder::new()
            .name("clipdeck-wl-watch".into())
            .spawn(move || watch_loop(stdout, &tools, compositor, &self_writes, &events))
            .map_err(|e| PlatformError::io("監視スレッドを起動できません", e))?;
        *watcher = Some(child);
        Ok(())
    }

    fn paste(&self, request: &PasteRequest) -> Result<()> {
        lock(&self.self_writes).remember_request(request);
        self.write_clipboard(request)?;
        if !request.copy_only {
            self.send_paste_keys(request.use_terminal_paste)?;
        }
        Ok(())
    }

    fn active_app(&self) -> Option<String> {
        active_app_for(self.compositor)
    }
}

fn active_app_for(compositor: Compositor) -> Option<String> {
    let run = |program: &'static str, args: &[&str]| {
        run_capture(program, OsStr::new(program), args)
            .ok()
            .and_then(|out| String::from_utf8(out).ok())
    };
    match compositor {
        Compositor::Hyprland => {
            run("hyprctl", &["activewindow", "-j"]).and_then(|j| parse_hyprctl_active_window(&j))
        }
        Compositor::Sway => run("swaymsg", &["-t", "get_tree"]).and_then(|j| parse_sway_tree(&j)),
        Compositor::Niri => run("niri", &["msg", "--json", "focused-window"])
            .and_then(|j| parse_niri_focused_window(&j)),
        Compositor::Kde | Compositor::Other => None,
    }
}

fn watch_loop(
    stdout: std::process::ChildStdout,
    tools: &Tools,
    compositor: Compositor,
    self_writes: &Mutex<SelfWriteCache>,
    events: &Sender<PlatformEvent>,
) {
    for line in BufReader::new(stdout).lines() {
        let Ok(line) = line else { break };
        if parse_watch_state(&line) != WatchState::Data {
            continue;
        }
        let source_app = active_app_for(compositor);
        let input = match fetch_clipboard(tools) {
            Ok(Some(input)) => input,
            Ok(None) | Err(_) => continue,
        };
        if lock(self_writes).is_self_write_input(&input) {
            continue;
        }
        let input = NewClipInput {
            source_app,
            ..input
        };
        if events.send(PlatformEvent::ClipboardChanged(input)).is_err() {
            return;
        }
    }
    let _ = events.send(PlatformEvent::BackendFailed(
        "wl-paste --watch が終了しました".into(),
    ));
}

/// 現在のクリップボード内容を取得する。機密データや空の場合は `None`
pub fn fetch_clipboard(tools: &Tools) -> Result<Option<NewClipInput>> {
    let wl_paste = tools.wl_paste.as_os_str();
    let types: Vec<String> =
        String::from_utf8_lossy(&run_capture("wl-paste", wl_paste, &["--list-types"])?)
            .lines()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
            .collect();
    let plan = plan_fetch(&types);
    let read = |mime: &str| run_capture("wl-paste", wl_paste, &["--no-newline", "--type", mime]);

    let mut hint = None;
    if plan.password_hint {
        let value = String::from_utf8_lossy(&read(PASSWORD_MANAGER_HINT_MIME)?).into_owned();
        if is_secret_hint(&value) {
            return Ok(None);
        }
        hint = Some(value);
    }
    let hints = ClipHints {
        offered_mime_types: types.clone(),
        password_manager_hint: hint,
    };
    if let Some(image) = plan.image {
        let data = read(&image)?;
        if data.is_empty() {
            return Ok(None);
        }
        return Ok(Some(NewClipInput {
            mime_type: image,
            data: Some(data),
            hints,
            ..NewClipInput::default()
        }));
    }
    let (mime_type, text) = if plan.uri_list {
        ("text/uri-list".to_owned(), read("text/uri-list")?)
    } else if let Some(text_mime) = &plan.text {
        ("text/plain;charset=utf-8".to_owned(), read(text_mime)?)
    } else {
        return Ok(None);
    };
    let text = String::from_utf8_lossy(&text).into_owned();
    if text.trim().is_empty() {
        return Ok(None);
    }
    let html = if plan.html {
        Some(String::from_utf8_lossy(&read("text/html")?).into_owned()).filter(|h| !h.is_empty())
    } else {
        None
    };
    Ok(Some(NewClipInput {
        mime_type,
        text: Some(text),
        html,
        hints,
        ..NewClipInput::default()
    }))
}

fn spawn_error(name: &'static str, err: std::io::Error) -> PlatformError {
    if err.kind() == std::io::ErrorKind::NotFound {
        PlatformError::ToolMissing(name)
    } else {
        PlatformError::io(format!("{name} を起動できません"), err)
    }
}

fn is_safe_mime_type(mime: &str) -> bool {
    !mime.is_empty()
        && !mime.starts_with('-')
        && mime.len() <= 255
        && mime.contains('/')
        && mime.bytes().all(|b| b.is_ascii_graphic() || b == b' ')
}

const MAX_STDERR_BYTES: u64 = 4096;

fn run_capture(name: &'static str, program: &OsStr, args: &[&str]) -> Result<Vec<u8>> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| spawn_error(name, e))?;
    let mut out = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        stdout
            .take((MAX_FRAME_SIZE + 1) as u64)
            .read_to_end(&mut out)
            .map_err(|e| PlatformError::io(format!("{name} の出力を読み込めません"), e))?;
    }
    if out.len() > MAX_FRAME_SIZE {
        let _ = child.kill();
        let _ = child.wait();
        return Err(PlatformError::CommandFailed {
            command: name.to_owned(),
            detail: format!("出力が上限（{MAX_FRAME_SIZE} バイト）を超えました"),
        });
    }
    let mut err_buf = Vec::new();
    if let Some(stderr) = child.stderr.take() {
        let _ = stderr.take(MAX_STDERR_BYTES).read_to_end(&mut err_buf);
    }
    let status = child
        .wait()
        .map_err(|e| PlatformError::io(format!("{name} の終了を待てません"), e))?;
    if !status.success() {
        return Err(PlatformError::CommandFailed {
            command: name.to_owned(),
            detail: String::from_utf8_lossy(&err_buf).trim().to_owned(),
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;

    fn types(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn compositor_detection() {
        let d = Compositor::detect_from;
        assert_eq!(
            d(Some("Hyprland"), false, false, false),
            Compositor::Hyprland
        );
        assert_eq!(d(None, true, false, false), Compositor::Hyprland);
        assert_eq!(d(Some("sway"), false, false, false), Compositor::Sway);
        assert_eq!(d(None, false, true, false), Compositor::Sway);
        assert_eq!(d(Some("niri"), false, false, false), Compositor::Niri);
        assert_eq!(d(None, false, false, true), Compositor::Niri);
        assert_eq!(d(Some("KDE"), false, false, false), Compositor::Kde);
        assert_eq!(d(Some("river"), false, false, false), Compositor::Other);
    }

    #[test]
    fn key_tool_choice_prefers_ydotool_on_kde() {
        let all = |_: &str| true;
        assert_eq!(
            KeyTool::choose(Compositor::Kde, all),
            Some(KeyTool::Ydotool)
        );
        assert_eq!(KeyTool::choose(Compositor::Sway, all), Some(KeyTool::Wtype));
        let only_ydotool = |p: &str| p == "ydotool";
        assert_eq!(
            KeyTool::choose(Compositor::Hyprland, only_ydotool),
            Some(KeyTool::Ydotool)
        );
        assert_eq!(KeyTool::choose(Compositor::Other, |_| false), None);
    }

    #[test]
    fn paste_key_sequences() {
        assert_eq!(
            KeyTool::Wtype.paste_args(false),
            ["-M", "ctrl", "-k", "v", "-m", "ctrl"]
        );
        assert!(KeyTool::Wtype.paste_args(true).contains(&"shift"));
        let ydo = KeyTool::Ydotool.paste_args(true);
        // 修飾キーの解放が Ctrl の押下より前に来る
        let release_alt = ydo.iter().position(|a| *a == "56:0").unwrap();
        let press_ctrl = ydo.iter().position(|a| *a == "29:1").unwrap();
        assert!(release_alt < press_ctrl);
        assert!(ydo.contains(&"42:1"));
        assert!(!KeyTool::Ydotool.paste_args(false).contains(&"42:1"));
        // 押下と解放が対になっている
        for args in [KeyTool::Ydotool.paste_args(false), ydo] {
            for code in ["29", "47"] {
                assert!(args.contains(&format!("{code}:1").as_str()));
                assert!(args.contains(&format!("{code}:0").as_str()));
            }
        }
    }

    #[test]
    fn watch_states() {
        assert_eq!(parse_watch_state("data"), WatchState::Data);
        assert_eq!(parse_watch_state(""), WatchState::Data);
        assert_eq!(parse_watch_state("sensitive\n"), WatchState::Sensitive);
        assert_eq!(parse_watch_state("nil"), WatchState::Cleared);
        assert_eq!(parse_watch_state("clear"), WatchState::Cleared);
    }

    #[test]
    fn fetch_plan_prefers_png_and_utf8() {
        let plan = plan_fetch(&types(&[
            "text/html",
            "STRING",
            "text/plain;charset=utf-8",
            "image/jpeg",
            "image/png",
            "x-kde-passwordManagerHint",
        ]));
        assert_eq!(plan.image.as_deref(), Some("image/png"));
        assert_eq!(plan.text.as_deref(), Some("text/plain;charset=utf-8"));
        assert!(plan.html);
        assert!(plan.password_hint);
        assert!(!plan.uri_list);

        let plan = plan_fetch(&types(&["image/x-exotic", "text/uri-list"]));
        assert_eq!(plan.image.as_deref(), Some("image/x-exotic"));
        assert!(plan.uri_list);
        assert_eq!(plan.text, None);
        assert_eq!(plan_fetch(&[]), FetchPlan::default());
    }

    #[test]
    fn parses_active_window_outputs() {
        assert_eq!(
            parse_hyprctl_active_window(r#"{"class":"kitty","initialClass":"x"}"#).as_deref(),
            Some("kitty")
        );
        assert_eq!(
            parse_hyprctl_active_window(r#"{"class":"","initialClass":"firefox"}"#).as_deref(),
            Some("firefox")
        );
        assert_eq!(parse_hyprctl_active_window("{}"), None);
        assert_eq!(parse_hyprctl_active_window("Invalid"), None);
        assert_eq!(
            parse_niri_focused_window(r#"{"id":1,"app_id":"foot"}"#).as_deref(),
            Some("foot")
        );
        assert_eq!(parse_niri_focused_window("null"), None);

        let tree = r#"{"focused":false,"nodes":[
            {"focused":false,"nodes":[{"focused":false,"app_id":"a","nodes":[]}]},
            {"focused":false,"nodes":[],"floating_nodes":[
                {"focused":true,"app_id":null,"window_properties":{"class":"XTerm"},"nodes":[]}
            ]}
        ]}"#;
        assert_eq!(parse_sway_tree(tree).as_deref(), Some("XTerm"));
        let tree = r#"{"focused":false,"nodes":[{"focused":true,"app_id":"foot","nodes":[]}]}"#;
        assert_eq!(parse_sway_tree(tree).as_deref(), Some("foot"));
        assert_eq!(parse_sway_tree(r#"{"focused":false,"nodes":[]}"#), None);
    }

    /// 偽コマンドの作成と外部プロセスの起動を直列化する
    ///
    /// 書き込み用に開いたスクリプトの記述子は、別スレッドが `fork` した子プロセスへ `exec` まで
    /// 引き継がれる。その間にスクリプトを実行すると Linux は `ETXTBSY` を返すため、偽コマンドを
    /// 使うテストは本体全体でこのロックを保持する。失敗時の再試行で回避しないのは、待ち時間の
    /// 上限を決められず、まれに失敗するテストが残るため
    fn spawn_guard() -> MutexGuard<'static, ()> {
        static SPAWN_LOCK: Mutex<()> = Mutex::new(());
        lock(&SPAWN_LOCK)
    }

    /// wl-clipboard と同じ引数を受け付ける偽のコマンドを作る
    fn fake_tools(dir: &Path, types: &str, contents: &[(&str, &str)]) -> Tools {
        let mut cases = String::new();
        for (mime, content) in contents {
            cases.push_str(&format!("  '{mime}') printf '%s' '{content}' ;;\n"));
        }
        let wl_paste = dir.join("wl-paste");
        std::fs::write(
            &wl_paste,
            format!(
                "#!/bin/sh\n\
                 if [ \"$1\" = --watch ]; then\n\
                 \x20 printf 'data\\nsensitive\\nnil\\n'; exit 0\n\
                 fi\n\
                 if [ \"$1\" = --list-types ]; then printf '{types}'; exit 0; fi\n\
                 case \"$3\" in\n{cases}  *) exit 1 ;;\nesac\n"
            ),
        )
        .unwrap();
        let wl_copy = dir.join("wl-copy");
        let sink = dir.join("copied");
        std::fs::write(
            &wl_copy,
            format!(
                "#!/bin/sh\necho \"$2\" > '{0}.type'\ncat > '{0}'\n",
                sink.display()
            ),
        )
        .unwrap();
        for path in [&wl_paste, &wl_copy] {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        Tools { wl_paste, wl_copy }
    }

    #[test]
    fn fetches_text_with_html() {
        let _guard = spawn_guard();
        let dir = tempfile::tempdir().unwrap();
        let tools = fake_tools(
            dir.path(),
            "text/html\\ntext/plain;charset=utf-8\\n",
            &[
                ("text/plain;charset=utf-8", "hello"),
                ("text/html", "<b>hello</b>"),
            ],
        );
        let input = fetch_clipboard(&tools).unwrap().unwrap();
        assert_eq!(input.text.as_deref(), Some("hello"));
        assert_eq!(input.html.as_deref(), Some("<b>hello</b>"));
        assert_eq!(input.hints.offered_mime_types.len(), 2);
    }

    #[test]
    fn fetch_skips_secret_hint() {
        let _guard = spawn_guard();
        let dir = tempfile::tempdir().unwrap();
        let tools = fake_tools(
            dir.path(),
            "text/plain\\nx-kde-passwordManagerHint\\n",
            &[
                ("text/plain", "hunter2"),
                ("x-kde-passwordManagerHint", "secret"),
            ],
        );
        assert_eq!(fetch_clipboard(&tools).unwrap(), None);
    }

    #[test]
    fn fetches_image_and_uri_list() {
        let _guard = spawn_guard();
        let dir = tempfile::tempdir().unwrap();
        let tools = fake_tools(dir.path(), "image/png\\n", &[("image/png", "PNGDATA")]);
        let input = fetch_clipboard(&tools).unwrap().unwrap();
        assert_eq!(input.mime_type, "image/png");
        assert_eq!(input.data.as_deref(), Some(&b"PNGDATA"[..]));

        let dir = tempfile::tempdir().unwrap();
        let tools = fake_tools(
            dir.path(),
            "text/uri-list\\ntext/plain\\n",
            &[("text/uri-list", "file:///tmp/a"), ("text/plain", "/tmp/a")],
        );
        let input = fetch_clipboard(&tools).unwrap().unwrap();
        assert_eq!(input.mime_type, "text/uri-list");
        assert_eq!(input.text.as_deref(), Some("file:///tmp/a"));
    }

    #[test]
    fn watch_emits_only_data_events_and_reports_exit() {
        let _guard = spawn_guard();
        let dir = tempfile::tempdir().unwrap();
        let tools = fake_tools(dir.path(), "text/plain\\n", &[("text/plain", "watched")]);
        let mut backend = WlrootsBackend::with_tools(Compositor::Other, tools, None);
        let (tx, rx) = mpsc::channel();
        backend.start(tx).unwrap();
        let timeout = Duration::from_secs(5);
        match rx.recv_timeout(timeout).unwrap() {
            PlatformEvent::ClipboardChanged(input) => {
                assert_eq!(input.text.as_deref(), Some("watched"));
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            rx.recv_timeout(timeout).unwrap(),
            PlatformEvent::BackendFailed(_)
        ));
    }

    #[test]
    fn copy_only_paste_writes_clipboard_and_suppresses_echo() {
        let _guard = spawn_guard();
        let dir = tempfile::tempdir().unwrap();
        let tools = fake_tools(
            dir.path(),
            "text/plain\\n",
            &[("text/plain", "copied text")],
        );
        let backend = WlrootsBackend::with_tools(Compositor::Other, tools.clone(), None);
        let mut request = PasteRequest::text("copied text");
        request.copy_only = true;
        backend.paste(&request).unwrap();
        assert_eq!(
            std::fs::read(dir.path().join("copied")).unwrap(),
            b"copied text"
        );
        assert_eq!(
            std::fs::read_to_string(dir.path().join("copied.type"))
                .unwrap()
                .trim(),
            "text/plain;charset=utf-8"
        );
        let echoed = fetch_clipboard(&tools).unwrap().unwrap();
        assert!(lock(&backend.self_writes).is_self_write_input(&echoed));
    }

    #[test]
    fn paste_without_key_tool_reports_missing_tool() {
        let _guard = spawn_guard();
        let dir = tempfile::tempdir().unwrap();
        let tools = fake_tools(dir.path(), "", &[]);
        let backend = WlrootsBackend::with_tools(Compositor::Other, tools, None);
        assert!(matches!(
            backend.paste(&PasteRequest::text("x")),
            Err(PlatformError::ToolMissing(_))
        ));
    }

    #[test]
    fn missing_wl_paste_is_reported() {
        let _guard = spawn_guard();
        let tools = Tools {
            wl_paste: "/nonexistent/wl-paste".into(),
            wl_copy: "/nonexistent/wl-copy".into(),
        };
        assert!(matches!(
            fetch_clipboard(&tools),
            Err(PlatformError::ToolMissing("wl-paste"))
        ));
        let mut backend = WlrootsBackend::with_tools(Compositor::Other, tools, None);
        let (tx, _rx) = mpsc::channel();
        assert!(matches!(
            backend.start(tx),
            Err(PlatformError::ToolMissing("wl-paste"))
        ));
    }
}
