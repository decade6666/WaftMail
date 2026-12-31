//! 签名文档的回归测试：导入、导出、往返、白名单与限制。

use super::*;
use base64::Engine as _;

/// 1x1 透明 PNG 与最小 JPEG 文件头（合成数据）。
fn tiny_png() -> Vec<u8> {
    const PNG: &[u8] = &[
        0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, b'I', b'H', b'D', b'R', 0x00, 0x00, 0x00, 0x01, 0x00,
        0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0a, b'I', b'D', b'A', b'T',
        0x78, 0x9c, 0x63, 0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0d, 0x0a, 0x2d, b'b', 0x00, 0x00, 0x00, 0x00, b'I', b'E',
        b'N', b'D', 0xae, 0x42, 0x60, 0x82,
    ];
    PNG.to_vec()
}

fn tiny_jpeg() -> Vec<u8> {
    const JPEG: &[u8] = &[
        0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0x00, 0x01, 0x01, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00,
        0xff, 0xdb, 0x00, 0x43, 0x00, 0x08, 0x06, 0x06, 0x07, 0x06, 0x05, 0x08, 0x07, 0x07, 0x07, 0x09, 0x09, 0x08, 0x0a, 0x0c,
        0x14, 0x0d, 0x0c, 0x0b, 0x0b, 0x0c, 0x19, 0x12, 0x13, 0x0f, 0x14, 0x1d, 0x1a, 0x1f, 0x1e, 0x1d, 0x1a, 0x1c, 0x1c, 0x20,
        0x24, 0x2e, 0x27, 0x20, 0x22, 0x2c, 0x23, 0x1c, 0x1c, 0x28, 0x37, 0x29, 0x2c, 0x30, 0x31, 0x34, 0x34, 0x34, 0x1f, 0x27,
        0x39, 0x3d, 0x38, 0x32, 0x3c, 0x2e, 0x33, 0x34, 0x32, 0xff, 0xc0, 0x00, 0x0b, 0x08, 0x00, 0x01, 0x00, 0x01, 0x01, 0x01,
        0x11, 0x00, 0xff, 0xc4, 0x00, 0x14, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0xff, 0xc4, 0x00, 0x14, 0x10, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xff, 0xda, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x3f, 0x00, 0xd2, 0xcf, 0x20, 0xff,
        0xd9,
    ];
    JPEG.to_vec()
}

