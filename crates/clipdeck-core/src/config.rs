//! `$XDG_CONFIG_HOME/clipdeck/config.toml` の読み書き

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Error, IoContext, Result};
use crate::paths;
use crate::store::write_atomic;

pub const CONFIG_FILE: &str = "config.toml";
pub const MIN_HISTORY: u32 = 10;
pub const MAX_HISTORY: u32 = 5000;
pub const MIN_ITEM_SIZE_MIB: u32 = 1;
pub const MAX_ITEM_SIZE_MIB: u32 = 256;
pub const MIN_POPUP_WIDTH: u32 = 360;
pub const MAX_POPUP_WIDTH: u32 = 720;
pub const MIN_POPUP_HEIGHT: u32 = 420;
pub const MAX_POPUP_HEIGHT: u32 = 900;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    /// GNOME の `color-scheme` に追従する
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// ピン留め以外の履歴の保持件数
    pub max_history: u32,
    /// 取り込む 1 件あたりの最大サイズ（MiB）
    pub max_item_size_mib: u32,
    pub store_images: bool,
    /// 起動時から記録を一時停止しておくか
    pub start_paused: bool,
    /// デーモン起動時にピン留め以外の履歴を削除するか
    pub clear_unpinned_on_boot: bool,
    pub theme: Theme,
    pub popup_width: u32,
    pub popup_height: u32,
    /// 取り込みから除外する追加のアプリ（`wm_class` / `app_id`）
    pub excluded_apps: Vec<String>,
    /// `Ctrl + Shift + V` で貼り付ける追加の端末アプリ
    pub extra_terminals: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            max_history: 500,
            max_item_size_mib: 32,
            store_images: true,
            start_paused: false,
            clear_unpinned_on_boot: false,
            theme: Theme::System,
            popup_width: 420,
            popup_height: 580,
            excluded_apps: Vec::new(),
            extra_terminals: Vec::new(),
        }
    }
}

impl Config {
    pub fn default_path() -> Result<PathBuf> {
        Ok(paths::config_dir()?.join(CONFIG_FILE))
    }

    /// ファイルが存在しなければ既定値を返す
    pub fn load(path: &Path) -> Result<Self> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(err) => {
                return Err(Error::io(
                    format!("{} を読み込めません", path.display()),
                    err,
                ));
            }
        };
        toml::from_str(&text).map_err(|source| Error::ConfigParse {
            path: path.to_path_buf(),
            source,
        })
    }

    pub fn load_default() -> Result<Self> {
        Self::load(&Self::default_path()?)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let text = toml::to_string_pretty(self)?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .io_context(|| format!("{} を作成できません", dir.display()))?;
        }
        write_atomic(path, text.as_bytes())
    }

    pub fn max_item_bytes(&self) -> u64 {
        u64::from(self.max_item_size_mib) * 1024 * 1024
    }

    /// 数値設定を許容範囲へ丸め、アプリ一覧の空白・空文字・重複を除去する
    pub fn sanitized(&self) -> Self {
        Self {
            max_history: self.max_history.clamp(MIN_HISTORY, MAX_HISTORY),
            max_item_size_mib: self
                .max_item_size_mib
                .clamp(MIN_ITEM_SIZE_MIB, MAX_ITEM_SIZE_MIB),
            store_images: self.store_images,
            start_paused: self.start_paused,
            clear_unpinned_on_boot: self.clear_unpinned_on_boot,
            theme: self.theme,
            popup_width: self.popup_width.clamp(MIN_POPUP_WIDTH, MAX_POPUP_WIDTH),
            popup_height: self.popup_height.clamp(MIN_POPUP_HEIGHT, MAX_POPUP_HEIGHT),
            excluded_apps: sanitize_app_list(&self.excluded_apps),
            extra_terminals: sanitize_app_list(&self.extra_terminals),
        }
    }
}

fn sanitize_app_list(list: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(list.len());
    for item in list {
        let trimmed = item.trim();
        if !trimmed.is_empty() && !out.iter().any(|existing| existing == trimmed) {
            out.push(trimmed.to_owned());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_yields_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::load(&dir.path().join("none.toml")).unwrap();
        assert_eq!(config, Config::default());
        assert_eq!(config.max_history, 500);
    }

    #[test]
    fn save_and_load_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/config.toml");
        let config = Config {
            max_history: 1000,
            theme: Theme::Dark,
            excluded_apps: vec!["org.example.Vault".into()],
            ..Config::default()
        };
        config.save(&path).unwrap();
        assert_eq!(Config::load(&path).unwrap(), config);
    }

    #[test]
    fn partial_file_fills_in_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "max_history = 42\ntheme = \"light\"\n").unwrap();
        let config = Config::load(&path).unwrap();
        assert_eq!(config.max_history, 42);
        assert_eq!(config.theme, Theme::Light);
        assert_eq!(config.popup_width, 420);
    }

    #[test]
    fn invalid_file_reports_parse_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "max_history = \"many\"\n").unwrap();
        assert!(matches!(
            Config::load(&path),
            Err(Error::ConfigParse { .. })
        ));
        std::fs::write(&path, "unknown_key = 1\n").unwrap();
        assert!(matches!(
            Config::load(&path),
            Err(Error::ConfigParse { .. })
        ));
    }

    #[test]
    fn max_item_bytes_converts_mib() {
        assert_eq!(Config::default().max_item_bytes(), 32 * 1024 * 1024);
    }

    #[test]
    fn sanitized_clamps_numbers_and_dedups_app_lists() {
        let raw = Config {
            max_history: 1,
            max_item_size_mib: 999,
            popup_width: 100,
            popup_height: 2000,
            excluded_apps: vec![
                "  firefox  ".into(),
                "".into(),
                "   ".into(),
                "firefox".into(),
                "1password".into(),
            ],
            extra_terminals: vec![
                " kitty ".into(),
                "wezterm".into(),
                "kitty".into(),
                "\t".into(),
            ],
            ..Config::default()
        };
        let clean = raw.sanitized();
        assert_eq!(clean.max_history, MIN_HISTORY);
        assert_eq!(clean.max_item_size_mib, MAX_ITEM_SIZE_MIB);
        assert_eq!(clean.popup_width, MIN_POPUP_WIDTH);
        assert_eq!(clean.popup_height, MAX_POPUP_HEIGHT);
        assert_eq!(clean.excluded_apps, vec!["firefox", "1password"]);
        assert_eq!(clean.extra_terminals, vec!["kitty", "wezterm"]);

        let upper = Config {
            max_history: 99_999,
            max_item_size_mib: 0,
            popup_width: 9999,
            popup_height: 10,
            ..Config::default()
        }
        .sanitized();
        assert_eq!(upper.max_history, MAX_HISTORY);
        assert_eq!(upper.max_item_size_mib, MIN_ITEM_SIZE_MIB);
        assert_eq!(upper.popup_width, MAX_POPUP_WIDTH);
        assert_eq!(upper.popup_height, MIN_POPUP_HEIGHT);
    }
}
