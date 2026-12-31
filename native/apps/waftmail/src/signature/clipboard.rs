//! Windows 签名专用剪贴板：安全读取 CF_HTML（按字节校验偏移）、PNG 与 DIB，
//! 并把一次剪贴板快照解析为已净化的签名文档。普通正文粘贴不经过这里。

use base64::Engine as _;

use super::{Align, Block, Image, ImageMime, ImageSource, Inline, Paragraph, SignatureDocument, MAX_IMAGES, MAX_TOTAL_IMAGE_BYTES};

/// 一次剪贴板读取的快照；测试只构造合成数据，不读取真实剪贴板。
#[derive(Clone, Debug, Default)]
pub(crate) struct ClipboardSnapshot {
    /// `HTML Format` 的原始字节（Windows CF_HTML）。
    pub(crate) cf_html: Option<Vec<u8>>,
    /// `CF_UNICODETEXT` 的纯文本。
    pub(crate) plain_text: Option<String>,
    /// `PNG` 注册格式的原始 PNG 字节。
    pub(crate) png: Option<Vec<u8>>,
    /// `CF_DIB`（无文件头的设备无关位图）或带 `BM` 头的 DIB。
    pub(crate) dib: Option<Vec<u8>>,
}

/// 读取当前 Windows 剪贴板；其他平台返回空快照。
pub(crate) fn read_clipboard_snapshot() -> ClipboardSnapshot {
    #[cfg(target_os = "windows")]
    {
        windows_clipboard::read_snapshot()
    }
    #[cfg(not(target_os = "windows"))]
    {
        ClipboardSnapshot::default()
    }
}

/// 解析 CF_HTML 字节：头里的偏移都是字节偏移，片段必须落在有效范围与 UTF-8 字符边界上。
pub(crate) fn parse_cf_html(bytes: &[u8]) -> Result<String, String> {
    if bytes.is_empty() || bytes.len() > 16 * 1024 * 1024 {
        return Err("剪贴板 HTML 数据无效".into());
    }
    let header = parse_cf_header(bytes)?;
    if header.start_html > header.end_html
        || header.start_fragment > header.end_fragment
        || header.end_html > bytes.len()
        || header.start_fragment < header.start_html
        || header.end_fragment > header.end_html
    {
        return Err("剪贴板 HTML 偏移无效".into());
    }
    let fragment = &bytes[header.start_fragment..header.end_fragment];
    decode_html_fragment(fragment)
}

struct CfHeader {
    start_html: usize,
    end_html: usize,
    start_fragment: usize,
    end_fragment: usize,
}

fn parse_cf_header(bytes: &[u8]) -> Result<CfHeader, String> {
    let mut fields: [Option<usize>; 4] = [None; 4];
    let mut pos = 0usize;
    while pos < bytes.len() && pos < 4096 {
        let line_end = bytes[pos..].iter().position(|&b| b == b'\n').map(|i| pos + i).unwrap_or(bytes.len());
        let mut line = &bytes[pos..line_end];
        if line.ends_with(b"\r") {
            line = &line[..line.len() - 1];
        }
        pos = line_end.saturating_add(1);
        if line.is_empty() || line[0] == b'<' {
            break;
        }
        let Some(colon) = line.iter().position(|&b| b == b':') else { break };
        let key = std::str::from_utf8(&line[..colon]).map_err(|_| "剪贴板 HTML 头无效")?;
        let value = std::str::from_utf8(&line[colon + 1..]).map_err(|_| "剪贴板 HTML 头无效")?;
        let slot = match key.to_ascii_lowercase().as_str() {
            "starthtml" => 0,
            "endhtml" => 1,
            "startfragment" => 2,
            "endfragment" => 3,
            _ => continue,
        };
        let trimmed = value.trim();
        if trimmed.is_empty() || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
            return Err("剪贴板 HTML 偏移无效".into());
        }
        let parsed = trimmed.parse::<usize>().map_err(|_| "剪贴板 HTML 偏移无效")?;
        fields[slot] = Some(parsed);
    }
    let [start_html, end_html, start_fragment, end_fragment] = fields;
    Ok(CfHeader {
        start_html: start_html.ok_or("剪贴板 HTML 缺少 StartHTML")?,
        end_html: end_html.ok_or("剪贴板 HTML 缺少 EndHTML")?,
        start_fragment: start_fragment.ok_or("剪贴板 HTML 缺少 StartFragment")?,
        end_fragment: end_fragment.ok_or("剪贴板 HTML 缺少 EndFragment")?,
    })
}

