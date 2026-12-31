//! What the Settings dialog reads and writes besides the plain `get_settings`/`save_settings`
//! of `api.rs`: a change to the app's settings that keeps whatever else is stored (fields this
//! build doesn't know, written by a newer desktop app), the AI service's "review on open"
//! switch, the account profile (sender name and signature), the cache statistics and the
//! legacy image-sender permissions. Each is the database half of the desktop app's command of
//! the same name (`src-tauri/src/commands.rs`).

use rusqlite::OptionalExtension;
use serde_json::{Map, Value};

use crate::api::{Core, Error, Result};
use crate::models::{AccountOrganization, AccountProfileFields, AiConfig, AppSettings};

/// The `kv_settings` rows these write.
const APP_SETTINGS_KEY: &str = "app_settings";
const AI_CONFIG_KEY: &str = "ai_config";

/// An account's name and signature as the Settings dialog edits them (`AccountProfileFields`
/// without the mailbox alias and group, which the compose page leaves as they are).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AccountProfile {
    pub display_name: String,
    pub signature: String,
}

impl AccountProfile {
    /// Wraps a canonical signature HTML fragment in the versioned marker block bound to
    /// `draft_id`.
    pub fn wrap_signature(draft_id: &str, html: &str) -> String {
        crate::mail::signature::wrap(draft_id, html)
    }

    /// The unique signature block bound to `draft_id` in `body`, as `(prefix, payload, suffix)`.
    pub fn split_signature<'a>(
        draft_id: &str,
        body: &'a str,
    ) -> Option<(&'a str, &'a str, &'a str)> {
        crate::mail::signature::split(draft_id, body)
    }

    /// Validates one PNG or JPEG signature image from its bytes: at most 1 MiB and 4,000,000
    /// pixels. Returns `(mime_type, width, height)`.
    pub fn validate_signature_image(bytes: &[u8]) -> Result<(&'static str, u32, u32), String> {
        crate::mail::signature::validate_image(bytes)
    }
}

/// A mailbox's profile as Settings › 账号 edits it (`AccountProfileFields`): the sender name,
/// the signature, and the mailbox's alias and group (`accountOrganization`), which are kept
/// with the app's settings.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MailboxProfile {
    pub display_name: String,
    pub signature: String,
    pub alias: String,
    pub group: String,
}

fn err(e: impl std::fmt::Display) -> Error {
    Error::from(e.to_string())
}

/// `stored` with every field `before` and `after` know set from `after`: a field `after` no
/// longer writes (an empty map, a `None` skipped by serde) is removed, and anything else in
/// `stored` (a field of a newer app) stays as it was. Not an object: replaced by `after`.
pub fn merge_known_fields(stored: Option<Value>, before: &Value, after: &Value) -> Value {
    let (Some(Value::Object(mut stored)), Value::Object(after)) = (stored, after) else {
        return after.clone();
    };
    if let Value::Object(before) = before {
        for key in before.keys() {
            if !after.contains_key(key) {
                stored.remove(key);
            }
        }
    }
    for (key, value) in after {
        stored.insert(key.clone(), value.clone());
    }
    Value::Object(stored)
}

