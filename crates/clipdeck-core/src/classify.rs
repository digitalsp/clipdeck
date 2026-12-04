//! クリップボード内容の種別判定とプレビュー生成
//!
//! 取り込みのたびに呼ばれるため、判定はすべて入力の借用だけで行い、ヒープ確保はプレビュー文字列に限る

use crate::model::{ClipKind, ColorValue, NewClipInput};

pub const PREVIEW_MAX_CHARS: usize = 240;
pub const PREVIEW_MAX_LINES: usize = 3;

/// 種別判定の結果
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Classification {
    pub kind: ClipKind,
    pub color: Option<ColorValue>,
}

pub fn classify(input: &NewClipInput) -> Classification {
    let plain = |kind| Classification { kind, color: None };
    if input.is_image() {
        return plain(ClipKind::Image);
    }
    let Some(text) = input.text.as_deref() else {
        return plain(ClipKind::PlainText);
    };
    if input.mime_type.eq_ignore_ascii_case("text/uri-list") || is_file_uri_list(text) {
        return plain(ClipKind::FileUris);
    }
    if let Some(color) = parse_color(text) {
        return Classification {
            kind: ClipKind::Color,
            color: Some(color),
        };
    }
    if is_single_url(text) {
        return plain(ClipKind::Url);
    }
    if input
        .html
        .as_deref()
        .is_some_and(|html| !html.trim().is_empty())
    {
        return plain(ClipKind::RichText);
    }
    if looks_like_code(text) {
        return plain(ClipKind::Code);
    }
    plain(ClipKind::PlainText)
}

// ---------------------------------------------------------------------------
// カラーコード
// ---------------------------------------------------------------------------

/// CSS 形式のカラーコードを解析する。前後の空白以外の余分な文字を含む場合は `None`
pub fn parse_color(text: &str) -> Option<ColorValue> {
    let s = text.trim();
    if s.len() > 64 {
        return None;
    }
    if let Some(hex) = s.strip_prefix('#') {
        return parse_hex_color(hex);
    }
    let open = s.find('(')?;
    let args = s[open + 1..].strip_suffix(')')?;
    let name = s[..open].trim_end();
    if name.eq_ignore_ascii_case("rgb") || name.eq_ignore_ascii_case("rgba") {
        parse_rgb_args(args)
    } else if name.eq_ignore_ascii_case("hsl") || name.eq_ignore_ascii_case("hsla") {
        parse_hsl_args(args)
    } else {
        None
    }
}

fn parse_hex_color(hex: &str) -> Option<ColorValue> {
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let nibble = |i: usize| hex_value(hex.as_bytes()[i]);
    let short = |i: usize| nibble(i) * 17;
    let byte = |i: usize| nibble(i * 2) * 16 + nibble(i * 2 + 1);
    match hex.len() {
        3 => Some(ColorValue::rgb(short(0), short(1), short(2))),
        4 => Some(ColorValue::rgba(short(0), short(1), short(2), short(3))),
        6 => Some(ColorValue::rgb(byte(0), byte(1), byte(2))),
        8 => Some(ColorValue::rgba(byte(0), byte(1), byte(2), byte(3))),
        _ => None,
    }
}

const fn hex_value(b: u8) -> u8 {
    match b {
        b'0'..=b'9' => b - b'0',
        b'a'..=b'f' => b - b'a' + 10,
        b'A'..=b'F' => b - b'A' + 10,
        _ => 0,
    }
}

