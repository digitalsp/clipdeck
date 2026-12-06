//! XDG Base Directory に従った保存先の解決

use std::ffi::OsString;
use std::io::ErrorKind;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use crate::error::{Error, IoContext, Result};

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

/// `$XDG_RUNTIME_DIR/clipdeck` を返す。未設定時は UID を含む専用一時ディレクトリを返す
///
/// 専用ディレクトリ（`0700`）にソケットを置くことで、作成直後の競合窓も含めて他ユーザーから隔離する
pub fn runtime_dir() -> PathBuf {
    resolve_runtime_dir(std::env::var_os("XDG_RUNTIME_DIR"), current_uid())
}

pub fn resolve_runtime_dir(value: Option<OsString>, uid: u32) -> PathBuf {
    match value {
        Some(value) if PathBuf::from(&value).is_absolute() => PathBuf::from(value).join(APP_DIR),
        _ => std::env::temp_dir().join(format!("clipdeck-{uid}")),
    }
}

fn current_uid() -> u32 {
    rustix::process::geteuid().as_raw()
}

/// 現在の実効 UID を取得する
pub(crate) fn current_uid_strict() -> Result<u32> {
    Ok(rustix::process::geteuid().as_raw())
}

/// プロセスをダンプ不可（`PR_SET_DUMPABLE = 0`）および権限昇格不可（`PR_SET_NO_NEW_PRIVS`）に設定し、
/// コアダンプや他プロセスからの `ptrace`・`/proc/<pid>/mem` 参照によるメモリ内漏洩を防ぐ
pub fn harden_process() -> Result<()> {
    let _ = rustix::thread::set_no_new_privs(true);
    rustix::process::set_dumpable_behavior(rustix::process::DumpableBehavior::NotDumpable).map_err(
        |err| {
            Error::io(
                "プロセスのダンプ禁止設定（PR_SET_DUMPABLE）に失敗しました",
                std::io::Error::from_raw_os_error(err.raw_os_error()),
            )
        },
    )
}

/// 所有者のみアクセス可能（`0700`）な実ディレクトリを用意し、既存時はシンボリックリンクと所有者を検証する
pub fn ensure_private_dir(dir: &Path) -> Result<()> {
    let uid = current_uid_strict()?;
    match std::fs::symlink_metadata(dir) {
        Ok(meta) => {
            if !meta.file_type().is_dir() {
                return Err(Error::io(
                    format!("{} はディレクトリではありません（シンボリックリンクを含む）", dir.display()),
                    std::io::Error::from(ErrorKind::AlreadyExists),
                ));
            }
            if meta.uid() != uid {
                return Err(Error::io(
                    format!("{} の所有者が現在のユーザーと一致しません", dir.display()),
                    std::io::Error::from(ErrorKind::PermissionDenied),
                ));
            }
            if meta.mode() & 0o077 != 0 {
                std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
                    .io_context(|| format!("{} の権限を 0700 に設定できません", dir.display()))?;
            }
            Ok(())
        }
        Err(err) if err.kind() == ErrorKind::NotFound => {
            let mut builder = std::fs::DirBuilder::new();
            builder.recursive(true).mode(0o700);
            builder
                .create(dir)
                .io_context(|| format!("{} を作成できません", dir.display()))?;
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
                .io_context(|| format!("{} の権限を 0700 に設定できません", dir.display()))?;
            Ok(())
        }
        Err(err) => Err(Error::io(
            format!("{} を確認できません", dir.display()),
            err,
        )),
    }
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
            PathBuf::from("/run/user/1000/clipdeck")
        );
        let fallback = resolve_runtime_dir(None, 1234);
        assert!(fallback.ends_with("clipdeck-1234"));
    }
}
