//! Atomic formatted blocks in the compose editor (12-31 follow-up): tables become one opaque
//! block through the host importer, paste at the selection, cut/copy/delete/undo/redo, block
//! edit replacement, draft reload, rejection and nesting limits. Synthetic data only.

use std::cell::RefCell;

use waftmail_rich_text::{Editor, NodeType, PasteOutcome, Selection};

thread_local! {
    static IMPORT_CALLS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn reset_calls() {
    IMPORT_CALLS.with(|c| c.borrow_mut().clear());
}

fn calls() -> Vec<String> {
    IMPORT_CALLS.with(|c| c.borrow().clone())
}

/// A tiny stand-in for the host's signature sanitizer: keeps only allowlisted tags, drops
/// attributes and comments, and returns the table HTML plus its cell text. Rejects markup
/// carrying `data-reject` or a script.
fn canonicalize(fragment: &str) -> Option<(String, String)> {
    let lower = fragment.to_ascii_lowercase();
    if !lower.contains("<table") || lower.contains("data-reject") || lower.contains("<script") {
        return None;
    }
    let bytes = fragment.as_bytes();
    let mut html = String::new();
    let mut text = String::new();
    let mut i = 0;
    let mut skip_until: Option<&str> = None;
    while i < fragment.len() {
        if let Some(end_tag) = skip_until {
            match lower[i..].find(end_tag) {
                Some(pos) => {
                    i += pos + end_tag.len();
                    skip_until = None;
                }
                None => break,
            }
            continue;
        }
        if fragment[i..].starts_with("<!--") {
            match fragment[i + 4..].find("-->") {
                Some(pos) => i += 4 + pos + 3,
                None => break,
            }
            continue;
        }
        if bytes[i] == b'<' {
            let mut j = i + 1;
            let mut quote: Option<u8> = None;
            while j < fragment.len() {
                let b = bytes[j];
                if let Some(q) = quote {
                    if b == q {
                        quote = None;
                    }
                } else if b == b'"' || b == b'\'' {
                    quote = Some(b);
                } else if b == b'>' {
                    break;
                }
                j += 1;
            }
            if j >= fragment.len() {
                break;
            }
            let raw = &fragment[i + 1..j];
            let closing = raw.starts_with('/');
            let name: String = raw
                .trim_start_matches('/')
                .trim_start()
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric())
                .collect::<String>()
                .to_ascii_lowercase();
            i = j + 1;
            if name == "script" || name == "style" {
                if !closing {
                    skip_until = Some(if name == "script" { "</script" } else { "</style" });
                }
                continue;
            }
            let allowed = ["table", "tbody", "thead", "tfoot", "tr", "td", "th", "p", "strong", "em", "u", "s", "br", "span", "a", "b", "i", "div"];
            if allowed.contains(&name.as_str()) {
                let out_name = match name.as_str() {
                    "b" => "strong",
                    "i" => "em",
                    "div" => "p",
                    other => other,
                };
                html.push('<');
                if closing {
                    html.push('/');
                }
                html.push_str(out_name);
                html.push('>');
            }
            if closing && matches!(name.as_str(), "td" | "th" | "p" | "tr" | "table") {
                text.push('\n');
            }
            continue;
        }
        let next = fragment[i..].find('<').map_or(fragment.len(), |p| i + p);
        let run = fragment[i..next]
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&nbsp;", " ")
            .replace("&amp;", "&");
        for c in run.chars() {
            match c {
                '&' => html.push_str("&amp;"),
                '<' => html.push_str("&lt;"),
                '>' => html.push_str("&gt;"),
                _ => html.push(c),
            }
        }
        text.push_str(&run);
        i = next;
    }
    let text = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n");
    Some((html, text))
}

fn test_importer(fragment: &str) -> Option<(String, String)> {
    IMPORT_CALLS.with(|c| c.borrow_mut().push(fragment.to_string()));
    canonicalize(fragment)
}

const TABLE: &str = "<table><tbody><tr><td>甲</td><td>乙</td></tr></tbody></table>";

