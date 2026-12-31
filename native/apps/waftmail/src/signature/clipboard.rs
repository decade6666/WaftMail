//! Windows 签名专用剪贴板：读取 CF_HTML、PNG 与 DIB，并把一次剪贴板快照解析为已净化的签名文档。
//! CF_HTML 解析与原始剪贴板读取复用 rich-text 的共享实现；普通正文粘贴不经过这里。

use base64::Engine as _;

pub(crate) use waftmail_rich_text::cf_html::{parse_cf_html, read_clipboard_snapshot, ClipboardSnapshot};

use super::{Align, Block, Image, ImageMime, ImageSource, Inline, Paragraph, SignatureDocument, MAX_IMAGES, MAX_TOTAL_IMAGE_BYTES};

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

#[cfg(test)]
mod shared_parser_tests {
    use super::{parse_cf_html, resolve_paste, ClipboardSnapshot};

    fn standard(fragment: &str) -> Vec<u8> {
        let prefix = "<html><body><!--StartFragment-->";
        let suffix = "<!--EndFragment--></body></html>";
        let header_len = "Version:0.9\r\nStartHTML:0000000000\r\nEndHTML:0000000000\r\nStartFragment:0000000000\r\nEndFragment:0000000000\r\n".len();
        let start_fragment = header_len + prefix.len();
        let end_fragment = start_fragment + fragment.len();
        let end_html = end_fragment + suffix.len();
        let mut out = format!(
            "Version:0.9\r\nStartHTML:{header_len:010}\r\nEndHTML:{end_html:010}\r\nStartFragment:{start_fragment:010}\r\nEndFragment:{end_fragment:010}\r\n"
        )
        .into_bytes();
        out.extend_from_slice(prefix.as_bytes());
        out.extend_from_slice(fragment.as_bytes());
        out.extend_from_slice(suffix.as_bytes());
        out
    }

    fn minus_one_context(fragment: &str) -> Vec<u8> {
        let prefix = "<html><body><!--StartFragment-->";
        let suffix = "<!--EndFragment--></body></html>";
        let header_len = "Version:0.9\r\nStartHTML:-1\r\nEndHTML:-1\r\nStartFragment:0000000000\r\nEndFragment:0000000000\r\n".len();
        let start_fragment = header_len + prefix.len();
        let end_fragment = start_fragment + fragment.len();
        let mut out = format!(
            "Version:0.9\r\nStartHTML:-1\r\nEndHTML:-1\r\nStartFragment:{start_fragment:010}\r\nEndFragment:{end_fragment:010}\r\n"
        )
        .into_bytes();
        out.extend_from_slice(prefix.as_bytes());
        out.extend_from_slice(fragment.as_bytes());
        out.extend_from_slice(suffix.as_bytes());
        out
    }

    #[test]
    fn signature_paste_wraps_table_row_fragment_and_keeps_both_cells() {
        let fragment = "<tr><td><strong>甲</strong></td><td>乙</td></tr>";
        let snap = ClipboardSnapshot { cf_html: Some(standard(fragment)), ..Default::default() };
        let doc = resolve_paste(&snap).unwrap().unwrap();
        assert_eq!(doc.text(), "甲\t乙");
        let html = doc.html();
        assert!(html.contains("<table><tbody><tr>"), "{html}");
        assert!(html.contains("<td><p><strong>甲</strong></p></td>"), "{html}");
        assert!(html.contains("<td><p>乙</p></td>"), "{html}");
    }

    #[test]
    fn signature_paste_accepts_minus_one_context_offsets() {
        let fragment = "<p>安全</p>";
        let bytes = minus_one_context(fragment);
        assert_eq!(parse_cf_html(&bytes).unwrap(), fragment);
        let snap = ClipboardSnapshot { cf_html: Some(bytes), ..Default::default() };
        let doc = resolve_paste(&snap).unwrap().unwrap();
        assert_eq!(doc.html(), "<p>安全</p>");
    }
}
