//! 12-31 排版反馈回归：Office 无框嵌套表格、宽度/内边距/垂直对齐、紧凑段落与分隔条、
//! 最内层表格移除，以及整块排版绘制签名。只用合成数据。

use gpui::{px, App, Pixels, Point, Window};
use waftmail_rich_text::EditorTheme;

use super::edit::SignatureEdit;
use super::view::{cell_padding_px, column_widths, resolved_table_width};
use super::*;

fn office_fixture() -> &'static str {
    r#"<div>
<table class=MsoNormalTable border=0 cellpadding=0 width=500 style='color:rgb(0,0,0);font-family:&quot;lucida Grande&quot;,Verdana;font-size:14px;width:375pt'>
<tbody><tr><td valign=top style='font-family:&quot;Helvetica Neue&quot;,Arial,sans-serif;font-size:12px;padding:9pt'>
<table border=0 cellpadding=0 width=100% style='width:500px'>
<tbody><tr><td valign=top style='padding:0pt'>
<p style='margin:0cm;font-size:11pt'><strong><span style='color:rgb(0,0,0)'>林晓岚</span></strong></p>
<p style='margin:0cm;font-size:10pt'><span style='color:rgb(90,90,90)'>产品经理</span></p>
<p style='margin:0cm;font-size:10pt'><span style='color:rgb(18,89,170)'><span style='font-size:10pt'>澄川科技</span></span></p>
<p style='margin:0cm;font-size:12pt;background:rgb(230,230,230)'><span style='font-size:1pt'>&nbsp;</span></p>
</td></tr></tbody></table>
<p class=MsoNormal style='margin:0cm'><o:p>&nbsp;</o:p></p>
<table border=0 cellpadding=0 width=100% style='width:500px'>
<tbody>
<tr><td valign=top style='width:54pt;padding:1.5pt 7.5pt 1.5pt 0cm'><p style='margin:0cm;font-size:9pt'><span style='color:rgb(90,90,90)'>电话</span></p></td><td valign=top style='padding:1.5pt 7.5pt 1.5pt 0cm'><p style='margin:0cm;font-size:10pt'><span>010-5550-0100</span></p></td></tr>
<tr><td valign=top style='width:54pt;padding:1.5pt 7.5pt 1.5pt 0cm'><p style='margin:0cm;font-size:9pt'><span style='color:rgb(90,90,90)'>邮箱</span></p></td><td valign=top style='padding:1.5pt 7.5pt 1.5pt 0cm'><p style='margin:0cm;font-size:10pt'><a href='mailto:lin.xiaolan@example.test' style='color:rgb(18,89,170)'>lin.xiaolan@example.test</a></p></td></tr>
<tr><td valign=top style='width:54pt;padding:1.5pt 7.5pt 1.5pt 0cm'><p style='margin:0cm;font-size:9pt'><span style='color:rgb(90,90,90)'>网址</span></p></td><td valign=top style='padding:1.5pt 7.5pt 1.5pt 0cm'><p style='margin:0cm;font-size:10pt'><a href='http://example.test/team' style='color:rgb(18,89,170)'>http://example.test/team</a></p></td></tr>
<tr><td valign=top style='width:54pt;padding:1.5pt 7.5pt 1.5pt 0cm'><p style='margin:0cm;font-size:9pt'><span style='color:rgb(90,90,90)'>地址</span></p></td><td valign=top style='padding:1.5pt 7.5pt 1.5pt 0cm'><p style='margin:0cm;font-size:10pt'><span>澄川市云港区示例大道一千零一号创新中心八号楼十二层前台收</span></p></td></tr>
<tr><td valign=top style='width:54pt;padding:1.5pt 7.5pt 1.5pt 0cm'><p style='margin:0cm;font-size:9pt'><span style='color:rgb(90,90,90)'>部门</span></p></td><td valign=top style='padding:1.5pt 7.5pt 1.5pt 0cm'><p style='margin:0cm;font-size:10pt'><span>企业解决方案部</span></p></td></tr>
</tbody></table>
<p class=MsoNormal style='margin:0cm'><o:p>&nbsp;</o:p></p>
<table border=0 cellpadding=0 width=375pt style='width:375pt'>
<tbody><tr><td valign=top style='padding:1.5pt 7.5pt 1.5pt 0cm'><p style='margin:0cm;font-size:8.5pt'><span style='color:rgb(90,90,90)'>本邮件及附件仅供指定收件人查阅，请勿转发或复制。</span></p></td></tr></tbody></table>
</td></tr></tbody></table>
</div>"#
}

