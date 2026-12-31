//! 签名导入补充回归：默认图片校验、缺图占位嵌套限制、CSS 带引号字体名。

use base64::Engine as _;

use super::*;

fn png_header(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = vec![0u8; 24];
    bytes[..8].copy_from_slice(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);
    bytes[8..12].copy_from_slice(&13u32.to_be_bytes());
    bytes[12..16].copy_from_slice(b"IHDR");
    bytes[16..20].copy_from_slice(&width.to_be_bytes());
    bytes[20..24].copy_from_slice(&height.to_be_bytes());
    bytes
}

fn data_uri(mime: &str, bytes: &[u8]) -> String {
    format!("data:image/{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes))
}

#[test]
fn signature_default_validator_rejects_pixel_limit_overrun() {
    let uri = data_uri("png", &png_header(3000, 3000));
    let err = SignatureDocument::from_html(&format!(r#"<p><img src="{uri}"></p>"#)).unwrap_err();
    assert!(err.contains("400 万") || err.contains("像素"), "{err}");
    let ok = data_uri("png", &png_header(2000, 2000));
    assert!(SignatureDocument::from_html(&format!(r#"<p><img src="{ok}"></p>"#)).is_ok());
}

#[test]
fn signature_missing_image_placeholder_text_respects_nesting_limit() {
    let nested = format!(
        r#"<p><span data-missing-image="1">{}缺失文字{}</span></p>"#,
        "<span>".repeat(MAX_NESTING + 2),
        "</span>".repeat(MAX_NESTING + 2)
    );
    let err = SignatureDocument::from_html(&nested).unwrap_err();
    assert!(err.contains("嵌套"), "{err}");
    let shallow = format!(
        r#"<p><span data-missing-image="1">{}缺失文字{}</span></p>"#,
        "<span>".repeat(4),
        "</span>".repeat(4)
    );
    let doc = SignatureDocument::from_html(&shallow).unwrap();
    assert_eq!(doc.text(), "缺失文字");
}

#[test]
fn signature_css_double_quoted_font_families_are_kept() {
    let html = r#"<p><span style='font-family:"Microsoft YaHei", "Segoe UI", sans-serif'>字</span></p>"#;
    let doc = SignatureDocument::from_html(html).unwrap();
    let out = doc.html();
    assert!(out.contains("font-family: Microsoft YaHei, Segoe UI, sans-serif;"), "{out}");
    let reparsed = SignatureDocument::from_html(&out).unwrap();
    assert_eq!(reparsed.html(), out);
    let bad = r#"<p><span style='font-family:"Arial\";color:red'>字</span></p>"#;
    let doc = SignatureDocument::from_html(bad).unwrap();
    let out = doc.html();
    assert!(!out.contains("font-family"), "{out}");
    assert!(!out.contains("color: red"), "{out}");
}
