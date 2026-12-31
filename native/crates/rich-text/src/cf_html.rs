//! Shared Windows `CF_HTML` parsing and raw clipboard snapshot access.
//!
//! The rich-text editor's Windows paste and the signature editor both read the same raw
//! clipboard formats (`HTML Format`, `CF_UNICODETEXT`, `PNG`, `CF_DIB`/`CF_DIBV5`) through
//! this module. The parser validates every header offset as a checked byte offset, accepts
//! Windows' `-1` context values and marker-delimited fragments only when the fragment offsets
//! are legitimately omitted or `-1`, and never falls back to markers for a malformed numeric
//! offset. Tests use synthetic payloads only.

/// Maximum accepted `HTML Format` payload size.
pub const MAX_HTML_BYTES: usize = 16 * 1024 * 1024;
/// Maximum accepted `CF_UNICODETEXT` payload size.
pub const MAX_TEXT_BYTES: usize = 8 * 1024 * 1024;
/// Maximum accepted image payload size.
pub const MAX_IMAGE_BYTES: usize = 32 * 1024 * 1024;

/// Raw bytes read from one clipboard snapshot.
#[derive(Clone, Debug, Default)]
pub struct ClipboardSnapshot {
    /// Raw `HTML Format` bytes (Windows CF_HTML).
    pub cf_html: Option<Vec<u8>>,
    /// `CF_UNICODETEXT` plain text.
    pub plain_text: Option<String>,
    /// Raw `PNG` bytes.
    pub png: Option<Vec<u8>>,
    /// `CF_DIB` or `CF_DIBV5` bytes.
    pub dib: Option<Vec<u8>>,
}

const START_FRAGMENT_MARKER: &[u8] = b"<!--StartFragment-->";
const END_FRAGMENT_MARKER: &[u8] = b"<!--EndFragment-->";
const MAX_HEADER_BYTES: usize = 4096;

fn invalid_offsets() -> String {
    "剪贴板 HTML 偏移无效".into()
}

#[derive(Clone, Copy)]
enum HeaderOffset {
    MinusOne,
    Number(usize),
}

struct CfHeader {
    start_html: Option<usize>,
    end_html: Option<usize>,
    start_fragment: Option<HeaderOffset>,
    end_fragment: Option<HeaderOffset>,
    body_start: usize,
}

/// Parses a CF_HTML payload into its HTML fragment.
pub fn parse_cf_html(bytes: &[u8]) -> Result<String, String> {
    if bytes.is_empty() || bytes.len() > MAX_HTML_BYTES {
        return Err("剪贴板 HTML 数据无效".into());
    }
    let header = parse_cf_header(bytes)?;
    let len = bytes.len();
    if header.start_html.is_some_and(|value| value > len) || header.end_html.is_some_and(|value| value > len) {
        return Err(invalid_offsets());
    }
    if let (Some(start), Some(end)) = (header.start_html, header.end_html) {
        if start > end {
            return Err(invalid_offsets());
        }
    }
    let (start_fragment, end_fragment) = match (header.start_fragment, header.end_fragment) {
        (Some(HeaderOffset::Number(start)), Some(HeaderOffset::Number(end))) => (start, end),
        (None | Some(HeaderOffset::MinusOne), None | Some(HeaderOffset::MinusOne)) => {
            marker_fragment_offsets(bytes, header.body_start)?
        }
        _ => return Err(invalid_offsets()),
    };
    if start_fragment < header.body_start || start_fragment > end_fragment || end_fragment > len {
        return Err(invalid_offsets());
    }
    if header.start_html.is_some_and(|start| start_fragment < start) {
        return Err(invalid_offsets());
    }
    if header.end_html.is_some_and(|end| end_fragment > end) {
        return Err(invalid_offsets());
    }
    decode_html_fragment(&bytes[start_fragment..end_fragment])
}

