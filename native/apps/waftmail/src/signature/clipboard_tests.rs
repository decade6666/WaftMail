//! 合成剪贴板夹具：CF_HTML 字节偏移、非 ASCII、缺图补图、PNG/DIB、限制与回退。

use base64::Engine as _;

use super::clipboard::{dib_to_png, parse_cf_html, resolve_paste, ClipboardSnapshot};
use super::{ImageMime, ImageSource, Inline, SignatureDocument, MAX_HTML_BYTES};

fn tiny_png() -> Vec<u8> {
    const PNG: &[u8] = &[
        0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, b'I', b'H', b'D', b'R', 0x00, 0x00, 0x00, 0x01, 0x00,
        0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0a, b'I', b'D', b'A', b'T',
        0x78, 0x9c, 0x63, 0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0d, 0x0a, 0x2d, b'b', 0x00, 0x00, 0x00, 0x00, b'I', b'E',
        b'N', b'D', 0xae, 0x42, 0x60, 0x82,
    ];
    PNG.to_vec()
}

/// Builds a Windows CF_HTML payload with 10-digit byte offsets and a Chinese fragment.
fn cf_html(fragment: &str) -> Vec<u8> {
    let prefix = "<html><body><!--StartFragment-->";
    let suffix = "<!--EndFragment--></body></html>";
    let header_len = format!(
        "Version:0.9\r\nStartHTML:{:010}\r\nEndHTML:{:010}\r\nStartFragment:{:010}\r\nEndFragment:{:010}\r\n",
        0, 0, 0, 0
    )
    .len();
    let start_html = header_len;
    let start_fragment = start_html + prefix.len();
    let end_fragment = start_fragment + fragment.as_bytes().len();
    let end_html = end_fragment + suffix.len();
    let mut out = format!(
        "Version:0.9\r\nStartHTML:{start_html:010}\r\nEndHTML:{end_html:010}\r\nStartFragment:{start_fragment:010}\r\nEndFragment:{end_fragment:010}\r\n"
    )
    .into_bytes();
    out.extend_from_slice(prefix.as_bytes());
    out.extend_from_slice(fragment.as_bytes());
    out.extend_from_slice(suffix.as_bytes());
    out
}

fn snapshot(cf_html: Option<Vec<u8>>, plain: Option<&str>) -> ClipboardSnapshot {
    ClipboardSnapshot { cf_html, plain_text: plain.map(str::to_string), png: None, dib: None }
}

#[test]
fn signature_cf_html_offsets_are_bytes_with_chinese_text() {
    let fragment = r#"<p><strong>中文</strong>签名</p>"#;
    let bytes = cf_html(fragment);
    assert_eq!(parse_cf_html(&bytes).unwrap(), fragment);
    let doc = resolve_paste(&snapshot(Some(bytes), Some("<b>literal</b>"))).unwrap().unwrap();
    assert_eq_doc(&doc, "<p><strong>中文</strong>签名</p>");
}

fn assert_eq_doc(doc: &SignatureDocument, expected_html: &str) {
    assert_eq!(doc.html(), expected_html);
    assert_eq!(doc.text(), SignatureDocument::from_html(expected_html).unwrap().text());
}

#[test]
fn signature_cf_html_bad_offsets_fall_back_to_plain_text_safely() {
    fn corrupt(bytes: &[u8], field: &str, value: &str) -> Vec<u8> {
        let text = String::from_utf8(bytes.to_vec()).unwrap();
        let key = format!("{field}:");
        let at = text.find(&key).unwrap() + key.len();
        let mut out = text.into_bytes();
        out.splice(at..at + 10, value.bytes());
        out
    }
    fn field_value(bytes: &[u8], field: &str) -> usize {
        let text = String::from_utf8(bytes.to_vec()).unwrap();
        let key = format!("{field}:");
        let at = text.find(&key).unwrap() + key.len();
        text[at..at + 10].parse().unwrap()
    }
    let good = cf_html("<p>安全</p>");
    let cases = vec![
        corrupt(&good, "StartFragment", "9999999999"),
        corrupt(&good, "EndFragment", "0000000001"),
        corrupt(&good, "EndHTML", "0000000001"),
        corrupt(&good, "StartFragment", &format!("{:010}", field_value(&good, "StartFragment") + 4)),
        good[..good.iter().position(|&b| b == b'S').unwrap()].to_vec(),
        b"Version:0.9\r\nStartHTML:1\r\n".to_vec(),
    ];
    for bad in cases {
        assert!(parse_cf_html(&bad).is_err(), "bad offsets must be rejected: {:?}", String::from_utf8_lossy(&bad[..bad.len().min(160)]));
        let doc = resolve_paste(&snapshot(Some(bad.clone()), Some("<b>A</b>\r\nB"))).unwrap().unwrap();
        assert_eq!(doc.html(), "<p>&lt;b&gt;A&lt;/b&gt;</p><p>B</p>");
        assert!(resolve_paste(&snapshot(Some(bad), None)).unwrap().is_none());
    }
}

