//! XDG Base Directory に従った保存先の解決

use std::ffi::OsString;
use std::path::PathBuf;

use crate::error::{Error, Result};

pub const APP_DIR: &str = "clipdeck";

/// 環境変数の値から XDG ディレクトリを決定する
///
/// 環境変数を直接読まない純粋関数にしているのは、Rust 2024 で `set_var` が `unsafe` になり
/// テストから環境を差し替えられないため
pub fn resolve_xdg(
    value: Option<OsString>,
    home: Option<OsString>,
    home_fallback: &str,
    var: &'static str,
) -> Result<PathBuf> {
    if let Some(value) = value {
        let path = PathBuf::from(value);
        // XDG 仕様では相対パスは無効として扱う
        if path.is_absolute() {
            return Ok(path);
        }
    }
    match home {
        Some(home) if !home.is_empty() => Ok(PathBuf::from(home).join(home_fallback)),
        _ => Err(Error::MissingBaseDir(var)),
    }
}

fn xdg_dir(var: &'static str, home_fallback: &str) -> Result<PathBuf> {
    resolve_xdg(
        std::env::var_os(var),
        std::env::var_os("HOME"),
        home_fallback,
        var,
    )
}

/// `$XDG_DATA_HOME/clipdeck`
pub fn data_dir() -> Result<PathBuf> {
    Ok(xdg_dir("XDG_DATA_HOME", ".local/share")?.join(APP_DIR))
}

/// `$XDG_CONFIG_HOME/clipdeck`
pub fn config_dir() -> Result<PathBuf> {
    Ok(xdg_dir("XDG_CONFIG_HOME", ".config")?.join(APP_DIR))
}

/// `$XDG_RUNTIME_DIR` を返す。未設定時は UID を含む一時ディレクトリを返す
///
/// `/tmp` 直下は他ユーザーと共有されるため、ソケットを置く場所として直接は使わない
pub fn runtime_dir() -> PathBuf {
    resolve_runtime_dir(std::env::var_os("XDG_RUNTIME_DIR"), current_uid())
}

pub fn resolve_runtime_dir(value: Option<OsString>, uid: u32) -> PathBuf {
    match value {
        Some(value) if PathBuf::from(&value).is_absolute() => PathBuf::from(value),
        _ => std::env::temp_dir().join(format!("clipdeck-{uid}")),
    }
}

fn current_uid() -> u32 {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata("/proc/self").map_or(0, |m| m.uid())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absolute_xdg_value_is_used_as_is() {
        let path = resolve_xdg(
            Some("/xdg/data".into()),
            Some("/home/u".into()),
            ".local/share",
            "XDG_DATA_HOME",
        )
        .unwrap();
        assert_eq!(path, PathBuf::from("/xdg/data"));
    }

    #[test]
    fn relative_or_missing_xdg_value_falls_back_to_home() {
        for value in [None, Some(OsString::from("relative/dir"))] {
            let path =
                resolve_xdg(value, Some("/home/u".into()), ".config", "XDG_CONFIG_HOME").unwrap();
            assert_eq!(path, PathBuf::from("/home/u/.config"));
        }
    }

    #[test]
    fn missing_home_is_an_error() {
        let err = resolve_xdg(None, None, ".config", "XDG_CONFIG_HOME").unwrap_err();
        assert!(matches!(err, Error::MissingBaseDir("XDG_CONFIG_HOME")));
    }

    #[test]
    fn runtime_dir_falls_back_to_uid_scoped_temp_dir() {
        assert_eq!(
            resolve_runtime_dir(Some("/run/user/1000".into()), 1000),
            PathBuf::from("/run/user/1000")
        );
        let fallback = resolve_runtime_dir(None, 1234);
        assert!(fallback.ends_with("clipdeck-1234"));
    }
}