fn parse_cf_header(bytes: &[u8]) -> Result<CfHeader, String> {
    let mut start_html: Option<HeaderOffset> = None;
    let mut end_html: Option<HeaderOffset> = None;
    let mut start_fragment: Option<HeaderOffset> = None;
    let mut end_fragment: Option<HeaderOffset> = None;
    let mut pos = 0usize;
    let mut body_start = bytes.len();
    while pos < bytes.len() && pos < MAX_HEADER_BYTES {
        let line_start = pos;
        if matches!(start_html, Some(HeaderOffset::Number(start)) if start == pos)
            || matches!(start_fragment, Some(HeaderOffset::Number(start)) if start == pos) {
            body_start = pos;
            break;
        }
        let line_end = bytes[pos..].iter().position(|&b| b == b'\n').map(|i| pos + i).unwrap_or(bytes.len());
        let mut line = &bytes[line_start..line_end];
        if line.ends_with(b"\r") {
            line = &line[..line.len() - 1];
        }
        if line.is_empty() || line[0] == b'<' {
            body_start = line_start;
            break;
        }
        let Some(colon) = line.iter().position(|&b| b == b':') else {
            body_start = line_start;
            break;
        };
        pos = line_end.saturating_add(1);
        let key = std::str::from_utf8(&line[..colon]).map_err(|_| "剪贴板 HTML 头无效".to_string())?;
        let value = std::str::from_utf8(&line[colon + 1..]).map_err(|_| "剪贴板 HTML 头无效".to_string())?;
        let slot = match key.to_ascii_lowercase().as_str() {
            "starthtml" => &mut start_html,
            "endhtml" => &mut end_html,
            "startfragment" => &mut start_fragment,
            "endfragment" => &mut end_fragment,
            _ => continue,
        };
        if slot.is_some() {
            return Err(invalid_offsets());
        }
        *slot = Some(parse_offset(value)?);
    }
    if body_start == bytes.len() && pos < bytes.len() && pos >= MAX_HEADER_BYTES {
        body_start = pos;
    }
    Ok(CfHeader {
        start_html: context_value(start_html),
        end_html: context_value(end_html),
        start_fragment,
        end_fragment,
        body_start,
    })
}

fn parse_offset(raw: &str) -> Result<HeaderOffset, String> {
    let trimmed = raw.trim();
    let (negative, digits) = match trimmed.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, trimmed),
    };
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(invalid_offsets());
    }
    let value = digits.parse::<usize>().map_err(|_| invalid_offsets())?;
    if negative {
        if value == 1 {
            Ok(HeaderOffset::MinusOne)
        } else {
            Err(invalid_offsets())
        }
    } else {
        Ok(HeaderOffset::Number(value))
    }
}

fn context_value(offset: Option<HeaderOffset>) -> Option<usize> {
    match offset {
        Some(HeaderOffset::Number(value)) => Some(value),
        _ => None,
    }
}

fn marker_fragment_offsets(bytes: &[u8], from: usize) -> Result<(usize, usize), String> {
    let bytes = bytes.split(|&byte| byte == 0).next().unwrap_or_default();
    let start = find_marker(bytes, START_FRAGMENT_MARKER, from).ok_or_else(invalid_offsets)?;
    let end = find_marker(bytes, END_FRAGMENT_MARKER, from).ok_or_else(invalid_offsets)?;
    let fragment_start = start + START_FRAGMENT_MARKER.len();
    if end < fragment_start || find_marker(bytes, START_FRAGMENT_MARKER, fragment_start).is_some()
        || find_marker(bytes, END_FRAGMENT_MARKER, end + END_FRAGMENT_MARKER.len()).is_some()
    {
        return Err(invalid_offsets());
    }
    Ok((fragment_start, end))
}

fn find_marker(bytes: &[u8], marker: &[u8], from: usize) -> Option<usize> {
    bytes.get(from..)?.windows(marker.len()).position(|window| window == marker).map(|index| from + index)
}

fn decode_html_fragment(fragment: &[u8]) -> Result<String, String> {
    if fragment.starts_with(&[0xff, 0xfe]) {
        let body = &fragment[2..];
        let mut end = body.len();
        while end >= 2 && body[end - 2] == 0 && body[end - 1] == 0 {
            end -= 2;
        }
        let body = &body[..end];
        if body.len() % 2 != 0 {
            return Err("剪贴板 HTML 编码无效".into());
        }
        let units: Vec<u16> = body.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        if units.contains(&0) {
            return Err("剪贴板 HTML 含无效 NUL".into());
        }
        let text = String::from_utf16(&units).map_err(|_| "剪贴板 HTML 编码无效".to_string())?;
        return Ok(normalize_table_fragment(text));
    }
    let fragment = trim_trailing_nuls(fragment);
    if fragment.contains(&0) {
        return Err("剪贴板 HTML 含无效 NUL".into());
    }
    let bytes = fragment.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(fragment);
    let text = std::str::from_utf8(bytes).map_err(|_| "剪贴板 HTML 不是有效的 UTF-8".to_string())?;
    Ok(normalize_table_fragment(text.to_string()))
}