/// 関数形式の引数を最大 4 個に分割する
///
/// `rgb(1, 2, 3)` のカンマ区切りと `rgb(1 2 3 / 50%)` の空白区切りの両方を受け付ける
fn split_args(args: &str) -> Option<([&str; 4], usize)> {
    let mut out = [""; 4];
    let mut count = 0;
    let (body, alpha) = match args.split_once('/') {
        Some((body, alpha)) => (body, Some(alpha.trim())),
        None => (args, None),
    };
    let comma_separated = body.contains(',');
    if comma_separated && alpha.is_some() {
        return None;
    }
    let parts: &mut dyn Iterator<Item = &str> = if comma_separated {
        &mut body.split(',').map(str::trim)
    } else {
        &mut body.split_ascii_whitespace()
    };
    for part in parts {
        if part.is_empty() || count == 4 {
            return None;
        }
        out[count] = part;
        count += 1;
    }
    if let Some(alpha) = alpha {
        if count != 3 || alpha.is_empty() {
            return None;
        }
        out[3] = alpha;
        count = 4;
    }
    Some((out, count))
}

fn parse_number(s: &str) -> Option<f64> {
    if s.is_empty()
        || !s
            .bytes()
            .all(|b| b.is_ascii_digit() || b == b'.' || b == b'-' || b == b'+')
    {
        return None;
    }
    let value: f64 = s.parse().ok()?;
    value.is_finite().then_some(value)
}

/// 0〜255 の整数または 0%〜100% を 0〜255 に変換する
fn parse_channel(s: &str) -> Option<u8> {
    let value = if let Some(pct) = s.strip_suffix('%') {
        let pct = parse_number(pct)?;
        if !(0.0..=100.0).contains(&pct) {
            return None;
        }
        pct / 100.0 * 255.0
    } else {
        let value = parse_number(s)?;
        if !(0.0..=255.0).contains(&value) {
            return None;
        }
        value
    };
    Some(value.round() as u8)
}

/// 0〜1 の小数または 0%〜100% を 0〜255 に変換する
fn parse_alpha(s: &str) -> Option<u8> {
    let unit = if let Some(pct) = s.strip_suffix('%') {
        parse_number(pct)? / 100.0
    } else {
        parse_number(s)?
    };
    if !(0.0..=1.0).contains(&unit) {
        return None;
    }
    Some((unit * 255.0).round() as u8)
}

fn parse_percent(s: &str) -> Option<f64> {
    let value = parse_number(s.strip_suffix('%')?)?;
    (0.0..=100.0).contains(&value).then_some(value / 100.0)
}

fn parse_hue(s: &str) -> Option<f64> {
    let s = s.strip_suffix("deg").unwrap_or(s);
    Some(parse_number(s)?.rem_euclid(360.0))
}

fn parse_rgb_args(args: &str) -> Option<ColorValue> {
    let (parts, count) = split_args(args)?;
    if !(3..=4).contains(&count) {
        return None;
    }
    let alpha = if count == 4 {
        parse_alpha(parts[3])?
    } else {
        255
    };
    Some(ColorValue::rgba(
        parse_channel(parts[0])?,
        parse_channel(parts[1])?,
        parse_channel(parts[2])?,
        alpha,
    ))
}

fn parse_hsl_args(args: &str) -> Option<ColorValue> {
    let (parts, count) = split_args(args)?;
    if !(3..=4).contains(&count) {
        return None;
    }
    let h = parse_hue(parts[0])?;
    let s = parse_percent(parts[1])?;
    let l = parse_percent(parts[2])?;
    let alpha = if count == 4 {
        parse_alpha(parts[3])?
    } else {
        255
    };
    let (r, g, b) = hsl_to_rgb(h, s, l);
    Some(ColorValue::rgba(r, g, b, alpha))
}

/// CSS Color Module Level 4 の `hslToRgb` と同じ計算
fn hsl_to_rgb(h: f64, s: f64, l: f64) -> (u8, u8, u8) {
    let a = s * l.min(1.0 - l);
    let f = |n: f64| {
        let k = (n + h / 30.0) % 12.0;
        let v = l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0);
        (v * 255.0).round().clamp(0.0, 255.0) as u8
    };
    (f(0.0), f(8.0), f(4.0))
}

// ---------------------------------------------------------------------------
// URL / ファイル URI
// ---------------------------------------------------------------------------

