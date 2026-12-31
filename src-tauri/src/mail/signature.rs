//! Rich signatures: the draft-bound marker block, the validation limits for stored and sent
//! fragments, and the conversion of embedded data-URI images into per-message inline parts.
//!
//! The canonical fragment is produced elsewhere (the native editor's serializer): lowercase
//! tags, inline styles, and each picture as a literal `<img src="data:image/png;base64,...">`
//! or JPEG with `src` first and standard base64 without whitespace. Nothing here fetches a
//! path or a URL, and only the canonical image `src` inside a block bound to the current
//! draft is rewritten; the rest of a body is never touched.

use base64::{engine::general_purpose::STANDARD as BASE64, Engine};

/// Longest signature HTML kept or sent, including its base64 image data.
pub(crate) const MAX_HTML_BYTES: usize = 4 * 1024 * 1024;
/// Deepest nesting of elements inside one signature fragment.
pub(crate) const MAX_NESTING_DEPTH: usize = 32;
/// Most pictures one signature fragment may hold.
pub(crate) const MAX_IMAGES: usize = 8;
/// Largest decoded size of one picture.
pub(crate) const MAX_IMAGE_BYTES: usize = 1024 * 1024;
/// Largest decoded area of one picture, in pixels.
pub(crate) const MAX_IMAGE_PIXELS: u64 = 4_000_000;
/// Largest decoded size of all pictures in one signature fragment together.
pub(crate) const MAX_TOTAL_IMAGE_BYTES: usize = 2 * 1024 * 1024;

const OPEN_MARKER: &str = "<!--waftmail-signature:v1:";
const CLOSE_MARKER: &str = "<!--/waftmail-signature:v1:";

/// One picture of a signature, ready to travel inline under its own message-specific id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OutgoingImage {
    pub cid: String,
    pub mime_type: &'static str,
    pub bytes: Vec<u8>,
    pub filename: String,
}

/// A body whose matching signature block was validated and had its pictures replaced by `cid:`
/// references, with the inline parts to send beside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PreparedSignature {
    pub html: String,
    pub images: Vec<OutgoingImage>,
}

/// Plain signature text with CRLF and lone CR normalized to LF.
pub(crate) fn normalize_text(text: &str) -> String {
    if !text.contains('\r') {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            out.push('\n');
        } else {
            out.push(c);
        }
    }
    out
}

fn marker_token(draft_id: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(draft_id.len() * 2);
    for &byte in draft_id.as_bytes() {
        out.push(HEX[usize::from(byte >> 4)] as char);
        out.push(HEX[usize::from(byte & 0x0f)] as char);
    }
    out
}

fn open_marker(draft_id: &str) -> String {
    format!("{OPEN_MARKER}{}-->", marker_token(draft_id))
}

fn close_marker(draft_id: &str) -> String {
    format!("{CLOSE_MARKER}{}-->", marker_token(draft_id))
}

/// Wraps `html` in the versioned marker pair bound to `draft_id`. The draft id is hex encoded
/// so the comment can never be closed or confused by characters in it.
pub(crate) fn wrap(draft_id: &str, html: &str) -> String {
    let token = marker_token(draft_id);
    format!("{OPEN_MARKER}{token}-->{html}{CLOSE_MARKER}{token}-->")
}

/// Splits the unique signature block bound to `draft_id` out of `body`: `(prefix, payload,
/// suffix)`. A body with no marker, another draft's marker, a duplicated or unpaired marker
/// yields `None`.
pub(crate) fn split<'a>(draft_id: &str, body: &'a str) -> Option<(&'a str, &'a str, &'a str)> {
    let mut opens = body.match_indices(OPEN_MARKER);
    let (open_index, _) = opens.next()?;
    if opens.next().is_some() {
        return None;
    }
    let mut closes = body.match_indices(CLOSE_MARKER);
    let (close_index, _) = closes.next()?;
    if closes.next().is_some() {
        return None;
    }
    let open = open_marker(draft_id);
    let close = close_marker(draft_id);
    if !body[open_index..].starts_with(&open) || !body[close_index..].starts_with(&close) {
        return None;
    }
    let payload_start = open_index + open.len();
    if close_index < payload_start {
        return None;
    }
    Some((
        &body[..open_index],
        &body[payload_start..close_index],
        &body[close_index + close.len()..],
    ))
}

