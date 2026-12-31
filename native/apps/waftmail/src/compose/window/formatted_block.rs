use super::*;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signature::{Block, SignatureEdit, OFFICE_DEMO};
    use waftmail_rich_text::{Editor, PasteOutcome, Selection};

    #[test]
    fn formatted_block_pastes_office_layout_between_paragraph_halves_and_reopens() {
        let mut editor = Editor::new("<p>前后</p>");
        editor.set_block_importer(Some(import_table));
        assert_eq!(editor.doc().child(0).text_content(), "前后");
        editor.set_selection(Selection::cursor(1 + "前".len()));
        assert_eq!(editor.paste_with_outcome(Some("fallback"), Some(OFFICE_DEMO), false), PasteOutcome::Applied);
        let html = editor.html();
        assert!(html.starts_with("<p>前</p><table"), "{html}");
        assert!(html.ends_with("</table><p>后</p>"));
        assert_eq!(html.matches("<table border=\"0\"").count(), 4);
        for part in ["mailto:design@example.test", "width: 375pt", "font-size: 1pt", "font-size: 8.5pt", "background-color: rgb(230, 230, 230)"] {
            assert!(html.contains(part), "{part}");
        }
        assert!(editor.text().contains("前台登记"));
        assert!(editor.text().contains("示例声明"));
        let mut reopened = Editor::new("");
        reopened.set_block_importer(Some(import_table));
        reopened.set_html(&html);
        assert_eq!(reopened.html(), html);
        reopened.set_selection(Selection::Node { pos: 2 + "前".len() });
        let table = reopened.selected_block_html().unwrap();
        assert!(reopened.replace_selected_block(&table.replace("设计师", "编辑")));
        assert!(reopened.text().contains("编辑"));
        assert!(reopened.undo());
        assert_eq!(reopened.html(), html);
        assert!(reopened.redo());
        assert!(reopened.text().contains("编辑"));
    }

    #[test]
    fn formatted_block_rejects_partial_replacement_and_sanitizes_import() {
        let bad = "<table><tr><td onclick='x()'><script>evil()</script><a href='javascript:x()'>内容</a></td></tr></table>";
        let (html, _) = import_table(bad).unwrap();
        assert!(html.contains("内容"));
        assert!(!html.contains("evil") && !html.contains("onclick") && !html.contains("javascript"));
        assert!(import_table(&format!("{bad}<p>尾段</p>")).is_none());
        assert!(import_table(&format!("{bad}{bad}")).is_none());
    }

    #[test]
    fn signature_explicit_source_preserves_layout_and_undo_but_plain_is_literal() {
        let mut edit = SignatureEdit::new(SignatureDocument::from_plain("旧文"));
        edit.select_all();
        assert!(edit.paste_html_source(OFFICE_DEMO).unwrap());
        assert_eq!(edit.html().matches("<table").count(), 4);
        assert!(edit.text().contains("示例声明"));
        assert!(edit.undo());
        assert_eq!(edit.text(), "旧文");
        assert!(!edit.paste_html_source("<script>bad()</script>").unwrap());
        assert!(edit.paste_plain("<b>字面</b>"));
        assert!(edit.text().contains("<b>字面</b>"));
    }

    #[test]
    fn signature_borderless_labels_without_width_leave_room_for_long_values() {
        let doc = SignatureDocument::from_html(OFFICE_DEMO).unwrap();
        let [Block::Table(outer)] = doc.blocks.as_slice() else { panic!("expected outer table") };
        assert_eq!(outer.rows.len(), 1);
        assert!(outer.borderless);
    }
}

/// Never store source markup. The painter, draft and outbound message must all be able to
/// consume the same canonical, size-limited table (including any nested tables).
pub(super) fn import_table(html: &str) -> Option<(String, String)> {
    let doc = SignatureDocument::from_html(html).ok()?;
    if !matches!(doc.blocks.as_slice(), [crate::signature::Block::Table(_)]) {
        return None;
    }
    let canonical = doc.html();
    SignatureDocument::from_html(&canonical).ok()?;
    Some((canonical, doc.text()))
}

