//! 配色とシステムのカラースキーム判定

use clipdeck_core::config::Theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const fn hex(rgb: u32) -> Self {
        Self::hexa(rgb, 255)
    }

    pub const fn hexa(rgb: u32, a: u8) -> Self {
        let [_, r, g, b] = rgb.to_be_bytes();
        Self { r, g, b, a }
    }

    pub const fn with_alpha(self, a: u8) -> Self {
        Self { a, ..self }
    }

    /// 不透明度を掛け合わせる
    pub fn fade(self, factor: f32) -> Self {
        let a = (f32::from(self.a) * factor.clamp(0.0, 1.0)).round() as u8;
        self.with_alpha(a)
    }

    pub fn to_skia(self) -> tiny_skia::Color {
        tiny_skia::Color::from_rgba8(self.r, self.g, self.b, self.a)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub dark: bool,
    pub body: Rgba,
    pub body_border: Rgba,
    pub shadow: Rgba,
    pub card: Rgba,
    pub card_border: Rgba,
    pub card_hover: Rgba,
    pub card_selected: Rgba,
    pub accent: Rgba,
    pub accent_border: Rgba,
    pub accent_text: Rgba,
    pub text: Rgba,
    pub text_secondary: Rgba,
    pub text_muted: Rgba,
    pub pin: Rgba,
    pub danger: Rgba,
    pub paused: Rgba,
    pub paused_bg: Rgba,
    pub code_bg: Rgba,
    pub field: Rgba,
    pub field_border: Rgba,
    pub segment: Rgba,
    pub segment_active: Rgba,
    pub pill: Rgba,
    pub button_hover: Rgba,
    pub scrollbar: Rgba,
    pub divider: Rgba,
    pub image_badge: Rgba,
}

impl Palette {
    pub const DARK: Self = Self {
        dark: true,
        body: Rgba::hexa(0x18_19_20, 248),
        body_border: Rgba::hexa(0xFF_FF_FF, 32),
        shadow: Rgba::hexa(0x00_00_00, 120),
        card: Rgba::hex(0x21_23_2C),
        card_border: Rgba::hexa(0xFF_FF_FF, 12),
        card_hover: Rgba::hex(0x27_2A_35),
        card_selected: Rgba::hex(0x28_30_44),
        accent: Rgba::hex(0x6B_A1_FF),
        accent_border: Rgba::hexa(0x6B_A1_FF, 175),
        accent_text: Rgba::hex(0x0B_10_1B),
        text: Rgba::hex(0xF3_F5_FA),
        text_secondary: Rgba::hex(0xB2_BA_CE),
        text_muted: Rgba::hex(0x8E_96_AD),
        pin: Rgba::hex(0xF2_B8_4B),
        danger: Rgba::hex(0xF2_74_74),
        paused: Rgba::hex(0xF6_B2_3C),
        paused_bg: Rgba::hexa(0xF6_B2_3C, 34),
        code_bg: Rgba::hex(0x14_16_1D),
        field: Rgba::hex(0x12_13_19),
        field_border: Rgba::hexa(0xFF_FF_FF, 28),
        segment: Rgba::hex(0x12_13_19),
        segment_active: Rgba::hex(0x2A_2E_3B),
        pill: Rgba::hexa(0xFF_FF_FF, 20),
        button_hover: Rgba::hexa(0xFF_FF_FF, 26),
        scrollbar: Rgba::hexa(0xFF_FF_FF, 76),
        divider: Rgba::hexa(0xFF_FF_FF, 20),
        image_badge: Rgba::hexa(0x0B_0C_10, 210),
    };

