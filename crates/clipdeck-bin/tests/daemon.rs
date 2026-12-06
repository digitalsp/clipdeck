use clipdeck_core::{
    config::{Config, MIN_POPUP_WIDTH, Theme},
    model::FilterKind,
    protocol::{
        self, BridgeToDaemon as Bridge, ClientToDaemon as Req, DaemonToBridge as Action,
        DaemonToClient as Reply, FrameReader,
    },
};
use std::{
    io::BufReader,
    os::unix::net::UnixStream,
    path::Path,
    process::{Child, Command},
    thread,
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
struct Daemon(Child);
impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn connect(path: &Path) -> Result<UnixStream> {
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        match UnixStream::connect(path) {
            Ok(s) => {
                s.set_read_timeout(Some(Duration::from_secs(3)))?;
                return Ok(s);
            }
            Err(_) if Instant::now() < until => thread::sleep(Duration::from_millis(5)),
            Err(e) => return Err(e.into()),
        }
    }
}
fn request(dir: &Path, r: Req) -> Result<Reply> {
    let mut stream = connect(&dir.join("clipdeck").join(protocol::DAEMON_SOCKET_NAME))?;
    protocol::write_frame(&mut stream, &r)?;
    Ok(FrameReader::new(BufReader::new(stream))
        .read_frame()?
        .ok_or("応答なし")?)
}
#[test]
fn capture_pin_paste_and_restart() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let config = root.join("config/clipdeck");
    std::fs::create_dir_all(&config)?;
    std::fs::write(
        config.join("config.toml"),
        "clear_unpinned_on_boot = true\nallow_cli_read = true\n",
    )?;
    let start = || -> Result<Daemon> {
        Ok(Daemon(
            Command::new(env!("CARGO_BIN_EXE_clipdeck"))
                .args(["daemon", "--headless"])
                .env("XDG_RUNTIME_DIR", root)
                .env("XDG_CONFIG_HOME", root.join("config"))
                .env("XDG_DATA_HOME", root.join("data"))
                .env("XDG_CURRENT_DESKTOP", "GNOME")
                .env("XDG_SESSION_TYPE", "wayland")
                .env("WAYLAND_DISPLAY", "test")
                .env("CLIPDECK_TEST_ALLOW_PEER_EXE", "1")
                .spawn()?,
        ))
    };
    let stop = |daemon: &mut Daemon, signal: &str| -> Result<()> {
        assert!(
            Command::new("kill")
                .args([signal, &daemon.0.id().to_string()])
                .status()?
                .success()
        );
        assert!(daemon.0.wait()?.success());
        assert!(!root.join("clipdeck").join(protocol::DAEMON_SOCKET_NAME).exists());
        assert!(!root.join("clipdeck").join(protocol::BRIDGE_SOCKET_NAME).exists());
        Ok(())
    };
    let mut daemon = start()?;
    let mut bridge = connect(&root.join("clipdeck").join(protocol::BRIDGE_SOCKET_NAME))?;
    let mut reader = FrameReader::new(BufReader::new(bridge.try_clone()?));
    for (text, hint) in [
        ("private", Some("secret")),
        (" keep ", None),
        ("temporary", None),
    ] {
        protocol::write_frame(
            &mut bridge,
            &Bridge::ClipboardChanged {
                mime_type: "text/plain".into(),
                mime_types: vec![],
                text: Some(text.into()),
                html: None,
                data_base64: None,
                source_app: None,
                password_manager_hint: hint.map(str::to_owned),
            },
        )?;
    }
    protocol::write_frame(
        &mut bridge,
        &Bridge::FocusChanged {
            focused_app: Some("kitty".into()),
        },
    )?;
    let list = || -> Result<_> {
        let Reply::Items { items } = request(
            root,
            Req::List {
                query: String::new(),
                filter: FilterKind::All,
                pinned_only: false,
                limit: 20,
                offset: 0,
            },
        )?
        else {
            return Err("一覧の応答がありません".into());
        };
        Ok(items)
    };
    let until = Instant::now() + Duration::from_secs(5);
    let items = loop {
        let items = list()?;
        if items.len() >= 2 || Instant::now() >= until {
            break items;
        }
        thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(items.len(), 2);
    let id = items
        .iter()
        .find(|i| i.preview_text.contains("keep"))
        .ok_or("項目がありません")?
        .id;
    assert_eq!(
        request(root, Req::TogglePin { id })?,
        Reply::PinChanged { id, pinned: true }
    );
    assert_eq!(
        request(
            root,
            Req::PasteItem {
                id,
                plain_text: true,
                copy_only: false,
                trim: true
            }
        )?,
        Reply::Ok
    );
    let Some(Action::PasteCommand {
        data_base64,
        use_terminal_paste,
        copy_only,
        ..
    }) = reader.read_frame()?
    else {
        return Err("貼り付け要求がありません".into());
    };
    assert!(use_terminal_paste);
    assert!(!copy_only);
    assert_eq!(protocol::decode_base64(&data_base64)?, b"keep");
    let before_restart = list()?;
    assert_eq!(before_restart.len(), 2);
    assert_eq!(before_restart[1].id, id);
    stop(&mut daemon, "-TERM")?;
    let mut daemon = start()?;
    let items = list()?;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].id, id);
    assert_eq!(items[0].use_count, 2);
    stop(&mut daemon, "-INT")?;
    Ok(())
}

