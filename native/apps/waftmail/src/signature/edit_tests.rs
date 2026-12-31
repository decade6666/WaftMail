//! 签名编辑内核的合成回归：格式命令、选区、表格、名片、图片、撤销重做与粘贴。

use base64::Engine as _;

use super::clipboard::ClipboardSnapshot;
use super::edit::{chinese_font_size_pt, SignatureEdit};
use super::{Align, SignatureDocument};

fn tiny_png() -> Vec<u8> {
    const PNG: &[u8] = &[
        0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, b'I', b'H', b'D', b'R', 0x00, 0x00, 0x00, 0x01, 0x00,
        0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0a, b'I', b'D', b'A', b'T',
        0x78, 0x9c, 0x63, 0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0d, 0x0a, 0x2d, b'b', 0x00, 0x00, 0x00, 0x00, b'I', b'E',
        b'N', b'D', 0xae, 0x42, 0x60, 0x82,
    ];
    PNG.to_vec()
}

fn png_header(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = vec![0u8; 24];
    bytes[..8].copy_from_slice(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);
    bytes[8..12].copy_from_slice(&13u32.to_be_bytes());
    bytes[12..16].copy_from_slice(b"IHDR");
    bytes[16..20].copy_from_slice(&width.to_be_bytes());
    bytes[20..24].copy_from_slice(&height.to_be_bytes());
    bytes
}

fn edit(html: &str) -> SignatureEdit {
    SignatureEdit::new(SignatureDocument::from_html(html).unwrap())
}

fn edit_plain(text: &str) -> SignatureEdit {
    SignatureEdit::new(SignatureDocument::from_plain(text))
}

#[test]
fn signature_edit_formats_selection_and_reports_state() {
    let mut e = edit("<p>你好世界</p>");
    e.set_selection(0, 6); // 你好
    assert_eq!(e.selection_text(), "你好");
    assert!(e.toggle_bold());
    assert!(e.format_state().bold);
    assert!(e.toggle_italic());
    assert!(e.toggle_underline());
    assert!(e.toggle_strike());
    e.set_font_family(Some("\"Microsoft YaHei\", sans-serif")).unwrap();
    e.set_font_size_pt(Some(12.0)).unwrap();
    e.set_text_color(Some("#1259aa")).unwrap();
    e.set_background_color(Some("#ffff00")).unwrap();
    let html = e.document().html();
    assert!(html.contains("<strong>"), "{html}");
    assert!(html.contains("<em>"), "{html}");
    assert!(html.contains("<u>"), "{html}");
    assert!(html.contains("<s>"), "{html}");
    assert!(html.contains("font-family: Microsoft YaHei, sans-serif;"), "{html}");
    assert!(html.contains("font-size: 12pt;"), "{html}");
    assert!(html.contains("color: rgb(18, 89, 170);"), "{html}");
    assert!(html.contains("background-color: rgb(255, 255, 0);"), "{html}");
    let state = e.format_state();
    assert_eq!(state.font_size_pt, Some(12.0));
    assert_eq!(state.font_family.as_deref(), Some("Microsoft YaHei, sans-serif"));
    assert_eq!(state.color.as_deref(), Some("rgb(18, 89, 170)"));
    assert_eq!(state.background.as_deref(), Some("rgb(255, 255, 0)"));
    assert!(e.clear_formatting());
    let html = e.document().html();
    assert_eq!(html, "<p>你好世界</p>");
    assert_eq!(e.text(), "你好世界");
}

