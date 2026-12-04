//! パスワードなどの機密データを履歴へ残さないための判定と、端末エミュレータの判定

use crate::model::NewClipInput;

pub const PASSWORD_MANAGER_HINT_MIME: &str = "x-kde-passwordManagerHint";

/// 機密データであることを示す MIME タイプ
const SECRET_MIME_TYPES: &[&str] = &[
    "application/x-keepass",
    "application/x-keepassxc",
    "application/x-bitwarden",
    "application/x-1password",
    "application/x-lastpass",
    "application/x-enpass",
    "application/x-passwordsafe",
    "x-kde-passwordManagerHint/secret",
];

/// パスワードマネージャの `wm_class` / `app_id`（逆ドメイン形式は最後の要素でも照合する）
const PASSWORD_MANAGERS: &[&str] = &[
    "keepassxc",
    "keepass",
    "keepass2",
    "keeweb",
    "bitwarden",
    "com.bitwarden.desktop",
    "1password",
    "seahorse",
    "org.gnome.seahorse.application",
    "passwordsafe",
    "org.gnome.world.secrets",
    "secrets",
    "enpass",
    "lastpass",
    "proton-pass",
    "proton pass",
    "protonpass",
    "dashlane",
    "nordpass",
    "gopass-ui",
    "qtpass",
    "kwalletmanager5",
    "kwalletmanager",
];

/// 端末エミュレータの `wm_class` / `app_id`（逆ドメイン形式は最後の要素でも照合する）
const TERMINALS: &[&str] = &[
    "gnome-terminal",
    "gnome-terminal-server",
    "org.gnome.terminal",
    "kgx",
    "console",
    "org.gnome.console",
    "ptyxis",
    "kitty",
    "alacritty",
    "wezterm",
    "wezterm-gui",
    "foot",
    "footclient",
    "ghostty",
    "tilix",
    "konsole",
    "terminator",
    "xterm",
    "uxterm",
    "urxvt",
    "rxvt",
    "rxvt-unicode",
    "st",
    "st-256color",
    "hyper",
    "tabby",
    "rio",
    "warp",
    "xfce4-terminal",
    "mate-terminal",
    "lxterminal",
    "qterminal",
    "terminology",
    "blackbox",
    "contour",
    "cool-retro-term",
    "guake",
    "tilda",
    "yakuake",
    "sakura",
    "kermit",
    "termite",
    "deepin-terminal",
    "io.elementary.terminal",
    "wave",
];

/// 除外理由
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IgnoreReason {
    PasswordManagerHint,
    SecretMimeType,
    PasswordManagerApp,
    UserExcludedApp,
}

/// `wm_class` が一覧のいずれかに一致するか（大文字小文字非依存）
///
/// `org.keepassxc.KeePassXC` のような逆ドメイン形式は、全体と最後の要素の両方で照合する
fn matches_app_list(wm_class: &str, list: &[&str]) -> bool {
    let name = wm_class.trim();
    if name.is_empty() {
        return false;
    }
    let last = name.rsplit('.').next().unwrap_or(name);
    list.iter()
        .any(|entry| entry.eq_ignore_ascii_case(name) || entry.eq_ignore_ascii_case(last))
}

pub fn is_password_manager(wm_class: &str) -> bool {
    matches_app_list(wm_class, PASSWORD_MANAGERS)
}

pub fn is_terminal(wm_class: &str) -> bool {
    matches_app_list(wm_class, TERMINALS)
}

/// 設定で追加された端末も含めて判定する
pub fn is_terminal_with(wm_class: &str, extra: &[String]) -> bool {
    is_terminal(wm_class)
        || extra
            .iter()
            .any(|e| matches_app_list(wm_class, &[e.as_str()]))
}

pub fn is_secret_mime(mime: &str) -> bool {
    let base = mime.split(';').next().unwrap_or(mime).trim();
    SECRET_MIME_TYPES
        .iter()
        .any(|m| m.eq_ignore_ascii_case(base))
}

/// `x-kde-passwordManagerHint` の値が `secret` か
pub fn is_secret_hint(value: &str) -> bool {
    value
        .trim()
        .trim_end_matches('\0')
        .eq_ignore_ascii_case("secret")
}