#[test]
fn signature_office_layout_fixture_roundtrips_tables_widths_padding_and_separator() {
    let doc = SignatureDocument::from_html(office_fixture()).unwrap();
    let html = doc.html();
    assert!(!html.contains("o:p"), "{html}");
    assert!(!html.contains("MsoNormal"), "{html}");
    assert!(!html.contains("class="), "{html}");
    assert!(!html.contains("0cm"), "{html}");
    assert!(!html.contains("url("), "{html}");
    assert_eq!(html.matches("<table").count(), 4, "{html}");
    assert_eq!(html.matches("border=\"0\"").count(), 4, "{html}");
    assert!(html.contains(r#"<table border="0" cellpadding="0" style="width: 375pt;">"#), "{html}");
    assert!(html.contains(r#"<table border="0" cellpadding="0" style="width: 500px;">"#), "{html}");
    assert!(html.contains(r#"<td style="padding: 9pt 9pt 9pt 9pt; vertical-align: top;">"#), "{html}");
    assert!(html.contains(r#"<td style="padding: 0pt 0pt 0pt 0pt; vertical-align: top;">"#), "{html}");
    assert!(html.contains(r#"<td style="padding: 1.5pt 7.5pt 1.5pt 0pt; vertical-align: top; width: 54pt;">"#), "{html}");
    assert!(html.contains(r#"<td style="padding: 1.5pt 7.5pt 1.5pt 0pt; vertical-align: top;">"#), "{html}");
    assert!(html.contains(r#"<p style="margin: 0; font-size: 11pt;">"#), "{html}");
    assert!(html.contains(r#"<p style="margin: 0; background-color: rgb(230, 230, 230); font-size: 12pt;">"#), "{html}");
    assert!(html.contains("font-size: 1pt;"), "{html}");
    assert!(html.contains("background-color: rgb(230, 230, 230);\">&nbsp;</span>"), "{html}");
    assert!(html.contains("font-size: 10pt;"), "{html}");
    assert!(html.contains("font-size: 8.5pt;"), "{html}");
    assert!(html.contains(r#"<a href="mailto:lin.xiaolan@example.test">"#), "{html}");
    assert!(html.contains(r#"<a href="http://example.test/team">"#), "{html}");
    let text = doc.text();
    assert!(text.contains("林晓岚"), "{text}");
    assert!(text.contains("澄川市云港区示例大道一千零一号创新中心八号楼十二层前台收"), "{text}");
    let reparsed = SignatureDocument::from_html(&html).unwrap();
    assert_eq!(reparsed.html(), html, "canonical layout html must be idempotent");
    assert_eq!(reparsed, doc, "layout model must survive roundtrip");
    assert_eq!(reparsed.text(), text);
}

#[test]
fn signature_default_table_and_paragraph_canonical_stay_unchanged() {
    let doc = SignatureDocument::from_html("<table><tr><td>甲</td><td>乙</td></tr></table>").unwrap();
    assert_eq!(doc.html(), "<table><tbody><tr><td><p>甲</p></td><td><p>乙</p></td></tr></tbody></table>");
    let Block::Table(table) = &doc.blocks[0] else { panic!("expected table") };
    assert_eq!(table.width, None);
    assert!(!table.borderless);
    assert_eq!(table.cell_padding, None);
    assert_eq!(table.rows[0][0].padding, None);
    assert_eq!(table.rows[0][0].vertical_align, None);
    assert_eq!(table.rows[0][0].width, None);
    let plain = SignatureDocument::from_html("<p>普通</p>").unwrap();
    assert_eq!(plain.html(), "<p>普通</p>");
}

#[test]
fn signature_layout_parsing_drops_unsafe_and_out_of_range_css() {
    let html = r#"<div style="position:fixed;background:url(https://evil.test/x.png)"><table border=1 cellpadding=99 width=9999px style="width: 50%; position: fixed"><tbody><tr><td valign=middle style="padding: 1pt 2pt 3pt 4pt 5pt; vertical-align: bottom; width: 101%; background-image: url(x)"><p style="margin: 10px; font-size: 0.5pt; background: url(https://evil.test/y.png)"><a href="javascript:alert(1)">坏</a><span style="font-size: 1pt">小</span></p></td></tr></tbody></table></div>"#;
    let doc = SignatureDocument::from_html(html).unwrap();
    let out = doc.html();
    assert!(!out.contains("evil"), "{out}");
    assert!(!out.contains("javascript"), "{out}");
    assert!(!out.contains("position"), "{out}");
    assert!(!out.contains("url("), "{out}");
    assert!(!out.contains("margin: 10px"), "{out}");
    assert!(!out.contains("font-size: 0.5pt"), "{out}");
    assert!(out.contains(r#"<table style="width: 50%;">"#), "{out}");
    assert!(!out.contains("border="), "{out}");
    assert!(!out.contains("cellpadding="), "{out}");
    assert!(out.contains(r#"<td style="vertical-align: bottom;">"#), "{out}");
    assert!(out.contains(r#"<p>坏<span style="font-size: 1pt;">小</span></p>"#), "{out}");
    let reparsed = SignatureDocument::from_html(&out).unwrap();
    assert_eq!(reparsed.html(), out);
    assert_eq!(reparsed, doc);
}

#[test]
fn signature_edit_removes_only_the_innermost_nested_table() {
    let mut edit = SignatureEdit::new(SignatureDocument::from_html(office_fixture()).unwrap());
    let flat = edit.flat_text();
    let at = flat.find("电话").expect("fixture contains label");
    edit.set_selection(at, at);
    assert!(edit.remove_table());
    let html = edit.html();
    assert_eq!(html.matches("<table").count(), 3, "{html}");
    assert!(!html.contains("电话"), "{html}");
    assert!(html.contains("林晓岚"), "{html}");
    assert!(html.contains("本邮件及附件仅供指定收件人查阅"), "{html}");
    assert!(edit.undo());
    assert_eq!(edit.html().matches("<table").count(), 4);
    assert!(edit.html().contains("电话"));
}

#[test]
fn signature_edit_removing_a_top_level_table_still_works() {
    let mut edit = SignatureEdit::new(SignatureDocument::from_plain(""));
    edit.insert_table(1, 1).unwrap();
    assert!(edit.remove_table());
    assert!(!edit.html().contains("<table"));
    assert!(edit.undo());
    assert!(edit.html().contains("<table><tbody>"));
}

#[test]
fn signature_layout_columns_clamp_width_and_keep_narrow_label_column() {
    let doc = SignatureDocument::from_html(
        r#"<table border=0 cellpadding=0 style="width:500px"><tbody><tr><td style="width:54pt">标签</td><td>值</td></tr></tbody></table>"#,
    )
    .unwrap();
    let Block::Table(table) = &doc.blocks[0] else { panic!("expected table") };
    assert_eq!(column_widths(table, 2, px(500.), px(0.)), vec![px(72.), px(428.)]);
    let narrow = resolved_table_width(table.width, px(320.));
    assert_eq!(narrow, px(320.));
    assert_eq!(column_widths(table, 2, narrow, px(0.)), vec![px(72.), px(248.)]);
    assert_eq!(resolved_table_width(Some(Width::Percent(50.)), px(400.)), px(200.));
    assert_eq!(resolved_table_width(Some(Width::Pt(375.)), px(800.)), px(500.));
    assert_eq!(resolved_table_width(Some(Width::Px(500.)), px(200.)), px(200.));
    let padding = cell_padding_px(table, Some(&table.rows[0][0]));
    assert_eq!((padding.top, padding.right, padding.bottom, padding.left), (px(0.), px(0.), px(0.), px(0.)));

    let bordered = SignatureDocument::from_html("<table><tbody><tr><td>甲</td></tr></tbody></table>").unwrap();
    let Block::Table(bordered_table) = &bordered.blocks[0] else { panic!("expected table") };
    assert!(!bordered_table.borderless);
    let padding = cell_padding_px(bordered_table, bordered_table.rows[0].first());
    assert_eq!(padding.left, px(6.));
}

#[test]
fn layout_html_block_matches_the_block_painter_contract() {
    let painter: fn(&str, Pixels, EditorTheme, &mut Window) -> (Pixels, Box<dyn Fn(Point<Pixels>, &mut Window, &mut App)>) =
        super::layout_html_block;
    let _ = painter;
}

#[test]
fn signature_auto_label_column_is_narrow_even_without_office_width_hint() {
    let doc = SignatureDocument::from_html(OFFICE_DEMO).unwrap();
    let Block::Table(outer) = &doc.blocks[0] else { panic!("outer table") };
    let table = outer.rows[0][0].blocks.iter().find_map(|b| match b {
        Block::Table(table) if table.rows.len() == 5 => Some(table),
        _ => None,
    }).unwrap();
    for width in [320., 500.] {
        let columns = column_widths(table, 2, px(width), px(0.));
        assert!(columns[0] >= px(36.) && columns[0] < px(80.), "{columns:?}");
        assert_eq!(columns[0] + columns[1], px(width));
    }
}

#[test]
fn signature_windows_formatted_clipboard_beats_fallback_and_preserves_the_last_row() {
    let payload = format!("Version:1.0\r\nStartHTML:-1\r\nEndHTML:-1\r\n<!--StartFragment-->{OFFICE_DEMO}<!--EndFragment-->\0");
    let mut edit = SignatureEdit::new(SignatureDocument::default());
    let snapshot = super::clipboard::ClipboardSnapshot {
        cf_html: Some(payload.into_bytes()),
        plain_text: Some("fallback".to_string()),
        ..Default::default()
    };
    assert!(edit.paste_snapshot(&snapshot).unwrap());
    let saved = edit.html();
    assert_eq!(saved.matches("<table border=\"0\"").count(), 4);
    assert!(saved.contains("示例声明"));
    assert_eq!(SignatureDocument::from_html(&saved).unwrap().html(), saved);
}
