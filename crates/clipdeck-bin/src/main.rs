mod daemon;
use clipdeck_core::{
    classify,
    model::{ClipId, ClipSummary, FilterKind, NewClipInput},
    protocol::{self, ClientToDaemon as Request, DaemonToClient as Reply, FrameReader},
    store::now_ms,
};
use clipdeck_platform::DesktopEnv;
use std::{env, io::BufReader, os::unix::net::UnixStream, process::Command};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
const USAGE: &str = "clipdeck daemon [--headless] | toggle | settings | list [--query 文字列] [--pinned] [--limit 件数] | paste ID [--plain] [--copy-only] [--trim] | clear | pause | resume | status | doctor | render-demo 出力.png [--settings]";

fn request(r: &Request) -> Result<Reply> {
    let mut socket = UnixStream::connect(protocol::daemon_socket_path())?;
    protocol::write_frame(&mut socket, r)?;
    match FrameReader::new(BufReader::new(socket)).read_frame()? {
        Some(Reply::Error { message }) => Err(message.into()),
        Some(r) => Ok(r),
        None => Err("デーモンが接続を閉じました".into()),
    }
}
fn parse(cmd: &str, args: &[String]) -> Result<Request> {
    let mut args = args.iter().map(String::as_str);
    let r = match cmd {
        "toggle" => Request::Toggle,
        "settings" => Request::OpenSettings,
        "clear" => Request::ClearUnpinned,
        "pause" | "resume" => Request::SetPaused {
            paused: cmd == "pause",
        },
        "status" => Request::Status,
        "list" => {
            let (mut query, mut pinned_only, mut limit) = (String::new(), false, 50);
            while let Some(opt) = args.next() {
                match opt {
                    "--query" => query = args.next().ok_or("検索文字列を指定してください")?.into(),
                    "--pinned" => pinned_only = true,
                    "--limit" => limit = args.next().ok_or("件数を指定してください")?.parse()?,
                    _ => return Err(format!("不明なオプション: {opt}").into()),
                }
            }
            Request::List {
                query,
                pinned_only,
                limit,
                filter: FilterKind::All,
                offset: 0,
            }
        }
        "paste" => {
            let id = ClipId(args.next().ok_or("ID を指定してください")?.parse()?);
            let (mut plain_text, mut copy_only, mut trim) = (false, false, false);
            for opt in args.by_ref() {
                match opt {
                    "--plain" => plain_text = true,
                    "--copy-only" => copy_only = true,
                    "--trim" => trim = true,
                    _ => return Err(format!("不明なオプション: {opt}").into()),
                }
            }
            Request::PasteItem {
                id,
                plain_text,
                copy_only,
                trim,
            }
        }
        _ => return Err(USAGE.into()),
    };
    if args.next().is_some() {
        return Err(USAGE.into());
    }
    Ok(r)
}
fn report(r: Reply) {
    match r {
        Reply::Status(s) => println!(
            "backend={} paused={} items={} bridge_connected={}",
            s.backend, s.paused, s.item_count, s.bridge_connected
        ),
        Reply::Items { items } => {
            for i in items {
                println!(
                    "{}\t{}\t{}",
                    i.id.0,
                    if i.pinned { "★" } else { " " },
                    i.preview_text.escape_debug()
                );
            }
        }
        Reply::Cleared { removed } => println!("{removed} 件削除しました"),
        _ => {}
    }
}
fn doctor() {
    let env = DesktopEnv::detect();
    println!("デスクトップ: {}", env.name());
    println!("ソケット: {}", protocol::daemon_socket_path().display());
    match request(&Request::Status) {
        Ok(r) => report(r),
        Err(e) => println!("デーモンに接続できません: {e}"),
    }
    let inspect = |label: &str, cmd: &str, args: &[&str]| {
        let value = Command::new(cmd)
            .args(args)
            .output()
            .map(|o| {
                String::from_utf8_lossy(if o.status.success() {
                    &o.stdout
                } else {
                    &o.stderr
                })
                .trim()
                .to_string()
            })
            .unwrap_or_else(|e| e.to_string());
        println!("{label}: {value}");
    };
    match env {
        DesktopEnv::GnomeWayland => {
            const UUID: &str = "clipdeck@digitalsp.github.io";
            inspect("拡張", "gnome-extensions", &["info", UUID]);
            inspect(
                "通知のショートカット",
                "gsettings",
                &["get", "org.gnome.shell.keybindings", "toggle-message-tray"],
            );
            let user_root = env::var_os("XDG_DATA_HOME")
                .map(std::path::PathBuf::from)
                .or_else(|| {
                    env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".local/share"))
                });
            let schema_dir = user_root
                .map(|r| r.join(format!("gnome-shell/extensions/{UUID}/schemas")))
                .filter(|p| p.exists())
                .or_else(|| {
                    let sys = std::path::PathBuf::from(format!(
                        "/usr/share/gnome-shell/extensions/{UUID}/schemas"
                    ));
                    sys.exists().then_some(sys)
                });
            if let Some(path) = schema_dir {
                inspect(
                    "ClipDeck のショートカット",
                    "gsettings",
                    &[
                        "--schemadir",
                        &path.to_string_lossy(),
                        "get",
                        "org.gnome.shell.extensions.clipdeck",
                        "toggle-popup",
                    ],
                );
            }
        }
        DesktopEnv::WlrootsWayland | DesktopEnv::KdeWayland => {
            use std::os::unix::fs::PermissionsExt;
            for tool in ["wl-paste", "wl-copy", "wtype", "ydotool", "hyprctl", "niri"] {
                let found = env::split_paths(&env::var_os("PATH").unwrap_or_default())
                    .map(|p| p.join(tool))
                    .find(|p| {
                        p.metadata()
                            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
                    });
                println!(
                    "{tool}: {}",
                    found.map_or_else(|| "未検出".into(), |p| p.display().to_string())
                );
            }
        }
        _ => {}
    }
}
fn demo(args: &[String]) -> Result<()> {
    use clipdeck_core::model::TabKind;
    let Some((path, rest)) = args.split_first() else {
        return Err(USAGE.into());
    };
    let mut scene = clipdeck_ui::SnapshotScene::default();
    let mut scale = 2.0f32;
    let mut empty = false;
    let mut iter = rest.iter().map(String::as_str);
    while let Some(opt) = iter.next() {
        match opt {
            "--light" => scene.light = true,
            "--paused" => scene.paused = true,
            "--confirm-clear" => scene.confirm_clear = true,
            "--settings" => {
                scene.settings = true;
                scene.config = Some(clipdeck_core::config::Config {
                    excluded_apps: vec!["org.keepassxc.KeePassXC".into(), "1Password".into()],
                    extra_terminals: vec!["kitty".into(), "wezterm".into()],
                    ..clipdeck_core::config::Config::default()
                });
            }
            "--empty" => empty = true,
            "--query" => scene.query = iter.next().ok_or("検索文字列を指定してください")?.into(),
            "--scale" => scale = iter.next().ok_or("倍率を指定してください")?.parse()?,
            "--tab" => {
                scene.tab = match iter.next().ok_or("タブを指定してください")? {
                    "history" => TabKind::History,
                    "pinned" => TabKind::Pinned,
                    "emoji" => TabKind::Emoji,
                    "kaomoji" => TabKind::Kaomoji,
                    "symbols" => TabKind::Symbols,
                    other => return Err(format!("不明なタブ: {other}").into()),
                };
            }
            _ => return Err(format!("不明なオプション: {opt}").into()),
        }
    }
    if scene.tab == TabKind::Emoji && !empty {
        scene.recent_expressions = vec!["🎉".into(), "👍".into(), "🔥".into(), "🚀".into()];
    }
    let now = now_ms();
    if !empty {
        for (n, (text, app, html)) in [
            ("来週の打ち合わせは火曜日の午後です。📅", "Text Editor", false),
            ("#649BFF", "Inkscape", false),
            ("fn main() {\n    println!(\"Hello, world!\");\n}", "Code", false),
            ("https://www.rust-lang.org/learn", "Firefox", false),
            ("デザイン確認メモ — コントラスト比 4.5:1 以上", "Firefox", true),
            ("レビューが完了しました 🎉", "Text Editor", false),
        ]
        .into_iter()
        .enumerate()
        {
            let mut input = NewClipInput::text(text);
            if html {
                input.html = Some(format!("<p>{text}</p>"));
            }
            let class = classify::classify(&input);
            scene.items.push(ClipSummary {
                id: ClipId(n as i64 + 1),
                kind: class.kind,
                color: class.color,
                preview_text: text.into(),
                char_count: text.chars().count() as u32,
                line_count: text.lines().count() as u32,
                byte_size: text.len() as u64,
                mime_type: input.mime_type,
                source_app: Some(app.into()),
                image_width: None,
                image_height: None,
                thumb_path: None,
                pinned: n == 1,
                created_at: now,
                updated_at: now - n as i64 * 60000,
                use_count: 0,
            });
        }
    }
    let pix = clipdeck_ui::render_snapshot(&scene, scale);
    let mut rgba = Vec::with_capacity(pix.data().len());
    for px in pix.pixels() {
        let c = px.demultiply();
        rgba.extend([c.red(), c.green(), c.blue(), c.alpha()]);
    }
    image::save_buffer_with_format(
        path,
        &rgba,
        pix.width(),
        pix.height(),
        image::ColorType::Rgba8,
        image::ImageFormat::Png,
    )?;
    Ok(())
}
fn run() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let Some((cmd, args)) = args.split_first() else {
        return Err(USAGE.into());
    };
    match (cmd.as_str(), args) {
        ("daemon", []) => daemon::run(false),
        ("daemon", [flag]) if flag == "--headless" => daemon::run(true),
        ("doctor", []) => {
            doctor();
            Ok(())
        }
        ("render-demo", rest) if !rest.is_empty() => demo(rest),
        ("--help" | "-h", []) => {
            println!("{USAGE}");
            Ok(())
        }
        _ => {
            report(request(&parse(cmd, args)?)?);
            Ok(())
        }
    }
}
fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("clipdeck: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}