fn strip_prefix_ignore_case<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &s[prefix.len()..])
}

/// 空白を含まない単一の `http(s)://` URL かどうか
pub fn is_single_url(text: &str) -> bool {
    let s = text.trim();
    !s.chars().any(char::is_whitespace) && url_host(s).is_some()
}

/// URL のホスト部（ユーザー情報・ポート除く）
fn url_host(url: &str) -> Option<&str> {
    let rest = strip_prefix_ignore_case(url, "https://")
        .or_else(|| strip_prefix_ignore_case(url, "http://"))?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = if host_port.starts_with('[') {
        // IPv6 リテラルはコロンを含むため、角括弧の終端までをホストとする
        &host_port[..=host_port.find(']')?]
    } else {
        host_port.split(':').next().unwrap_or_default()
    };
    let valid = !host.is_empty()
        && host
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | '[' | ']' | ':'));
    valid.then_some(host)
}

/// URL のドメイン（先頭の `www.` を除く）。UI のドメインバッジ用
pub fn url_domain(text: &str) -> Option<&str> {
    let host = url_host(text.trim())?;
    Some(strip_prefix_ignore_case(host, "www.").unwrap_or(host))
}

fn uri_list_lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
}

/// `text/uri-list` 形式で、コメント以外の全行が `file://` URI であるか
pub fn is_file_uri_list(text: &str) -> bool {
    let mut any = false;
    for line in uri_list_lines(text) {
        if strip_prefix_ignore_case(line, "file://").is_none() {
            return false;
        }
        any = true;
    }
    any
}

/// URI リストに含まれるファイル名（パーセントデコード済み）の一覧
pub fn file_uri_names(text: &str) -> Vec<String> {
    uri_list_lines(text)
        .filter_map(|line| strip_prefix_ignore_case(line, "file://"))
        .map(|path| {
            let name = path
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .unwrap_or(path);
            percent_decode(name)
        })
        .collect()
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && bytes[i + 1].is_ascii_hexdigit()
            && bytes[i + 2].is_ascii_hexdigit()
        {
            out.push(hex_value(bytes[i + 1]) * 16 + hex_value(bytes[i + 2]));
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ---------------------------------------------------------------------------
// コード断片
// ---------------------------------------------------------------------------

const CODE_KEYWORDS: &[&str] = &[
    "fn ", "let ", "const ", "var ", "def ", "class ", "import ", "from ", "return", "function",
    "#include", "pub ", "impl ", "struct ", "enum ", "if (", "for (", "while (", "elif ", "else",
    "public ", "private ", "async ", "await ", "SELECT ", "package ", "func ", "echo ", "export ",
];

const CODE_TOKENS: &[&str] = &[
    "=>", "->", "::", "==", "!=", "&&", "||", "</", "/>", "();", "{}", "+=", ":=", "#!",
];

fn line_has_code_signal(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return false;
    }
    let last = trimmed.as_bytes()[trimmed.len() - 1];
    if matches!(last, b';' | b'{' | b'}' | b'(' | b')' | b'[' | b']' | b',') && trimmed.is_ascii() {
        return true;
    }
    if trimmed.starts_with("//")
        || trimmed.starts_with("/*")
        || trimmed.starts_with("# ") && last == b':'
    {
        return true;
    }
    if last == b':'
        && trimmed.is_ascii()
        && CODE_KEYWORDS
            .iter()
            .any(|k| trimmed.starts_with(k.trim_end()))
    {
        return true;
    }
    CODE_KEYWORDS.iter().any(|k| trimmed.starts_with(k))
        || CODE_TOKENS.iter().any(|t| trimmed.contains(t))
}

/// 複数行で、インデントや構文トークンを含む行が十分に多ければコードとみなす
pub fn looks_like_code(text: &str) -> bool {
    let mut lines = 0usize;
    let mut signal = 0usize;
    let mut indented = 0usize;
    let mut brackets = 0usize;
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        lines += 1;
        if line.starts_with("  ") || line.starts_with('\t') {
            indented += 1;
        }
        if line_has_code_signal(line) {
            signal += 1;
        }
        brackets += line
            .bytes()
            .filter(|b| matches!(b, b'{' | b'}' | b'(' | b')' | b';'))
            .count();
    }
    if lines < 2 {
        return false;
    }
    let structured = indented > 0 || brackets >= 2;
    structured && signal * 2 >= lines
}