impl Core {
    /// `updateSettings`: applies `change` to the settings as stored now and saves them, in one
    /// transaction. Unlike [`Core::save_settings`] (the app's `save_settings`, which writes
    /// the whole struct) the stored JSON keeps the fields this build doesn't know. Returns the
    /// settings saved.
    ///
    /// The app's command also applies some settings to the system (start at login, the
    /// window theme, the tray and menu bar); that is the caller's to do, or not.
    pub fn update_settings(&self, change: impl FnOnce(&mut AppSettings)) -> Result<AppSettings> {
        // On the app's own write connection (see db_writer.rs): a second connection writing
        // here could make the app's next read-then-write transaction fail as "locked".
        let saved = self.database().with_writer(|conn| {
            let tx = conn.transaction().map_err(|e| e.to_string())?;
            let stored: Option<Value> = read_json(&tx, APP_SETTINGS_KEY).map_err(|e| e.to_string())?;
            // As the app reads them: what doesn't parse as settings reads as the defaults.
            let current = stored
                .clone()
                .and_then(|v| serde_json::from_value::<AppSettings>(v).ok())
                .unwrap_or_default();
            let before = serde_json::to_value(&current).map_err(|e| e.to_string())?;
            let mut next = current;
            change(&mut next);
            let after = serde_json::to_value(&next).map_err(|e| e.to_string())?;
            write_json(&tx, APP_SETTINGS_KEY, &merge_known_fields(stored, &before, &after)).map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
            // As the desktop's `save_settings`: a change to automatic to-do extraction or its
            // range wakes the scan (todo_list.rs).
            if before.get("autoExtractTodos") != after.get("autoExtractTodos")
                || before.get("todoScanHours") != after.get("todoScanHours")
            {
                crate::todos::wake_auto_scan();
            }
            Ok(next)
        })?;
        crate::net_proxy::apply(&saved);
        Ok(saved)
    }

    /// `aiConfig.autoAnalyzePhishing` (打开邮件时自动获取 AI 复核意见), as stored; off when the
    /// AI service was never set up.
    pub fn ai_auto_analyze_phishing(&self) -> Result<bool> {
        let conn = self.settings_connection()?;
        Ok(read_json(&conn, AI_CONFIG_KEY)?
            .and_then(|v| v.get("autoAnalyzePhishing").and_then(Value::as_bool))
            .unwrap_or(false))
    }