fn trim_trailing_nuls(bytes: &[u8]) -> &[u8] {
    let mut end = bytes.len();
    while end > 0 && bytes[end - 1] == 0 {
        end -= 1;
    }
    &bytes[..end]
}

/// A body parser would drop the surrounding rows of a fragment starting at a cell.
/// Look past clipboard prologues without slicing into a multibyte character.
pub fn normalize_table_fragment(fragment: String) -> String {
    let mut trimmed = fragment.as_str();
    loop {
        trimmed = trimmed.trim_start_matches(|ch: char| ch.is_whitespace() || ch == '\u{feff}');
        if let Some(comment) = trimmed.strip_prefix("<!--") {
            let Some((_, tail)) = comment.split_once("-->") else { break };
            trimmed = tail;
        } else if trimmed.get(..5).is_some_and(|tag| tag.eq_ignore_ascii_case("<meta"))
            && trimmed[5..].starts_with(char::is_whitespace) {
            let Some((_, tail)) = trimmed.split_once('>') else { break };
            trimmed = tail;
        } else {
            break;
        }
    }
    let Some(rest) = trimmed.strip_prefix('<') else { return fragment };
    if rest.starts_with('/') || rest.starts_with('!') || rest.starts_with('?') {
        return fragment;
    }
    let name_end = rest.find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(rest.len());
    let name = &rest[..name_end];
    if name.is_empty() {
        return fragment;
    }
    if name.eq_ignore_ascii_case("td") || name.eq_ignore_ascii_case("th") {
        format!("<table><tr>{fragment}</tr></table>")
    } else if ["tr", "tbody", "thead", "tfoot", "caption", "col", "colgroup"].iter().any(|tag| name.eq_ignore_ascii_case(tag)) {
        format!("<table>{fragment}</table>")
    } else {
        fragment
    }
}

/// Reads the current clipboard snapshot; unsupported platforms return an empty snapshot.
pub fn read_clipboard_snapshot() -> ClipboardSnapshot {
    #[cfg(target_os = "windows")]
    {
        windows::read_snapshot()
    }
    #[cfg(not(target_os = "windows"))]
    {
        ClipboardSnapshot::default()
    }
}