#[test]
fn config_get_update_persists_across_restart() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let config_dir = root.join("config/clipdeck");
    let config_path = config_dir.join("config.toml");
    std::fs::create_dir_all(&config_dir)?;
    std::fs::write(&config_path, "allow_cli_read = true\n")?;
    let start = || -> Result<Daemon> {
        Ok(Daemon(
            Command::new(env!("CARGO_BIN_EXE_clipdeck"))
                .args(["daemon", "--headless"])
                .env("XDG_RUNTIME_DIR", root)
                .env("XDG_CONFIG_HOME", root.join("config"))
                .env("XDG_DATA_HOME", root.join("data"))
                .env("XDG_CURRENT_DESKTOP", "GNOME")
                .env("XDG_SESSION_TYPE", "wayland")
                .env("WAYLAND_DISPLAY", "test")
                .env("CLIPDECK_TEST_ALLOW_PEER_EXE", "1")
                .spawn()?,
        ))
    };
    let stop = |daemon: &mut Daemon| -> Result<()> {
        assert!(
            Command::new("kill")
                .args(["-TERM", &daemon.0.id().to_string()])
                .status()?
                .success()
        );
        assert!(daemon.0.wait()?.success());
        Ok(())
    };

    let mut daemon = start()?;
    // デーモンが待ち受けを始めるまで接続確認
    let Reply::Config { config: initial } = request(root, Req::GetConfig)? else {
        return Err("初期設定を取得できません".into());
    };
    assert_eq!(
        initial,
        Config {
            allow_cli_read: true,
            ..Config::default()
        }
    );

    let updated = Config {
        max_history: 250,
        max_item_size_mib: 16,
        store_images: false,
        start_paused: true,
        clear_unpinned_on_boot: true,
        theme: Theme::Light,
        popup_width: 100, // MIN_POPUP_WIDTH へクランプされる
        popup_height: 640,
        excluded_apps: vec!["  1password  ".into(), "1password".into(), "".into()],
        extra_terminals: vec![" wezterm ".into()],
        allow_cli_read: true,
        ..Config::default()
    };
    let expected = updated.sanitized();
    assert_eq!(expected.popup_width, MIN_POPUP_WIDTH);

    let Reply::Config { config: returned } =
        request(root, Req::UpdateConfig { config: updated })?
    else {
        return Err("設定更新の応答が不正です".into());
    };
    assert_eq!(returned, expected);
    assert!(config_path.exists());
    assert_eq!(Config::load(&config_path)?, expected);
    stop(&mut daemon)?;

    let mut daemon = start()?;
    let Reply::Config { config: reloaded } = request(root, Req::GetConfig)? else {
        return Err("再起動後の設定を取得できません".into());
    };
    assert_eq!(reloaded, expected);
    stop(&mut daemon)?;
    Ok(())
}