    /// `save_ai_config` with only `autoAnalyzePhishing` changed, as the reading page's switch
    /// saves it (no key given, so the Keychain is not touched). The rest of the stored AI
    /// configuration stays as it is; without one, the defaults are saved with the change.
    pub fn set_ai_auto_analyze_phishing(&self, on: bool) -> Result<()> {
        Ok(self.database().with_writer(|conn| {
            let tx = conn.transaction().map_err(|e| e.to_string())?;
            let mut stored = match read_json(&tx, AI_CONFIG_KEY).map_err(|e| e.to_string())? {
                Some(Value::Object(map)) => map,
                _ => match serde_json::to_value(AiConfig::default()).map_err(|e| e.to_string())? {
                    Value::Object(map) => map,
                    _ => Map::new(),
                },
            };
            stored.insert("autoAnalyzePhishing".into(), Value::Bool(on));
            write_json(&tx, AI_CONFIG_KEY, &Value::Object(stored)).map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())
        })?)
    }

    /// `edit_account_profile` from the compose page (默认签名账号): the sender name and
    /// signature change from `original` to `updated`, unless the account changed since
    /// `original` was read (then the app's message, 邮箱资料已更新，请重新打开编辑). The mailbox
    /// alias and group are left alone.
    pub fn edit_account_profile(&self, account_id: &str, original: &AccountProfile, updated: &AccountProfile) -> Result<()> {
        let fields = |p: &AccountProfile| AccountProfileFields {
            display_name: p.display_name.clone(),
            signature: p.signature.clone(),
            organization: AccountOrganization::default(),
        };
        self.database().edit_account_profile(account_id, fields(original), fields(updated))?;
        crate::icloud::touched(self.host());
        Ok(())
    }

    /// `edit_account_profile` from Settings › 账号 (编辑邮箱): each of the sender name,
    /// signature, alias and group changes from `original` to `updated`, unless it changed
    /// since `original` was read (then the app's message, 邮箱资料已更新，请重新打开编辑, and
    /// nothing is saved). Goes through the app's write connection.
    pub fn edit_mailbox_profile(&self, account_id: &str, original: &MailboxProfile, updated: &MailboxProfile) -> Result<()> {
        let fields = |p: &MailboxProfile| AccountProfileFields {
            display_name: p.display_name.clone(),
            signature: p.signature.clone(),
            organization: AccountOrganization { alias: p.alias.clone(), group: p.group.clone() },
        };
        self.database().edit_account_profile(account_id, fields(original), fields(updated))?;
        crate::icloud::touched(self.host());
        Ok(())
    }

    /// The stored rich signature format for `account_id`, when it is valid and was saved for
    /// this plain text. Never rewrites anything.
    pub fn signature_html(&self, account_id: &str, plain: &str) -> Result<Option<String>> {
        Ok(self.database().signature_html(account_id, plain)?)
    }

    /// `edit_account_profile` together with the account's rich signature format: the plain
    /// text and format are compared as one pair, so a change made elsewhere in either is not
    /// overwritten, and a changed text without a new format drops the old one.
    pub fn edit_account_profile_with_signature(
        &self,
        account_id: &str,
        original: &AccountProfile,
        updated: &AccountProfile,
        original_html: Option<&str>,
        updated_html: Option<&str>,
    ) -> Result<()> {
        let fields = |p: &AccountProfile| AccountProfileFields {
            display_name: p.display_name.clone(),
            signature: p.signature.clone(),
            organization: AccountOrganization::default(),
        };
        self.database().edit_account_profile_with_signature(
            account_id,
            fields(original),
            fields(updated),
            original_html,
            updated_html,
        )?;
        crate::icloud::touched(self.host());
        Ok(())
    }

    /// `edit_mailbox_profile` together with the account's rich signature format, saved in the
    /// same transaction as the name, signature and organization.
    pub fn edit_mailbox_profile_with_signature(
        &self,
        account_id: &str,
        original: &MailboxProfile,
        updated: &MailboxProfile,
        original_html: Option<&str>,
        updated_html: Option<&str>,
    ) -> Result<()> {
        let fields = |p: &MailboxProfile| AccountProfileFields {
            display_name: p.display_name.clone(),
            signature: p.signature.clone(),
            organization: AccountOrganization { alias: p.alias.clone(), group: p.group.clone() },
        };
        self.database().edit_account_profile_with_signature(
            account_id,
            fields(original),
            fields(updated),
            original_html,
            updated_html,
        )?;
        crate::icloud::touched(self.host());
        Ok(())
    }

    /// `get_cache_stats`: the messages kept locally and the bytes of their stored bodies.
    pub fn cache_stats(&self) -> Result<(i64, i64)> {
        Ok(self.database().get_cache_stats()?)
    }

    /// `list_allowed_image_senders`: senders whose pictures an older version always loaded.
    pub fn allowed_image_senders(&self) -> Result<Vec<String>> {
        Ok(self.database().list_allowed_image_senders()?)
    }

    /// `allow_image_sender`: always loads this sender's pictures.
    pub fn allow_image_sender(&self, email: &str) -> Result<()> {
        Ok(self.database().allow_image_sender(email)?)
    }

    /// `revoke_image_sender`.
    pub fn revoke_image_sender(&self, email: &str) -> Result<()> {
        Ok(self.database().revoke_image_sender(email)?)
    }

    /// For reading only (`query_only`): writes go through the app's write connection.
    pub(crate) fn settings_connection(&self) -> Result<rusqlite::Connection> {
        // Reading UI state during takeover must never recreate a missing mailbox.
        let conn = rusqlite::Connection::open_with_flags(self.database_path(), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(err)?;
        conn.execute_batch("PRAGMA busy_timeout = 5000; PRAGMA query_only = ON;").map_err(err)?;
        Ok(conn)
    }
}

fn read_json(conn: &rusqlite::Connection, key: &str) -> Result<Option<Value>> {
    let json: Option<String> = conn
        .query_row("SELECT value_json FROM kv_settings WHERE key = ?1", [key], |r| r.get(0))
        .optional()
        .map_err(err)?;
    Ok(json.and_then(|j| serde_json::from_str(&j).ok()))
}