use crate::signature::{SignatureEditor, SignatureEditorEvent};

pub(super) struct BlockEditor {
    pub(super) editor: Entity<SignatureEditor>,
    scroll: ScrollHandle,
    revision: u64,
    selection: waftmail_rich_text::Selection,
    error: Option<String>,
    _events: Subscription,
}

impl ComposeWindow {
    pub(super) fn open_block_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.block_editor.is_some() || self.confirm.is_some() || self.submitting || self.checking || self.ai_draft_writing() {
            return;
        }
        let source = self.editor.read(cx);
        let Some(html) = source.selected_block_html() else { return };
        let (revision, selection) = (source.editor().version(), source.editor().selection().clone());
        let Ok(doc) = SignatureDocument::from_html(&html) else {
            return self.html_error(cx);
        };
        let scroll = ScrollHandle::new();
        let editor = cx.new(|cx| {
            let mut e = SignatureEditor::new(doc, "", window, cx);
            e.set_scroll_handle(Some(scroll.clone()));
            e.set_theme(Some(if self.dark { EditorTheme::dark() } else { EditorTheme::light() }), cx);
            e
        });
        let events = cx.subscribe(&editor, |view, _, event: &SignatureEditorEvent, cx| {
            let lang = view.lang();
            if let Some(block) = &mut view.block_editor {
                match event {
                    SignatureEditorEvent::Changed => block.error = None,
                    SignatureEditorEvent::Error(message) => block.error = Some(lang.diagnostic(message)),
                    _ => {}
                }
                cx.notify();
            }
        });
        self.slash_close(cx);
        editor.update(cx, |e, cx| e.focus(window, cx));
        self.block_editor = Some(BlockEditor { editor, scroll, revision, selection, error: None, _events: events });
        cx.notify();
    }

    pub(super) fn html_error(&mut self, cx: &mut Context<Self>) {
        let message = self.lang().t("无法粘贴此 HTML，请检查内容或改用纯文本粘贴。");
        self.toast(super::super::toast::ToastKind::Error, message, cx);
    }

    pub(super) fn block_warning(&mut self, message: &str, cx: &mut Context<Self>) {
        let text = self.lang().t(message);
        if let Some(block) = &mut self.block_editor {
            block.error = Some(text);
            cx.notify();
        }
    }

    pub(super) fn finish_block(&mut self, apply: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(block) = &self.block_editor else { return };
        if block.editor.read(cx).is_composing() {
            return;
        }
        if apply {
            let source = self.editor.read(cx).editor();
            if source.version() != block.revision || source.selection() != &block.selection {
                return self.block_warning("正文已更改，请取消后重新打开表格。", cx);
            }
            let updated = block.editor.read(cx).html();
            if source.selected_block_html().as_deref() != Some(updated.as_str())
                && !self.editor.update(cx, |e, cx| e.replace_selected_block(&updated, window, cx))
            {
                return self.block_warning("请保留一张完整的表格。要删除表格，请取消后在正文中选中并删除。", cx);
            }
        }
        self.block_editor = None;
        self.editor.update(cx, |e, cx| e.focus(window, cx));
        cx.notify();
    }

    fn block_tools(&self, block: &BlockEditor, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();
        let state = block.editor.read(cx).format_state();
        let lang = self.lang();
        let mut tools = div().flex().items_center().gap(px(4.));
        for (id, label, active, format) in [
            ("bold", "粗体", state.bold, Format::Bold),
            ("italic", "斜体", state.italic, Format::Italic),
            ("underline", "下划线", state.underline, Format::Underline),
        ] {
            let editor = block.editor.clone();
            tools = tools.child(icon_button(t, id, id, active).tooltip(tip(lang.t(label), t, self.dark))
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                    editor.update(cx, |e, cx| match format {
                        Format::Bold => e.toggle_bold(window, cx),
                        Format::Italic => e.toggle_italic(window, cx),
                        _ => e.toggle_underline(window, cx),
                    });
                }));
        }
        let size = state.font_size_pt.unwrap_or(crate::signature::DEFAULT_FONT_PT);
        for (id, label, value) in [("smaller", "A−", Some(size - 1.)), ("larger", "A+", Some(size + 1.)),
            ("undo", "撤销", None), ("redo", "重做", None)] {
            let editor = block.editor.clone();
            let ink = t.ink;
            tools = tools.child(div().id(id).px(px(6.)).text_size(px(13.)).text_color(t.ink_2)
                .hover(move |d| d.text_color(ink)).child(if value.is_some() { label.to_owned() } else { lang.t(label) })
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                    editor.update(cx, |e, cx| match value {
                        Some(pt) => { let _ = e.set_font_size_pt(Some(pt.clamp(4., 200.)), window, cx); }
                        None if id == "undo" => { e.undo(window, cx); }
                        None => { e.redo(window, cx); }
                    });
                }));
        }
        tools.into_any_element()
    }

    pub(super) fn render_block_editor(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let block = self.block_editor.as_ref()?;
        let t = self.theme();
        let lang = self.lang();
        let width = (f32::from(window.viewport_size().width) * 0.92).min(700.);
        let height = (f32::from(window.viewport_size().height) * 0.86).min(560.);
        let body = div().relative().flex_1().min_h_0().flex().flex_col().border_1().border_color(t.border).bg(t.paper)
            .child(div().id("table-body").flex_1().min_h_0().overflow_y_scroll().track_scroll(&block.scroll)
                .pl(px(8.)).pr(px(18.)).py(px(8.)).child(block.editor.clone()))
            .children(scrollbar(t, Source::Div(&block.scroll), 0.));
        let buttons = equal_buttons(2, 8.)
            .child(dialog_button(t, "table-cancel", lang.t("取消"), DialogButton::Cancel, false, window)
                .on_click(cx.listener(|view, _, window, cx| view.finish_block(false, window, cx))))
            .child(dialog_button(t, "table-apply", lang.t("应用"), DialogButton::Main, false, window)
                .on_click(cx.listener(|view, _, window, cx| view.finish_block(true, window, cx))));
        let panel = div().w(px(width)).h(px(height)).flex().flex_col().p(px(16.)).gap(px(8.))
            .rounded(px(14.)).border_1().border_color(t.border).bg(t.surface_elevated).text_color(t.ink)
            .child(div().font_weight(FontWeight::SEMIBOLD).child(lang.t("编辑表格")))
            .child(self.block_tools(block, cx)).child(body)
            .children(block.error.clone().map(|text| div().text_size(px(13.)).text_color(t.red).child(text)))
            .child(div().flex().justify_end().child(buttons));
        Some(deferred(div().id("table-dialog").absolute().size_full().flex().items_center().justify_center()
            .bg(gpui::rgba(0x00000059)).occlude().child(panel)).with_priority(5).into_any_element())
    }
}