#[test]
fn signature_edit_link_commands_use_the_parse_whitelist() {
    let mut e = edit("<p>链接文字</p>");
    e.set_selection(0, 12);
    e.set_link("https://example.test/a?b=1&c=2").unwrap();
    assert!(e.document().html().contains(r#"<a href="https://example.test/a?b=1&amp;c=2">链接文字</a>"#));
    assert_eq!(e.format_state().link.as_deref(), Some("https://example.test/a?b=1&c=2"));
    for bad in ["javascript:alert(1)", "file:///etc/passwd", "data:text/html,x", "vbscript:x", "example.test"] {
        let before = e.document().html();
        let err = e.set_link(bad).unwrap_err();
        assert!(err.contains("链接"), "{bad}: {err}");
        assert_eq!(e.document().html(), before);
    }
    e.set_link("mailto:user@example.test").unwrap();
    assert!(e.document().html().contains(r#"<a href="mailto:user@example.test">"#));
    assert!(e.remove_link());
    assert!(!e.document().html().contains("<a "));
}

#[test]
fn signature_edit_alignment_and_lists() {
    let mut e = edit("<p>一</p><p>二</p>");
    e.set_selection(0, 0);
    assert!(e.set_alignment(Align::Center));
    assert_eq!(e.document().html(), "<p style=\"text-align: center;\">一</p><p>二</p>");
    e.set_selection(0, 3);
    assert!(e.toggle_bullet_list());
    assert!(e.document().html().starts_with("<ul><li><p style=\"text-align: center;\">一</p></li></ul>"), "{}", e.document().html());
    assert!(e.format_state().bullet_list);
    assert!(e.toggle_ordered_list());
    assert!(e.document().html().starts_with("<ol><li><p style=\"text-align: center;\">一</p></li></ol>"), "{}", e.document().html());
    assert!(e.format_state().ordered_list);
    assert!(e.toggle_ordered_list());
    assert!(e.document().html().starts_with("<p style=\"text-align: center;\">一</p>"), "{}", e.document().html());
}

#[test]
fn signature_edit_table_insert_edit_cell_and_remove() {
    let mut e = edit_plain("");
    e.insert_table(2, 2).unwrap();
    let html = e.document().html();
    assert!(html.starts_with("<table><tbody><tr><td><p></p></td><td><p></p></td></tr><tr><td><p></p></td><td><p></p></td></tr></tbody></table>"), "{html}");
    assert!(e.format_state().in_table);
    assert!(e.insert_text("甲"));
    assert!(e.document().html().contains("<td><p>甲</p></td>"), "{}", e.document().html());
    e.set_selection(4, 4); // second cell starts after "甲" and its separator
    assert!(e.insert_text("乙"));
    assert!(e.document().html().contains("<td><p>乙</p></td>"), "{}", e.document().html());
    e.set_selection(4, 7);
    assert!(e.toggle_bold());
    assert!(e.document().html().contains("<td><p><strong>乙</strong></p></td>"), "{}", e.document().html());
    e.set_selection(0, 0);
    assert!(e.remove_table());
    assert!(!e.document().html().contains("<table"));
    assert!(e.undo());
    assert!(e.document().html().contains("<table><tbody><tr>"));
    assert!(e.insert_table(0, 2).is_err());
    assert!(e.insert_table(2, 100).is_err());
}

#[test]
fn signature_edit_card_inserts_editable_name_and_email() {
    let mut e = edit_plain("前");
    e.insert_card("张三", "zhang@example.test").unwrap();
    let html = e.document().html();
    assert!(html.contains("张三"), "{html}");
    assert!(html.contains(r#"<a href="mailto:zhang@example.test">zhang@example.test</a>"#), "{html}");
    assert!(!html.to_ascii_lowercase().contains("vcard"), "{html}");
    assert_eq!(e.text(), "前\n张三\nzhang@example.test");
    for bad in ["", "no-at", "a b@example.test", "x\"@example.test", "a@b\nc"] {
        assert!(e.insert_card("李四", bad).is_err(), "{bad}");
    }
    assert!(e.insert_card("李\n四", "li@example.test").is_err());
    assert!(e.undo());
    assert!(!e.document().html().contains("张三"));
}

#[test]
fn signature_edit_image_validation_replace_missing_and_resize() {
    let mut e = edit(r#"<p>前<img src="file:///absent.png" alt="Logo">后</p>"#);
    assert!(e.has_missing_image());
    assert_eq!(e.flat_text(), "前\u{FFFC}后");
    e.set_selection(3, 3);
    assert!(e.format_state().at_image);
    e.replace_image_bytes(&tiny_png()).unwrap();
    let html = e.document().html();
    assert!(html.contains("data:image/png;base64,"), "{html}");
    assert!(html.contains(r#"alt="Logo""#), "{html}");
    assert!(!e.has_missing_image());

    let bad = e.insert_image_bytes(b"not an image").unwrap_err();
    assert!(bad.contains("图片"), "{bad}");
    let too_many = e.insert_image_bytes(&png_header(3000, 3000)).unwrap_err();
    assert!(too_many.contains("像素") || too_many.contains("400 万"), "{too_many}");

    e.set_selection(3, 6);
    assert!(e.remove_image());
    assert_eq!(e.text(), "前后");
    assert!(!e.document().html().contains("data:image"));
    assert!(e.undo());
    assert!(e.document().html().contains("data:image/png;base64,"));

    let mut e = edit_plain("");
    e.insert_image_bytes(&png_header(4, 2)).unwrap();
    let html = e.document().html();
    assert!(html.contains(r#"width="4" height="2""#), "{html}");
    e.scale_image_to_width(200).unwrap();
    let html = e.document().html();
    assert!(html.contains(r#"width="200" height="100""#), "{html}");
    e.resize_image(Some(80), None).unwrap();
    let html = e.document().html();
    assert!(html.contains(r#"width="80" height="40""#), "{html}");
    assert!(e.resize_image(Some(0), None).is_err());
}

#[test]
fn signature_edit_image_count_and_total_limits() {
    let mut e = edit_plain("");
    let one = tiny_png();
    for _ in 0..super::MAX_IMAGES {
        e.insert_image_bytes(&one).unwrap();
    }
    let err = e.insert_image_bytes(&one).unwrap_err();
    assert!(err.contains("8"), "{err}");
    let mut chunk = tiny_png();
    chunk.resize(800 * 1024, 0);
    let mut e = edit_plain("");
    e.insert_image_bytes(&chunk).unwrap();
    e.insert_image_bytes(&chunk).unwrap();
    let err = e.insert_image_bytes(&chunk).unwrap_err();
    assert!(err.contains("总大小") || err.contains("2 MiB"), "{err}");
}

#[test]
fn signature_edit_undo_redo_and_selection_replacement_with_chinese() {
    let mut e = edit("<p>甲乙丙</p>");
    e.set_selection(3, 6); // 乙
    assert_eq!(e.selection_text(), "乙");
    assert!(e.insert_text("X"));
    assert_eq!(e.text(), "甲X丙");
    assert!(e.undo());
    assert_eq!(e.text(), "甲乙丙");
    assert!(e.redo());
    assert_eq!(e.text(), "甲X丙");
    e.set_selection(0, 4); // 甲X
    assert!(e.insert_text("中文"));
    assert_eq!(e.text(), "中文丙");
    assert_eq!(e.selection(), super::edit::SelectionState::new(6, 6));
    assert!(e.backspace());
    assert_eq!(e.text(), "中丙");
    e.set_selection(0, 0);
    assert!(e.delete_forward());
    assert_eq!(e.text(), "丙");
}

#[test]
fn signature_edit_ime_like_range_replacement_and_cross_paragraph_merge() {
    let mut e = edit("<p>ab</p>");
    e.set_selection(1, 1);
    assert!(e.replace_range(1, 1, "中文"));
    assert_eq!(e.text(), "a中文b");
    assert!(e.replace_range(1, 7, "汉字"));
    assert_eq!(e.text(), "a汉字b");
    let mut e = edit("<p>甲</p><p>乙</p><p>丙</p>");
    let flat = e.flat_text();
    assert_eq!(flat, "甲\n乙\n丙");
    e.set_selection(0, flat.len());
    assert!(e.insert_text("合"));
    assert_eq!(e.text(), "合");
}

#[test]
fn signature_edit_newlines_split_paragraphs_and_cells() {
    let mut e = edit_plain("");
    assert!(e.insert_text("甲\n乙"));
    assert_eq!(e.document().html(), "<p>甲</p><p>乙</p>");
    assert_eq!(e.selection(), super::edit::SelectionState::new(7, 7));

    let mut e = edit_plain("");
    e.insert_table(1, 1).unwrap();
    assert!(e.insert_text("甲\n乙"));
    assert!(e.document().html().contains("<td><p>甲</p><p>乙</p></td>"), "{}", e.document().html());
}

#[test]
fn signature_edit_paste_replaces_selection_and_keeps_plain_literal() {
    let mut e = edit("<p>前文后</p>");
    e.set_selection(3, 6); // 文
    assert!(e.paste_plain("<b>A</b>\r\nB"));
    let text = e.text();
    assert!(text.contains("<b>A</b>"), "{text}");
    assert!(text.contains('B'), "{text}");
    assert!(!e.document().html().contains("<b>"), "{}", e.document().html());

    let mut e = edit("<p>甲后</p>");
    e.set_selection(0, 3);
    let snap = ClipboardSnapshot { plain_text: Some("粗体".into()), ..Default::default() };
    assert!(e.paste_snapshot(&snap).unwrap());
    assert_eq_text(&e, "粗体后");

    let fragment = r#"<p><strong>粗</strong>体</p>"#;
    let cf = {
        let prefix = "<html><body><!--StartFragment-->";
        let suffix = "<!--EndFragment--></body></html>";
        let header_len = format!(
            "Version:0.9\r\nStartHTML:{:010}\r\nEndHTML:{:010}\r\nStartFragment:{:010}\r\nEndFragment:{:010}\r\n",
            0, 0, 0, 0
        )
        .len();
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
    };
    let mut e = edit("<p>甲后</p>");
    e.set_selection(0, 3);
    let snap = ClipboardSnapshot { cf_html: Some(cf), plain_text: None, png: None, dib: None };
    assert!(e.paste_snapshot(&snap).unwrap());
    let html = e.document().html();
    assert!(html.contains("<strong>粗</strong>"), "{html}");
    assert_eq!(e.text(), "粗体后");
}

#[test]
fn signature_edit_keeps_the_suffix_after_the_last_pasted_line() {
    let mut e = edit_plain("前文后");
    e.set_selection(3, 6);
    assert!(e.paste_plain("甲\r\n乙"));
    assert_eq!(e.text(), "前甲\n乙后");
    assert!(e.insert_text("！"));
    assert_eq!(e.text(), "前甲\n乙！后");
}

#[test]
fn signature_edit_replacing_everything_with_a_table_keeps_no_empty_prefix() {
    let mut e = edit_plain("original");
    e.select_all();
    let pasted = SignatureDocument::from_html("<table><tr><td>甲</td><td>乙</td></tr></table>").unwrap();
    assert!(e.paste_document(&pasted));
    assert_eq!(e.html(), pasted.html());
    assert_eq!(e.selection().head, e.flat_text().len());
    assert!(e.undo());
    assert_eq!(e.text(), "original");
}

#[test]
fn signature_edit_counts_existing_images_when_pasting() {
    let mut e = edit_plain("Hi");
    let png = tiny_png();
    for _ in 0..super::MAX_IMAGES {
        e.insert_image_bytes(&png).unwrap();
    }
    let original = e.html();
    let snap = ClipboardSnapshot { png: Some(png), ..Default::default() };
    assert!(e.paste_snapshot(&snap).is_err());
    assert_eq!(e.html(), original);
    assert!(e.undo());
    assert_ne!(e.html(), original);
}

fn assert_eq_text(e: &SignatureEdit, expected: &str) {
    assert_eq!(e.text(), expected);
}

#[test]
fn signature_edit_paste_error_leaves_document_unchanged() {
    let mut e = edit("<p>保留</p>");
    e.set_selection(0, 6);
    let big = vec![0u8; super::MAX_IMAGE_BYTES + 1];
    let uri = format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(&big));
    let fragment = format!("<p><img src=\"{uri}\"></p>");
    let prefix = "<html><body><!--StartFragment-->";
    let suffix = "<!--EndFragment--></body></html>";
    let header_len = format!(
        "Version:0.9\r\nStartHTML:{:010}\r\nEndHTML:{:010}\r\nStartFragment:{:010}\r\nEndFragment:{:010}\r\n",
        0, 0, 0, 0
    )
    .len();
    let start_fragment = header_len + prefix.len();
    let end_fragment = start_fragment + fragment.len();
    let end_html = end_fragment + suffix.len();
    let mut cf = format!(
        "Version:0.9\r\nStartHTML:{header_len:010}\r\nEndHTML:{end_html:010}\r\nStartFragment:{start_fragment:010}\r\nEndFragment:{end_fragment:010}\r\n"
    )
    .into_bytes();
    cf.extend_from_slice(prefix.as_bytes());
    cf.extend_from_slice(fragment.as_bytes());
    cf.extend_from_slice(suffix.as_bytes());
    let snap = ClipboardSnapshot { cf_html: Some(cf), plain_text: Some("fallback".into()), png: None, dib: None };
    assert!(e.paste_snapshot(&snap).is_err());
    assert_eq!(e.text(), "保留");
    assert_eq!(e.document().html(), "<p>保留</p>");
}

#[test]
fn signature_edit_chinese_font_size_names() {
    assert_eq!(chinese_font_size_pt("小四"), Some(12.0));
    assert_eq!(chinese_font_size_pt("五号"), Some(10.5));
    assert_eq!(chinese_font_size_pt("初号"), Some(42.0));
    assert_eq!(chinese_font_size_pt("不存在"), None);
    let mut e = edit("<p>字</p>");
    e.set_selection(0, 3);
    assert!(e.set_font_size_pt(Some(300.0)).is_err());
    assert!(e.set_font_family(Some("bad;font")).is_err());
    assert!(e.set_text_color(Some("url(https://evil.test)")).is_err());
}

#[test]
fn signature_edit_collapsed_pending_style_applies_to_typed_text() {
    let mut e = edit("<p>字</p>");
    e.set_selection(3, 3);
    assert!(e.toggle_bold());
    assert!(e.format_state().bold);
    assert!(e.insert_text("粗"));
    assert_eq!(e.document().html(), "<p>字<strong>粗</strong></p>");
    assert_eq!(e.format_state().bold, true);
    assert!(e.insert_text("还粗"));
    assert_eq!(e.document().html(), "<p>字<strong>粗还粗</strong></p>");
}

#[test]
fn signature_edit_selects_missing_images_for_manual_replacement() {
    let mut e = edit(r#"<p><img src="file:///a.png" alt="一"><img src="file:///b.png" alt="二"></p>"#);
    assert!(e.has_missing_image());
    assert!(e.select_first_missing_image());
    assert!(e.format_state().at_image);
    e.replace_image_bytes(&tiny_png()).unwrap();
    assert!(e.has_missing_image());
    assert!(e.select_first_missing_image());
    e.replace_image_bytes(&tiny_png()).unwrap();
    assert!(!e.has_missing_image());
    assert!(!e.select_first_missing_image());
    assert_eq!(e.document().html().matches("data:image/png;base64,").count(), 2);
}

#[test]
fn signature_edit_select_all_delete_clears_content() {
    let mut e = edit("<p>甲</p><table><tr><td>乙</td></tr></table>");
    e.select_all();
    assert!(e.insert_text(""));
    assert_eq!(e.text(), "");
    assert!(!e.document().html().contains("乙"));
    assert!(e.undo());
    assert_eq!(e.text(), "甲\n乙");
}
