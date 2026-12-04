//! 表示用の文字列整形

use clipdeck_core::classify;
use clipdeck_core::model::{ClipKind, ClipSummary};

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

/// `たった今`、`3分前`、`2時間前`、`昨日` のような相対時刻
pub fn relative_time(now_ms: i64, at_ms: i64) -> String {
    let elapsed = now_ms.saturating_sub(at_ms).max(0);
    if elapsed < MINUTE {
        "たった今".to_owned()
    } else if elapsed < HOUR {
        format!("{}分前", elapsed / MINUTE)
    } else if elapsed < DAY {
        format!("{}時間前", elapsed / HOUR)
    } else if elapsed < 2 * DAY {
        "昨日".to_owned()
    } else if elapsed < 7 * DAY {
        format!("{}日前", elapsed / DAY)
    } else if elapsed < 30 * DAY {
        format!("{}週間前", elapsed / (7 * DAY))
    } else if elapsed < 365 * DAY {
        format!("{}か月前", elapsed / (30 * DAY))
    } else {
        format!("{}年前", elapsed / (365 * DAY))
    }
}

/// `org.mozilla.firefox` や `firefox` を `Firefox` のように表示する
pub fn display_app_name(app: &str) -> Option<String> {
    let name = app.trim();
    let last = name.rsplit('.').next().unwrap_or(name).trim();
    if last.is_empty() {
        return None;
    }
    let mut chars = last.chars();
    let first = chars.next()?;
    Some(first.to_uppercase().chain(chars).collect())
}

/// `142 KB` のような容量表記
pub fn format_bytes(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = KB * 1024;
    if bytes < KB {
        format!("{bytes} B")
    } else if bytes < MB {
        format!("{} KB", (bytes + KB / 2) / KB)
    } else {
        format!("{:.1} MB", bytes as f64 / MB as f64)
    }
}

/// カード下部に出す規模（文字数・行数・形式）
pub fn size_label(item: &ClipSummary) -> String {
    match item.kind {
        ClipKind::Image => match (item.image_width, item.image_height) {
            (Some(w), Some(h)) => format!("{w}×{h}"),
            _ => format_bytes(item.byte_size),
        },
        ClipKind::FileUris => {
            let count = classify::file_uri_names(&item.preview_text).len().max(1);
            format!("{count}個のファイル")
        }
        ClipKind::Color => "カラー".to_owned(),
        ClipKind::Url => "リンク".to_owned(),
        ClipKind::PlainText | ClipKind::RichText | ClipKind::Code => {
            if item.line_count > 1 {
                format!("{}行 · {}文字", item.line_count, item.char_count)
            } else {
                format!("{}文字", item.char_count)
            }
        }
    }
}

/// 1 文字の表示幅（em）の概算
fn char_width_em(c: char) -> f32 {
    match c {
        '\t' => 2.0,
        ' '..='~' => 0.56,
        '\u{1100}'..='\u{115F}'
        | '\u{2E80}'..='\u{A4CF}'
        | '\u{AC00}'..='\u{D7A3}'
        | '\u{F900}'..='\u{FAFF}'
        | '\u{FE30}'..='\u{FE4F}'
        | '\u{FF00}'..='\u{FF60}'
        | '\u{FFE0}'..='\u{FFE6}' => 1.0,
        '\u{1F300}'..='\u{1FAFF}' => 1.2,
        _ => 0.6,
    }
}

/// 折り返し後の行数を見積もる
///
/// カードの高さはスクロール位置の計算に全件分必要になる。全件をシェーピングせずに済むよう、
/// 文字種ごとの平均幅から行数を見積もり、描画時はこの行数を上限に省略記号で切り詰める
pub fn estimate_wrapped_lines(text: &str, width_em: f32, max_lines: u32) -> u32 {
    let width_em = width_em.max(1.0);
    let mut total = 0u32;
    for line in text.lines() {
        let em: f32 = line.chars().map(char_width_em).sum();
        let visual = (em / width_em).ceil().max(1.0) as u32;
        total = total.saturating_add(visual);
        if total >= max_lines {
            return max_lines;
        }
    }
    total.clamp(1, max_lines.max(1))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use clipdeck_core::model::ClipId;

    use super::*;

    fn summary(kind: ClipKind, preview: &str) -> ClipSummary {
        ClipSummary {
            id: ClipId(1),
            kind,
            preview_text: preview.into(),
            char_count: 12,
            line_count: 1,
            byte_size: 145_408,
            mime_type: "text/plain".into(),
            source_app: None,
            color: None,
            image_width: None,
            image_height: None,
            thumb_path: None::<PathBuf>,
            pinned: false,
            created_at: 0,
            updated_at: 0,
            use_count: 1,
        }
    }

    #[test]
    fn relative_time_uses_natural_japanese_units() {
        let now = 1_000 * DAY;
        assert_eq!(relative_time(now, now - 5_000), "たった今");
        assert_eq!(relative_time(now, now + 5_000), "たった今");
        assert_eq!(relative_time(now, now - 3 * MINUTE), "3分前");
        assert_eq!(relative_time(now, now - 2 * HOUR - 10), "2時間前");
        assert_eq!(relative_time(now, now - 30 * HOUR), "昨日");
        assert_eq!(relative_time(now, now - 3 * DAY), "3日前");
        assert_eq!(relative_time(now, now - 15 * DAY), "2週間前");
        assert_eq!(relative_time(now, now - 90 * DAY), "3か月前");
        assert_eq!(relative_time(now, now - 800 * DAY), "2年前");
    }

    #[test]
    fn app_names_are_shortened_and_capitalized() {
        assert_eq!(
            display_app_name("org.mozilla.firefox").as_deref(),
            Some("Firefox")
        );
        assert_eq!(display_app_name("kitty").as_deref(), Some("Kitty"));
        assert_eq!(display_app_name("  "), None);
        assert_eq!(display_app_name("app."), None);
    }

    #[test]
    fn byte_sizes_are_rounded() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(145_408), "142 KB");
        assert_eq!(format_bytes(3 * 1024 * 1024 + 300_000), "3.3 MB");
    }

    #[test]
    fn size_labels_describe_each_kind() {
        let mut text = summary(ClipKind::PlainText, "hello");
        assert_eq!(size_label(&text), "12文字");
        text.line_count = 3;
        assert_eq!(size_label(&text), "3行 · 12文字");

        let mut image = summary(ClipKind::Image, "");
        assert_eq!(size_label(&image), "142 KB");
        image.image_width = Some(1920);
        image.image_height = Some(1080);
        assert_eq!(size_label(&image), "1920×1080");

        let files = summary(ClipKind::FileUris, "file:///tmp/a.txt\nfile:///tmp/b.txt");
        assert_eq!(size_label(&files), "2個のファイル");
        assert_eq!(size_label(&summary(ClipKind::Url, "https://a")), "リンク");
    }

    #[test]
    fn wrapped_line_estimate_is_bounded() {
        assert_eq!(estimate_wrapped_lines("short", 30.0, 3), 1);
        assert_eq!(estimate_wrapped_lines("", 30.0, 3), 1);
        assert_eq!(estimate_wrapped_lines("a\nb", 30.0, 3), 2);
        let long_cjk = "あ".repeat(70);
        assert_eq!(estimate_wrapped_lines(&long_cjk, 30.0, 3), 3);
        assert_eq!(estimate_wrapped_lines(&"あ".repeat(45), 30.0, 3), 2);
        assert_eq!(estimate_wrapped_lines("a\nb\nc\nd\ne", 30.0, 3), 3);
    }
}