/// Validates one signature picture from its bytes alone: PNG or JPEG, at most 1 MiB and
/// 4,000,000 pixels. Returns `(mime_type, width, height)`; the dimensions come from the
/// header, before any pixel decoding.
pub(crate) fn validate_image(bytes: &[u8]) -> Result<(&'static str, u32, u32), String> {
    if bytes.is_empty() {
        return Err("签名图片为空".into());
    }
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err("单张签名图片不能超过 1 MB".into());
    }
    let (mime_type, width, height) = image_dimensions(bytes)?;
    if width == 0 || height == 0 {
        return Err("签名图片尺寸无效".into());
    }
    if u64::from(width) * u64::from(height) > MAX_IMAGE_PIXELS {
        return Err("签名图片像素不能超过 400 万".into());
    }
    Ok((mime_type, width, height))
}

fn image_dimensions(bytes: &[u8]) -> Result<(&'static str, u32, u32), String> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        if bytes.len() < 24 || &bytes[12..16] != b"IHDR" {
            return Err("PNG 图片头无效".into());
        }
        let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        return Ok(("image/png", width, height));
    }
    if bytes.starts_with(&[0xff, 0xd8]) {
        if bytes.len() < 4 || bytes[2] != 0xff {
            return Err("JPEG 图片头无效".into());
        }
        let mut index = 2usize;
        while index + 3 < bytes.len() {
            if bytes[index] != 0xff {
                return Err("JPEG 数据无效".into());
            }
            while index < bytes.len() && bytes[index] == 0xff {
                index += 1;
            }
            let marker = match bytes.get(index) {
                Some(&marker) => marker,
                None => break,
            };
            index += 1;
            match marker {
                0xd8 | 0x01 | 0xd0..=0xd7 => continue,
                0xd9 | 0xda => break,
                _ => {}
            }
            if index + 2 > bytes.len() {
                return Err("JPEG 数据不完整".into());
            }
            let length = usize::from(u16::from_be_bytes([bytes[index], bytes[index + 1]]));
            if length < 2 || index + length > bytes.len() {
                return Err("JPEG 数据不完整".into());
            }
            if matches!(
                marker,
                0xc0 | 0xc1
                    | 0xc2
                    | 0xc3
                    | 0xc5
                    | 0xc6
                    | 0xc7
                    | 0xc9
                    | 0xca
                    | 0xcb
                    | 0xcd
                    | 0xce
                    | 0xcf
            ) {
                if length < 7 {
                    return Err("JPEG 尺寸无效".into());
                }
                let height = u32::from(u16::from_be_bytes([bytes[index + 3], bytes[index + 4]]));
                let width = u32::from(u16::from_be_bytes([bytes[index + 5], bytes[index + 6]]));
                return Ok(("image/jpeg", width, height));
            }
            index += length;
        }
        return Err("JPEG 缺少尺寸信息".into());
    }
    Err("签名图片必须是 PNG 或 JPEG".into())
}

/// Checks a canonical signature fragment against the size, nesting, image and safety limits.
pub(crate) fn validate_html(html: &str) -> Result<(), String> {
    scan_html(html).map(|_| ())
}

#[cfg(test)]
mod signature_policy_tests {
    use super::validate_html;