/// 取り込みを除外すべきなら理由を返す
pub fn ignore_reason(input: &NewClipInput, user_excluded_apps: &[String]) -> Option<IgnoreReason> {
    if input
        .hints
        .password_manager_hint
        .as_deref()
        .is_some_and(is_secret_hint)
    {
        return Some(IgnoreReason::PasswordManagerHint);
    }
    let mimes = std::iter::once(input.mime_type.as_str())
        .chain(input.hints.offered_mime_types.iter().map(String::as_str));
    for mime in mimes {
        if is_secret_mime(mime) {
            return Some(IgnoreReason::SecretMimeType);
        }
    }
    if let Some(app) = input.source_app.as_deref() {
        if is_password_manager(app) {
            return Some(IgnoreReason::PasswordManagerApp);
        }
        if user_excluded_apps
            .iter()
            .any(|e| matches_app_list(app, &[e.as_str()]))
        {
            return Some(IgnoreReason::UserExcludedApp);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ClipHints;

    #[test]
    fn password_managers_match_case_insensitively() {
        for app in [
            "KeePassXC",
            "org.keepassxc.KeePassXC",
            "Bitwarden",
            "com.bitwarden.desktop",
            "1Password",
            "Seahorse",
            "org.gnome.seahorse.Application",
            "org.gnome.World.Secrets",
        ] {
            assert!(is_password_manager(app), "{app}");
        }
        for app in [
            "firefox",
            "org.mozilla.firefox",
            "",
            "keepassxc-browser-helper",
        ] {
            assert!(!is_password_manager(app), "{app}");
        }
    }

    #[test]
    fn terminals_match_known_wm_classes() {
        for app in [
            "gnome-terminal-server",
            "Gnome-terminal",
            "org.gnome.Terminal",
            "kgx",
            "org.gnome.Console",
            "org.gnome.Ptyxis",
            "kitty",
            "Alacritty",
            "org.wezfurlong.wezterm",
            "foot",
            "com.mitchellh.ghostty",
            "com.gexperts.Tilix",
            "org.kde.konsole",
            "Terminator",
            "XTerm",
            "URxvt",
            "st-256color",
            "Hyper",
            "Tabby",
            "rio",
            "dev.warp.Warp",
        ] {
            assert!(is_terminal(app), "{app}");
        }
        for app in ["firefox", "code", "org.gnome.Nautilus", "steam", ""] {
            assert!(!is_terminal(app), "{app}");
        }
    }

    #[test]
    fn extra_terminals_from_config() {
        let extra = vec!["MyTerm".to_owned()];
        assert!(is_terminal_with("myterm", &extra));
        assert!(!is_terminal_with("other", &extra));
    }

    #[test]
    fn secret_mime_and_hint() {
        assert!(is_secret_mime("application/x-keepass"));
        assert!(is_secret_mime("Application/X-KeePass; charset=utf-8"));
        assert!(!is_secret_mime("text/plain"));
        assert!(is_secret_hint("secret"));
        assert!(is_secret_hint("Secret\0"));
        assert!(!is_secret_hint("public"));
    }

    #[test]
    fn ignore_reason_checks_all_sources() {
        let base = NewClipInput::text("hunter2");
        assert_eq!(ignore_reason(&base, &[]), None);

        let mut hinted = base.clone();
        hinted.hints = ClipHints {
            offered_mime_types: vec![PASSWORD_MANAGER_HINT_MIME.into()],
            password_manager_hint: Some("secret".into()),
        };
        assert_eq!(
            ignore_reason(&hinted, &[]),
            Some(IgnoreReason::PasswordManagerHint)
        );

        let mut secret_mime = base.clone();
        secret_mime.hints.offered_mime_types = vec!["application/x-keepass".into()];
        assert_eq!(
            ignore_reason(&secret_mime, &[]),
            Some(IgnoreReason::SecretMimeType)
        );

        let from_manager = base.clone().with_source_app("KeePassXC");
        assert_eq!(
            ignore_reason(&from_manager, &[]),
            Some(IgnoreReason::PasswordManagerApp)
        );

        let from_user_excluded = base.with_source_app("org.example.Vault");
        assert_eq!(
            ignore_reason(&from_user_excluded, &["vault".to_owned()]),
            Some(IgnoreReason::UserExcludedApp)
        );
    }
}
