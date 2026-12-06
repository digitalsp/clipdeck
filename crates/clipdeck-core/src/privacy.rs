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
    "application/x-nspasteboard-concealed",
    "application/x-nspasteboard-concealed-type",
    "org.nspasteboard.ConcealedType",
    "org.nspasteboard.TransientType",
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
    SensitivePattern,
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

/// テキストが秘密鍵・APIキー・認証情報付きURLなど高確度の機密情報を含むか判定する
pub fn is_sensitive_text(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }
    // PEM 秘密鍵
    if trimmed.contains("-----BEGIN ") && trimmed.contains("PRIVATE KEY-----") {
        return true;
    }
    // 既知のトークン・APIキープレフィックス
    const TOKEN_PREFIXES: &[&str] = &[
        "ghp_",
        "gho_",
        "ghu_",
        "ghs_",
        "ghr_",
        "github_pat_",
        "sk-proj-",
        "sk-ant-",
        "sk_live_",
        "rk_live_",
        "xoxb-",
        "xoxp-",
        "xoxa-",
        "xoxr-",
    ];
    for word in trimmed.split_whitespace() {
        let token = word.trim_matches(|c: char| matches!(c, '"' | '\'' | ',' | ';' | '(' | ')'));
        if TOKEN_PREFIXES
            .iter()
            .any(|p| token.starts_with(p) && token.len() >= p.len() + 16)
        {
            return true;
        }
        // AWS Access Key ID (AKIA / ASIA + 16文字の英大文字・数字)
        if (token.starts_with("AKIA") || token.starts_with("ASIA"))
            && token.len() == 20
            && token.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        {
            return true;
        }
        // Google API Key (AIza + 35文字)
        if token.starts_with("AIza")
            && token.len() == 39
            && token
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return true;
        }
    }
    // 単一行の認証ヘッダ・認証情報付き URL・機密環境変数代入
    if !trimmed.contains('\n') {
        let lower = trimmed.to_ascii_lowercase();
        if (lower.starts_with("authorization: bearer ") || lower.starts_with("authorization: basic "))
            && trimmed.len() >= 28
        {
            return true;
        }
        if has_url_credentials(trimmed) {
            return true;
        }
        if let Some((lhs, rhs)) = trimmed.split_once('=') {
            let key = lhs.trim().trim_start_matches("export ").trim();
            let val = rhs.trim().trim_matches(|c| c == '"' || c == '\'');
            let is_secret_key = !key.is_empty()
                && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                && [
                    "PASSWORD",
                    "PASSWD",
                    "SECRET",
                    "API_KEY",
                    "PRIVATE_KEY",
                    "ACCESS_TOKEN",
                    "AUTH_TOKEN",
                ]
                .iter()
                .any(|s| key.to_ascii_uppercase().ends_with(s));
            if is_secret_key && val.len() >= 6 && !val.starts_with('$') {
                return true;
            }
        }
    }
    false
}

fn has_url_credentials(s: &str) -> bool {
    let Some((scheme, rest)) = s.split_once("://") else {
        return false;
    };
    if !matches!(
        scheme.to_ascii_lowercase().as_str(),
        "http" | "https" | "postgres" | "postgresql" | "mysql" | "redis" | "rediss" | "mongodb" | "mongodb+srv" | "amqp" | "amqps"
    ) {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let Some((userinfo, host)) = authority.rsplit_once('@') else {
        return false;
    };
    if host.is_empty() {
        return false;
    }
    userinfo
        .split_once(':')
        .is_some_and(|(_, pass)| !pass.is_empty())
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
    if input.text.as_deref().is_some_and(is_sensitive_text) {
        return Some(IgnoreReason::SensitivePattern);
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

        let pem = NewClipInput::text("-----BEGIN OPENSSH PRIVATE KEY-----\nabc\n-----END OPENSSH PRIVATE KEY-----");
        assert_eq!(ignore_reason(&pem, &[]), Some(IgnoreReason::SensitivePattern));
    }

    #[test]
    fn sensitive_text_detects_secrets_without_false_positives() {
        for secret in [
            "-----BEGIN RSA PRIVATE KEY-----\nMIIE...\n-----END RSA PRIVATE KEY-----",
            "ghp_1234567890abcdef1234567890abcdef1234",
            "AKIAIOSFODNN7EXAMPLE",
            "sk-proj-1234567890abcdef1234567890",
            "Authorization: Bearer eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9",
            "postgres://admin:s3cr3tpass@db.example.com:5432/app",
            "export API_KEY=my_super_secret_value",
        ] {
            assert!(is_sensitive_text(secret), "should detect: {secret}");
        }
        for safe in [
            "https://github.com/digitalsp/clipdeck",
            "https://example.com/docs?q=password",
            "普通の日本語テキスト",
            "export API_KEY=$API_KEY",
            "let x = 42;",
        ] {
            assert!(!is_sensitive_text(safe), "should not detect: {safe}");
        }
    }
}
