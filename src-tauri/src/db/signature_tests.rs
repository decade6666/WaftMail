//! Rich signatures stored beside the plain account signature: the canonical HTML fragment and
//! the plain-text snapshot it was saved with. Only synthetic data is used.

use crate::db::Database;
use crate::models::{
    Account, AccountOrganization, AccountProfileFields, AuthMethod, ProviderCapabilities,
    ProviderKind, ServerConfig,
};

const PNG_BASE64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==";
const TABLE_FIXTURE: &str = "<table><tr><td><strong>甲</strong></td><td><span style=\"font-size:12pt;color:#1259aa\">乙</span></td></tr></table>";

fn scratch() -> std::path::PathBuf {
    crate::perf_tests::scratch()
}

fn account(id: &str, signature: &str) -> Account {
    Account {
        id: id.into(),
        email: format!("{id}@example.test"),
        display_name: "Fixture".into(),
        provider: ProviderKind::CustomImap,
        auth_method: AuthMethod::Password,
        color: "#0090FF".into(),
        signature: signature.into(),
        server_config: ServerConfig::default(),
        capabilities: ProviderCapabilities {
            labels: false,
            threading: "references".into(),
            server_search: false,
            drafts: false,
            send_as: false,
            change_stream: "poll".into(),
            realtime: "none".into(),
        },
        needs_reauth: false,
        last_synced_at: None,
        unread_count: 0,
        created_at: 1,
    }
}

fn fields(display_name: &str, signature: &str) -> AccountProfileFields {
    AccountProfileFields {
        display_name: display_name.into(),
        signature: signature.into(),
        organization: AccountOrganization::default(),
    }
}

fn html_with_logo() -> String {
    format!("{TABLE_FIXTURE}<p><img src=\"data:image/png;base64,{PNG_BASE64}\" alt=\"logo\" width=\"1\" height=\"1\"></p>")
}

fn html_with_text(text: &str) -> String {
    format!("<p><strong>{text}</strong></p>")
}