#[test]
fn signature_paste_plain_text_keeps_literal_tags() {
    let doc = resolve_paste(&snapshot(None, Some("<b>A</b>\r\nB"))).unwrap().unwrap();
    assert_eq!(doc.html(), "<p>&lt;b&gt;A&lt;/b&gt;</p><p>B</p>");
}

#[test]
fn signature_cf_html_missing_image_is_filled_from_single_clipboard_png() {
    let fragment = r#"<p>前<img src="file:///absent.png" alt="Logo">后</p>"#;
    let mut snap = snapshot(Some(cf_html(fragment)), Some("前后"));
    snap.png = Some(tiny_png());
    let doc = resolve_paste(&snap).unwrap().unwrap();
    let out = doc.html();
    assert!(out.contains("data:image/png;base64,"), "{out}");
    assert!(out.contains(r#"alt="Logo""#), "{out}");
    assert!(!out.contains("file:"), "{out}");
    assert!(!out.contains("data-missing-image"), "{out}");
    let reparsed = SignatureDocument::from_html(&out).unwrap();
    assert_eq!(reparsed.html(), out);

    // Two missing images: no guess, both stay placeholders.
    let two = r#"<p><img src="file:///a.png"><img src="file:///b.png"></p>"#;
    let mut snap = snapshot(Some(cf_html(two)), None);
    snap.png = Some(tiny_png());
    let out = resolve_paste(&snap).unwrap().unwrap().html();
    assert_eq!(out.matches("data-missing-image").count(), 2, "{out}");
    assert!(!out.contains("data:image/png"), "{out}");

    // Embedded data wins; the one missing image gets the clipboard image.
    let embedded = format!(
        r#"<p><img src="data:image/png;base64,{}" alt="内嵌"><img src="file:///missing.png" alt="缺"></p>"#,
        base64::engine::general_purpose::STANDARD.encode(tiny_png())
    );
    let mut snap = snapshot(Some(cf_html(&embedded)), None);
    snap.png = Some(tiny_png());
    let out = resolve_paste(&snap).unwrap().unwrap().html();
    assert_eq!(out.matches("data:image/png;base64,").count(), 2, "{out}");
    assert!(!out.contains("data-missing-image"), "{out}");
}

#[test]
fn signature_cf_html_missing_image_is_filled_from_single_clipboard_dib() {
    let dib = synthetic_dib();
    let fragment = r#"<p><img src="file:///absent.png" alt="Logo"></p>"#;
    let mut snap = snapshot(Some(cf_html(fragment)), None);
    snap.dib = Some(dib);
    let doc = resolve_paste(&snap).unwrap().unwrap();
    let out = doc.html();
    assert!(out.contains("data:image/png;base64,"), "{out}");
    assert!(!out.contains("data-missing-image"), "{out}");
    let img = find_first_image(&doc).expect("image inserted");
    match img.source {
        ImageSource::Data { mime, .. } => assert_eq!(mime, ImageMime::Png),
        ImageSource::Missing => panic!("expected data image"),
    }
}

fn find_first_image(doc: &SignatureDocument) -> Option<&super::Image> {
    fn in_blocks(blocks: &[super::Block]) -> Option<&super::Image> {
        for block in blocks {
            match block {
                super::Block::Paragraph(p) => {
                    for inline in &p.inlines {
                        if let Inline::Image(img) = inline {
                            return Some(img);
                        }
                    }
                }
                super::Block::List(l) => {
                    for item in &l.items {
                        if let Some(img) = in_blocks(item) {
                            return Some(img);
                        }
                    }
                }
                super::Block::Table(t) => {
                    for row in &t.rows {
                        for cell in row {
                            if let Some(img) = in_blocks(&cell.blocks) {
                                return Some(img);
                            }
                        }
                    }
                }
            }
        }
        None
    }
    in_blocks(&doc.blocks)
}

/// 2x2, 24-bit bottom-up DIB: bottom row blue/green, top row red/white.
fn synthetic_dib() -> Vec<u8> {
    let mut dib = Vec::new();
    dib.extend_from_slice(&40u32.to_le_bytes());
    dib.extend_from_slice(&2i32.to_le_bytes());
    dib.extend_from_slice(&2i32.to_le_bytes());
    dib.extend_from_slice(&1u16.to_le_bytes());
    dib.extend_from_slice(&24u16.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes());
    dib.extend_from_slice(&16u32.to_le_bytes());
    dib.extend_from_slice(&[0u8; 16]);
    let row = |b: u8, g: u8, r: u8, b2: u8, g2: u8, r2: u8| {
        let mut bytes = vec![b, g, r, b2, g2, r2];
        bytes.extend_from_slice(&[0, 0]);
        bytes
    };
    dib.extend_from_slice(&row(255, 0, 0, 0, 255, 0));
    dib.extend_from_slice(&row(0, 0, 255, 255, 255, 255));
    dib
}

#[test]
fn signature_dib_to_png_converts_24bit_bottom_up() {
    let png = dib_to_png(&synthetic_dib()).unwrap();
    assert!(png.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]));
    let (mime, width, height) = waftmail_core::AccountProfile::validate_signature_image(&png).unwrap();
    assert_eq!((mime, width, height), ("image/png", 2, 2));
    let decoder = png::Decoder::new(std::io::Cursor::new(&png));
    let mut reader = decoder.read_info().unwrap();
    let mut buf = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut buf).unwrap();
    assert_eq!((info.width, info.height), (2, 2));
    let rgba = &buf[..info.buffer_size()];
    assert_eq!(&rgba[0..4], &[255, 0, 0, 255], "top-left red");
    assert_eq!(&rgba[4..8], &[255, 255, 255, 255], "top-right white");
    assert_eq!(&rgba[8..12], &[0, 0, 255, 255], "bottom-left blue");
    assert_eq!(&rgba[12..16], &[0, 255, 0, 255], "bottom-right green");
    // Malformed DIBs are rejected before allocating.
    assert!(dib_to_png(&[]).is_err());
    assert!(dib_to_png(&[0u8; 20]).is_err());
    let mut huge = synthetic_dib();
    huge[4..8].copy_from_slice(&100_000i32.to_le_bytes());
    huge[8..12].copy_from_slice(&100_000i32.to_le_bytes());
    assert!(dib_to_png(&huge).is_err());
}

#[test]
fn signature_image_only_clipboard_inserts_validated_image() {
    let snap = ClipboardSnapshot { png: Some(tiny_png()), ..Default::default() };
    let doc = resolve_paste(&snap).unwrap().unwrap();
    assert!(doc.html().contains("data:image/png;base64,"));
    let bad = ClipboardSnapshot { png: Some(b"not an image".to_vec()), ..Default::default() };
    let err = resolve_paste(&bad).unwrap_err();
    assert!(err.contains("图片"), "{err}");
}

#[test]
fn signature_cf_html_oversize_or_invalid_image_reports_error() {
    let big = vec![0u8; MAX_HTML_BYTES / 2];
    let uri = format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(&big));
    let fragment = format!(r#"<p><img src="{uri}"></p>"#);
    let mut snap = snapshot(Some(cf_html(&fragment)), Some("fallback"));
    snap.png = Some(tiny_png());
    let err = resolve_paste(&snap).unwrap_err();
    assert!(err.contains("1 MiB"), "{err}");
}
