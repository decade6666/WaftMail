//! 设置签名编辑器的回归：工具栏布局与动作、调高拖动、滚动区布局、格式命令与样式保存。

use base64::Engine as _;

use super::*;
use crate::signature::{SignatureDocument, SignatureEdit};

fn tiny_png() -> Vec<u8> {
    const PNG: &[u8] = &[
        0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, b'I', b'H', b'D', b'R', 0x00, 0x00, 0x00, 0x01, 0x00,
        0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0a, b'I', b'D', b'A', b'T',
        0x78, 0x9c, 0x63, 0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0d, 0x0a, 0x2d, b'b', 0x00, 0x00, 0x00, 0x00, b'I', b'E',
        b'N', b'D', 0xae, 0x42, 0x60, 0x82,
    ];
    PNG.to_vec()
}

fn image_only_html() -> String {
    format!(r#"<p><img src="data:image/png;base64,{}"></p>"#, base64::engine::general_purpose::STANDARD.encode(tiny_png()))
}

#[test]
fn signature_toolbar_layout_shows_the_primary_row_and_moves_overflow_to_more() {
    // 默认窗口：首排全部可见，更多里只有额外操作。
    let default_box = signature_box_width(1280.);
    assert_eq!(default_box, 534.);
    let plan = toolbar_layout(default_box);
    assert_eq!(plan.visible, ToolbarItem::PRIMARY.to_vec());
    assert!(plan.hidden.is_empty());

    // 最窄窗口（740×560）：尾部名片、图片、链接收进更多，仍可访问。
    let min_plan = toolbar_layout(signature_box_width(740.));
    assert!(!min_plan.visible.is_empty());
    assert_eq!(min_plan.hidden, vec![ToolbarItem::Card, ToolbarItem::Image, ToolbarItem::Link]);
    let mut all: Vec<ToolbarItem> = min_plan.visible.iter().chain(min_plan.hidden.iter()).copied().collect();
    all.sort_by_key(|item| ToolbarItem::PRIMARY.iter().position(|p| p == item));
    assert_eq!(all, ToolbarItem::PRIMARY.to_vec());

    // 很窄时首排为空，全部在更多里；更多按钮始终占得下。
    let narrow = toolbar_layout(signature_box_width(400.));
    assert!(narrow.visible.is_empty());
    assert_eq!(narrow.hidden, ToolbarItem::PRIMARY.to_vec());

    for viewport in [740., 900., 1280., 1600.] {
        let box_width = signature_box_width(viewport);
        let plan = toolbar_layout(box_width);
        let widths: f32 = plan.visible.iter().map(|item| item.width()).sum();
        let gaps = plan.visible.len().saturating_sub(1) as f32 * SIGNATURE_TOOLBAR_GAP;
        let used = 2. + 2. * SIGNATURE_TOOLBAR_PAD + widths + gaps + SIGNATURE_TOOLBAR_GAP + SIGNATURE_MORE_WIDTH;
        assert!(used <= box_width + 0.01, "viewport {viewport}: used {used} > {box_width}");
        assert_eq!(plan.visible.len() + plan.hidden.len(), ToolbarItem::PRIMARY.len());
    }

    // 每个首排按钮都有实际动作，没有空按钮。
    assert_eq!(ToolbarItem::Font.action(), Action::Open(Popover::Font));
    assert_eq!(ToolbarItem::Size.action(), Action::Open(Popover::Size));
    assert_eq!(ToolbarItem::Bold.action(), Action::ToggleBold);
    assert_eq!(ToolbarItem::Italic.action(), Action::ToggleItalic);
    assert_eq!(ToolbarItem::Underline.action(), Action::ToggleUnderline);
    assert_eq!(ToolbarItem::Color.action(), Action::Open(Popover::TextColor));
    assert_eq!(ToolbarItem::AlignLeft.action(), Action::SetAlign(Align::Left));
    assert_eq!(ToolbarItem::AlignCenter.action(), Action::SetAlign(Align::Center));
    assert_eq!(ToolbarItem::AlignRight.action(), Action::SetAlign(Align::Right));
    assert_eq!(ToolbarItem::Card.action(), Action::InsertCard);
    assert_eq!(ToolbarItem::Image.action(), Action::Open(Popover::Image));
    assert_eq!(ToolbarItem::Link.action(), Action::Open(Popover::Link));

    // 更多里始终有删除线、底色、列表、表格、清除格式、撤销重做、清空与图片操作。
    for action in [
        Action::ToggleStrike,
        Action::Open(Popover::BackgroundColor),
        Action::BulletList,
        Action::OrderedList,
        Action::Open(Popover::Table),
        Action::RemoveTable,
        Action::ClearFormatting,
        Action::Undo,
        Action::Redo,
        Action::Clear,
        Action::InsertImage,
        Action::ReplaceImage,
        Action::RemoveImage,
    ] {
        assert!(MORE_EXTRA_ACTIONS.contains(&action), "{action:?}");
    }
}

#[test]
fn signature_font_size_and_color_choices_match_the_reference() {
    let sizes = font_size_choices();
    assert!(sizes.iter().any(|(pt, name)| (*pt - 12.0).abs() < 0.01 && name == "小四"));
    assert!(sizes.iter().any(|(pt, name)| (*pt - 10.5).abs() < 0.01 && name == "五号"));
    assert!(sizes.windows(2).all(|pair| pair[0].0 <= pair[1].0));
    assert_eq!(font_size_label(None, Lang::ZhCn), "小四");
    assert_eq!(font_size_label(Some(12.0), Lang::ZhCn), "小四");
    assert_eq!(font_size_label(Some(10.5), Lang::ZhCn), "五号");
    assert_eq!(font_size_label(Some(12.0), Lang::En), "12 pt");
    assert_eq!(font_size_label(Some(10.5), Lang::En), "10.5 pt");

    assert_eq!(font_family_label(None, Lang::ZhCn), "微软雅黑");
    assert_eq!(font_family_label(None, Lang::En), "Microsoft YaHei");
    assert_eq!(font_family_label(Some("Microsoft YaHei, sans-serif"), Lang::ZhCn), "微软雅黑");
    assert_eq!(font_family_label(Some("SimSun"), Lang::ZhCn), "宋体");
    assert_eq!(font_family_label(Some("Georgia"), Lang::En), "Georgia");
    assert!(FONT_FAMILIES.iter().any(|(_, css)| *css == "Microsoft YaHei"));

    assert_eq!(color_input_value(None), "");
    assert_eq!(color_input_value(Some("#1259aa")), "#1259aa");
    assert_eq!(color_input_value(Some("rgb(18, 89, 170)")), "#1259aa");
    assert_eq!(color_input_value(Some("red")), "#ff0000");
}

#[test]
fn signature_height_drag_and_window_limits_keep_the_toolbar_fixed() {
    assert_eq!(signature_max_height(560.), 280.);
    assert_eq!(signature_max_height(1080.), 480.);
    assert_eq!(signature_max_height(400.), 200.);
    assert_eq!(signature_max_height(150.), 96.);
    assert_eq!(clamp_signature_height(200., 560.), 200.);
    assert_eq!(clamp_signature_height(500., 560.), 280.);
    assert_eq!(clamp_signature_height(50., 560.), 96.);
    assert_eq!(signature_height_after_drag(200., 40., 1080.), 240.);
    assert_eq!(signature_height_after_drag(200., -1000., 1080.), 96.);
    assert_eq!(signature_height_after_drag(450., 200., 1080.), 480.);

    let mut ui = SignatureUi::new(SignatureDocument::from_plain("签名"), None, false);
    assert_eq!(ui.height, 200.);
    ui.start_resize(100.);
    assert!(ui.drag_resize(140., 1080.));
    assert_eq!(ui.height, 240.);
    assert!(!ui.drag_resize(140., 1080.));
    assert!(ui.end_resize());
    assert!(!ui.drag_resize(300., 1080.));
    // 窗口变矮后收进上限，再次同步不重复改动。
    assert!(ui.clamp_height(300.));
    assert_eq!(ui.height, 150.);
    assert!(!ui.clamp_height(300.));
    assert!(ui.set_dark(true));
    assert!(!ui.set_dark(true));
}

#[test]
fn signature_scroll_layout_keeps_measurement_and_drawing_in_sync() {
    // 测量与绘制共用同一高度：边框 + 工具栏 + 编辑区 + 缺图提示 / 错误行。
    assert_eq!(signature_box_height(SIGNATURE_DEFAULT_HEIGHT, false, false), 2. + SIGNATURE_TOOLBAR_HEIGHT + 200.);
    assert_eq!(signature_box_height(200., true, false), 2. + SIGNATURE_TOOLBAR_HEIGHT + 200. + SIGNATURE_NOTICE_HEIGHT);
    assert_eq!(
        signature_box_height(200., true, true),
        2. + SIGNATURE_TOOLBAR_HEIGHT + 200. + 2. * SIGNATURE_NOTICE_HEIGHT
    );
    let viewport = signature_box_height(200., false, false) - 2. - SIGNATURE_TOOLBAR_HEIGHT;
    assert_eq!(viewport, 200.);
    // 长签名只滚动编辑区：文档再长，编辑框仍是这个高度。
    let long: String = (0..80).map(|i| format!("第 {i} 行")).collect::<Vec<_>>().join("\n");
    let doc = SignatureDocument::from_plain(&long);
    assert!(doc.text().len() > 500);
    assert_eq!(signature_box_height(SIGNATURE_DEFAULT_HEIGHT, false, false), 238.);

    // 编辑区宽度扣掉边框和滚动条槽，长网址与图片不会压在滚动条下。
    let wide = signature_box_width(1280.);
    assert_eq!(signature_editor_width(1280.), wide - 2. - crate::scrollbar::GUTTER);
    assert_eq!(signature_editor_width(740.), signature_box_width(740.) - 2. - crate::scrollbar::GUTTER);
    assert!(signature_fit_width(1280.) < signature_editor_width(1280.) as u32);
    assert!(signature_fit_width(740.) > 0);
}

#[test]
fn signature_popover_state_and_image_actions_toggle() {
    let mut ui = SignatureUi::new(SignatureDocument::from_plain("x"), None, false);
    ui.open_popover(Popover::Font);
    assert_eq!(ui.popover, Some(Popover::Font));
    ui.open_popover(Popover::Size);
    assert_eq!(ui.popover, Some(Popover::Size));
    ui.open_popover(Popover::Size);
    assert_eq!(ui.popover, None);
    ui.open_popover(Popover::Link);
    ui.close_popover();
    assert_eq!(ui.popover, None);

    let mut plain = SignatureEdit::new(SignatureDocument::from_plain("前"));
    plain.set_selection(0, 0);
    let state = plain.format_state();
    assert!(!state.at_image);
    assert_eq!(image_actions_enabled(&state, false), (false, false));
    assert_eq!(image_actions_enabled(&state, true), (true, false));

    let missing = SignatureDocument::from_html(r#"<p><img src="file:///absent.png" alt="Logo"></p>"#).unwrap();
    let mut edit = SignatureEdit::new(missing);
    edit.set_selection(0, 0);
    let state = edit.format_state();
    assert!(state.at_image);
    assert_eq!(image_actions_enabled(&state, true), (true, true));
    assert_eq!(image_actions_enabled(&state, false), (true, true));
}

#[test]
fn signature_toolbar_commands_edit_the_selection_and_keep_it() {
    let mut edit = SignatureEdit::new(SignatureDocument::from_plain("你好\n世界"));
    edit.set_selection(0, 6); // 你好
    assert_eq!(edit.selection_text(), "你好");
    assert!(edit.toggle_bold());
    assert!(edit.toggle_italic());
    assert!(edit.toggle_underline());
    assert!(edit.toggle_strike());
    assert_eq!(edit.selection_text(), "你好");
    edit.set_font_family(Some("Microsoft YaHei")).unwrap();
    edit.set_font_size_pt(Some(12.0)).unwrap();
    edit.set_text_color(Some("#1259aa")).unwrap();
    edit.set_background_color(Some("#ffff00")).unwrap();
    let html = edit.document().html();
    for needle in [
        "font-family: Microsoft YaHei;",
        "font-size: 12pt;",
        "color: rgb(18, 89, 170);",
        "background-color: rgb(255, 255, 0);",
        "<strong>",
        "<em>",
        "<u>",
        "<s>",
    ] {
        assert!(html.contains(needle), "{needle}: {html}");
    }
    assert_eq!(edit.text(), "你好\n世界");

    // 链接只接受白名单协议，取消链接恢复文字。
    assert!(edit.set_link("https://example.test/a").is_ok());
    assert!(edit.document().html().contains(r#"<a href="https://example.test/a">"#));
    let before = edit.document().html();
    assert!(edit.set_link("javascript:alert(1)").is_err());
    assert_eq!(edit.document().html(), before);
    assert!(edit.remove_link());
    assert!(!edit.document().html().contains("<a "));

    // 对齐、列表、清除格式、撤销重做。
    assert!(edit.set_alignment(Align::Center));
    assert!(edit.document().html().contains("text-align: center;"));
    edit.set_selection(0, 0);
    assert!(edit.toggle_bullet_list());
    assert!(edit.format_state().bullet_list);
    assert!(edit.toggle_ordered_list());
    assert!(edit.format_state().ordered_list);
    assert!(edit.undo());
    assert!(edit.redo());
    assert!(edit.undo());
    assert!(edit.undo());
    edit.set_selection(0, 6);
    assert!(edit.clear_formatting());
    assert_eq!(edit.document().html(), "<p>你好</p><p>世界</p>");
    assert!(edit.undo());

    // 名片使用传入的显示名与邮箱，不附带联系人文件。
    assert!(edit.insert_card("Alex Chen", "alex@example.test").is_ok());
    let html = edit.document().html();
    assert!(html.contains("Alex Chen"), "{html}");
    assert!(html.contains(r#"<a href="mailto:alex@example.test">alex@example.test</a>"#), "{html}");
    assert!(!html.to_ascii_lowercase().contains("vcard"));

    // 表格插入、单元格输入、移除与撤销。
    let mut table = SignatureEdit::new(SignatureDocument::from_plain(""));
    table.insert_table(2, 2).unwrap();
    assert!(table.format_state().in_table);
    assert!(table.insert_text("甲"));
    assert!(table.document().html().contains("<td><p>甲</p></td>"));
    table.set_selection(0, 0);
    assert!(table.remove_table());
    assert!(!table.document().html().contains("<table"));
    assert!(table.undo());
    assert!(table.document().html().contains("<table"));
}

#[test]
fn signature_toolbar_image_commands_scale_and_remove_proportionally() {
    let mut edit = SignatureEdit::new(SignatureDocument::from_plain(""));
    edit.insert_image_bytes(&tiny_png()).unwrap();
    let state = edit.format_state();
    assert!(state.at_image);
    assert_eq!(image_actions_enabled(&state, edit.has_missing_image()), (true, true));
    edit.scale_image_to_width(240).unwrap();
    assert!(edit.document().html().contains(r#"width="240" height="240""#));
    edit.scale_image_to_width(120).unwrap();
    assert!(edit.document().html().contains(r#"width="120" height="120""#));
    assert!(edit.remove_image());
    assert_eq!(edit.text(), "");
    assert!(edit.undo());
    assert!(edit.document().html().contains("data:image/png;base64,"));
    assert!(edit.undo());
    assert_eq!(edit.text(), "");
    assert!(edit.document().html().contains(r#"width="240" height="240""#));
}

#[test]
fn signature_save_keeps_legacy_plain_and_image_only_format() {
    // 旧纯文本签名没有格式：只改名称、未动签名时不写格式。
    let initial = SignatureDocument::from_plain("Best\nAlex");
    let ui = SignatureUi::new(initial.clone(), None, false);
    assert_eq!(ui.updated_html(&initial, initial.html()), None);

    // 只改格式也能保存：文字不变，HTML 变了。
    let mut edit = SignatureEdit::new(initial.clone());
    edit.select_all();
    assert!(edit.toggle_bold());
    let doc = edit.document().clone();
    assert_eq!(edit.text(), "Best\nAlex");
    let html = ui.updated_html(&doc, doc.html()).expect("format-only change is saved");
    assert!(html.contains("<strong>Best</strong>"), "{html}");

    // 已保存的富文本未改动时沿用原值，不重写。
    let rich = SignatureDocument::from_html(r#"<p><strong>Best</strong></p>"#).unwrap();
    let original_html = rich.html();
    let rich_ui = SignatureUi::new(rich.clone(), Some(original_html.clone()), false);
    assert_eq!(rich_ui.updated_html(&rich, rich.html()), Some(original_html));

    // 只有图片、文字为空时不能丢掉格式。
    let image_doc = SignatureDocument::from_html(&image_only_html()).unwrap();
    assert_eq!(image_doc.text(), "");
    assert!(!image_doc.blocks.is_empty());
    let plain_ui = SignatureUi::new(SignatureDocument::from_plain(""), None, false);
    let saved = plain_ui.updated_html(&image_doc, image_doc.html()).expect("image-only signature keeps its HTML");
    assert!(saved.contains("data:image/png;base64,"), "{saved}");
    // 重新读回后仍然只有图片，文本为空但格式在。
    let reread = SignatureDocument::from_html(&saved).unwrap();
    assert_eq!(reread.text(), "");
    assert!(!reread.blocks.is_empty());

    // 工具栏插入的 Logo 同样只有图片、文字为空，保存时带尺寸。
    let mut image_edit = SignatureEdit::new(SignatureDocument::from_plain(""));
    image_edit.insert_image_bytes(&tiny_png()).unwrap();
    let doc = image_edit.document().clone();
    assert_eq!(doc.text(), "");
    assert!(!doc.blocks.is_empty());
    let saved = plain_ui.updated_html(&doc, doc.html()).expect("inserted logo keeps its HTML");
    assert!(saved.contains(r#"width="1" height="1""#), "{saved}");

    // 清空后不再保存格式：无论是空文档还是编辑器清空后留下的空段落。
    let cleared = SignatureDocument::from_plain("");
    assert!(cleared.blocks.is_empty());
    assert_eq!(plain_ui.updated_html(&cleared, cleared.html()), None);
    assert_eq!(ui.updated_html(&cleared, cleared.html()), None);
    let mut clear_edit = SignatureEdit::new(rich.clone());
    clear_edit.select_all();
    clear_edit.insert_text("");
    let cleared = clear_edit.document().clone();
    assert!(!cleared.blocks.is_empty());
    assert_eq!(cleared.text(), "");
    assert_eq!(rich_ui.updated_html(&cleared, cleared.html()), None);

    // 无法解析的旧格式仍保留比较值，编辑后可以保存新的格式。
    let broken_html = "<p><img src=\"data:image/png;base64,AAAA\"></p>".to_owned();
    assert!(SignatureDocument::from_html(&broken_html).is_err());
    let broken = Some(broken_html);
    let (loaded, kept) = load_signature_document("旧签名", broken.clone());
    assert_eq!(loaded.text(), "旧签名");
    assert_eq!(kept, broken);
    let fallback_ui = SignatureUi::new(loaded.clone(), kept, false);
    assert_eq!(fallback_ui.updated_html(&loaded, loaded.html()), broken);
    let edited = SignatureDocument::from_plain("新签名");
    assert_eq!(fallback_ui.updated_html(&edited, edited.html()), Some("<p>新签名</p>".to_owned()));
    assert_eq!(load_signature_document("旧签名", None).1, None);

    // 改了文字而没有旧格式：同时保存新文字对应的格式。
    let renamed = SignatureDocument::from_plain("Kind regards");
    let saved = ui.updated_html(&renamed, renamed.html()).expect("changed plain text saves its format");
    assert_eq!(saved, "<p>Kind regards</p>");
}

#[test]
fn signature_image_file_read_is_bounded_and_validated() {
    let dir = std::env::temp_dir().join(format!("waftmail-signature-image-{}-{}", std::process::id(), uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let png_path = dir.join("logo.png");
    std::fs::write(&png_path, tiny_png()).unwrap();
    assert_eq!(read_signature_image_file(&png_path).unwrap(), tiny_png());

    let large_path = dir.join("large.png");
    let mut large = tiny_png();
    large.resize(MAX_IMAGE_BYTES + 1, 0);
    std::fs::write(&large_path, &large).unwrap();
    let error = read_signature_image_file(&large_path).unwrap_err();
    assert!(error.contains("1 MB"), "{error}");

    let text_path = dir.join("not-image.png");
    std::fs::write(&text_path, b"not an image").unwrap();
    let error = read_signature_image_file(&text_path).unwrap_err();
    assert!(error.contains("PNG 或 JPEG"), "{error}");

    let error = read_signature_image_file(&dir.join("missing.png")).unwrap_err();
    assert!(error.contains("无法读取图片文件"), "{error}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn signature_context_menu_maps_paste_and_edit_commands() {
    use crate::text_menu::{Choice, Command};
    let command = |command| context_menu_action(&Choice::Command(command));
    assert_eq!(command(Command::Cut), Some(MenuAction::Cut));
    assert_eq!(command(Command::Copy), Some(MenuAction::Copy));
    assert_eq!(command(Command::Paste), Some(MenuAction::Paste));
    assert_eq!(command(Command::PasteAsPlainText), Some(MenuAction::PastePlain));
    assert_eq!(command(Command::SelectAll), Some(MenuAction::SelectAll));
    assert_eq!(command(Command::Undo), Some(MenuAction::Undo));
    assert_eq!(command(Command::Redo), Some(MenuAction::Redo));
    assert_eq!(command(Command::Delete), Some(MenuAction::Delete));
    assert_eq!(command(Command::Bold), Some(MenuAction::Bold));
    assert_eq!(command(Command::Italic), Some(MenuAction::Italic));
    assert_eq!(command(Command::Underline), Some(MenuAction::Underline));
    assert_eq!(command(Command::LookUp), None);
    assert_eq!(context_menu_action(&Choice::Guess("guess".into())), None);
}