    #[test]
    fn limits_styles_to_the_editors_formatting_properties() {
        assert!(validate_html(r#"<span style="color: rgb(30, 64, 255); font-family: 微软雅黑; font-size: 10.5pt;">字</span>"#).is_ok());
        assert!(validate_html(r#"<span style="position:fixed;top:0">text</span>"#).is_err());
        assert!(validate_html(
            r#"<span style="background:u&#114;l(https://example.invalid/a)">text</span>"#
        )
        .is_err());
    }

    #[test]
    fn rejects_non_editor_tags_and_attributes() {
        assert!(validate_html("<custom-box>name</custom-box>").is_err());
        assert!(
            validate_html(r#"<a href="https://example.invalid" download="file">name</a>"#).is_err()
        );
    }

    #[test]
    fn rejects_unbalanced_or_mismatched_signature_markup() {
        assert!(validate_html("<p><em>text</p></em>").is_err());
        assert!(validate_html("<p>text").is_err());
    }

    #[test]
    fn accepts_canonical_layout_tables_paragraphs_and_cells() {
        let html = concat!(
            r#"<table border="0" cellpadding="0" style="width: 375pt;"><tbody><tr>"#,
            r#"<td style="padding: 9pt 9pt 9pt 9pt; vertical-align: top;">"#,
            r#"<table border="0" cellpadding="0" style="width: 500px;"><tbody><tr>"#,
            r#"<td style="padding: 0pt 0pt 0pt 0pt; vertical-align: top;">"#,
            r#"<p style="margin: 0; font-size: 11pt;"><span style="font-family: Helvetica Neue, Arial, sans-serif; font-size: 11pt; color: rgb(0, 0, 0);"><strong>林晓岚</strong></span></p>"#,
            r#"<p style="margin: 0; background-color: rgb(230, 230, 230); font-size: 12pt;"><span style="font-family: Helvetica Neue, Arial, sans-serif; font-size: 1pt; color: rgb(0, 0, 0); background-color: rgb(230, 230, 230);">&nbsp;</span></p>"#,
            r#"</td></tr></tbody></table>"#,
            r#"<p style="margin: 0; font-size: 9pt;"></p>"#,
            r#"<table border="0" cellpadding="0" style="width: 500px;"><tbody><tr>"#,
            r#"<td style="padding: 1.5pt 7.5pt 1.5pt 0pt; vertical-align: top; width: 54pt;"><p style="margin: 0; font-size: 9pt;"><span style="font-family: Helvetica Neue, Arial, sans-serif; font-size: 9pt; color: rgb(90, 90, 90);">邮箱</span></p></td>"#,
            r#"<td style="padding: 1.5pt 7.5pt 1.5pt 0pt; vertical-align: top;"><p style="margin: 0; font-size: 10pt;"><a href="mailto:lin.xiaolan@example.test"><span style="font-family: Helvetica Neue, Arial, sans-serif; font-size: 10pt; color: rgb(18, 89, 170);">lin.xiaolan@example.test</span></a></p></td>"#,
            r#"</tr></tbody></table>"#,
            r#"<table border="0" cellpadding="0" style="width: 375pt;"><tbody><tr>"#,
            r#"<td style="padding: 1.5pt 7.5pt 1.5pt 0pt; vertical-align: top;"><p style="margin: 0; font-size: 8.5pt;"><span style="font-family: Helvetica Neue, Arial, sans-serif; font-size: 8.5pt; color: rgb(90, 90, 90);">本邮件及附件仅供指定收件人查阅，请勿转发或复制。</span></p></td>"#,
            r#"</tr></tbody></table></td></tr></tbody></table>"#,
        );
        assert!(validate_html(html).is_ok());
        assert!(validate_html(r#"<table style="width: 100%;"><tbody><tr><td style="padding: 0pt; vertical-align: middle; width: 50%;">字</td></tr></tbody></table>"#).is_ok());
    }

    #[test]
    fn rejects_unsafe_or_out_of_range_layout_styles() {
        let cell = r#"<table><tbody><tr><td style="STYLE">字</td></tr></tbody></table>"#;
        for bad in [
            "padding: 200pt;",
            "padding: 1pt 2pt 3pt 4pt 5pt;",
            "padding: 1.5cm;",
            "vertical-align: center;",
            "color: red;",
            "position: fixed;",
            "width: 101%;",
        ] {
            assert!(validate_html(&cell.replace("STYLE", bad)).is_err(), "{bad}");
        }
        for bad in [
            r#"<table border="1"><tbody><tr><td>字</td></tr></tbody></table>"#,
            r#"<table cellpadding="99"><tbody><tr><td>字</td></tr></tbody></table>"#,
            r#"<table style="width: 2001px;"><tbody><tr><td>字</td></tr></tbody></table>"#,
            r#"<table style="width: 1501pt;"><tbody><tr><td>字</td></tr></tbody></table>"#,
            r#"<table style="position: fixed;"><tbody><tr><td>字</td></tr></tbody></table>"#,
            r#"<p style="margin: 10px;">字</p>"#,
            r#"<p style="background: url(https://example.invalid/x);">字</p>"#,
            r#"<span style="font-size: 0.5pt;">字</span>"#,
        ] {
            assert!(validate_html(bad).is_err(), "{bad}");
        }
    }
}

struct ScannedImage {
    mime_type: &'static str,
    bytes: Vec<u8>,
    /// Byte span of the `data:...` value inside `src="..."`.
    value_start: usize,
    value_end: usize,
}

// Only the vocabulary emitted by the native signature serializer belongs here.
fn allowed_tag(name: &str) -> bool {
    matches!(
        name,
        "p" | "br"
            | "span"
            | "strong"
            | "em"
            | "u"
            | "s"
            | "a"
            | "img"
            | "ul"
            | "ol"
            | "li"
            | "table"
            | "tbody"
            | "tr"
            | "td"
    )
}

fn is_attr_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b':')
}

fn is_base64_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'=')
}

fn parse_tag_name(bytes: &[u8], start: usize) -> Result<(String, usize), String> {
    let mut end = start;
    while end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'-') {
        end += 1;
    }
    if end == start {
        return Err("签名 HTML 标签无效".into());
    }
    let name = std::str::from_utf8(&bytes[start..end])
        .map_err(|_| "签名 HTML 标签无效")?
        .to_ascii_lowercase();
    Ok((name, end))
}

fn allowed_href(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    !value.chars().any(char::is_control)
        && ["http://", "https://", "mailto:", "tel:"]
            .iter()
            .any(|prefix| lower.starts_with(prefix))
}

fn allowed_color(value: &str) -> bool {
    if let Some(hex) = value.strip_prefix('#') {
        return matches!(hex.len(), 3 | 4 | 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit());
    }
    if let Some(rgb) = value
        .strip_prefix("rgb(")
        .or_else(|| value.strip_prefix("rgba("))
    {
        return rgb
            .strip_suffix(')')
            .is_some_and(|v| v.bytes().all(|b| b.is_ascii_digit() || b", .".contains(&b)));
    }
    !value.is_empty() && value.bytes().all(|b| b.is_ascii_alphabetic() || b == b'-')
}

fn allowed_style(tag: &str, style: &str) -> bool {
    style.split_terminator(';').all(|declaration| {
        let Some((name, value)) = declaration.split_once(':') else {
            return false;
        };
        let value = value.trim();
        match (tag, name.trim()) {
            ("p" | "span", "text-align") => matches!(value, "left" | "center" | "right"),
            ("p" | "span", "color" | "background-color") => allowed_color(value),
            ("p" | "span", "font-size") => value
                .strip_suffix("pt")
                .and_then(|pt| pt.parse::<f32>().ok())
                .is_some_and(|size| (1.0..=200.0).contains(&size)),
            ("p" | "span", "font-family") => value
                .chars()
                .all(|c| c.is_alphanumeric() || " -_',.".contains(c)),
            ("p", "margin") => value == "0",
            ("table" | "td", "width") => allowed_width(value),
            ("td", "padding") => allowed_padding(value),
            ("td", "vertical-align") => matches!(value, "top" | "middle" | "bottom"),
            _ => false,
        }
    })
}

fn is_decimal_bytes(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit() || b == b'.')
}

fn allowed_width(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    let (num, unit) = if let Some(n) = lower.strip_suffix("px") {
        (n, "px")
    } else if let Some(n) = lower.strip_suffix("pt") {
        (n, "pt")
    } else if let Some(n) = lower.strip_suffix('%') {
        (n, "%")
    } else {
        return false;
    };
    if !is_decimal_bytes(num) {
        return false;
    }
    let Ok(n) = num.parse::<f32>() else {
        return false;
    };
    if !n.is_finite() {
        return false;
    }
    match unit {
        "px" => (1.0..=2000.0).contains(&n),
        "pt" => (1.0..=1500.0).contains(&n),
        _ => (1.0..=100.0).contains(&n),
    }
}

fn allowed_padding(value: &str) -> bool {
    let tokens: Vec<&str> = value.split_whitespace().collect();
    if tokens.is_empty() || tokens.len() > 4 {
        return false;
    }
    tokens.iter().all(|token| {
        let Some(num) = token.strip_suffix("pt") else {
            return false;
        };
        is_decimal_bytes(num)
            && num
                .parse::<f32>()
                .ok()
                .is_some_and(|n| n.is_finite() && (0.0..=72.0).contains(&n))
    })
}

fn validate_attribute(tag: &str, attr: &str, value: Option<&str>) -> Result<(), String> {
    let value = value.ok_or("签名属性缺少值")?;
    let valid = match (tag, attr) {
        ("a", "href") => allowed_href(value),
        ("p" | "span" | "table" | "td", "style") => allowed_style(tag, value),
        ("table", "border") => value == "0",
        ("table", "cellpadding") => value.parse::<u32>().is_ok_and(|n| n <= 50),
        ("span", "data-missing-image") => value == "1",
        ("ol", "start") => value.parse::<u32>().is_ok(),
        ("img", "alt") => !value.contains(['<', '>']),
        ("img", "width" | "height") => value
            .parse::<u32>()
            .is_ok_and(|n| (1..=10_000).contains(&n)),
        _ => false,
    };
    if !valid {
        return Err("签名含有不支持的属性或格式".into());
    }
    Ok(())
}

fn scan_html(html: &str) -> Result<Vec<ScannedImage>, String> {
    if html.len() > MAX_HTML_BYTES {
        return Err("签名 HTML 不能超过 4 MB".into());
    }
    let bytes = html.as_bytes();
    let mut images: Vec<ScannedImage> = Vec::new();
    let mut total_image_bytes = 0usize;
    let mut open_tags = Vec::new();
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] != b'<' {
            index += 1;
            continue;
        }
        let next = *bytes.get(index + 1).ok_or("签名 HTML 不完整")?;
        if next == b'!' {
            return Err("签名 HTML 不允许注释或声明".into());
        }
        if next == b'/' {
            let (name, mut pos) = parse_tag_name(bytes, index + 2)?;
            if !allowed_tag(&name) {
                return Err(format!("签名 HTML 不允许 <{name}>"));
            }
            while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
                pos += 1;
            }
            if bytes.get(pos) != Some(&b'>') {
                return Err("签名 HTML 结束标签无效".into());
            }
            if open_tags.pop().as_ref() != Some(&name) {
                return Err("签名 HTML 标签不匹配".into());
            }
            index = pos + 1;
            continue;
        }
        if !next.is_ascii_alphabetic() {
            return Err("签名 HTML 含有无效标签".into());
        }
        let (name, mut pos) = parse_tag_name(bytes, index + 1)?;
        if !allowed_tag(&name) {
            return Err(format!("签名 HTML 不允许 <{name}>"));
        }
        let is_img = name == "img";
        if is_img {
            let rest = &html[index..];
            let (mime_type, prefix) = if rest.starts_with("<img src=\"data:image/png;base64,") {
                ("image/png", "<img src=\"data:image/png;base64,")
            } else if rest.starts_with("<img src=\"data:image/jpeg;base64,") {
                ("image/jpeg", "<img src=\"data:image/jpeg;base64,")
            } else {
                return Err("签名图片必须是内嵌的 PNG 或 JPEG".into());
            };
            let value_start = index + "<img src=\"".len();
            let data_start = index + prefix.len();
            let mut data_end = data_start;
            while data_end < bytes.len() && is_base64_byte(bytes[data_end]) {
                data_end += 1;
            }
            if bytes.get(data_end) != Some(&b'"') {
                return Err("签名图片数据无效".into());
            }
            let encoded = &html[data_start..data_end];
            let max_encoded = ((MAX_IMAGE_BYTES + 2) / 3) * 4;
            if encoded.len() > max_encoded {
                return Err("单张签名图片不能超过 1 MB".into());
            }
            if images.len() >= MAX_IMAGES {
                return Err("签名图片不能超过 8 张".into());
            }
            let decoded = BASE64
                .decode(encoded)
                .map_err(|_| "签名图片编码无效".to_string())?;
            let (actual_mime, _, _) = validate_image(&decoded)?;
            if actual_mime != mime_type {
                return Err("签名图片类型与内容不符".into());
            }
            total_image_bytes = total_image_bytes.saturating_add(decoded.len());
            if total_image_bytes > MAX_TOTAL_IMAGE_BYTES {
                return Err("签名图片总大小不能超过 2 MB".into());
            }
            images.push(ScannedImage {
                mime_type,
                bytes: decoded,
                value_start,
                value_end: data_end,
            });
            pos = data_end + 1;
        }
        let mut self_closing = false;
        loop {
            while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
                pos += 1;
            }
            if pos >= bytes.len() {
                return Err("签名 HTML 标签未闭合".into());
            }
            if bytes[pos] == b'>' {
                pos += 1;
                break;
            }
            if bytes[pos] == b'/' {
                if bytes.get(pos + 1) == Some(&b'>') {
                    self_closing = true;
                    pos += 2;
                    break;
                }
                return Err("签名 HTML 标签无效".into());
            }
            let name_start = pos;
            while pos < bytes.len() && is_attr_name_byte(bytes[pos]) {
                pos += 1;
            }
            if pos == name_start {
                return Err("签名 HTML 属性无效".into());
            }
            let attr_name = html[name_start..pos].to_ascii_lowercase();
            let mut value: Option<(usize, usize)> = None;
            while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
                pos += 1;
            }
            if bytes.get(pos) == Some(&b'=') {
                pos += 1;
                while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
                    pos += 1;
                }
                match bytes.get(pos) {
                    Some(&quote @ (b'"' | b'\'')) => {
                        let start = pos + 1;
                        let mut end = start;
                        while end < bytes.len() && bytes[end] != quote {
                            end += 1;
                        }
                        if end >= bytes.len() {
                            return Err("签名 HTML 属性未闭合".into());
                        }
                        value = Some((start, end));
                        pos = end + 1;
                    }
                    Some(_) => {
                        let start = pos;
                        while pos < bytes.len()
                            && !bytes[pos].is_ascii_whitespace()
                            && bytes[pos] != b'>'
                        {
                            pos += 1;
                        }
                        value = Some((start, pos));
                    }
                    None => return Err("签名 HTML 属性无效".into()),
                }
            }
            let attr_value = value.map(|(start, end)| &html[start..end]);
            validate_attribute(&name, &attr_name, attr_value)?;
        }
        if !matches!(name.as_str(), "br" | "img") {
            if self_closing {
                return Err("签名 HTML 标签未闭合".into());
            }
            open_tags.push(name);
            if open_tags.len() > MAX_NESTING_DEPTH {
                return Err("签名 HTML 嵌套层数超过 32 层".into());
            }
        }
        index = pos;
    }
    if !open_tags.is_empty() {
        return Err("签名 HTML 标签未闭合".into());
    }
    Ok(images)
}