// ---------------------------------------------------------------------------
// プレビュー・統計
// ---------------------------------------------------------------------------

/// UI 表示用のプレビュー文字列を作る
///
/// 行内の連続空白を 1 個にまとめ、空行を除いた先頭 3 行までを保持する
///
/// 上限を超えた場合は末尾を `…` にし、ellipsis を含めて最大 240 文字に収める
pub fn make_preview(text: &str) -> String {
    let mut out = String::with_capacity(text.len().min(PREVIEW_MAX_CHARS * 4));
    let mut chars = 0usize;
    let mut lines = 0usize;
    let mut truncated = false;

    'outer: for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if lines == PREVIEW_MAX_LINES || chars >= PREVIEW_MAX_CHARS {
            truncated = true;
            break;
        }
        if lines > 0 {
            out.push('\n');
            chars += 1;
        }
        lines += 1;
        let mut pending_space = false;
        for c in line.chars() {
            if c.is_whitespace() {
                pending_space = true;
                continue;
            }
            let needed = 1 + usize::from(pending_space);
            if chars + needed > PREVIEW_MAX_CHARS {
                truncated = true;
                break 'outer;
            }
            if pending_space {
                out.push(' ');
                pending_space = false;
            }
            out.push(sanitize_control(c));
            chars += needed;
        }
    }
    if truncated {
        if chars >= PREVIEW_MAX_CHARS {
            out.pop();
        }
        while out.ends_with([' ', '\n']) {
            out.pop();
        }
        out.push('…');
    }
    out
}

/// 制御文字は描画できないため置換文字にする
fn sanitize_control(c: char) -> char {
    if c.is_control() { '\u{FFFD}' } else { c }
}

/// 文字数と行数（最低 1 行）
pub fn text_stats(text: &str) -> (u32, u32) {
    let chars = text.chars().count();
    let lines = text.lines().count().max(1);
    (
        u32::try_from(chars).unwrap_or(u32::MAX),
        u32::try_from(lines).unwrap_or(u32::MAX),
    )
}

/// HTML 断片から検索・書式なし貼り付け用のプレーンテキストを抽出する
///
/// 外部の HTML パーサクレートに依存せずビルドとバイナリを軽量に保つため最小限の走査で処理する
pub fn strip_html_to_plain_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len().min(4096));
    let bytes = html.as_bytes();
    let mut i = 0;
    let mut skip_tag: Option<&'static [u8]> = None;

    while i < bytes.len() {
        if let Some(end_tag) = skip_tag {
            if bytes[i] == b'<'
                && bytes.get(i + 1) == Some(&b'/')
                && bytes
                    .get(i + 2..i + 2 + end_tag.len())
                    .is_some_and(|s| s.eq_ignore_ascii_case(end_tag))
            {
                if let Some(rel) = bytes[i..].iter().position(|&b| b == b'>') {
                    i += rel + 1;
                    skip_tag = None;
                    continue;
                }
            }
            i += 1;
            continue;
        }

        if bytes[i] == b'<' {
            let Some(rel_end) = bytes[i..].iter().position(|&b| b == b'>') else {
                break;
            };
            let tag_raw = &html[i + 1..i + rel_end];
            let trimmed = tag_raw.trim();
            let is_closing = trimmed.starts_with('/');
            let name_src = trimmed.trim_start_matches('/').trim_start();
            let name_len = name_src
                .bytes()
                .position(|b| b.is_ascii_whitespace() || b == b'/')
                .unwrap_or(name_src.len());
            let name = &name_src[..name_len];
            if !is_closing {
                if name.eq_ignore_ascii_case("script") {
                    skip_tag = Some(b"script");
                } else if name.eq_ignore_ascii_case("style") {
                    skip_tag = Some(b"style");
                } else if name.eq_ignore_ascii_case("br") {
                    out.push('\n');
                }
            } else if matches_block_tag(name) && !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            i += rel_end + 1;
            continue;
        }

        if bytes[i] == b'&' {
            if let Some(rel_semi) = bytes[i..bytes.len().min(i + 16)]
                .iter()
                .position(|&b| b == b';')
            {
                let entity = &html[i + 1..i + rel_semi];
                if let Some(decoded) = decode_html_entity(entity) {
                    out.push(decoded);
                    i += rel_semi + 1;
                    continue;
                }
            }
        }

        let Some(ch) = html[i..].chars().next() else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
    }

    out.trim().to_owned()
}