fn editor_with_blocks(html: &str) -> Editor {
    reset_calls();
    let mut e = Editor::new("");
    e.set_fixed_clock(10_000);
    e.set_block_importer(Some(test_importer));
    e.set_html(html);
    // Keep the initial load in its own history group.
    e.tick(1_000);
    e
}

fn cursor(e: &Editor) -> usize {
    e.selection().cursor_pos().expect("a caret")
}

#[test]
fn the_default_editor_still_parses_tables_as_before() {
    let html = format!("<p>before</p>{TABLE}<p>after</p>");
    let mut e = Editor::new("");
    e.set_html(&html);
    let has_block = e.doc().descendants(&mut |n, _, _, _| {
        if n.node_type() == NodeType::FormattedBlock {
            panic!("no formatted block without an importer");
        }
        true
    });
    let _ = has_block;
    assert!(!e.html().contains("<table"));
    assert!(e.text().contains('甲') && e.text().contains('乙'));
    assert!(NodeType::from_name("formattedBlock").is_none());
}

#[test]
fn set_html_keeps_text_around_canonical_tables_as_blocks() {
    let mut e = editor_with_blocks(&format!("<p>before</p>{TABLE}<p>after</p>"));
    assert_eq!(e.html(), format!("<p>before</p>{TABLE}<p>after</p>"));
    assert_eq!(e.text(), "before\n\n甲\n乙\n\nafter");
    // <p>before</p> is 1 + 6 + 1 = 8, the block is 8..9, <p>after</p> follows at 9.
    assert_eq!(e.doc().child_count(), 3);
    assert_eq!(e.doc().child(1).node_type(), NodeType::FormattedBlock);
    e.set_selection(Selection::Node { pos: 8 });
    assert_eq!(e.selected_block_html().as_deref(), Some(TABLE));
    assert_eq!(calls().len(), 1);
    assert!(calls()[0].starts_with("<table"));
}

#[test]
fn a_pasted_table_block_lands_at_the_selection_not_the_end() {
    let mut e = editor_with_blocks("<p>abcd</p><p>tail</p>");
    // Caret between "ab" and "cd" in the first paragraph.
    e.set_selection(Selection::cursor(3));
    reset_calls();
    let pasted = format!("before{TABLE}after");
    assert_eq!(e.paste_with_outcome(Some("before甲\n乙after"), Some(&pasted), false), PasteOutcome::Applied);
    assert_eq!(e.html(), format!("<p>abbefore</p>{TABLE}<p>aftercd</p><p>tail</p>"));
    assert_eq!(e.doc().child_count(), 4);
    assert_eq!(e.doc().child(1).node_type(), NodeType::FormattedBlock);
    assert_eq!(calls().len(), 1);
}

#[test]
fn pasted_block_splits_surrounding_paragraph_markup_and_keeps_it() {
    let mut e = editor_with_blocks("<p>start</p>");
    let end = cursor(&e);
    e.set_selection(Selection::cursor(end));
    reset_calls();
    let pasted = format!("<p>one <strong>two</strong></p>{TABLE}<p>three</p>");
    assert!(e.paste(Some("one two\n甲\n乙\nthree"), Some(&pasted), false));
    assert_eq!(
        e.html(),
        format!("<p>startone <strong>two</strong></p>{TABLE}<p>three</p>")
    );
}

#[test]
fn rejected_markup_leaves_the_selection_and_document_untouched() {
    let mut e = editor_with_blocks("<p>keep me</p>");
    e.set_selection(Selection::text(1, 5));
    reset_calls();
    let bad = "<table data-reject><tbody><tr><td>bad</td></tr></tbody></table>";
    assert_eq!(e.paste_with_outcome(Some("bad"), Some(bad), false), PasteOutcome::Rejected);
    assert_eq!(e.html(), "<p>keep me</p>");
    assert_eq!((e.selection().from(e.doc()), e.selection().to(e.doc())), (1, 5));
    assert_eq!(calls().len(), 1);

    // The same through explicit HTML source and through a script-bearing table.
    assert_eq!(e.paste_html_source(bad), PasteOutcome::Rejected);
    assert_eq!(e.html(), "<p>keep me</p>");
    let script = "<table><tr><td><script>alert(1)</script>x</td></tr></table>";
    assert_eq!(e.paste_html_source(script), PasteOutcome::Rejected);
    assert_eq!(e.html(), "<p>keep me</p>");
    assert_eq!((e.selection().from(e.doc()), e.selection().to(e.doc())), (1, 5));
}