#[cfg(test)]
#[test]
fn windows_formatted_block_and_account_signature_remain_separate_in_compose_request() {
    use crate::signature::OFFICE_DEMO;
    use waftmail_rich_text::{cf_html::parse_cf_html, Editor};
    let payload = format!("Version:1.0\r\nStartHTML:-1\r\nEndHTML:-1\r\n<!--StartFragment-->{OFFICE_DEMO}<!--EndFragment-->\0");
    let fragment = parse_cf_html(payload.as_bytes()).unwrap();
    let mut editor = Editor::new_with_blocks("", import_table);
    assert!(editor.paste(Some("fallback"), Some(&fragment), false));
    let automatic = ComposeSignature::initial(Some("<p>署名</p>"), true);
    let (html, text) = signature::request_body_with_quote(&automatic, "demo", &editor.html(), &editor.text(), None);
    assert_eq!(html.matches("<table border=\"0\"").count(), 4);
    assert!(text.contains("示例声明"));
    assert_eq!(text.matches("署名").count(), 1);
    let (body, restored) = ComposeSignature::restore("demo", &html);
    let reopened = Editor::new_with_blocks(&body, import_table);
    assert_eq!(reopened.html(), editor.html());
    assert_eq!(restored.document.unwrap().text(), "署名");
}