    pub const LIGHT: Self = Self {
        dark: false,
        body: Rgba::hexa(0xF6_F7_FB, 250),
        body_border: Rgba::hexa(0x10_18_30, 34),
        shadow: Rgba::hexa(0x10_18_30, 64),
        card: Rgba::hex(0xFF_FF_FF),
        card_border: Rgba::hexa(0x10_18_30, 18),
        card_hover: Rgba::hex(0xF1_F4_FA),
        card_selected: Rgba::hex(0xEB_F2_FF),
        accent: Rgba::hex(0x25_63_EB),
        accent_border: Rgba::hexa(0x25_63_EB, 165),
        accent_text: Rgba::hex(0xFF_FF_FF),
        text: Rgba::hex(0x17_1B_26),
        text_secondary: Rgba::hex(0x47_4E_61),
        text_muted: Rgba::hex(0x5C_64_78),
        pin: Rgba::hex(0xC7_84_0C),
        danger: Rgba::hex(0xCC_33_33),
        paused: Rgba::hex(0xB8_6E_00),
        paused_bg: Rgba::hexa(0xF5_9E_0B, 34),
        code_bg: Rgba::hex(0xF0_F2_F8),
        field: Rgba::hex(0xFF_FF_FF),
        field_border: Rgba::hexa(0x10_18_30, 34),
        segment: Rgba::hex(0xE8_EB_F3),
        segment_active: Rgba::hex(0xFF_FF_FF),
        pill: Rgba::hexa(0x10_18_30, 16),
        button_hover: Rgba::hexa(0x10_18_30, 18),
        scrollbar: Rgba::hexa(0x10_18_30, 74),
        divider: Rgba::hexa(0x10_18_30, 22),
        image_badge: Rgba::hexa(0x0B_0C_10, 185),
    };

    pub const fn for_dark(dark: bool) -> Self {
        if dark { Self::DARK } else { Self::LIGHT }
    }
}

/// 設定値とシステムの判定結果から、ダークテーマを使うかを決める
pub fn resolve_dark(theme: Theme, system_dark: Option<bool>) -> bool {
    match theme {
        Theme::Dark => true,
        Theme::Light => false,
        Theme::System => system_dark.unwrap_or(true),
    }
}

/// `gsettings get org.gnome.desktop.interface color-scheme` の出力を解釈する
pub fn parse_color_scheme(output: &str) -> Option<bool> {
    let value = output.trim().trim_matches('\'');
    match value {
        "prefer-dark" => Some(true),
        "default" | "prefer-light" => Some(false),
        _ => None,
    }
}

/// GNOME のカラースキームを問い合わせる。判定できなければ `None`
pub fn query_system_dark() -> Option<bool> {
    let output = std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "color-scheme"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_color_scheme(&String::from_utf8_lossy(&output.stdout))
}

pub struct ThemeMonitor(std::process::Child);
impl ThemeMonitor {
    pub fn start(proxy: winit::event_loop::EventLoopProxy<crate::UiCommand>) -> Option<Self> {
        use std::{
            io::{BufRead, BufReader},
            process::{Command, Stdio},
        };
        let mut child = Command::new("gsettings")
            .args(["monitor", "org.gnome.desktop.interface", "color-scheme"])
            .stdout(Stdio::piped())
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let stdout = child.stdout.take()?;
        std::thread::spawn(move || {
            let send = |dark| {
                proxy
                    .send_event(crate::UiCommand::Internal(crate::InternalEvent(
                        crate::app::Internal::SystemTheme(dark),
                    )))
                    .is_ok()
            };
            if let Some(dark) = query_system_dark() {
                send(dark);
            }
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Some(dark) = line
                    .split_once(':')
                    .and_then(|(_, s)| parse_color_scheme(s))
                {
                    if !send(dark) {
                        break;
                    }
                }
            }
        });
        Some(Self(child))
    }
}
impl Drop for ThemeMonitor {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_gsettings_output() {
        assert_eq!(parse_color_scheme("'prefer-dark'\n"), Some(true));
        assert_eq!(parse_color_scheme("'default'\n"), Some(false));
        assert_eq!(parse_color_scheme("'prefer-light'"), Some(false));
        assert_eq!(parse_color_scheme("No such schema"), None);
    }

    #[test]
    fn explicit_theme_overrides_system() {
        assert!(resolve_dark(Theme::Dark, Some(false)));
        assert!(!resolve_dark(Theme::Light, Some(true)));
        assert!(resolve_dark(Theme::System, Some(true)));
        assert!(!resolve_dark(Theme::System, Some(false)));
        assert!(resolve_dark(Theme::System, None));
    }

    #[test]
    fn hex_colors_unpack_channels() {
        assert_eq!(
            Rgba::hex(0x64_9B_FF),
            Rgba {
                r: 0x64,
                g: 0x9B,
                b: 0xFF,
                a: 255
            }
        );
        assert_eq!(Rgba::hex(0x10_20_30).fade(0.5).a, 128);
    }
}