#[test]
fn cli_read_blocked_by_default_and_ephemeral_secret_works() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let config_dir = root.join("config/clipdeck");
    let start = || -> Result<Daemon> {
        Ok(Daemon(
            Command::new(env!("CARGO_BIN_EXE_clipdeck"))
                .args(["daemon", "--headless"])
                .env("XDG_RUNTIME_DIR", root)
                .env("XDG_CONFIG_HOME", root.join("config"))
                .env("XDG_DATA_HOME", root.join("data"))
                .env("XDG_CURRENT_DESKTOP", "GNOME")
                .env("XDG_SESSION_TYPE", "wayland")
                .env("WAYLAND_DISPLAY", "test")
                .env("CLIPDECK_TEST_ALLOW_PEER_EXE", "1")
                .spawn()?,
        ))
    };
    let stop = |daemon: &mut Daemon| -> Result<()> {
        assert!(
            Command::new("kill")
                .args(["-TERM", &daemon.0.id().to_string()])
                .status()?
                .success()
        );
        assert!(daemon.0.wait()?.success());
        Ok(())
    };

    // 1. 既定（allow_cli_read = false）では外部 CLI からの List が拒否され Status のみ通る
    let mut daemon = start()?;
    assert!(matches!(request(root, Req::Status)?, Reply::Status(_)));
    assert!(matches!(
        request(
            root,
            Req::List {
                query: String::new(),
                filter: FilterKind::All,
                pinned_only: false,
                limit: 10,
                offset: 0,
            }
        )?,
        Reply::Error { .. }
    ));
    stop(&mut daemon)?;

    // 2. sensitive_policy = "ephemeral"（既定）で機密トークンがメモリのみ一時保持・マスク表示・貼付可能
    std::fs::create_dir_all(&config_dir)?;
    std::fs::write(config_dir.join("config.toml"), "allow_cli_read = true\n")?;
    let mut daemon = start()?;
    let mut bridge = connect(&root.join("clipdeck").join(protocol::BRIDGE_SOCKET_NAME))?;
    let mut reader = FrameReader::new(BufReader::new(bridge.try_clone()?));
    let secret = "ghp_1234567890abcdef1234567890abcdef1234";
    protocol::write_frame(
        &mut bridge,
        &Bridge::ClipboardChanged {
            mime_type: "text/plain".into(),
            mime_types: vec![],
            text: Some(secret.into()),
            html: None,
            data_base64: None,
            source_app: None,
            password_manager_hint: None,
        },
    )?;

    let until = Instant::now() + Duration::from_secs(5);
    let items = loop {
        let Reply::Items { items } = request(
            root,
            Req::List {
                query: String::new(),
                filter: FilterKind::All,
                pinned_only: false,
                limit: 10,
                offset: 0,
            },
        )?
        else {
            return Err("一覧の応答がありません".into());
        };
        if !items.is_empty() || Instant::now() >= until {
            break items;
        }
        thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(items.len(), 1);
    assert!(items[0].id.0 < 0);
    assert!(items[0].preview_text.contains("機密候補"));
    assert!(!items[0].preview_text.contains("ghp_"));

    // 貼り付け時は実値が送出される
    assert_eq!(
        request(
            root,
            Req::PasteItem {
                id: items[0].id,
                plain_text: false,
                copy_only: true,
                trim: false,
            }
        )?,
        Reply::Ok
    );
    let Some(Action::PasteCommand { data_base64, .. }) = reader.read_frame()? else {
        return Err("貼り付け要求がありません".into());
    };
    assert_eq!(protocol::decode_base64(&data_base64)?, secret.as_bytes());

    // 未ピンのまま再起動するとディスクに保存されていないため消滅する
    stop(&mut daemon)?;
    let mut daemon = start()?;
    let Reply::Items { items } = request(
        root,
        Req::List {
            query: String::new(),
            filter: FilterKind::All,
            pinned_only: false,
            limit: 10,
            offset: 0,
        },
    )?
    else {
        return Err("一覧の応答がありません".into());
    };
    assert!(items.is_empty());
    stop(&mut daemon)?;
    Ok(())
}
