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
        body_border: Rgba::hexa(0xFF_FF_FF, 26),
        shadow: Rgba::hexa(0x00_00_00, 110),
        card: Rgba::hex(0x21_23_2C),
        card_hover: Rgba::hex(0x28_2B_36),
        card_selected: Rgba::hex(0x2A_30_42),
        accent: Rgba::hex(0x64_9B_FF),
        accent_border: Rgba::hexa(0x64_9B_FF, 140),
        accent_text: Rgba::hex(0x0E_12_1C),
        text: Rgba::hex(0xF3_F5_FA),
        text_secondary: Rgba::hex(0xA1_A8_BC),
        text_muted: Rgba::hex(0x6E_75_8A),
        pin: Rgba::hex(0xF2_B8_4B),
        danger: Rgba::hex(0xF0_6A_6A),
        paused: Rgba::hex(0xF5_A6_23),
        code_bg: Rgba::hex(0x14_16_1D),
        field: Rgba::hex(0x11_12_18),
        field_border: Rgba::hexa(0xFF_FF_FF, 20),
        segment: Rgba::hex(0x11_12_18),
        segment_active: Rgba::hex(0x2A_2D_3A),
        pill: Rgba::hexa(0xFF_FF_FF, 18),
        button_hover: Rgba::hexa(0xFF_FF_FF, 22),
        scrollbar: Rgba::hexa(0xFF_FF_FF, 70),
        divider: Rgba::hexa(0xFF_FF_FF, 16),
        image_badge: Rgba::hexa(0x0B_0C_10, 200),
    };

    pub const LIGHT: Self = Self {
        dark: false,
        body: Rgba::hexa(0xF7_F8_FC, 250),
        body_border: Rgba::hexa(0x10_18_30, 30),
        shadow: Rgba::hexa(0x10_18_30, 60),
        card: Rgba::hex(0xFF_FF_FF),
        card_hover: Rgba::hex(0xF2_F4_FA),
        card_selected: Rgba::hex(0xEE_F4_FF),
        accent: Rgba::hex(0x3B_7A_F5),
        accent_border: Rgba::hexa(0x3B_7A_F5, 140),
        accent_text: Rgba::hex(0xFF_FF_FF),
        text: Rgba::hex(0x1A_1D_26),
        text_secondary: Rgba::hex(0x52_59_6B),
        text_muted: Rgba::hex(0x8A_90_A2),
        pin: Rgba::hex(0xD9_96_14),
        danger: Rgba::hex(0xD9_43_43),
        paused: Rgba::hex(0xD9_8A_0B),
        code_bg: Rgba::hex(0xF0_F2_F7),
        field: Rgba::hex(0xFF_FF_FF),
        field_border: Rgba::hexa(0x10_18_30, 28),
        segment: Rgba::hex(0xEA_EC_F3),
        segment_active: Rgba::hex(0xFF_FF_FF),
        pill: Rgba::hexa(0x10_18_30, 14),
        button_hover: Rgba::hexa(0x10_18_30, 16),
        scrollbar: Rgba::hexa(0x10_18_30, 70),
        divider: Rgba::hexa(0x10_18_30, 18),
        image_badge: Rgba::hexa(0x0B_0C_10, 170),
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