#[test]
fn plain_paste_keeps_its_plain_text_behaviour() {
    let mut e = editor_with_blocks("<p>replace me</p>");
    e.set_selection(Selection::text(1, 8));
    reset_calls();
    let html = format!("<p>rich</p>{TABLE}");
    assert!(e.paste(Some("literal <table> text"), Some(&html), true));
    assert!(e.html().contains("literal &lt;table&gt; text"));
    assert!(!e.html().contains("<table"));
    assert!(calls().is_empty(), "plain paste never calls the table importer");
}

#[test]
fn cut_copy_delete_and_paste_move_a_block_and_undo_redo_work() {
    let mut e = editor_with_blocks(&format!("<p>a</p>{TABLE}<p>b</p>"));
    // <p>a</p> is 3, the block sits at 3..4.
    e.set_selection(Selection::Node { pos: 3 });
    let data = e.copy().expect("a block copies");
    assert!(data.html.contains("<table"));
    assert!(data.html.contains("data-pm-slice"));
    assert_eq!(data.text, "甲\n乙");
    assert_eq!(e.html(), format!("<p>a</p>{TABLE}<p>b</p>"));

    // Backspace on a selected block deletes it as one history step.
    e.tick(1_000);
    assert!(e.key("Backspace").handled);
    assert_eq!(e.html(), "<p>a</p><p>b</p>");
    assert!(e.undo());
    assert_eq!(e.html(), format!("<p>a</p>{TABLE}<p>b</p>"));
    assert!(e.redo());
    assert_eq!(e.html(), "<p>a</p><p>b</p>");

    // Cut, then paste the clipboard back at the end of the first paragraph.
    assert!(e.undo());
    e.tick(1_000);
    e.set_selection(Selection::Node { pos: 3 });
    let cut = e.cut().expect("a block cuts");
    assert_eq!(cut.text, "甲\n乙");
    assert_eq!(e.html(), "<p>a</p><p>b</p>");
    e.tick(1_000);
    e.set_selection(Selection::cursor(2));
    reset_calls();
    assert!(e.paste(Some(&cut.text), Some(&cut.html), false));
    assert_eq!(e.html(), format!("<p>a</p>{TABLE}<p>b</p>"));
    assert_eq!(calls().len(), 1);
    assert!(e.undo());
    assert_eq!(e.html(), "<p>a</p><p>b</p>");
    assert!(e.redo());
    assert_eq!(e.html(), format!("<p>a</p>{TABLE}<p>b</p>"));
}

#[test]
fn a_selected_block_can_be_replaced_by_a_reimported_block() {
    let mut e = editor_with_blocks(&format!("<p>a</p>{TABLE}<p>b</p>"));
    e.tick(1_000);
    e.set_selection(Selection::Node { pos: 3 });
    let replacement = "<table data-pm-slice=\"1 1 []\"><tbody><tr><td><strong>新</strong></td></tr></tbody></table>";
    reset_calls();
    assert!(e.replace_selected_block(replacement));
    assert_eq!(
        e.html(),
        "<p>a</p><table><tbody><tr><td><strong>新</strong></td></tr></tbody></table><p>b</p>"
    );
    assert_eq!(
        e.selected_block_html().as_deref(),
        Some("<table><tbody><tr><td><strong>新</strong></td></tr></tbody></table>")
    );
    assert_eq!(calls().len(), 1);
    assert!(e.undo());
    assert_eq!(e.html(), format!("<p>a</p>{TABLE}<p>b</p>"));
    assert!(e.redo());

    // Refused or table-less markup leaves the block as it was.
    assert!(!e.replace_selected_block("<table data-reject><tr><td>x</td></tr></table>"));
    assert!(!e.replace_selected_block("<p>no table</p>"));
    assert!(!e.replace_selected_block("<script>x</script>"));
    assert_eq!(
        e.html(),
        "<p>a</p><table><tbody><tr><td><strong>新</strong></td></tr></tbody></table><p>b</p>"
    );
    // Without a selected block there is nothing to replace.
    e.set_selection(Selection::cursor(1));
    assert!(e.selected_block_html().is_none());
    assert!(!e.replace_selected_block(TABLE));
}