/// Reads only the raw `HTML Format` payload; unsupported platforms return `None`.
pub fn read_cf_html() -> Option<Vec<u8>> {
    #[cfg(target_os = "windows")]
    {
        windows::read_html()
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

/// Returns the clipboard sequence number when the platform supports it.
pub fn clipboard_sequence() -> Option<u32> {
    #[cfg(target_os = "windows")]
    {
        windows::sequence()
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

/// Reports whether the clipboard currently offers an HTML flavour.
pub fn clipboard_has_html() -> bool {
    #[cfg(target_os = "windows")]
    {
        windows::has_html()
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

#[cfg(target_os = "windows")]
mod windows {
    use std::ffi::c_void;

    use super::{ClipboardSnapshot, MAX_HTML_BYTES, MAX_IMAGE_BYTES, MAX_TEXT_BYTES};

    type Handle = *mut c_void;
    type Bool = i32;
    const CF_UNICODETEXT: u32 = 13;
    const CF_DIB: u32 = 8;
    const CF_DIBV5: u32 = 17;
    const HTML_FORMAT_NAME: &str = "HTML Format";

    #[link(name = "user32")]
    unsafe extern "system" {
        fn OpenClipboard(owner: *mut c_void) -> Bool;
        fn CloseClipboard() -> Bool;
        fn GetClipboardData(format: u32) -> Handle;
        fn RegisterClipboardFormatW(name: *const u16) -> u32;
        fn IsClipboardFormatAvailable(format: u32) -> Bool;
        fn GetClipboardSequenceNumber() -> u32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalLock(mem: Handle) -> *mut c_void;
        fn GlobalUnlock(mem: Handle) -> Bool;
        fn GlobalSize(mem: Handle) -> usize;
    }

    fn wide(name: &str) -> Vec<u16> {
        name.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn register(name: &str) -> u32 {
        let w = wide(name);
        unsafe { RegisterClipboardFormatW(w.as_ptr()) }
    }

    fn open_clipboard() -> bool {
        for _ in 0..5 {
            if unsafe { OpenClipboard(std::ptr::null_mut()) } != 0 {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        false
    }

    unsafe fn read_format(format: u32, max_bytes: usize) -> Option<Vec<u8>> {
        if format == 0 {
            return None;
        }
        unsafe {
            let handle = GetClipboardData(format);
            if handle.is_null() {
                return None;
            }
            let size = GlobalSize(handle);
            if size == 0 || size > max_bytes {
                return None;
            }
            let ptr = GlobalLock(handle) as *const u8;
            if ptr.is_null() {
                return None;
            }
            let bytes = std::slice::from_raw_parts(ptr, size).to_vec();
            GlobalUnlock(handle);
            Some(bytes)
        }
    }

    fn decode_utf16(bytes: &[u8]) -> Option<String> {
        let units: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
        Some(String::from_utf16_lossy(&units[..end]))
    }

    pub(super) fn read_snapshot() -> ClipboardSnapshot {
        let mut snapshot = ClipboardSnapshot::default();
        if !open_clipboard() {
            return snapshot;
        }
        let html_format = register(HTML_FORMAT_NAME);
        let png_format = register("PNG");
        unsafe {
            snapshot.cf_html = read_format(html_format, MAX_HTML_BYTES);
            snapshot.plain_text = read_format(CF_UNICODETEXT, MAX_TEXT_BYTES).and_then(|b| decode_utf16(&b));
            snapshot.png = read_format(png_format, MAX_IMAGE_BYTES);
            snapshot.dib = read_format(CF_DIB, MAX_IMAGE_BYTES).or_else(|| read_format(CF_DIBV5, MAX_IMAGE_BYTES));
            CloseClipboard();
        }
        snapshot
    }

    pub(super) fn read_html() -> Option<Vec<u8>> {
        if !open_clipboard() {
            return None;
        }
        let format = register(HTML_FORMAT_NAME);
        let bytes = unsafe { read_format(format, MAX_HTML_BYTES) };
        unsafe {
            CloseClipboard();
        }
        bytes
    }

    pub(super) fn sequence() -> Option<u32> {
        let number = unsafe { GetClipboardSequenceNumber() };
        (number != 0).then_some(number)
    }

    pub(super) fn has_html() -> bool {
        let format = register(HTML_FORMAT_NAME);
        format != 0 && unsafe { IsClipboardFormatAvailable(format) } != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PREFIX: &str = "<html><body><!--StartFragment-->";
    const SUFFIX: &str = "<!--EndFragment--></body></html>";

    #[derive(Clone, Copy)]
    enum Offset {
        Auto,
        Literal(isize),
    }

    fn placeholder(offset: Offset) -> String {
        match offset {
            Offset::Auto => "0000000000".to_string(),
            Offset::Literal(value) => value.to_string(),
        }
    }

    fn build_bytes(
        prefix: &[u8],
        fragment: &[u8],
        suffix: &[u8],
        sh: Offset,
        eh: Offset,
        sf: Offset,
        ef: Offset,
    ) -> Vec<u8> {
        let make = |shv: &str, ehv: &str, sfv: &str, efv: &str| {
            format!(
                "Version:0.9\r\nStartHTML:{shv}\r\nEndHTML:{ehv}\r\nStartFragment:{sfv}\r\nEndFragment:{efv}\r\n"
            )
            .into_bytes()
        };
        let header_len = make(&placeholder(sh), &placeholder(eh), &placeholder(sf), &placeholder(ef)).len();
        let start_html = header_len;
        let start_fragment = start_html + prefix.len();
        let end_fragment = start_fragment + fragment.len();
        let end_html = end_fragment + suffix.len();
        let format_value = |offset: Offset, value: usize| match offset {
            Offset::Auto => format!("{value:010}"),
            Offset::Literal(literal) => literal.to_string(),
        };
        let mut out = make(
            &format_value(sh, start_html),
            &format_value(eh, end_html),
            &format_value(sf, start_fragment),
            &format_value(ef, end_fragment),
        );
        out.extend_from_slice(prefix);
        out.extend_from_slice(fragment);
        out.extend_from_slice(suffix);
        out
    }

    fn standard(fragment: &str) -> Vec<u8> {
        build_bytes(
            PREFIX.as_bytes(),
            fragment.as_bytes(),
            SUFFIX.as_bytes(),
            Offset::Auto,
            Offset::Auto,
            Offset::Auto,
            Offset::Auto,
        )
    }

    fn field_value(bytes: &[u8], field: &str) -> usize {
        let text = String::from_utf8(bytes.to_vec()).unwrap();
        let key = format!("{field}:");
        let at = text.find(&key).unwrap() + key.len();
        let end = text[at..].find("\r\n").unwrap() + at;
        text[at..end].parse().unwrap()
    }

    fn replace_field(bytes: &[u8], field: &str, value: &str) -> Vec<u8> {
        let text = String::from_utf8(bytes.to_vec()).unwrap();
        let key = format!("{field}:");
        let at = text.find(&key).unwrap() + key.len();
        let end = text[at..].find("\r\n").unwrap() + at;
        let mut out = text.into_bytes();
        out.splice(at..end, value.bytes());
        out
    }

    #[test]
    fn parses_fragment_with_byte_offsets_and_chinese_text() {
        let fragment = r#"<p><strong>中文</strong>签名</p>"#;
        assert_eq!(parse_cf_html(&standard(fragment)).unwrap(), fragment);
    }

    #[test]
    fn accepts_minus_one_context_offsets_and_omitted_context() {
        let fragment = "<p>安全</p>";
        let minus_one_context = build_bytes(
            PREFIX.as_bytes(),
            fragment.as_bytes(),
            SUFFIX.as_bytes(),
            Offset::Literal(-1),
            Offset::Literal(-1),
            Offset::Auto,
            Offset::Auto,
        );
        assert_eq!(parse_cf_html(&minus_one_context).unwrap(), fragment);

        // Context keys entirely absent, fragment offsets present.
        let fixed_len = b"Version:0.9\r\nStartFragment:0000000000\r\nEndFragment:0000000000\r\nEndHTML:0000000000\r\n".len();
        let sf = fixed_len + PREFIX.len();
        let ef = sf + fragment.len();
        let eh = ef + SUFFIX.len();
        let mut omitted = b"Version:0.9\r\n".to_vec();
        omitted.extend_from_slice(
            format!("StartFragment:{sf:010}\r\nEndFragment:{ef:010}\r\nEndHTML:{eh:010}\r\n").as_bytes(),
        );
        omitted.extend_from_slice(PREFIX.as_bytes());
        omitted.extend_from_slice(fragment.as_bytes());
        omitted.extend_from_slice(SUFFIX.as_bytes());
        assert_eq!(parse_cf_html(&omitted).unwrap(), fragment);
    }

    #[test]
    fn falls_back_to_markers_only_for_absent_or_minus_one_fragment_offsets() {
        let fragment = "<p>标记</p>";
        let all_minus_one = build_bytes(
            PREFIX.as_bytes(),
            fragment.as_bytes(),
            SUFFIX.as_bytes(),
            Offset::Literal(-1),
            Offset::Literal(-1),
            Offset::Literal(-1),
            Offset::Literal(-1),
        );
        assert_eq!(parse_cf_html(&all_minus_one).unwrap(), fragment);

        let mut omitted_fragment_offsets = b"Version:0.9\r\n".to_vec();
        omitted_fragment_offsets.extend_from_slice(PREFIX.as_bytes());
        omitted_fragment_offsets.extend_from_slice(fragment.as_bytes());
        omitted_fragment_offsets.extend_from_slice(SUFFIX.as_bytes());
        assert_eq!(parse_cf_html(&omitted_fragment_offsets).unwrap(), fragment);

        let minus_one_fragment = build_bytes(
            PREFIX.as_bytes(),
            fragment.as_bytes(),
            SUFFIX.as_bytes(),
            Offset::Auto,
            Offset::Auto,
            Offset::Literal(-1),
            Offset::Literal(-1),
        );
        assert_eq!(parse_cf_html(&minus_one_fragment).unwrap(), fragment);
    }

    #[test]
    fn numeric_fragment_offsets_take_precedence_over_markers() {
        let bytes = standard("<p>real</p>");
        let sf = field_value(&bytes, "StartFragment") + 3;
        let ef = field_value(&bytes, "EndFragment") - 4;
        let bytes = replace_field(&bytes, "StartFragment", &format!("{sf:010}"));
        let bytes = replace_field(&bytes, "EndFragment", &format!("{ef:010}"));
        assert_eq!(parse_cf_html(&bytes).unwrap(), "real");
    }

    #[test]
    fn rejects_invalid_numeric_fragment_offsets_even_with_markers_present() {
        let fragment = "<p>坏偏移</p>";
        let cases = [
            (Offset::Literal(9_999_999_999), Offset::Auto),
            (Offset::Auto, Offset::Literal(1)),
            (Offset::Literal(-2), Offset::Auto),
            (Offset::Auto, Offset::Literal(-2)),
            (Offset::Literal(9_999), Offset::Auto),
            (Offset::Auto, Offset::Literal(9_999)),
            (Offset::Literal(isize::MAX), Offset::Auto),
            (Offset::Literal(isize::MIN), Offset::Auto),
            (Offset::Auto, Offset::Literal(-1)),
            (Offset::Literal(-1), Offset::Auto),
        ];
        for (sf, ef) in cases {
            let bytes = build_bytes(
                PREFIX.as_bytes(),
                fragment.as_bytes(),
                SUFFIX.as_bytes(),
                Offset::Auto,
                Offset::Auto,
                sf,
                ef,
            );
            assert!(
                parse_cf_html(&bytes).is_err(),
                "invalid fragment offsets must be rejected: {:?}",
                String::from_utf8_lossy(&bytes[..bytes.len().min(160)])
            );
        }

        let good = standard(fragment);
        let sf = field_value(&good, "StartFragment");
        let ef = field_value(&good, "EndFragment");
        for bad in [
            replace_field(&good, "StartFragment", &format!("{:010}", sf + 4)),
            replace_field(&good, "StartFragment", "abc"),
            replace_field(&good, "EndFragment", &format!("{:010}", sf.saturating_sub(1))),
            replace_field(&good, "StartFragment", &format!("{:010}", ef + 1)),
            replace_field(&good, "EndFragment", &format!("{:010}", good.len() + 1)),
        ] {
            assert!(parse_cf_html(&bad).is_err());
        }
    }

    #[test]
    fn rejects_contradictory_or_out_of_range_context_offsets() {
        let fragment = "<p>上下文</p>";
        let cases = [
            (Offset::Literal(9_999_999_999), Offset::Auto),
            (Offset::Auto, Offset::Literal(9_999_999_999)),
            (Offset::Auto, Offset::Literal(1)),
            (Offset::Literal(9_999), Offset::Auto),
        ];
        for (sh, eh) in cases {
            let bytes = build_bytes(
                PREFIX.as_bytes(),
                fragment.as_bytes(),
                SUFFIX.as_bytes(),
                sh,
                eh,
                Offset::Auto,
                Offset::Auto,
            );
            assert!(parse_cf_html(&bytes).is_err());
        }

        let long_fragment = format!("<p>{}</p>", "字".repeat(400));
        let bytes = build_bytes(
            PREFIX.as_bytes(),
            long_fragment.as_bytes(),
            SUFFIX.as_bytes(),
            Offset::Literal(700),
            Offset::Literal(300),
            Offset::Auto,
            Offset::Auto,
        );
        assert!(parse_cf_html(&bytes).is_err());

        // StartFragment before StartHTML.
        let bytes = build_bytes(
            PREFIX.as_bytes(),
            fragment.as_bytes(),
            SUFFIX.as_bytes(),
            Offset::Auto,
            Offset::Auto,
            Offset::Literal(10),
            Offset::Auto,
        );
        assert!(parse_cf_html(&bytes).is_err());
    }

    #[test]
    fn rejects_utf8_boundary_splits_and_invalid_bytes() {
        let fragment = "<p>中文边界</p>";
        let good = standard(fragment);
        let sf = field_value(&good, "StartFragment");
        let ef = field_value(&good, "EndFragment");
        // '<p>' is 3 bytes; 中 is 3 bytes; '</p>' is 4 bytes. Splitting inside 中/界 is invalid.
        for split in [4usize, 5] {
            let bad = replace_field(&good, "StartFragment", &format!("{:010}", sf + split));
            assert!(parse_cf_html(&bad).is_err(), "start split {split} must be rejected");
        }
        for split in [5usize, 6] {
            let bad = replace_field(&good, "EndFragment", &format!("{:010}", ef - split));
            assert!(parse_cf_html(&bad).is_err(), "end split {split} must be rejected");
        }
        let mut invalid = good;
        let at = field_value(&invalid, "StartFragment") + 4;
        invalid[at] = 0xff;
        assert!(parse_cf_html(&invalid).is_err());
    }

    #[test]
    fn decodes_utf16le_fragment_with_bom() {
        let mut fragment = vec![0xff, 0xfe];
        for unit in "中文".encode_utf16() {
            fragment.extend_from_slice(&unit.to_le_bytes());
        }
        let bytes = build_bytes(
            PREFIX.as_bytes(),
            &fragment,
            SUFFIX.as_bytes(),
            Offset::Auto,
            Offset::Auto,
            Offset::Auto,
            Offset::Auto,
        );
        assert_eq!(parse_cf_html(&bytes).unwrap(), "中文");

        let mut odd = fragment.clone();
        odd.push(0);
        let bytes = build_bytes(
            PREFIX.as_bytes(),
            &odd,
            SUFFIX.as_bytes(),
            Offset::Auto,
            Offset::Auto,
            Offset::Auto,
            Offset::Auto,
        );
        assert!(parse_cf_html(&bytes).is_err());
    }

    #[test]
    fn accepts_trailing_nul_padding_and_rejects_embedded_nul() {
        let fragment = "<p>填充</p>";
        let mut padded = standard(fragment);
        padded.extend_from_slice(&[0, 0, 0]);
        assert_eq!(parse_cf_html(&padded).unwrap(), fragment);

        let bytes = standard("<p>a</p>\0\0");
        assert_eq!(parse_cf_html(&bytes).unwrap(), "<p>a</p>");

        let bytes = standard("<p>a\0b</p>");
        assert!(parse_cf_html(&bytes).is_err());
    }

    #[test]
    fn wraps_table_part_fragments_once_and_keeps_nested_tables() {
        assert_eq!(
            parse_cf_html(&standard("<tr><td>甲</td><td>乙</td></tr>")).unwrap(),
            "<table><tr><td>甲</td><td>乙</td></tr></table>"
        );
        assert_eq!(
            parse_cf_html(&standard("<td>甲</td><td>乙</td>")).unwrap(),
            "<table><tr><td>甲</td><td>乙</td></tr></table>"
        );
        assert_eq!(
            parse_cf_html(&standard("<TBODY><TR><TH>甲</TH></TR></TBODY>")).unwrap(),
            "<table><TBODY><TR><TH>甲</TH></TR></TBODY></table>"
        );
        assert_eq!(
            parse_cf_html(&standard("  <tr><td>甲</td></tr>")).unwrap(),
            "<table>  <tr><td>甲</td></tr></table>"
        );
        let nested = "<tr><td><table><tr><td>内</td></tr></table></td></tr>";
        assert_eq!(
            parse_cf_html(&standard(nested)).unwrap(),
            format!("<table>{nested}</table>")
        );
        let full = "<table><tr><td><table><tr><td>内</td></tr></table></td></tr></table>";
        assert_eq!(parse_cf_html(&standard(full)).unwrap(), full);
        let paragraph = "<p>甲</p>";
        assert_eq!(parse_cf_html(&standard(paragraph)).unwrap(), paragraph);
    }

    #[test]
    fn marker_only_clipboard_must_identify_one_fragment_before_the_terminator() {
        let pair = "<!--StartFragment-->A<!--EndFragment-->";
        for data in [format!("{pair}{pair}"), format!("\0{pair}"), format!("<!--StartFragment-->{pair}")] {
            assert!(parse_cf_html(format!("Version:1.0\r\n<html>{data}</html>").as_bytes()).is_err());
        }
    }

    #[test]
    fn spreadsheet_column_definitions_keep_their_table_rows() {
        let fragment = "<col width=80><tbody><tr><td>样例</td></tr></tbody>";
        assert_eq!(parse_cf_html(&standard(fragment)).unwrap(), format!("<table>{fragment}</table>"));
    }

    #[test]
    fn rejects_empty_and_oversize_payloads() {
        assert!(parse_cf_html(&[]).is_err());
        let oversize = vec![b'a'; MAX_HTML_BYTES + 1];
        assert!(parse_cf_html(&oversize).is_err());
    }
}

#[test]
fn conflicting_header_fields_and_numeric_ranges_inside_the_header_are_invalid() {
    let ambiguous = b"Version:1.0\r\nStartFragment:9999\r\nStartFragment:-1\r\nEndFragment:-1\r\n<!--StartFragment-->x<!--EndFragment-->";
    assert!(parse_cf_html(ambiguous).is_err());
    assert!(parse_cf_html(b"Version:1.0\r\nStartFragment:0\r\nEndFragment:7\r\n<html>text</html>").is_err());
}