fn matches_block_tag(name: &str) -> bool {
    name.eq_ignore_ascii_case("p")
        || name.eq_ignore_ascii_case("div")
        || name.eq_ignore_ascii_case("li")
        || name.eq_ignore_ascii_case("tr")
        || name.eq_ignore_ascii_case("blockquote")
        || name.eq_ignore_ascii_case("pre")
        || (name.len() == 2
            && name.as_bytes()[0].eq_ignore_ascii_case(&b'h')
            && (b'1'..=b'6').contains(&name.as_bytes()[1]))
}

fn decode_html_entity(entity: &str) -> Option<char> {
    match entity {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" => Some(' '),
        _ => {
            let num = entity.strip_prefix('#')?;
            let code = if let Some(hex) = num.strip_prefix(['x', 'X']) {
                u32::from_str_radix(hex, 16).ok()?
            } else {
                num.parse::<u32>().ok()?
            };
            char::from_u32(code)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_stripping_decodes_entities_and_preserves_breaks() {
        let html = "<style>body{color:red}</style><p>Hello &amp; <b>世界</b></p><div>2行目<br>3&#x884C;目</div>";
        assert_eq!(strip_html_to_plain_text(html), "Hello & 世界\n2行目\n3行目");
    }

    fn kind_of(text: &str) -> ClipKind {
        classify(&NewClipInput::text(text)).kind
    }

    #[test]
    fn hex_colors_of_all_lengths() {
        assert_eq!(parse_color("#f0a"), Some(ColorValue::rgb(0xff, 0x00, 0xaa)));
        assert_eq!(
            parse_color("#f0a8"),
            Some(ColorValue::rgba(0xff, 0x00, 0xaa, 0x88))
        );
        assert_eq!(
            parse_color("  #1E90FF\n"),
            Some(ColorValue::rgb(30, 144, 255))
        );
        assert_eq!(
            parse_color("#1e90ff80"),
            Some(ColorValue::rgba(30, 144, 255, 128))
        );
    }

    #[test]
    fn invalid_hex_colors_are_rejected() {
        for s in [
            "#",
            "#12",
            "#12345",
            "#1234567",
            "#gggggg",
            "#123456789",
            "# fff",
            "#fff ok",
        ] {
            assert_eq!(parse_color(s), None, "{s}");
        }
    }

    #[test]
    fn rgb_and_rgba_functions() {
        assert_eq!(
            parse_color("rgb(255, 0, 128)"),
            Some(ColorValue::rgb(255, 0, 128))
        );
        assert_eq!(
            parse_color("RGB(10,20,30)"),
            Some(ColorValue::rgb(10, 20, 30))
        );
        assert_eq!(
            parse_color("rgba(0, 0, 0, 0.5)"),
            Some(ColorValue::rgba(0, 0, 0, 128))
        );
        assert_eq!(
            parse_color("rgba(0,0,0,50%)"),
            Some(ColorValue::rgba(0, 0, 0, 128))
        );
        assert_eq!(
            parse_color("rgb(100%, 0%, 50%)"),
            Some(ColorValue::rgb(255, 0, 128))
        );
        assert_eq!(
            parse_color("rgb(255 0 0 / 25%)"),
            Some(ColorValue::rgba(255, 0, 0, 64))
        );
    }

    #[test]
    fn rgb_functions_reject_out_of_range_or_malformed() {
        for s in [
            "rgb(256, 0, 0)",
            "rgb(-1, 0, 0)",
            "rgb(1, 2)",
            "rgb(1, 2, 3, 4, 5)",
            "rgba(0, 0, 0, 1.5)",
            "rgb(1,,2,3)",
            "rgb(a, b, c)",
            "rgb(1, 2, 3",
            "rgb(1 2 3 / )",
            "rgb(1, 2, 3 / 0.5)",
            "cmyk(1, 2, 3)",
        ] {
            assert_eq!(parse_color(s), None, "{s}");
        }
    }

    #[test]
    fn hsl_functions_convert_correctly() {
        assert_eq!(
            parse_color("hsl(0, 100%, 50%)"),
            Some(ColorValue::rgb(255, 0, 0))
        );
        assert_eq!(
            parse_color("hsl(120, 100%, 50%)"),
            Some(ColorValue::rgb(0, 255, 0))
        );
        assert_eq!(
            parse_color("hsl(240deg, 100%, 50%)"),
            Some(ColorValue::rgb(0, 0, 255))
        );
        assert_eq!(
            parse_color("hsl(0, 0%, 100%)"),
            Some(ColorValue::rgb(255, 255, 255))
        );
        assert_eq!(
            parse_color("hsl(210, 50%, 40%)"),
            Some(ColorValue::rgb(51, 102, 153))
        );
        assert_eq!(
            parse_color("hsl(-120, 100%, 50%)"),
            Some(ColorValue::rgb(0, 0, 255))
        );
        assert_eq!(
            parse_color("hsla(0, 100%, 50%, 0.5)"),
            Some(ColorValue::rgba(255, 0, 0, 128))
        );
        assert_eq!(parse_color("hsl(0, 100, 50)"), None);
        assert_eq!(parse_color("hsl(0, 120%, 50%)"), None);
    }

    #[test]
    fn color_text_is_classified_as_color() {
        let c = classify(&NewClipInput::text("#336699"));
        assert_eq!(c.kind, ClipKind::Color);
        assert_eq!(c.color, Some(ColorValue::rgb(0x33, 0x66, 0x99)));
        assert_eq!(kind_of("the color #336699 is nice"), ClipKind::PlainText);
    }

    #[test]
    fn urls_and_domains() {
        assert!(is_single_url("https://example.com"));
        assert!(is_single_url("  HTTP://Example.com/path?q=1#x \n"));
        assert!(!is_single_url("https://"));
        assert!(!is_single_url("ftp://example.com"));
        assert!(!is_single_url("see https://example.com"));
        assert!(!is_single_url("https://a.com https://b.com"));
        assert_eq!(
            url_domain("https://www.rust-lang.org/learn"),
            Some("rust-lang.org")
        );
        assert_eq!(
            url_domain("https://user:pw@docs.rs:8443/x"),
            Some("docs.rs")
        );
        assert_eq!(url_domain("http://[::1]:8080/"), Some("[::1]"));
        assert_eq!(url_domain("https://日本語.jp/"), Some("日本語.jp"));
        assert_eq!(kind_of("https://example.com/a"), ClipKind::Url);
    }

    #[test]
    fn file_uri_lists() {
        let list = "# comment\r\nfile:///home/u/a%20b.txt\r\nfile:///home/u/dir/\r\n";
        assert!(is_file_uri_list(list));
        assert_eq!(file_uri_names(list), vec!["a b.txt", "dir"]);
        assert!(!is_file_uri_list("file:///a\nhttps://b"));
        assert!(!is_file_uri_list("# only comment"));
        assert_eq!(kind_of("file:///tmp/x.png"), ClipKind::FileUris);

        let mut input = NewClipInput::text("file:///tmp/a");
        input.mime_type = "text/uri-list".into();
        assert_eq!(classify(&input).kind, ClipKind::FileUris);
    }

    #[test]
    fn percent_decoding_handles_multibyte_and_trailing_percent() {
        assert_eq!(percent_decode("%E6%97%A5%E6%9C%AC.txt"), "日本.txt");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("a%2"), "a%2");
    }

    #[test]
    fn code_snippets_are_detected() {
        let rust = "fn main() {\n    println!(\"hi\");\n}";
        let python = "def f(x):\n    return x + 1\n";
        let js = "const a = () => {\n  return 1;\n};";
        let sql = "SELECT id, name\n  FROM users\n  WHERE id = 1;";
        for code in [rust, python, js, sql] {
            assert!(looks_like_code(code), "{code}");
            assert_eq!(kind_of(code), ClipKind::Code);
        }
    }

    #[test]
    fn prose_is_not_code() {
        let ja = "今日は良い天気です。\n明日も晴れるでしょう。";
        let en = "Hello there,\nthis is a normal letter.\nRegards";
        let single = "let x = 1;";
        for text in [ja, en, single] {
            assert!(!looks_like_code(text), "{text}");
        }
        assert_eq!(kind_of(ja), ClipKind::PlainText);
    }

    #[test]
    fn html_makes_rich_text_unless_more_specific() {
        let mut input = NewClipInput::text("bold text");
        input.html = Some("<b>bold text</b>".into());
        assert_eq!(classify(&input).kind, ClipKind::RichText);
        input.text = Some("https://example.com".into());
        assert_eq!(classify(&input).kind, ClipKind::Url);
    }

    #[test]
    fn image_input_is_image() {
        assert_eq!(
            classify(&NewClipInput::image("image/png", vec![0; 4])).kind,
            ClipKind::Image
        );
    }

    #[test]
    fn preview_collapses_whitespace_and_limits_lines() {
        assert_eq!(make_preview("  a \t  b  "), "a b");
        assert_eq!(make_preview("one\n\n\ntwo\r\nthree"), "one\ntwo\nthree");
        assert_eq!(make_preview("1\n2\n3\n4"), "1\n2\n3…");
        assert_eq!(make_preview(""), "");
        assert_eq!(make_preview("a\u{7}b"), "a\u{FFFD}b");
    }

    #[test]
    fn preview_truncates_on_char_boundaries() {
        let long = "あ".repeat(1000);
        let preview = make_preview(&long);
        assert_eq!(preview.chars().count(), PREVIEW_MAX_CHARS);
        assert!(preview.ends_with('…'));

        let emoji = "👍🏽 ".repeat(500);
        let preview = make_preview(&emoji);
        assert!(preview.chars().count() <= PREVIEW_MAX_CHARS);
        assert!(preview.ends_with('…'));
        assert!(!preview.contains(" …"));
    }

    #[test]
    fn preview_of_exactly_limit_is_not_truncated() {
        let text = "x".repeat(PREVIEW_MAX_CHARS);
        assert_eq!(make_preview(&text), text);
        let over = "x".repeat(PREVIEW_MAX_CHARS + 1);
        let preview = make_preview(&over);
        assert_eq!(preview.chars().count(), PREVIEW_MAX_CHARS);
        assert!(preview.ends_with('…'));
    }

    #[test]
    fn text_stats_counts_chars_and_lines() {
        assert_eq!(text_stats("日本語\nabc"), (7, 2));
        assert_eq!(text_stats(""), (0, 1));
    }
}