#[test]
fn signature_html_saves_with_plain_and_reopens_from_disk() {
    let dir = scratch();
    let path = dir.join("waftmail.sqlite");
    let db = Database::open(&path).unwrap();
    db.insert_account(&account("acct-a", "Best,\r\nAlex")).unwrap();
    let html = html_with_logo();

    // The editor sends the text in LF; the stored legacy bytes stay as they were and the
    // format is saved beside them.
    db.edit_account_profile_with_signature(
        "acct-a",
        fields("Fixture", "Best,\nAlex"),
        fields("Fixture", "Best,\nAlex"),
        None,
        Some(&html),
    )
    .unwrap();
    assert_eq!(db.get_account("acct-a").unwrap().unwrap().signature, "Best,\r\nAlex");
    assert_eq!(db.signature_html("acct-a", "Best,\nAlex").unwrap(), Some(html.clone()));
    assert_eq!(db.signature_html("acct-a", "Best,\r\nAlex").unwrap(), Some(html.clone()));
    assert_eq!(db.signature_html("acct-a", "Something else").unwrap(), None);

    // Format-only change: text unchanged, format replaced.
    let updated = "<p><em>Best</em></p>";
    db.edit_account_profile_with_signature(
        "acct-a",
        fields("Fixture", "Best,\nAlex"),
        fields("Fixture", "Best,\nAlex"),
        Some(&html),
        Some(updated),
    )
    .unwrap();
    assert_eq!(db.signature_html("acct-a", "Best,\nAlex").unwrap(), Some(updated.into()));

    // Reopen the file: the format is still there and still bound to the same text.
    drop(db);
    let db = Database::open(&path).unwrap();
    assert_eq!(db.signature_html("acct-a", "Best,\nAlex").unwrap(), Some(updated.into()));
    assert_eq!(db.get_account("acct-a").unwrap().unwrap().signature, "Best,\r\nAlex");
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn signature_text_change_invalidates_stored_html() {
    let dir = scratch();
    let path = dir.join("waftmail.sqlite");
    let db = Database::open(&path).unwrap();
    db.insert_account(&account("acct-a", "Hi")).unwrap();
    let html = html_with_text("Hi");
    db.edit_account_profile_with_signature(
        "acct-a",
        fields("Fixture", "Hi"),
        fields("Fixture", "Hi"),
        None,
        Some(&html),
    )
    .unwrap();
    assert!(db.signature_html("acct-a", "Hi").unwrap().is_some());

    // The old plain-text entrypoint changes the text: the old format no longer applies.
    db.edit_account_profile("acct-a", fields("Fixture", "Hi"), fields("Fixture", "Hello"))
        .unwrap();
    assert_eq!(db.signature_html("acct-a", "Hi").unwrap(), None);
    assert_eq!(db.signature_html("acct-a", "Hello").unwrap(), None);
    assert_eq!(signature_rows(&path, "acct-a"), 0);

    // Text and format changed together: the new format is kept.
    db.edit_account_profile_with_signature(
        "acct-a",
        fields("Fixture", "Hello"),
        fields("Fixture", "Hello!"),
        None,
        Some(&html_with_text("Hello!")),
    )
    .unwrap();
    assert_eq!(
        db.signature_html("acct-a", "Hello!").unwrap(),
        Some(html_with_text("Hello!"))
    );
    assert_eq!(db.signature_html("acct-a", "Hello").unwrap(), None);

    // An update from another path (desktop command, iCloud, WebDAV) changes the text: the
    // database trigger drops the stored format.
    db.update_account_profile("acct-a", "Fixture", "#0090FF", "External change").unwrap();
    assert_eq!(db.signature_html("acct-a", "External change").unwrap(), None);
    assert_eq!(db.signature_html("acct-a", "Hello!").unwrap(), None);

    // The same text written again keeps the format; a different text through the upsert
    // path invalidates it too.
    let html = html_with_text("External change");
    db.edit_account_profile_with_signature(
        "acct-a",
        fields("Fixture", "External change"),
        fields("Fixture", "External change"),
        None,
        Some(&html),
    )
    .unwrap();
    db.insert_account(&account("acct-a", "External change")).unwrap();
    assert_eq!(
        db.signature_html("acct-a", "External change").unwrap(),
        Some(html.clone())
    );
    db.insert_account(&account("acct-a", "Upserted change")).unwrap();
    assert_eq!(db.signature_html("acct-a", "Upserted change").unwrap(), None);

    // A CRLF-only external rewrite is not an actual text change: the format stays.
    db.insert_account(&account("acct-a", "Line1\nLine2")).unwrap();
    let html = html_with_text("Line1\nLine2");
    db.edit_account_profile_with_signature(
        "acct-a",
        fields("Fixture", "Line1\nLine2"),
        fields("Fixture", "Line1\nLine2"),
        None,
        Some(&html),
    )
    .unwrap();
    db.update_account_profile("acct-a", "Fixture", "#0090FF", "Line1\r\nLine2").unwrap();
    assert_eq!(db.signature_html("acct-a", "Line1\nLine2").unwrap(), Some(html));
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn signature_edits_compare_plain_and_format_together() {
    let dir = scratch();
    let path = dir.join("waftmail.sqlite");
    let db = Database::open(&path).unwrap();
    db.insert_account(&account("acct-a", "A")).unwrap();
    let html_a = html_with_text("A");
    db.edit_account_profile_with_signature(
        "acct-a",
        fields("Fixture", "A"),
        fields("Fixture", "A"),
        None,
        Some(&html_a),
    )
    .unwrap();

    // Stale text: refused, nothing written.
    let refused = db
        .edit_account_profile_with_signature(
            "acct-a",
            fields("Fixture", "Old"),
            fields("Fixture", "New"),
            None,
            Some(&html_with_text("New")),
        )
        .unwrap_err();
    assert!(refused.contains("邮箱资料已更新"), "{refused}");
    assert_eq!(db.get_account("acct-a").unwrap().unwrap().signature, "A");
    assert_eq!(db.signature_html("acct-a", "A").unwrap(), Some(html_a.clone()));

    // Stale format: refused, nothing written.
    let refused = db
        .edit_account_profile_with_signature(
            "acct-a",
            fields("Fixture", "A"),
            fields("Fixture", "A"),
            Some("<p>Stale</p>"),
            Some("<p>New</p>"),
        )
        .unwrap_err();
    assert!(refused.contains("邮箱资料已更新"), "{refused}");
    assert_eq!(db.signature_html("acct-a", "A").unwrap(), Some(html_a.clone()));

    // Someone else changes the text and format; an edit built from the old pair is refused
    // even if it only changes the format.
    let html_b = html_with_text("B");
    db.edit_account_profile_with_signature(
        "acct-a",
        fields("Fixture", "A"),
        fields("Fixture", "B"),
        Some(&html_a),
        Some(&html_b),
    )
    .unwrap();
    let refused = db
        .edit_account_profile_with_signature(
            "acct-a",
            fields("Fixture", "A"),
            fields("Fixture", "A"),
            Some(&html_a),
            Some("<p>A new format</p>"),
        )
        .unwrap_err();
    assert!(refused.contains("邮箱资料已更新"), "{refused}");
    assert_eq!(db.signature_html("acct-a", "B").unwrap(), Some(html_b.clone()));

    // An edit that changes neither text nor format (only the name) keeps the current format.
    db.edit_account_profile_with_signature(
        "acct-a",
        fields("Fixture", "B"),
        fields("Renamed", "B"),
        Some(&html_b),
        Some(&html_b),
    )
    .unwrap();
    assert_eq!(db.get_account("acct-a").unwrap().unwrap().display_name, "Renamed");
    assert_eq!(db.signature_html("acct-a", "B").unwrap(), Some(html_b.clone()));

    // Clearing the signature clears the format too.
    db.edit_account_profile_with_signature(
        "acct-a",
        fields("Renamed", "B"),
        fields("Renamed", ""),
        Some(&html_b),
        None,
    )
    .unwrap();
    assert_eq!(db.get_account("acct-a").unwrap().unwrap().signature, "");
    assert_eq!(db.signature_html("acct-a", "").unwrap(), None);
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn signature_concurrent_saves_do_not_overwrite_each_other() {
    use std::sync::{Arc, Barrier};

    let dir = scratch();
    let path = dir.join("waftmail.sqlite");
    let db = Database::open(&path).unwrap();
    db.insert_account(&account("acct-a", "Start")).unwrap();
    let start = Arc::new(Barrier::new(3));
    let mut handles = Vec::new();
    for (text, html) in [("First", html_with_text("First")), ("Second", html_with_text("Second"))] {
        let db = db.clone();
        let start = start.clone();
        handles.push(std::thread::spawn(move || {
            start.wait();
            db.edit_account_profile_with_signature(
                "acct-a",
                fields("Fixture", "Start"),
                fields("Fixture", text),
                None,
                Some(&html),
            )
        }));
    }
    start.wait();
    let results: Vec<_> = handles.into_iter().map(|handle| handle.join().unwrap()).collect();
    assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1, "{results:?}");
    assert_eq!(
        results
            .iter()
            .filter(|result| result.as_ref().is_err_and(|e| e.contains("邮箱资料已更新")))
            .count(),
        1,
        "{results:?}"
    );
    let saved = db.get_account("acct-a").unwrap().unwrap().signature;
    let expected = html_with_text(&saved);
    assert_eq!(db.signature_html("acct-a", &saved).unwrap(), Some(expected));
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn signature_save_is_atomic_and_accounts_are_isolated() {
    let dir = scratch();
    let path = dir.join("waftmail.sqlite");
    let db = Database::open(&path).unwrap();
    db.insert_account(&account("acct-a", "A")).unwrap();
    db.insert_account(&account("acct-b", "A")).unwrap();
    let html = html_with_text("A");
    db.edit_account_profile_with_signature(
        "acct-a",
        fields("Fixture", "A"),
        fields("Fixture", "A"),
        None,
        Some(&html),
    )
    .unwrap();
    assert_eq!(db.signature_html("acct-a", "A").unwrap(), Some(html.clone()));
    assert_eq!(db.signature_html("acct-b", "A").unwrap(), None);

    // Invalid HTML is refused and the whole edit is rolled back, name included.
    for invalid in [
        "<script>alert(1)</script>".to_string(),
        "<p onclick=\"alert(1)\">x</p>".to_string(),
        "<a href=\"javascript:alert(1)\">x</a>".to_string(),
        "<img src=\"file:///absent.png\">".to_string(),
        "<!-- comment --><p>x</p>".to_string(),
        format!("<p><img src=\"data:image/gif;base64,{PNG_BASE64}\"></p>"),
        format!("{}{}", "<div>".repeat(33), "</div>".repeat(33)),
        "a".repeat(4 * 1024 * 1024 + 1),
    ] {
        let error = db
            .edit_account_profile_with_signature(
                "acct-a",
                fields("Fixture", "A"),
                fields("Changed name", "A"),
                Some(&html),
                Some(&invalid),
            )
            .unwrap_err();
        assert!(!error.is_empty());
        let saved = db.get_account("acct-a").unwrap().unwrap();
        assert_eq!((saved.display_name.as_str(), saved.signature.as_str()), ("Fixture", "A"));
        assert_eq!(db.signature_html("acct-a", "A").unwrap(), Some(html.clone()));
    }

    // Image limits: a single image over 1 MiB, and more than 2 MiB in total.
    let mut big = vec![0u8; 1024 * 1024 + 1];
    big[..24].copy_from_slice(&png_header(1, 1));
    let big_uri = base64(&big);
    let error = db
        .edit_account_profile_with_signature(
            "acct-a",
            fields("Fixture", "A"),
            fields("Fixture", "A"),
            Some(&html),
            Some(&format!("<p><img src=\"data:image/png;base64,{big_uri}\"></p>")),
        )
        .unwrap_err();
    assert!(error.contains("1 MB"), "{error}");

    let mut image = vec![0u8; 800 * 1024];
    image[..24].copy_from_slice(&png_header(1, 1));
    let uri = base64(&image);
    let many = format!("<p>{}</p>", vec![format!("<img src=\"data:image/png;base64,{uri}\">"); 3].join(""));
    let error = db
        .edit_account_profile_with_signature(
            "acct-a",
            fields("Fixture", "A"),
            fields("Fixture", "A"),
            Some(&html),
            Some(&many),
        )
        .unwrap_err();
    assert!(error.contains("2 MB"), "{error}");
    assert_eq!(db.signature_html("acct-a", "A").unwrap(), Some(html.clone()));

    // Deleting the account removes its stored format (cascade), and a new account with the
    // same id does not inherit it.
    db.delete_account("acct-a").unwrap();
    assert_eq!(signature_rows(&path, "acct-a"), 0);
    db.insert_account(&account("acct-a", "New")).unwrap();
    assert_eq!(db.signature_html("acct-a", "New").unwrap(), None);
    assert_eq!(db.signature_html("acct-a", "A").unwrap(), None);
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

fn signature_rows(path: &std::path::Path, account_id: &str) -> i64 {
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.query_row(
        "SELECT COUNT(*) FROM account_signature_html WHERE account_id = ?1",
        [account_id],
        |row| row.get(0),
    )
    .unwrap()
}

fn png_header(width: u32, height: u32) -> [u8; 24] {
    let mut header = [0u8; 24];
    header[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
    header[8..12].copy_from_slice(&13u32.to_be_bytes());
    header[12..16].copy_from_slice(b"IHDR");
    header[16..20].copy_from_slice(&width.to_be_bytes());
    header[20..24].copy_from_slice(&height.to_be_bytes());
    header
}

fn base64(bytes: &[u8]) -> String {
    use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
    BASE64.encode(bytes)
}

#[test]
fn signature_old_database_gains_table_and_trigger_on_reopen() {
    let dir = scratch();
    let path = dir.join("waftmail.sqlite");
    let db = Database::open(&path).unwrap();
    db.insert_account(&account("acct-a", "Legacy\r\nText")).unwrap();
    let html = html_with_logo();
    db.edit_account_profile_with_signature(
        "acct-a",
        fields("Fixture", "Legacy\nText"),
        fields("Fixture", "Legacy\nText"),
        None,
        Some(&html),
    )
    .unwrap();
    assert_eq!(db.signature_html("acct-a", "Legacy\nText").unwrap(), Some(html.clone()));
    drop(db);

    // A database written before the rich signature table existed.
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.execute_batch(
        "DROP TRIGGER invalidate_account_signature_html;
         DROP TABLE account_signature_html;",
    )
    .unwrap();
    drop(raw);

    let db = Database::open(&path).unwrap();
    assert_eq!(db.signature_html("acct-a", "Legacy\nText").unwrap(), None);
    db.edit_account_profile_with_signature(
        "acct-a",
        fields("Fixture", "Legacy\nText"),
        fields("Fixture", "Legacy\nText"),
        None,
        Some(&html),
    )
    .unwrap();
    assert_eq!(db.signature_html("acct-a", "Legacy\nText").unwrap(), Some(html));
    db.update_account_profile("acct-a", "Fixture", "#0090FF", "Changed later").unwrap();
    assert_eq!(db.signature_html("acct-a", "Changed later").unwrap(), None);
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}