fn decode_html_fragment(fragment: &[u8]) -> Result<String, String> {
    if fragment.starts_with(&[0xef, 0xbb, 0xbf]) {
        return String::from_utf8(fragment[3..].to_vec()).map_err(|_| "剪贴板 HTML 不是有效的 UTF-8".into());
    }
    if fragment.starts_with(&[0xff, 0xfe]) {
        let body = &fragment[2..];
        if body.len() % 2 != 0 {
            return Err("剪贴板 HTML 编码无效".into());
        }
        let units: Vec<u16> = body.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        return String::from_utf16(&units).map_err(|_| "剪贴板 HTML 编码无效".into());
    }
    std::str::from_utf8(fragment).map(str::to_string).map_err(|_| "剪贴板 HTML 不是有效的 UTF-8".into())
}

/// 把一次剪贴板快照解析为签名文档：
/// 1. 合法 CF_HTML 片段按 HTML 净化导入（损坏的 CF_HTML 退回纯文本）；
/// 2. 片段只有一个缺图占位且快照带有效 PNG/DIB 时补上该图；
/// 3. 只有纯文本时按文字粘贴，字面标签不解析；
/// 4. 只有图片时校验后作为单张图片文档。
pub(crate) fn resolve_paste(snapshot: &ClipboardSnapshot) -> Result<Option<SignatureDocument>, String> {
    if let Some(raw) = &snapshot.cf_html {
        match parse_cf_html(raw) {
            Ok(fragment) if !fragment.trim().is_empty() => match SignatureDocument::from_html(&fragment) {
                Ok(mut doc) => {
                    fill_single_missing_image(&mut doc, snapshot);
                    return Ok(Some(doc));
                }
                Err(err) => return Err(err),
            },
            _ => {}
        }
    }
    if let Some(text) = &snapshot.plain_text {
        if !text.is_empty() {
            return Ok(Some(SignatureDocument::from_plain(text)));
        }
    }
    let has_image = snapshot.png.as_ref().is_some_and(|b| !b.is_empty()) || snapshot.dib.as_ref().is_some_and(|b| !b.is_empty());
    if has_image {
        let image = validated_clipboard_image(snapshot).ok_or_else(|| "签名图片必须是有效的 PNG 或 JPEG".to_string())?;
        let inline = Inline::Image(Image {
            source: ImageSource::Data {
                mime: image.mime,
                base64: base64::engine::general_purpose::STANDARD.encode(&image.bytes),
                bytes_len: image.bytes.len(),
            },
            alt: None,
            width: Some(image.width),
            height: Some(image.height),
        });
        return Ok(Some(SignatureDocument {
            blocks: vec![Block::Paragraph(Paragraph { align: Align::Left, inlines: vec![inline] })],
        }));
    }
    Ok(None)
}

struct ValidatedImage {
    mime: ImageMime,
    bytes: Vec<u8>,
    width: u32,
    height: u32,
}

fn validated_clipboard_image(snapshot: &ClipboardSnapshot) -> Option<ValidatedImage> {
    if let Some(png) = snapshot.png.as_ref().filter(|b| !b.is_empty()) {
        if let Ok(image) = validate_bytes(png) {
            return Some(image);
        }
    }
    let dib = snapshot.dib.as_ref().filter(|b| !b.is_empty())?;
    let png = dib_to_png(dib).ok()?;
    validate_bytes(&png).ok()
}

fn validate_bytes(bytes: &[u8]) -> Result<ValidatedImage, String> {
    let (mime_type, width, height) = waftmail_core::AccountProfile::validate_signature_image(bytes)?;
    let mime = match mime_type {
        "image/png" => ImageMime::Png,
        "image/jpeg" => ImageMime::Jpeg,
        _ => return Err("签名图片必须是 PNG 或 JPEG".into()),
    };
    Ok(ValidatedImage { mime, bytes: bytes.to_vec(), width, height })
}

fn fill_single_missing_image(doc: &mut SignatureDocument, snapshot: &ClipboardSnapshot) {
    if count_missing_images(&doc.blocks) != 1 {
        return;
    }
    let Some(image) = validated_clipboard_image(snapshot) else { return };
    let (count, total) = count_data_images(&doc.blocks);
    if count >= MAX_IMAGES || total + image.bytes.len() > MAX_TOTAL_IMAGE_BYTES {
        return;
    }
    replace_first_missing(&mut doc.blocks, &image);
}