fn data_uri(mime: &str, bytes: &[u8]) -> String {
    format!("data:image/{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes))
}

fn assert_roundtrip(doc: &SignatureDocument) {
    let html = doc.html();
    let reparsed = SignatureDocument::from_html(&html).expect("canonical html must parse");
    assert_eq!(reparsed.html(), html, "html must be idempotent");
    assert_eq!(reparsed.text(), doc.text(), "text must survive roundtrip");
    assert_eq!(&reparsed, doc, "model must survive roundtrip");
}

#[test]
fn signature_table_fixture_keeps_two_editable_cells() {
    let doc = SignatureDocument::from_html(
        r#"<table><tr><td><strong>甲</strong></td><td><span style="font-size:12pt;color:#1259aa">乙</span></td></tr></table>"#,
    )
    .unwrap();
    assert_eq!(doc.text(), "甲\t乙");
    let html = doc.html();
    assert!(html.contains("<table><tbody><tr>"), "{html}");
    assert!(html.contains("<td><p><strong>甲</strong></p></td>"), "{html}");
    assert!(html.contains(r#"<td><p><span style="font-size: 12pt; color: rgb(18, 89, 170);">乙</span></p></td>"#), "{html}");
    assert_roundtrip(&doc);
}

#[test]
fn signature_literal_plain_html_is_not_parsed_as_markup() {
    let doc = SignatureDocument::from_plain("<b>A</b>\r\nB");
    assert_eq!(doc.text(), "<b>A</b>\nB");
    let html = doc.html();
    assert_eq!(html, "<p>&lt;b&gt;A&lt;/b&gt;</p><p>B</p>");
    assert!(!html.contains("<b>"));
    assert_roundtrip(&doc);
}

#[test]
fn signature_plain_preserves_newlines_spaces_and_unicode() {
    let plain = "第一行\n\n  缩进 两个空格\n最后一行";
    let doc = SignatureDocument::from_plain(plain);
    assert_eq!(doc.text(), plain);
    assert_roundtrip(&doc);
    assert_eq_plain_roundtrip(plain);
}

fn assert_eq_plain_roundtrip(plain: &str) {
    let normalized = plain.replace("\r\n", "\n").replace('\r', "\n");
    let doc = SignatureDocument::from_plain(plain);
    let reparsed = SignatureDocument::from_html(&doc.html()).unwrap();
    assert_eq!(reparsed.text(), normalized);
    assert_eq!(reparsed.html(), doc.html());
}

#[test]
fn signature_plain_crlf_normalizes_to_lf_and_empty_stays_empty() {
    let doc = SignatureDocument::from_plain("A\r\nB\rC");
    assert_eq!(doc.text(), "A\nB\nC");
    let empty = SignatureDocument::from_plain("");
    assert_eq_empty(&empty);
    assert_eq!(empty.html(), "");
    assert_eq!(empty.text(), "");
    let blank = SignatureDocument::from_plain("\n");
    assert_eq!(blank.text(), "\n");
    assert_eq!(blank.html(), "<p></p><p></p>");
}

fn assert_eq_empty(doc: &SignatureDocument) {
    assert!(doc.blocks.is_empty());
}

#[test]
fn signature_inline_styles_and_tags_roundtrip() {
    let html = r#"<p style="text-align:center"><b>粗</b><i>斜</i><u>下</u><s>删</s><span style="font-family:'Microsoft YaHei', sans-serif;font-size:10.5pt;color:#ff0000;background-color:#ffff00">格式</span></p>"#;
    let doc = SignatureDocument::from_html(html).unwrap();
    assert_eq!(doc.text(), "粗斜下删格式");
    let out = doc.html();
    assert!(out.starts_with(r#"<p style="text-align: center;">"#), "{out}");
    assert!(out.contains("<strong>粗</strong>"), "{out}");
    assert!(out.contains("<em>斜</em>"), "{out}");
    assert!(out.contains("<u>下</u>"), "{out}");
    assert!(out.contains("<s>删</s>"), "{out}");
    assert!(out.contains("font-size: 10.5pt;"), "{out}");
    assert!(out.contains("color: rgb(255, 0, 0);"), "{out}");
    assert!(out.contains("background-color: rgb(255, 255, 0);"), "{out}");
    assert_roundtrip(&doc);
}

#[test]
fn signature_px_font_size_converts_at_96dpi() {
    let doc = SignatureDocument::from_html(r#"<p><span style="font-size:16px">小四</span><span style="font-size:14px">五号</span></p>"#).unwrap();
    let out = doc.html();
    assert!(out.contains("font-size: 12pt;"), "{out}");
    assert!(out.contains("font-size: 10.5pt;"), "{out}");
    assert_roundtrip(&doc);
}

#[test]
fn signature_lists_and_alignment_roundtrip() {
    let html = r#"<ol start="3"><li>一</li><li><p>二</p><p>续</p></li></ol><ul><li>点</li></ul><p style="text-align:right">右</p>"#;
    let doc = SignatureDocument::from_html(html).unwrap();
    assert_eq!(doc.text(), "一\n二\n续\n点\n右");
    let out = doc.html();
    assert!(out.contains(r#"<ol start="3"><li><p>一</p></li>"#), "{out}");
    assert!(out.contains("<ul><li><p>点</p></li></ul>"), "{out}");
    assert!(out.contains(r#"<p style="text-align: right;">右</p>"#), "{out}");
    assert_roundtrip(&doc);
}

#[test]
fn signature_links_only_allow_http_https_mailto_tel() {
    let html = r#"<p><a href="https://example.test/a?b=1&amp;c=2">安全</a><a href="mailto:a@example.test">信</a><a href="tel:+123">电</a><a href="javascript:alert(1)">坏</a><a href="file:///etc/passwd">文件</a><a href="data:text/html,x">数据</a></p>"#;
    let doc = SignatureDocument::from_html(html).unwrap();
    let out = doc.html();
    assert!(out.contains(r#"<a href="https://example.test/a?b=1&amp;c=2">安全</a>"#), "{out}");
    assert!(out.contains(r#"<a href="mailto:a@example.test">信</a>"#), "{out}");
    assert!(out.contains(r#"<a href="tel:+123">电</a>"#), "{out}");
    assert!(!out.contains("javascript"), "{out}");
    assert!(!out.contains("file:"), "{out}");
    assert!(!out.contains("data:"), "{out}");
    assert_eq!(doc.text(), "安全信电坏文件数据");
    assert_roundtrip(&doc);
}

#[test]
fn signature_dangerous_markup_and_styles_are_dropped() {
    let html = r#"<p onclick="alert(1)" style="background-image:url(https://evil.test/x.png);color:#123456">文<script>alert(1)</script><style>p{color:red}</style><iframe src="https://evil.test"></iframe><!-- 注释 -->本</p>"#;
    let doc = SignatureDocument::from_html(html).unwrap();
    let out = doc.html();
    assert!(!out.contains("script"), "{out}");
    assert!(!out.contains("iframe"), "{out}");
    assert!(!out.contains("onclick"), "{out}");
    assert!(!out.contains("url("), "{out}");
    assert!(!out.contains("<!--"), "{out}");
    assert_eq!(out, r#"<p><span style="color: rgb(18, 52, 86);">文本</span></p>"#);
    assert_roundtrip(&doc);
}

#[test]
fn signature_file_image_path_becomes_missing_placeholder_without_io() {
    let doc = SignatureDocument::from_html(r#"<p>前<img src="file:///absent.png" alt="标志">后</p>"#).unwrap();
    let out = doc.html();
    assert!(!out.contains("file:"), "{out}");
    assert!(out.contains(r#"<span data-missing-image="1">标志</span>"#), "{out}");
    assert_eq!(doc.text(), "前标志后");
    assert_roundtrip(&doc);
}

#[test]
fn signature_png_and_jpeg_data_images_roundtrip_with_src_first() {
    let png = data_uri("png", &tiny_png());
    let jpeg = data_uri("jpeg", &tiny_jpeg());
    let html = format!(r#"<p><img alt="标志" width="120" height="40" src="{png}"><img src="{jpeg}" alt="照片"></p>"#);
    let doc = SignatureDocument::from_html(&html).unwrap();
    let out = doc.html();
    let img1 = format!(r#"<img src="{png}" alt="标志" width="120" height="40">"#);
    let img2 = format!(r#"<img src="{jpeg}" alt="照片">"#);
    assert!(out.contains(&img1), "{out}");
    assert!(out.contains(&img2), "{out}");
    assert!(out.find("<img src=").is_some());
    assert!(!out.contains("base64, "), "no whitespace in base64");
    assert_eq!(doc.text(), "标志照片");
    assert_roundtrip(&doc);
}

#[test]
fn signature_image_mime_and_header_must_match() {
    let mismatched = data_uri("png", &tiny_jpeg());
    let err = SignatureDocument::from_html(&format!(r#"<p><img src="{mismatched}"></p>"#)).unwrap_err();
    assert!(err.contains("图片"), "{err}");
    let bad = "data:image/png;base64,AAAA";
    let err = SignatureDocument::from_html(&format!(r#"<p><img src="{bad}"></p>"#)).unwrap_err();
    assert!(err.contains("图片"), "{err}");
    let bad64 = "data:image/png;base64,@@@";
    let err = SignatureDocument::from_html(&format!(r#"<p><img src="{bad64}"></p>"#)).unwrap_err();
    assert!(err.contains("图片"), "{err}");
}

#[test]
fn signature_image_validator_hook_runs_before_accepting() {
    let uri = data_uri("png", &tiny_png());
    let html = format!(r#"<p><img src="{uri}"></p>"#);
    let calls = std::cell::Cell::new(0usize);
    let validate = |bytes: &[u8]| -> Result<(), String> {
        calls.set(calls.get() + 1);
        assert_eq!(bytes, tiny_png().as_slice());
        Err("拒绝的图片".into())
    };
    let err = SignatureDocument::from_html_validated(&html, &validate).unwrap_err();
    assert_eq!(err, "拒绝的图片");
    assert_eq!(calls.get(), 1);
    let ok = |_: &[u8]| -> Result<(), String> { Ok(()) };
    let doc = SignatureDocument::from_html_validated(&html, &ok).unwrap();
    assert_eq!(doc.html(), format!(r#"<p><img src="{uri}"></p>"#));
}

#[test]
fn signature_image_count_and_size_limits() {
    let uri = data_uri("png", &tiny_png());
    let one = format!(r#"<p><img src="{uri}"></p>"#);
    let nine = one.repeat(MAX_IMAGES + 1);
    let err = SignatureDocument::from_html(&nine).unwrap_err();
    assert!(err.contains("图片"), "{err}");
    let eight = one.repeat(MAX_IMAGES);
    assert!(SignatureDocument::from_html(&eight).is_ok());

    let big = vec![0u8; MAX_IMAGE_BYTES + 1];
    let big_uri = data_uri("png", &big);
    let err = SignatureDocument::from_html(&format!(r#"<p><img src="{big_uri}"></p>"#)).unwrap_err();
    assert!(err.contains("1 MiB"), "{err}");

    let mut chunk = tiny_png();
    chunk.resize(800 * 1024, 0);
    let chunk_uri = data_uri("png", &chunk);
    let mut total = String::new();
    for _ in 0..3 {
        total.push_str(&format!(r#"<p><img src="{chunk_uri}"></p>"#));
    }
    assert!(total.len() < MAX_HTML_BYTES);
    let err = SignatureDocument::from_html(&total).unwrap_err();
    assert!(err.contains("总大小"), "{err}");
}

#[test]
fn signature_html_size_and_nesting_limits() {
    let huge = "a".repeat(MAX_HTML_BYTES + 1);
    let err = SignatureDocument::from_html(&huge).unwrap_err();
    assert!(err.contains("HTML"), "{err}");

    let ok = format!("{}x{}", "<span>".repeat(MAX_NESTING - 1), "</span>".repeat(MAX_NESTING - 1));
    assert!(SignatureDocument::from_html(&ok).is_ok());
    let too_deep = format!("{}x{}", "<span>".repeat(MAX_NESTING + 1), "</span>".repeat(MAX_NESTING + 1));
    let err = SignatureDocument::from_html(&too_deep).unwrap_err();
    assert!(err.contains("嵌套"), "{err}");
}

#[test]
fn signature_whitespace_collapses_but_breaks_and_nbsp_survive() {
    let html = "<p>  a   b\n c <br> d&nbsp;&nbsp;e  </p>";
    let doc = SignatureDocument::from_html(html).unwrap();
    assert_eq!(doc.text(), "a b c\nd  e");
    let out = doc.html();
    assert_eq!(out, "<p>a b c<br>d&nbsp;&nbsp;e</p>");
    assert_roundtrip(&doc);
}

#[test]
fn signature_empty_paragraphs_and_block_boundaries_roundtrip() {
    let html = "<p></p><div><p>甲</p><p></p><p>乙</p></div><div>丙</div>";
    let doc = SignatureDocument::from_html(html).unwrap();
    assert_eq!(doc.text(), "\n甲\n\n乙\n丙");
    assert_roundtrip(&doc);
}

#[test]
fn signature_composite_document_is_idempotent() {
    let png = data_uri("png", &tiny_png());
    let html = format!(
        r#"<p style="text-align:center"><span style="font-family:Arial;font-size:16px;color:#112233;background-color:#eeeeee">抬头</span></p><p><strong>姓名</strong> | <a href="mailto:a@example.test">a@example.test</a></p><ul><li>电话</li></ul><table><tr><td>部门</td><td><img src="{png}" alt="Logo" width="64" height="32"></td></tr></table>"#
    );
    let doc = SignatureDocument::from_html(&html).unwrap();
    let first = doc.html();
    let second = SignatureDocument::from_html(&first).unwrap();
    assert_eq!(second.html(), first);
    assert_eq!(second.text(), doc.text());
}