/// Prepares a compose HTML body for sending. When `draft_id` names the unique signature block
/// in `body`, its fragment is validated, its pictures are replaced by fresh random `cid:`
/// references and returned as inline parts, and the internal markers are removed. Without a
/// matching block the body is returned unchanged (`None`). A matching block that is malformed
/// or fails validation is an error, never sent as-is.
pub(crate) fn prepare_outgoing(
    draft_id: Option<&str>,
    body: &str,
) -> Result<Option<PreparedSignature>, String> {
    let Some(draft_id) = draft_id else {
        return Ok(None);
    };
    let Some((prefix, payload, suffix)) = split(draft_id, body) else {
        if body.contains(&open_marker(draft_id)) || body.contains(&close_marker(draft_id)) {
            return Err("签名标记不完整或重复，请重新打开草稿后再发送".into());
        }
        return Ok(None);
    };
    let scanned = scan_html(payload)?;
    let mut rewritten = String::with_capacity(payload.len());
    let mut images = Vec::with_capacity(scanned.len());
    let mut cursor = 0usize;
    for (index, image) in scanned.iter().enumerate() {
        let cid = format!("sig-{}", uuid::Uuid::new_v4().simple());
        rewritten.push_str(&payload[cursor..image.value_start]);
        rewritten.push_str("cid:");
        rewritten.push_str(&cid);
        cursor = image.value_end;
        let extension = if image.mime_type == "image/png" {
            "png"
        } else {
            "jpg"
        };
        images.push(OutgoingImage {
            cid,
            mime_type: image.mime_type,
            bytes: image.bytes.clone(),
            filename: format!("signature-{}.{extension}", index + 1),
        });
    }
    rewritten.push_str(&payload[cursor..]);
    let mut html = String::with_capacity(prefix.len() + rewritten.len() + suffix.len());
    html.push_str(prefix);
    html.push_str(&rewritten);
    html.push_str(suffix);
    Ok(Some(PreparedSignature { html, images }))
}

#[test]
fn signature_preparation_keeps_the_body_table_before_the_signature_and_quote() {
    let table = concat!(
        r#"<table border="0" cellpadding="0" style="width: 375pt;"><tbody><tr>"#,
        r#"<td style="padding: 9pt 9pt 9pt 9pt; vertical-align: top;">"#,
        r#"<table border="0"><tbody><tr><td><p style="margin: 0; font-size: 8.5pt;">"#,
        "示例声明</p></td></tr></tbody></table></td></tr></tbody></table>"
    );
    let automatic = table.replace("示例声明", "自动署名");
    let marked = wrap("layout", &automatic);
    let request = format!("<p>前文</p>{table}<p>后文</p>{marked}<blockquote>引用</blockquote>");
    let prepared = prepare_outgoing(Some("layout"), &request).unwrap().unwrap();
    assert_eq!(prepared.html, format!("<p>前文</p>{table}<p>后文</p>{automatic}<blockquote>引用</blockquote>"));
    assert!(prepared.images.is_empty());
    assert!(prepare_outgoing(Some("layout"), table).unwrap().is_none());
}