fn count_data_images(blocks: &[Block]) -> (usize, usize) {
    let mut count = 0;
    let mut bytes = 0;
    for block in blocks {
        match block {
            Block::Paragraph(p) => {
                for inline in &p.inlines {
                    if let Inline::Image(Image { source: ImageSource::Data { bytes_len, .. }, .. }) = inline {
                        count += 1;
                        bytes += *bytes_len;
                    }
                }
            }
            Block::List(list) => {
                for item in &list.items {
                    let (c, b) = count_data_images(item);
                    count += c;
                    bytes += b;
                }
            }
            Block::Table(table) => {
                for row in &table.rows {
                    for cell in row {
                        let (c, b) = count_data_images(&cell.blocks);
                        count += c;
                        bytes += b;
                    }
                }
            }
        }
    }
    (count, bytes)
}

fn count_missing_images(blocks: &[Block]) -> usize {
    let mut count = 0;
    for block in blocks {
        match block {
            Block::Paragraph(p) => {
                count += p.inlines.iter().filter(|i| matches!(i, Inline::Image(Image { source: ImageSource::Missing, .. }))).count();
            }
            Block::List(list) => {
                for item in &list.items {
                    count += count_missing_images(item);
                }
            }
            Block::Table(table) => {
                for row in &table.rows {
                    for cell in row {
                        count += count_missing_images(&cell.blocks);
                    }
                }
            }
        }
    }
    count
}

fn replace_first_missing(blocks: &mut [Block], image: &ValidatedImage) -> bool {
    for block in blocks {
        match block {
            Block::Paragraph(p) => {
                for inline in &mut p.inlines {
                    if let Inline::Image(img) = inline {
                        if matches!(img.source, ImageSource::Missing) {
                            img.source = ImageSource::Data {
                                mime: image.mime,
                                base64: base64::engine::general_purpose::STANDARD.encode(&image.bytes),
                                bytes_len: image.bytes.len(),
                            };
                            if img.width.is_none() {
                                img.width = Some(image.width);
                            }
                            if img.height.is_none() {
                                img.height = Some(image.height);
                            }
                            return true;
                        }
                    }
                }
            }
            Block::List(list) => {
                for item in &mut list.items {
                    if replace_first_missing(item, image) {
                        return true;
                    }
                }
            }
            Block::Table(table) => {
                for row in &mut table.rows {
                    for cell in row {
                        if replace_first_missing(&mut cell.blocks, image) {
                            return true;
                        }
                    }
                }
            }
        }
    }
    false
}