#[test]
fn explicit_html_source_paste_handles_tables_and_plain_markup() {
    let mut e = editor_with_blocks("<p>hello</p>");
    e.set_selection(Selection::cursor(6));
    reset_calls();
    assert_eq!(e.paste_html_source(&format!("{TABLE}")), PasteOutcome::Applied);
    assert_eq!(e.html(), format!("<p>hello</p>{TABLE}<p></p>"));
    assert_eq!(calls().len(), 1);

    // Ordinary non-table markup keeps the usual paste parsing.
    reset_calls();
    assert_eq!(
        e.paste_html_source("<p><strong>bold</strong> <a href=\"https://example.com\">link</a></p>"),
        PasteOutcome::Applied
    );
    assert!(e.html().contains("<strong>bold</strong>"));
    assert!(e.html().contains("href=\"https://example.com\""));
    assert!(calls().is_empty());
    assert_eq!(e.paste_html_source("   "), PasteOutcome::NotApplied);
}

#[test]
fn nested_tables_are_imported_as_one_outer_block() {
    let outer = "<table><tbody><tr><td>outer<table><tbody><tr><td>inner</td></tr></tbody></table></td></tr></tbody></table>";
    let mut e = editor_with_blocks("<p></p>");
    e.set_selection(Selection::cursor(1));
    reset_calls();
    assert!(e.paste(Some("outer inner"), Some(outer), false));
    assert_eq!(calls().len(), 1, "only the outer table reaches the importer");
    assert!(calls()[0].contains("outer") && calls()[0].contains("inner"));
    assert_eq!(e.html(), format!("{outer}<p></p>"));
    assert!(e.text().contains("outer") && e.text().contains("inner"));
}

#[test]
fn deeply_nested_markup_is_rejected_before_parsing() {
    // The parser's nesting limit is 64; 72 is over it.
    let depth = 72;
    let deep = format!("{}<p>deep</p>{}", "<div>".repeat(depth), "</div>".repeat(depth));
    let mut e = editor_with_blocks("<p>keep</p>");
    e.set_selection(Selection::text(1, 5));
    reset_calls();
    assert_eq!(e.paste_with_outcome(Some("deep"), Some(&deep), false), PasteOutcome::Rejected);
    assert_eq!(e.html(), "<p>keep</p>");
    assert_eq!((e.selection().from(e.doc()), e.selection().to(e.doc())), (1, 5));
    assert_eq!(e.paste_html_source(&deep), PasteOutcome::Rejected);
    assert_eq!(e.html(), "<p>keep</p>");
    assert!(calls().is_empty());

    // A draft reload with excessive nesting leaves the current document alone.
    e.set_html(&deep);
    assert_eq!(e.html(), "<p>keep</p>");
}

#[test]
fn reopening_a_draft_resanitizes_tables_and_keeps_rejected_text() {
    let mut e = editor_with_blocks("");
    let stored = format!(
        "<p>intro</p><table data-pm-slice=\"0 0 []\" style=\"color:red\"><tbody><tr><td>甲</td><td>乙</td></tr></tbody></table><p>outro</p>"
    );
    e.set_html(&stored);
    assert_eq!(e.html(), format!("<p>intro</p>{TABLE}<p>outro</p>"));
    assert_eq!(calls().len(), 1);
    assert!(calls()[0].contains("data-pm-slice"), "the stored table is passed through the importer");

    // A table the sanitizer refuses on reload keeps its text as ordinary content.
    let mut e2 = editor_with_blocks("<p>old</p>");
    e2.set_html("<p>before</p><table data-reject><tbody><tr><td>甲</td></tr></tbody></table><p>after</p>");
    assert!(!e2.html().contains("<table"));
    assert!(e2.text().contains("before") && e2.text().contains('甲') && e2.text().contains("after"));
}