fn write_json(conn: &rusqlite::Connection, key: &str, value: &Value) -> Result<()> {
    conn.execute(
        "INSERT INTO kv_settings (key, value_json) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json",
        rusqlite::params![key, value.to_string()],
    )
    .map_err(err)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::merge_known_fields;
    use serde_json::json;

    #[test]
    fn merging_keeps_unknown_fields_and_drops_cleared_ones() {
        let stored = json!({ "theme": "light", "futureOption": { "a": 1 }, "accountOrganization": { "x": {} } });
        let before = json!({ "theme": "light", "accountOrganization": { "x": {} } });
        let after = json!({ "theme": "dark" });
        assert_eq!(
            merge_known_fields(Some(stored), &before, &after),
            json!({ "theme": "dark", "futureOption": { "a": 1 } })
        );
    }

    #[test]
    fn what_is_not_an_object_is_replaced() {
        let after = json!({ "theme": "dark" });
        assert_eq!(merge_known_fields(Some(json!("garbage")), &json!({}), &after), after);
        assert_eq!(merge_known_fields(None, &json!({}), &after), after);
    }
}

#[cfg(test)]
mod signature_tests {
    use super::*;
    use crate::models::{Account, AuthMethod, ProviderCapabilities, ProviderKind, ServerConfig};
    use base64::{engine::general_purpose::STANDARD as BASE64, Engine};

    const PNG_BASE64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==";
    const TABLE_FIXTURE: &str = "<table><tr><td><strong>甲</strong></td><td><span style=\"font-size:12pt;color:#1259aa\">乙</span></td></tr></table>";

    fn png_bytes() -> Vec<u8> {
        BASE64.decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==").unwrap()
    }

    fn jpeg_bytes() -> Vec<u8> {
        vec![
            0xff, 0xd8, 0xff, 0xc0, 0x00, 0x11, 0x08, 0x00, 0x02, 0x00, 0x03, 0x03, 0x01, 0x22,
            0x00, 0x02, 0x11, 0x01, 0x03, 0x11, 0x01, 0xff, 0xd9,
        ]
    }