/// DIB（`CF_DIB`/`CF_DIBV5`，可带 `BM` 文件头）转 PNG；只支持 24/32 位未压缩或位域格式。
pub(crate) fn dib_to_png(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let data = if bytes.starts_with(b"BM") {
        if bytes.len() < 14 {
            return Err("DIB 数据不完整".into());
        }
        &bytes[14..]
    } else {
        bytes
    };
    if data.len() < 40 {
        return Err("DIB 数据不完整".into());
    }
    let header_size = read_u32(data, 0)? as usize;
    if header_size < 40 || header_size > data.len() {
        return Err("DIB 头无效".into());
    }
    let width = read_i32(data, 4)?;
    let raw_height = read_i32(data, 8)?;
    if width <= 0 || raw_height == 0 || width > 100_000 || raw_height.unsigned_abs() > 100_000 {
        return Err("DIB 尺寸无效".into());
    }
    let width = width as u32;
    let height = raw_height.unsigned_abs();
    let pixels = u64::from(width) * u64::from(height);
    if pixels > 4_000_000 {
        return Err("签名图片像素不能超过 400 万".into());
    }
    let bit_count = read_u16(data, 14)?;
    let compression = read_u32(data, 16)?;
    if bit_count != 24 && bit_count != 32 {
        return Err("DIB 仅支持 24 或 32 位图片".into());
    }
    let bytes_per_pixel = (bit_count / 8) as usize;
    let (masks, pixel_offset) = match compression {
        0 => (None, header_size),
        3 => {
            let masks = if header_size >= 52 {
                Some((read_u32(data, 40)?, read_u32(data, 44)?, read_u32(data, 48)?, read_u32(data, 52)?))
            } else if header_size >= 40 && data.len() >= 52 {
                Some((read_u32(data, 40)?, read_u32(data, 44)?, read_u32(data, 48)?, 0))
            } else {
                return Err("DIB 位域无效".into());
            };
            (masks, header_size.max(52))
        }
        _ => return Err("DIB 压缩方式不受支持".into()),
    };
    let stride = (width as usize * bytes_per_pixel).div_ceil(4) * 4;
    let needed = pixel_offset.checked_add(stride.checked_mul(height as usize).ok_or("DIB 尺寸无效")?).ok_or("DIB 尺寸无效")?;
    if data.len() < needed {
        return Err("DIB 数据不完整".into());
    }
    let mut rgba = vec![0u8; pixels as usize * 4];
    let mut all_alpha_zero = true;
    for y in 0..height {
        let src_y = if raw_height > 0 { height - 1 - y } else { y };
        let row_start = pixel_offset + src_y as usize * stride;
        for x in 0..width {
            let at = row_start + x as usize * bytes_per_pixel;
            let (r, g, b, a) = if let Some((rm, gm, bm, am)) = masks {
                let pixel = read_u32(data, at)?;
                let a = if am == 0 { 255 } else { extract_channel(pixel, am) };
                (extract_channel(pixel, rm), extract_channel(pixel, gm), extract_channel(pixel, bm), a)
            } else {
                let b = data[at];
                let g = data[at + 1];
                let r = data[at + 2];
                let a = if bytes_per_pixel == 4 { data[at + 3] } else { 255 };
                (r, g, b, a)
            };
            if a != 0 {
                all_alpha_zero = false;
            }
            let out = ((y * width + x) * 4) as usize;
            rgba[out] = r;
            rgba[out + 1] = g;
            rgba[out + 2] = b;
            rgba[out + 3] = a;
        }
    }
    if bytes_per_pixel == 4 && all_alpha_zero && masks.is_none() {
        for pixel in rgba.chunks_exact_mut(4) {
            pixel[3] = 255;
        }
    }
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(|_| "DIB 转换 PNG 失败".to_string())?;
        writer.write_image_data(&rgba).map_err(|_| "DIB 转换 PNG 失败".to_string())?;
    }
    if out.len() > super::MAX_IMAGE_BYTES {
        return Err(format!("签名图片超过 {} MiB 上限", super::MAX_IMAGE_BYTES / (1024 * 1024)));
    }
    Ok(out)
}

fn extract_channel(pixel: u32, mask: u32) -> u8 {
    if mask == 0 {
        return 0;
    }
    let shift = mask.trailing_zeros();
    let max = (mask >> shift) as u64;
    let value = ((pixel & mask) >> shift) as u64;
    ((value * 255 + max / 2) / max) as u8
}

fn read_u32(data: &[u8], at: usize) -> Result<u32, String> {
    let slice = data.get(at..at + 4).ok_or("DIB 数据不完整")?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_i32(data: &[u8], at: usize) -> Result<i32, String> {
    Ok(read_u32(data, at)? as i32)
}

fn read_u16(data: &[u8], at: usize) -> Result<u16, String> {
    let slice = data.get(at..at + 2).ok_or("DIB 数据不完整")?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

#[cfg(target_os = "windows")]
mod windows_clipboard {
    use std::ffi::c_void;

    use super::ClipboardSnapshot;

    type Handle = *mut c_void;
    type Bool = i32;
    const CF_UNICODETEXT: u32 = 13;
    const CF_DIB: u32 = 8;
    const CF_DIBV5: u32 = 17;
    const MAX_TEXT_BYTES: usize = 8 * 1024 * 1024;
    const MAX_HTML_BYTES: usize = 16 * 1024 * 1024;
    const MAX_IMAGE_BYTES: usize = 32 * 1024 * 1024;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn OpenClipboard(owner: *mut c_void) -> Bool;
        fn CloseClipboard() -> Bool;
        fn GetClipboardData(format: u32) -> Handle;
        fn RegisterClipboardFormatW(name: *const u16) -> u32;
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

    unsafe fn read_format(format: u32, max_bytes: usize) -> Option<Vec<u8>> {
        if format == 0 {
            return None;
        }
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

    fn decode_utf16(bytes: &[u8]) -> Option<String> {
        let units: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
        Some(String::from_utf16_lossy(&units[..end]))
    }

    pub(super) fn read_snapshot() -> ClipboardSnapshot {
        let mut snapshot = ClipboardSnapshot::default();
        let mut opened = false;
        for _ in 0..5 {
            if unsafe { OpenClipboard(std::ptr::null_mut()) } != 0 {
                opened = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        if !opened {
            return snapshot;
        }
        let html_format = register("HTML Format");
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
}
