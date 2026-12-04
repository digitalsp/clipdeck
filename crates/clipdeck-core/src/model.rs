//! UI・デーモン・ストア間で共有するデータモデル

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ClipId(pub i64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipKind {
    PlainText,
    RichText,
    Image,
    Url,
    Color,
    Code,
    FileUris,
}

impl ClipKind {
    pub const ALL: [Self; 7] = [
        Self::PlainText,
        Self::RichText,
        Self::Image,
        Self::Url,
        Self::Color,
        Self::Code,
        Self::FileUris,
    ];

    /// DB に保存する値。並び順を変えると既存 DB の意味が変わるため、追加は末尾に限る
    pub const fn to_db(self) -> i64 {
        match self {
            Self::PlainText => 0,
            Self::RichText => 1,
            Self::Image => 2,
            Self::Url => 3,
            Self::Color => 4,
            Self::Code => 5,
            Self::FileUris => 6,
        }
    }

    pub const fn from_db(value: i64) -> Option<Self> {
        Some(match value {
            0 => Self::PlainText,
            1 => Self::RichText,
            2 => Self::Image,
            3 => Self::Url,
            4 => Self::Color,
            5 => Self::Code,
            6 => Self::FileUris,
            _ => return None,
        })
    }

    pub const fn is_textual(self) -> bool {
        !matches!(self, Self::Image)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ColorValue {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl ColorValue {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// `0xRRGGBBAA` 形式へ詰める（DB の INTEGER 列に 1 値で保存するため）
    pub const fn to_u32(self) -> u32 {
        u32::from_be_bytes([self.r, self.g, self.b, self.a])
    }

    pub const fn from_u32(value: u32) -> Self {
        let [r, g, b, a] = value.to_be_bytes();
        Self { r, g, b, a }
    }

    /// `#rrggbb`、不透明でなければ `#rrggbbaa`
    pub fn to_hex(self) -> String {
        if self.a == 255 {
            format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
        } else {
            format!("#{:02x}{:02x}{:02x}{:02x}", self.r, self.g, self.b, self.a)
        }
    }
}

/// UI のリスト表示専用の軽量な要約。本文全体や画像バイトは含まない
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClipSummary {
    pub id: ClipId,
    pub kind: ClipKind,
    pub preview_text: String,
    pub char_count: u32,
    pub line_count: u32,
    pub byte_size: u64,
    pub mime_type: String,
    pub source_app: Option<String>,
    pub color: Option<ColorValue>,
    pub image_width: Option<u32>,
    pub image_height: Option<u32>,
    pub thumb_path: Option<PathBuf>,
    pub pinned: bool,
    /// UNIX エポックからのミリ秒
    pub created_at: i64,
    /// UNIX エポックからのミリ秒
    pub updated_at: i64,
    pub use_count: u32,
}

/// 貼り付け時にだけ読み込む完全なペイロード
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipPayload {
    pub id: ClipId,
    pub kind: ClipKind,
    pub mime_type: String,
    pub text: Option<String>,
    pub html: Option<String>,
    pub data: Option<Vec<u8>>,
}

impl ClipPayload {
    /// 書式なし貼り付けで使うテキスト
    pub fn plain_text(&self) -> Option<&str> {
        self.text.as_deref()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TabKind {
    #[default]
    History,
    Pinned,
    Emoji,
    Kaomoji,
    Symbols,
}

impl TabKind {
    pub const ALL: [Self; 5] = [
        Self::History,
        Self::Pinned,
        Self::Emoji,
        Self::Kaomoji,
        Self::Symbols,
    ];

    pub fn next(self) -> Self {
        cycle(&Self::ALL, self, 1)
    }

    pub fn prev(self) -> Self {
        cycle(&Self::ALL, self, Self::ALL.len() - 1)
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::History => "履歴",
            Self::Pinned => "ピン",
            Self::Emoji => "絵文字",
            Self::Kaomoji => "顔文字",
            Self::Symbols => "記号",
        }
    }

    pub const fn expression_kind(self) -> Option<ExpressionKind> {
        match self {
            Self::Emoji => Some(ExpressionKind::Emoji),
            Self::Kaomoji => Some(ExpressionKind::Kaomoji),
            Self::Symbols => Some(ExpressionKind::Symbol),
            Self::History | Self::Pinned => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FilterKind {
    #[default]
    All,
    Text,
    Image,
    LinkOrCode,
}

impl FilterKind {
    pub const ALL: [Self; 4] = [Self::All, Self::Text, Self::Image, Self::LinkOrCode];

    pub fn next(self) -> Self {
        cycle(&Self::ALL, self, 1)
    }

    /// このフィルタに含まれる種別。`None` は絞り込みなし
    pub const fn kinds(self) -> Option<&'static [ClipKind]> {
        match self {
            Self::All => None,
            Self::Text => Some(&[ClipKind::PlainText, ClipKind::RichText, ClipKind::Color]),
            Self::Image => Some(&[ClipKind::Image]),
            Self::LinkOrCode => Some(&[ClipKind::Url, ClipKind::Code, ClipKind::FileUris]),
        }
    }

    pub fn matches(self, kind: ClipKind) -> bool {
        self.kinds().is_none_or(|kinds| kinds.contains(&kind))
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "すべて",
            Self::Text => "テキスト",
            Self::Image => "画像",
            Self::LinkOrCode => "リンク・コード",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExpressionKind {
    Emoji,
    Kaomoji,
    Symbol,
}

impl ExpressionKind {
    pub const fn to_db(self) -> i64 {
        match self {
            Self::Emoji => 0,
            Self::Kaomoji => 1,
            Self::Symbol => 2,
        }
    }
}

fn cycle<T: Copy + PartialEq>(all: &[T], current: T, step: usize) -> T {
    let index = all.iter().position(|&v| v == current).unwrap_or(0);
    all[(index + step) % all.len()]
}

/// 取り込み時に付随する、コンテンツ以外の情報
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClipHints {
    /// コピー元が提供した全 MIME タイプ
    pub offered_mime_types: Vec<String>,
    /// `x-kde-passwordManagerHint` の値
    pub password_manager_hint: Option<String>,
}

/// クリップボードから取り込む 1 件分の入力
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewClipInput {
    /// 主となる MIME タイプ（画像なら `image/png` など）
    pub mime_type: String,
    pub text: Option<String>,
    pub html: Option<String>,
    pub data: Option<Vec<u8>>,
    /// コピー元ウィンドウの `wm_class` / `app_id`
    pub source_app: Option<String>,
    pub hints: ClipHints,
}

impl NewClipInput {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            mime_type: "text/plain;charset=utf-8".to_owned(),
            text: Some(text.into()),
            ..Self::default()
        }
    }

    pub fn image(mime_type: impl Into<String>, data: Vec<u8>) -> Self {
        Self {
            mime_type: mime_type.into(),
            data: Some(data),
            ..Self::default()
        }
    }

    pub fn with_source_app(mut self, app: impl Into<String>) -> Self {
        self.source_app = Some(app.into());
        self
    }

    pub fn is_image(&self) -> bool {
        self.data.is_some() && is_image_mime(&self.mime_type)
    }
}

pub fn is_image_mime(mime: &str) -> bool {
    mime.get(..6)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("image/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_kind_db_round_trip() {
        for kind in ClipKind::ALL {
            assert_eq!(ClipKind::from_db(kind.to_db()), Some(kind));
        }
        assert_eq!(ClipKind::from_db(99), None);
    }

    #[test]
    fn color_value_packs_and_formats() {
        let color = ColorValue::rgba(0x12, 0x34, 0x56, 0x78);
        assert_eq!(ColorValue::from_u32(color.to_u32()), color);
        assert_eq!(color.to_hex(), "#12345678");
        assert_eq!(ColorValue::rgb(255, 0, 16).to_hex(), "#ff0010");
    }

    #[test]
    fn tabs_cycle_in_both_directions() {
        assert_eq!(TabKind::History.next(), TabKind::Pinned);
        assert_eq!(TabKind::Symbols.next(), TabKind::History);
        assert_eq!(TabKind::History.prev(), TabKind::Symbols);
        assert_eq!(
            TabKind::Emoji.expression_kind(),
            Some(ExpressionKind::Emoji)
        );
        assert_eq!(TabKind::Pinned.expression_kind(), None);
    }

    #[test]
    fn filters_cycle_and_match_kinds() {
        assert_eq!(FilterKind::LinkOrCode.next(), FilterKind::All);
        assert!(FilterKind::All.matches(ClipKind::Image));
        assert!(FilterKind::Text.matches(ClipKind::RichText));
        assert!(!FilterKind::Text.matches(ClipKind::Image));
        assert!(FilterKind::LinkOrCode.matches(ClipKind::Code));
        assert!(FilterKind::LinkOrCode.matches(ClipKind::Url));
        assert!(!FilterKind::Image.matches(ClipKind::Url));
    }

    #[test]
    fn image_mime_detection_is_case_insensitive() {
        assert!(is_image_mime("image/png"));
        assert!(is_image_mime("IMAGE/JPEG"));
        assert!(!is_image_mime("text/plain"));
        assert!(!is_image_mime("img"));
        assert!(NewClipInput::image("image/png", vec![1]).is_image());
        assert!(!NewClipInput::text("x").is_image());
    }

    #[test]
    fn summary_serializes_with_snake_case_kind() {
        let json = serde_json::to_string(&ClipKind::FileUris).unwrap();
        assert_eq!(json, "\"file_uris\"");
    }
}