    fn png_header(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = vec![0u8; 24];
        bytes[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
        bytes[8..12].copy_from_slice(&13u32.to_be_bytes());
        bytes[12..16].copy_from_slice(b"IHDR");
        bytes[16..20].copy_from_slice(&width.to_be_bytes());
        bytes[20..24].copy_from_slice(&height.to_be_bytes());
        bytes
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "waftmail-core-signature-{name}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ))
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

    fn html_with_logo() -> String {
        format!(
            "{TABLE_FIXTURE}<p><img src=\"data:image/png;base64,{PNG_BASE64}\" alt=\"logo\"></p>"
        )
    }

    #[test]
    fn signature_framing_round_trips_and_binds_to_draft_id() {
        let html = "<p>Best,<br><strong>Alex</strong></p>";
        let wrapped = AccountProfile::wrap_signature("draft:abc-1", html);
        assert!(wrapped.starts_with("<!--waftmail-signature:v1:"));
        assert!(wrapped.ends_with("-->"));
        assert!(wrapped.contains(html));
        let open_end = wrapped.find("-->").unwrap();
        let token = &wrapped["<!--waftmail-signature:v1:".len()..open_end];
        assert!(!token.is_empty());
        assert!(token.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
        assert_eq!(
            AccountProfile::split_signature("draft:abc-1", &wrapped),
            Some(("", html, ""))
        );

        let body = format!("<p>Before</p>{wrapped}<blockquote>Quote</blockquote>");
        assert_eq!(
            AccountProfile::split_signature("draft:abc-1", &body),
            Some(("<p>Before</p>", html, "<blockquote>Quote</blockquote>"))
        );
        // A different draft never matches.
        assert_eq!(AccountProfile::split_signature("draft:abc-2", &body), None);
        // Two blocks (or a duplicated marker) are not a unique pair.
        let twice = format!("{wrapped}{wrapped}");
        assert_eq!(AccountProfile::split_signature("draft:abc-1", &twice), None);
        // An unpaired marker is refused.
        let open_only = &wrapped[..open_end + 3];
        assert_eq!(AccountProfile::split_signature("draft:abc-1", open_only), None);
        // The encoding is comment-safe even when the draft id contains comment syntax.
        let tricky = "draft:一-->二--<tag>";
        let wrapped = AccountProfile::wrap_signature(tricky, html);
        let open_end = wrapped.find("-->").unwrap();
        let token = &wrapped["<!--waftmail-signature:v1:".len()..open_end];
        assert!(token.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(
            AccountProfile::split_signature(tricky, &format!("x{wrapped}y")),
            Some(("x", html, "y"))
        );
    }

    #[test]
    fn signature_image_validation_checks_header_size_and_pixels() {
        assert_eq!(
            AccountProfile::validate_signature_image(&png_bytes()),
            Ok(("image/png", 1, 1))
        );
        assert_eq!(
            AccountProfile::validate_signature_image(&jpeg_bytes()),
            Ok(("image/jpeg", 3, 2))
        );
        for invalid in [
            b"GIF89a\x01\x00\x01\x00".to_vec(),
            b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>".to_vec(),
            b"not an image".to_vec(),
            Vec::new(),
            vec![0xff, 0xd8, 0xff, 0xd9],
        ] {
            assert!(AccountProfile::validate_signature_image(&invalid).is_err());
        }
        // Dimensions come from the header before any pixels are decoded.
        let mut huge = png_header(3000, 3000);
        huge.extend_from_slice(&[0u8; 64]);
        let error = AccountProfile::validate_signature_image(&huge).unwrap_err();
        assert!(error.contains("400"), "{error}");
        let mut empty = png_header(0, 10);
        empty.extend_from_slice(&[0u8; 64]);
        assert!(AccountProfile::validate_signature_image(&empty).is_err());
        // Size is checked before decoding too.
        let mut oversized = png_header(1, 1);
        oversized.resize(1024 * 1024 + 1, 0);
        let error = AccountProfile::validate_signature_image(&oversized).unwrap_err();
        assert!(error.contains("1 MB"), "{error}");
    }

    #[test]
    fn signature_core_saves_reads_and_invalidates_html_with_plain_text() {
        let dir = scratch("core");
        let core = Core::open(&dir).unwrap();
        core.database()
            .insert_account(&account("acct-a", "Best,\r\nAlex"))
            .unwrap();
        let html = html_with_logo();

        // First save: legacy CRLF bytes stay, LF text and HTML are stored together.
        let original = AccountProfile {
            display_name: "Fixture".into(),
            signature: "Best,\nAlex".into(),
        };
        core.edit_account_profile_with_signature(
            "acct-a",
            &original,
            &original,
            None,
            Some(&html),
        )
        .unwrap();
        assert_eq!(core.signature_html("acct-a", "Best,\nAlex").unwrap(), Some(html.clone()));
        assert_eq!(core.signature_html("acct-a", "Best,\r\nAlex").unwrap(), Some(html.clone()));
        assert_eq!(core.signature_html("acct-a", "Other").unwrap(), None);
        let saved = core.list_accounts().unwrap().into_iter().next().unwrap();
        assert_eq!(saved.signature, "Best,\r\nAlex");

        // Format-only change.
        let updated = "<p><em>Best</em></p>";
        core.edit_account_profile_with_signature(
            "acct-a",
            &original,
            &original,
            Some(&html),
            Some(updated),
        )
        .unwrap();
        assert_eq!(core.signature_html("acct-a", "Best,\nAlex").unwrap(), Some(updated.into()));

        // A stale pair is refused with the app's message and changes nothing.
        let refused = core
            .edit_account_profile_with_signature(
                "acct-a",
                &original,
                &original,
                None,
                Some(&html),
            )
            .unwrap_err();
        assert!(refused.message().contains("邮箱资料已更新"), "{refused}");
        assert_eq!(core.signature_html("acct-a", "Best,\nAlex").unwrap(), Some(updated.into()));

        // Invalid HTML is refused and keeps the old format.
        let refused = core
            .edit_account_profile_with_signature(
                "acct-a",
                &original,
                &original,
                Some(updated),
                Some("<script>alert(1)</script>"),
            )
            .unwrap_err();
        assert!(!refused.message().is_empty());
        assert_eq!(core.signature_html("acct-a", "Best,\nAlex").unwrap(), Some(updated.into()));

        // Changing text with a new format replaces both; the old text has no format.
        let renamed = AccountProfile {
            display_name: "Renamed".into(),
            signature: "Kind regards".into(),
        };
        let new_html = "<p><strong>Kind regards</strong></p>";
        core.edit_account_profile_with_signature(
            "acct-a",
            &original,
            &renamed,
            Some(updated),
            Some(new_html),
        )
        .unwrap();
        assert_eq!(core.signature_html("acct-a", "Kind regards").unwrap(), Some(new_html.into()));
        assert_eq!(core.signature_html("acct-a", "Best,\nAlex").unwrap(), None);
        let saved = core.list_accounts().unwrap().into_iter().next().unwrap();
        assert_eq!((saved.display_name.as_str(), saved.signature.as_str()), ("Renamed", "Kind regards"));

        // The old entrypoint changing only the name keeps the format; changing the text
        // drops it.
        core.edit_account_profile(
            "acct-a",
            &renamed,
            &AccountProfile {
                display_name: "Name only".into(),
                signature: "Kind regards".into(),
            },
        )
        .unwrap();
        assert_eq!(core.signature_html("acct-a", "Kind regards").unwrap(), Some(new_html.into()));
        core.edit_account_profile(
            "acct-a",
            &AccountProfile {
                display_name: "Name only".into(),
                signature: "Kind regards".into(),
            },
            &AccountProfile {
                display_name: "Name only".into(),
                signature: "Plain only".into(),
            },
        )
        .unwrap();
        assert_eq!(core.signature_html("acct-a", "Plain only").unwrap(), None);
        assert_eq!(core.signature_html("acct-a", "Kind regards").unwrap(), None);

        // 编辑邮箱 saves the alias and group together with the format.
        let mailbox_original = MailboxProfile {
            display_name: "Name only".into(),
            signature: "Plain only".into(),
            alias: String::new(),
            group: String::new(),
        };
        let mailbox_updated = MailboxProfile {
            display_name: "Name only".into(),
            signature: "Plain only".into(),
            alias: "工作".into(),
            group: "公司".into(),
        };
        let mailbox_html = "<p><u>Plain only</u></p>";
        core.edit_mailbox_profile_with_signature(
            "acct-a",
            &mailbox_original,
            &mailbox_updated,
            None,
            Some(mailbox_html),
        )
        .unwrap();
        assert_eq!(core.signature_html("acct-a", "Plain only").unwrap(), Some(mailbox_html.into()));
        let organization = core.settings().unwrap().account_organization;
        assert_eq!(organization["acct-a"].alias, "工作");

        // A stored format that no longer validates is not handed out on read.
        {
            let conn = rusqlite::Connection::open(core.database_path()).unwrap();
            conn.execute(
                "INSERT INTO account_signature_html(account_id, plain, html, updated_at)
                 VALUES (?1, 'Plain only', '<script>alert(1)</script>', 0)
                 ON CONFLICT(account_id) DO UPDATE SET plain=excluded.plain, html=excluded.html",
                ["acct-a"],
            )
            .unwrap();
        }
        assert_eq!(core.signature_html("acct-a", "Plain only").unwrap(), None);
        core.edit_mailbox_profile_with_signature(
            "acct-a",
            &mailbox_updated,
            &mailbox_updated,
            Some("<script>alert(1)</script>"),
            Some(mailbox_html),
        )
        .unwrap();

        // Closing and reopening keeps the format and settings.
        drop(core);
        let core = Core::open(&dir).unwrap();
        assert_eq!(core.signature_html("acct-a", "Plain only").unwrap(), Some(mailbox_html.into()));
        assert_eq!(core.settings().unwrap().account_organization["acct-a"].alias, "工作");

        // Clearing the signature removes the format too.
        let cleared = MailboxProfile {
            signature: String::new(),
            ..mailbox_updated.clone()
        };
        core.edit_mailbox_profile_with_signature(
            "acct-a",
            &mailbox_updated,
            &cleared,
            Some(mailbox_html),
            None,
        )
        .unwrap();
        assert_eq!(core.signature_html("acct-a", "").unwrap(), None);
        assert_eq!(core.signature_html("acct-a", "Plain only").unwrap(), None);
        drop(core);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