#[test]
fn clipboard_context_cannot_inject_an_internal_block() {
    let mut e = editor_with_blocks("<p></p>");
    e.set_selection(Selection::cursor(1));
    let forged = "<p data-pm-slice=\"0 0 [&quot;formattedBlock&quot;,{}]\">x</p>";
    assert!(e.paste(Some("x"), Some(forged), false));
    assert!(!e.html().contains("<table"));
    e.doc().descendants(&mut |n, _, _, _| {
        assert_ne!(n.node_type(), NodeType::FormattedBlock);
        true
    });
}

#[test]
fn block_plain_text_is_in_text_and_copy() {
    let mut e = editor_with_blocks(&format!("<p>a</p>{TABLE}<p>b</p>"));
    assert_eq!(e.text(), "a\n\n甲\n乙\n\nb");
    e.set_selection(Selection::text(0, e.doc().content().size()));
    let data = e.copy().expect("all copies");
    assert!(data.text.contains('甲') && data.text.contains('乙'));
    assert!(data.html.contains("<table"));
}

#[test]
fn opening_a_draft_is_not_an_edit_and_immediate_block_changes_undo_separately() {
    let html = format!("<p>ab</p>{TABLE}<p>cd</p>");
    let mut e = Editor::new_with_blocks(&html, test_importer);
    assert_eq!(e.html(), html);
    assert!(!e.can_undo());
    e.set_fixed_clock(10000);
    e.set_selection(Selection::Node { pos: 4 });
    assert!(e.replace_selected_block(&TABLE.replace('甲', "first")));
    assert!(e.replace_selected_block(&TABLE.replace('甲', "second")));
    assert!(e.undo());
    assert!(e.text().contains("first"));
    assert!(e.undo());
    assert_eq!(e.html(), html);
    assert!(!e.can_undo());
}

#[test]
fn nonprinting_html_does_not_erase_the_selected_paragraph() {
    let mut e = Editor::new_with_blocks("<p>abc</p>", test_importer);
    e.set_selection(Selection::Text { anchor: 1, head: 4 });
    let before = e.selection().clone();
    assert_ne!(e.paste_html_source("<script>bad()</script>"), PasteOutcome::Applied);
    assert_eq!(e.html(), "<p>abc</p>");
    assert_eq!(e.selection(), &before);
    assert!(!e.can_undo());
}

#[test]
fn very_deep_drafts_recover_visible_text_without_importing_active_content() {
    let markup = format!("<p>hello</p>{}<script>bad()</script>recovered{}<p>end</p>", "<div>".repeat(100), "</div>".repeat(100));
    let e = Editor::new_with_blocks(&markup, test_importer);
    assert!(e.text().contains("hello") && e.text().contains("recovered") && e.text().contains("end"));
    assert!(!e.html().contains("bad()"));
    assert!(!e.can_undo());
}

#[test]
fn html_starting_with_a_short_tag_and_multibyte_text_is_safe_to_paste() {
    let mut e = Editor::new_with_blocks("", test_importer);
    assert_eq!(e.paste_html_source("<div>中文</div>"), PasteOutcome::Applied);
    assert_eq!(e.text(), "中文");
}

#[test]
fn both_html_paste_paths_handle_unicode_after_metadata_and_partial_table_roots() {
    for html in ["<div>中文</div>", "<p>a中文</p>", "<a>😀</a>", "<b>中文</b>", "中", "中文",
        "\u{feff}<META charset=utf-8><div>中文</div>", "<!--中文--><meta charset=utf-8><td>中文</td>",
        "<tr><td>中文</td></tr>", "<tbody><tr><td>中文</td></tr></tbody>"] {
        for source in [true, false] {
            let mut e = Editor::new_with_blocks("", test_importer);
            let result = if source { e.paste_html_source(html) } else { e.paste_with_outcome(Some("fallback"), Some(html), false) };
            assert_eq!(result, PasteOutcome::Applied, "{html}");
            assert!(e.text().contains('中') || e.text().contains('😀'), "{html}");
            assert_eq!(e.html().contains("<table"), html.contains("<td>"), "{html}");
        }
    }
}
