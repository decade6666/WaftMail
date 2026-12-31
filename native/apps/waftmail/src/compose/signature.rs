//! 写信窗口的富签名：自动签名、草稿恢复、本封移除、切换发件账号、快捷 slash 与请求拼装。
//!
//! 富签名在正文之后、引用之前独立预览，不进入正文编辑器，也不交给 AI。草稿里只以绑定
//! 当前 `draft_id` 的版本化标记块保存；恢复时只拆出当前草稿的唯一匹配块（在引用之前），
//! 重新解析校验后展示，其余正文与引用原样保留。没有块的草稿（包括用户主动移除的）不自动
//! 加回。旧的纯文本签名沿用原规则，字面 HTML 标签不会被解析。

use super::purify::js_trim;
use super::reply::{append_quoted_html, append_quoted_text, signature_html, QuotedReply};
use crate::signature::SignatureDocument;
use waftmail_core::AccountProfile;

/// 内部签名标记注释的前缀（与 `waftmail_core` 的标记格式一致）。
const OPEN_PREFIX: &str = "<!--waftmail-signature:v1:";
const CLOSE_PREFIX: &str = "<!--/waftmail-signature:v1:";
/// 回复引用区最外层元素带的属性；签名块只在其之前拆出。
const QUOTE_MARKER: &str = "data-waftmail-reply-quote=\"1\"";

/// 一封邮件当前的富签名状态。
#[derive(Clone, Debug, Default)]
pub(crate) struct ComposeSignature {
    /// 当前展示的富签名（已解析校验），没有则不展示。
    pub(crate) document: Option<SignatureDocument>,
    /// 是否随发件账号自动变化：新信/回复的自动签名和带签名块的草稿为真；转发、再次编辑、
    /// 没有块的草稿以及用户移除之后为假。
    pub(crate) follows_account: bool,
}

impl ComposeSignature {
    /// 新信或回复：原规则会放签名的场合，若发件账号有可用的富签名则展示它（不放进编辑器）。
    pub(crate) fn initial(account_rich: Option<&str>, inserts: bool) -> Self {
        if inserts {
            if let Some(doc) = account_document(account_rich) {
                return ComposeSignature { document: Some(doc), follows_account: true };
            }
        }
        Self::default()
    }

    /// 打开已保存草稿：只拆出绑定 `draft_id`、位于引用之前的唯一签名块并重新校验；
    /// 返回移除该块后的正文 HTML 和签名状态。没有匹配块时不自动添加。
    pub(crate) fn restore(draft_id: &str, html_body: &str) -> (String, Self) {
        if !draft_id.is_empty() {
            if let Some((prefix, payload, suffix)) = AccountProfile::split_signature(draft_id, html_body) {
                // Moving a block out of the middle would reorder authored text on reopen.
                let at_end = suffix.trim().is_empty() || (suffix.contains(QUOTE_MARKER) && {
                    let (tail, quote) = super::reply::extract_compose_quoted_reply(suffix, None);
                    tail.trim().is_empty() && quote.is_some()
                });
                if at_end && !prefix.contains(QUOTE_MARKER) {
                    let body = strip_signature_markers(&format!("{prefix}{suffix}"));
                    return match parse_document(payload) {
                        Some(doc) => (body, ComposeSignature { document: Some(doc), follows_account: true }),
                        None => (body, ComposeSignature::default()),
                    };
                }
            }
        }
        (strip_signature_markers(html_body), ComposeSignature::default())
    }

    /// 用户在本封移除签名：之后切换账号、AI 重写和重开草稿都不恢复。
    pub(crate) fn remove(&mut self) {
        self.document = None;
        self.follows_account = false;
    }

    /// 切换发件账号：自动签名跟随新账号；用户移除的保持移除。返回是否变化。
    pub(crate) fn follow_account(&mut self, account_rich: Option<&str>) -> bool {
        if !self.follows_account {
            return false;
        }
        let next = account_document(account_rich);
        if self.document == next {
            return false;
        }
        self.document = next;
        true
    }

    /// 快捷 slash：恢复或显示一份富签名，已显示时不重复。返回是否变化。
    pub(crate) fn show(&mut self, account_rich: Option<&str>) -> bool {
        if self.document.is_some() {
            return false;
        }
        let Some(doc) = account_document(account_rich) else { return false };
        self.document = Some(doc);
        self.follows_account = true;
        true
    }

    /// 组装请求的正文 HTML 与纯文本：签名在正文之后，以当前 `draft_id` 包标记。
    pub(crate) fn request_body(&self, draft_id: &str, body_html: &str, body_text: &str) -> (String, String) {
        let clean_html = strip_signature_markers(body_html);
        let Some(doc) = &self.document else {
            return (clean_html, body_text.to_owned());
        };
        // 没有实际 draft id 时不输出未绑定标记或未转换的图片数据。
        if draft_id.is_empty() {
            return (clean_html, body_text.to_owned());
        }
        let html = format!("{clean_html}{}", AccountProfile::wrap_signature(draft_id, &doc.html()));
        (html, join_text(body_text, &doc.text()))
    }
}

fn account_document(account_rich: Option<&str>) -> Option<SignatureDocument> {
    parse_document(account_rich?)
}

/// 解析并净化一份签名 HTML；空文档或无效内容视为没有签名。
fn parse_document(html: &str) -> Option<SignatureDocument> {
    SignatureDocument::from_html(html).ok().filter(|doc| !doc.html().is_empty())
}

/// 正文纯文本与签名纯文本：与纯文本签名同处正文末尾的排布（空正文时只留签名）。
fn join_text(body_text: &str, signature_text: &str) -> String {
    if signature_text.trim().is_empty() {
        return body_text.to_owned();
    }
    if body_text.trim().is_empty() {
        return signature_text.to_owned();
    }
    format!("{}\n\n{signature_text}", body_text.trim_end())
}

/// 去掉正文里的内部签名标记注释（不删普通正文和引用）。
pub(crate) fn strip_signature_markers(html: &str) -> String {
    if !html.contains(OPEN_PREFIX) && !html.contains(CLOSE_PREFIX) {
        return html.to_owned();
    }
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    loop {
        let open = rest.find(OPEN_PREFIX);
        let close = rest.find(CLOSE_PREFIX);
        let (at, prefix) = match (open, close) {
            (None, None) => {
                out.push_str(rest);
                break;
            }
            (Some(a), Some(b)) if a <= b => (a, OPEN_PREFIX),
            (Some(a), None) => (a, OPEN_PREFIX),
            (None, Some(b)) => (b, CLOSE_PREFIX),
            (Some(_), Some(b)) => (b, CLOSE_PREFIX),
        };
        out.push_str(&rest[..at]);
        let after = &rest[at + prefix.len()..];
        rest = match after.find("-->") {
            Some(end) => &after[end + 3..],
            // 未闭合的内部标记也不留下。
            None => after,
        };
    }
    out
}

/// 写信请求的正文：正文 + 富签名（当前 draft_id 标记）+ 引用，以及对应的纯文本。
pub(crate) fn request_body_with_quote(
    signature: &ComposeSignature,
    draft_id: &str,
    body_html: &str,
    body_text: &str,
    quote: Option<&QuotedReply>,
) -> (String, String) {
    let (html, text) = signature.request_body(draft_id, body_html, body_text);
    (append_quoted_html(&html, quote), append_quoted_text(&text, quote))
}

/// AI 重写回复或切换版本后的编辑器 HTML：富签名账号不向正文拼接纯文本签名。
pub(crate) fn ai_rewrite_html(rich: bool, revised_html: &str, plain_signature: &str) -> String {
    if rich {
        revised_html.to_owned()
    } else {
        format!("{revised_html}{}", signature_html(plain_signature))
    }
}

/// AI 重写的 `previous_version`：富签名不在编辑器里，不剥正文末尾的纯文本签名；
/// 旧纯文本账号保持原来的剥离规则。
pub(crate) fn ai_previous_text(rich: bool, editor_text: &str, plain_signature: &str) -> String {
    let text = js_trim(editor_text);
    if rich {
        return text.to_owned();
    }
    let signature = js_trim(plain_signature);
    match text.strip_suffix(signature) {
        Some(body) if !signature.is_empty() => js_trim(body).to_owned(),
        _ => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compose::reply::{extract_compose_quoted_reply, format_quoted_plain_text, ReplyFields, ReplyMode};
    use crate::compose::{open_compose_draft, ComposeAccount, ComposeDraft, ComposeMode, ComposePartial};
    use crate::signature::SignatureDocument;
    use waftmail_core::models::{Account, AuthMethod, ComposeRequest, ProviderCapabilities, ProviderKind, ServerConfig};
    use waftmail_core::{AccountProfile, Core};

    const PNG_BASE64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==";
    const TABLE_FIXTURE: &str = r#"<table><tr><td><strong>甲</strong></td><td><span style="font-size:12pt;color:#1259aa">乙</span></td></tr></table>"#;

    fn rich_html() -> String {
        format!("{TABLE_FIXTURE}<p>Best, <strong>Alex</strong></p><p><img src=\"data:image/png;base64,{PNG_BASE64}\" alt=\"Logo\"></p>")
    }

    fn account_row(id: &str, signature: &str) -> Account {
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

    fn scratch(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("waftmail-compose-signature-{name}-{}-{}", std::process::id(), uuid::Uuid::new_v4()))
    }

    /// 真实链路：Core 保存账号和本机富签名 → `signature_html` → 写信窗口的账号列表。
    struct Fixture {
        dir: std::path::PathBuf,
        accounts: Vec<ComposeAccount>,
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn fixture(name: &str, accounts: &[(&str, &str, Option<String>)]) -> Fixture {
        let dir = scratch(name);
        let core = Core::open(&dir).unwrap();
        for (id, plain, rich) in accounts {
            core.insert_account_for_test(&account_row(id, plain)).unwrap();
            if let Some(html) = rich {
                let profile = AccountProfile { display_name: "Fixture".into(), signature: (*plain).to_owned() };
                core.edit_account_profile_with_signature(id, &profile, &profile, None, Some(html)).unwrap();
            }
        }
        let accounts = core.list_accounts().unwrap().into_iter().map(|a| ComposeAccount::from_core(&core, a)).collect();
        Fixture { dir, accounts }
    }

    fn reply_partial(account_id: &str, mode: ReplyMode) -> ComposePartial {
        let quote = QuotedReply {
            attribution: "Alex <alex@example.test> 写道：".into(),
            html: "<p>Original <strong>body</strong></p>".into(),
            text: "Original body".into(),
        };
        ComposePartial::from_reply(
            ReplyFields {
                mode,
                reply_notice: String::new(),
                account_id: account_id.into(),
                to: vec!["alex@example.test".into()],
                cc: Vec::new(),
                subject: "Re: Plan".into(),
                html_body: String::new(),
                quoted_reply: Some(quote),
                thread_id: "thread-1".into(),
                in_reply_to: Some("<m1@example.test>".into()),
                references: Some("<m1@example.test>".into()),
            },
            Vec::new(),
        )
    }

    fn saved_request(draft: &ComposeDraft, body_html: &str, body_text: &str) -> ComposeRequest {
        let (html_body, text_body) =
            request_body_with_quote(&draft.signature, &draft.draft_id, body_html, body_text, draft.quoted_reply.as_ref());
        ComposeRequest {
            account_id: draft.account_id.clone(),
            to: draft.to.clone(),
            cc: draft.cc.clone(),
            bcc: draft.bcc.clone(),
            subject: draft.subject.clone(),
            html_body,
            text_body,
            in_reply_to: draft.in_reply_to.clone(),
            references: draft.references.clone(),
            thread_id: draft.thread_id.clone(),
            draft_id: Some(draft.draft_id.clone()),
            attachments: Vec::new(),
        }
    }

    #[test]
    fn new_mail_and_reply_preview_the_rich_signature_once_before_the_quote() {
        let rich = rich_html();
        let fx = fixture("roundtrip", &[("acct-a", "Best,\nAlex", Some(rich.clone()))]);
        let canonical = SignatureDocument::from_html(&rich).unwrap();
        assert!(canonical_has_logo(&canonical));

        let draft = open_compose_draft(ComposePartial::default(), &fx.accounts, Some("acct-a"));
        assert_eq!(draft.account_id, "acct-a");
        assert_eq!(draft.signature.document.as_ref(), Some(&canonical));
        assert!(!draft.html_body.contains("Best,"), "rich signature stays out of the editor: {}", draft.html_body);
        assert!(!draft.html_body.contains("waftmail-signature"));
        assert!(!draft.html_body.contains(PNG_BASE64));

        let body_html = "<p>Hello <strong>Ann</strong></p>";
        let body_text = "Hello Ann";
        let request = saved_request(&draft, body_html, body_text);
        let (prefix, payload, suffix) = AccountProfile::split_signature(&draft.draft_id, &request.html_body).expect("bound to draft");
        assert_eq!(prefix, body_html);
        assert_eq!(payload, canonical.html());
        assert_eq!(suffix, "");
        assert_eq!(request.html_body.matches(OPEN_PREFIX).count(), 1);
        assert_eq!(request.text_body, format!("{body_text}\n\n{}", canonical.text()));

        // 重开草稿：签名只还原一次，正文、引用与 Logo 都在。
        let reopened = open_compose_draft(ComposePartial::from_request(request.clone()), &fx.accounts, None);
        assert_eq!(reopened.draft_id, draft.draft_id);
        assert_eq!(reopened.signature.document.as_ref(), Some(&canonical));
        assert!(!reopened.html_body.contains("waftmail-signature"));
        let (editor_html, quote) = extract_compose_quoted_reply(&reopened.html_body, reopened.quoted_reply.as_ref());
        assert_eq!(editor_html, body_html);
        assert!(quote.is_none(), "a new mail has no quote");
        let again = saved_request(&reopened, &editor_html, body_text);
        assert_eq!(again.html_body, request.html_body, "reopening neither duplicates nor loses the signature");
        assert_eq!(again.text_body, request.text_body);

        // 回复与全部回复：自动签名同样独立预览，编辑器只有正文。
        for mode in [ReplyMode::Reply, ReplyMode::ReplyAll] {
            let reply = open_compose_draft(reply_partial("acct-a", mode), &fx.accounts, Some("acct-a"));
            assert_eq!(reply.signature.document.as_ref(), Some(&canonical));
            assert_eq!(reply.html_body, "", "plain signature is not injected into the reply editor");
            let reply_request = saved_request(&reply, "<p>Reply</p>", "Reply");
            let (prefix, payload, suffix) =
                AccountProfile::split_signature(&reply.draft_id, &reply_request.html_body).expect("reply signature bound");
            assert_eq!((prefix, payload), ("<p>Reply</p>", canonical.html().as_str()));
            assert!(suffix.contains("gmail_quote"), "{suffix}");
            assert_eq!(reply_request.html_body.matches(OPEN_PREFIX).count(), 1);
            let reply_quote = reply.quoted_reply.as_ref().expect("reply quote");
            assert_eq!(
                reply_request.text_body,
                format!("Reply\n\n{}\n\n{}", canonical.text(), format_quoted_plain_text(reply_quote))
            );
            // 重开回复草稿：引用仍在签名之后，正文、签名与引用都不重复。
            let reply_reopened = open_compose_draft(ComposePartial::from_request(reply_request.clone()), &fx.accounts, None);
            assert_eq!(reply_reopened.signature.document.as_ref(), Some(&canonical));
            let (reply_editor, reply_quote_kept) =
                extract_compose_quoted_reply(&reply_reopened.html_body, reply_reopened.quoted_reply.as_ref());
            assert_eq!(reply_editor, "<p>Reply</p>");
            let reply_quote_kept = reply_quote_kept.expect("quote kept");
            assert_eq!(reply_quote_kept.text, "Original body");
            let (reply_html, reply_text) = request_body_with_quote(
                &reply_reopened.signature,
                &reply_reopened.draft_id,
                &reply_editor,
                "Reply",
                Some(&reply_quote_kept),
            );
            assert_eq!(reply_html, reply_request.html_body);
            assert_eq!(reply_text, reply_request.text_body);
        }
    }

    fn canonical_has_logo(doc: &SignatureDocument) -> bool {
        doc.html().contains(&format!("data:image/png;base64,{PNG_BASE64}"))
    }

    #[test]
    fn removing_the_signature_sticks_through_reopen_and_sender_switch_until_slash_shows_it_once() {
        let rich = rich_html();
        let fx = fixture("remove", &[("acct-a", "Best,\nAlex", Some(rich.clone()))]);
        let canonical = SignatureDocument::from_html(&rich).unwrap();
        let mut draft = open_compose_draft(ComposePartial::default(), &fx.accounts, Some("acct-a"));
        draft.signature.remove();
        assert!(draft.signature.document.is_none());
        let request = saved_request(&draft, "<p>Hi</p>", "Hi");
        assert_eq!(request.html_body, "<p>Hi</p>");
        assert_eq!(request.text_body, "Hi");
        assert!(!request.html_body.contains("waftmail-signature"));

        // 保存后重开：没有块就不自动加回（即使账号仍有富签名）。
        let mut reopened = open_compose_draft(ComposePartial::from_request(request), &fx.accounts, None);
        assert!(reopened.signature.document.is_none());
        assert!(!reopened.signature.follows_account);
        assert_eq!(saved_request(&reopened, "<p>Hi</p>", "Hi").html_body, "<p>Hi</p>");
        // 切换发件账号也不恢复已移除的签名。
        assert!(!reopened.signature.follow_account(Some(&rich)));
        assert!(reopened.signature.document.is_none());

        // 快捷 slash 恢复一份；重复执行不叠加。
        assert!(reopened.signature.show(Some(&rich)));
        assert_eq!(reopened.signature.document.as_ref(), Some(&canonical));
        assert!(!reopened.signature.show(Some(&rich)));
        let shown = saved_request(&reopened, "<p>Hi</p>", "Hi");
        let (prefix, payload, suffix) = AccountProfile::split_signature(&reopened.draft_id, &shown.html_body).unwrap();
        assert_eq!((prefix, payload, suffix), ("<p>Hi</p>", canonical.html().as_str(), ""));
        assert_eq!(shown.html_body.matches(OPEN_PREFIX).count(), 1);

        // 没有签名块的旧草稿重开：不自动添加，slash 可显示。
        let old = open_compose_draft(
            ComposePartial {
                mode: Some(ComposeMode::New),
                account_id: Some("acct-a".into()),
                html_body: Some("<p>old</p>".into()),
                draft_id: Some("draft:old".into()),
                ..ComposePartial::default()
            },
            &fx.accounts,
            None,
        );
        assert!(old.signature.document.is_none());
        assert!(!old.signature.follows_account);
        assert_eq!(old.html_body, "<p>old</p>");
    }

    #[test]
    fn a_new_window_uses_format_only_changes_without_rewriting_open_drafts() {
        let fx = fixture("fresh-window", &[("acct", "Team", Some("<p><strong>Team</strong></p>".into()))]);
        let old = open_compose_draft(ComposePartial::default(), &fx.accounts, None);
        let core = Core::open(&fx.dir).unwrap();
        let profile = AccountProfile { display_name: "Fixture".into(), signature: "Team".into() };
        let updated = "<p><u>Team</u></p>";
        core.edit_account_profile_with_signature("acct", &profile, &profile, fx.accounts[0].rich_signature.as_deref(), Some(updated)).unwrap();
        let accounts = ComposeAccount::for_new_window(&core).unwrap();
        let next = open_compose_draft(ComposePartial::default(), &accounts, None);
        assert_eq!(next.signature.document.unwrap().html(), updated);
        assert_eq!(old.signature.document.unwrap().html(), "<p><strong>Team</strong></p>");
    }

    #[test]
    fn switching_from_an_unsigned_account_can_show_the_new_senders_signature() {
        let accounts = [ComposeAccount { id: "empty".into(), ..ComposeAccount::default() }];
        let mut draft = open_compose_draft(ComposePartial::default(), &accounts, None);
        assert!(draft.signature.document.is_none());
        assert!(draft.signature.follow_account(Some("<p><strong>New</strong></p>")));
        assert_eq!(draft.signature.document.unwrap().text(), "New");
    }

    #[test]
    fn the_automatic_signature_follows_the_sender_account() {
        let rich_a = rich_html();
        let rich_b = "<p><strong>B</strong> team</p>".to_owned();
        let fx = fixture(
            "switch",
            &[
                ("acct-a", "Best,\nAlex", Some(rich_a.clone())),
                ("acct-b", "B team", Some(rich_b.clone())),
                ("acct-c", "Plain only", None),
            ],
        );
        let doc_a = SignatureDocument::from_html(&rich_a).unwrap();
        let doc_b = SignatureDocument::from_html(&rich_b).unwrap();
        let mut draft = open_compose_draft(ComposePartial::default(), &fx.accounts, Some("acct-a"));
        assert_eq!(draft.account_id, "acct-a");
        assert_eq!(draft.signature.document.as_ref(), Some(&doc_a));

        assert!(draft.signature.follow_account(Some(&rich_b)));
        assert_eq!(draft.signature.document.as_ref(), Some(&doc_b));
        assert!(draft.signature.follow_account(None));
        assert!(draft.signature.document.is_none());
        assert!(draft.signature.follow_account(Some(&rich_a)));
        assert_eq!(draft.signature.document.as_ref(), Some(&doc_a));

        draft.signature.remove();
        assert!(!draft.signature.follow_account(Some(&rich_b)));
        assert!(draft.signature.document.is_none());

        // 带签名块恢复的草稿也随发件账号更新。
        let fresh = open_compose_draft(ComposePartial::default(), &fx.accounts, Some("acct-a"));
        let saved = saved_request(&fresh, "<p>x</p>", "x");
        let mut restored = open_compose_draft(ComposePartial::from_request(saved), &fx.accounts, None);
        assert!(restored.signature.follows_account);
        assert!(restored.signature.follow_account(Some(&rich_b)));
        assert_eq!(restored.signature.document.as_ref(), Some(&doc_b));
    }

    #[test]
    fn forward_again_edit_and_plain_signatures_keep_the_original_rules() {
        let rich = rich_html();
        let fx = fixture(
            "rules",
            &[("acct-a", "Best,\nAlex", Some(rich.clone())), ("acct-plain", "Old <b>A</b>\nB", None)],
        );
        // 转发：原规则不自动加签名。
        let forward = open_compose_draft(
            ComposePartial {
                mode: Some(ComposeMode::Forward),
                account_id: Some("acct-a".into()),
                html_body: Some("<p><br></p><blockquote>orig</blockquote>".into()),
                ..ComposePartial::default()
            },
            &fx.accounts,
            None,
        );
        assert!(forward.signature.document.is_none());
        assert!(!forward.signature.follows_account);
        assert_eq!(forward.html_body, "<p><br></p><blockquote>orig</blockquote>");
        let mut forward = forward;
        assert!(forward.signature.show(Some(&rich)));
        assert!(!forward.signature.show(Some(&rich)));

        // 再次编辑：原规则不自动加签名。
        let again = open_compose_draft(
            ComposePartial {
                mode: Some(ComposeMode::New),
                account_id: Some("acct-a".into()),
                html_body: Some("<p>sent</p>".into()),
                ..ComposePartial::default()
            },
            &fx.accounts,
            None,
        );
        assert!(again.signature.document.is_none());
        assert!(!again.signature.follows_account);
        assert_eq!(again.html_body, "<p>sent</p>");

        // 旧纯文本账号：沿用 reply::signature_html，放在编辑器正文，不带内部标记。
        let plain = open_compose_draft(ComposePartial { account_id: Some("acct-plain".into()), ..ComposePartial::default() }, &fx.accounts, None);
        assert!(plain.signature.document.is_none());
        assert_eq!(plain.html_body, signature_html("Old <b>A</b>\nB"));
        let request = saved_request(&plain, &plain.html_body, "Old <b>A</b>\nB");
        assert!(!request.html_body.contains("waftmail-signature"));
        assert_eq!(request.html_body, plain.html_body);

        // 恢复旧纯文本草稿：正文原样保留，不自动变成富签名。
        let old = open_compose_draft(
            ComposePartial::from_request(ComposeRequest {
                account_id: "acct-plain".into(),
                to: Vec::new(),
                cc: Vec::new(),
                bcc: Vec::new(),
                subject: "s".into(),
                html_body: plain.html_body.clone(),
                text_body: "Old <b>A</b>\nB".into(),
                in_reply_to: None,
                references: None,
                thread_id: None,
                draft_id: Some("draft:old-plain".into()),
                attachments: Vec::new(),
            }),
            &fx.accounts,
            None,
        );
        assert!(old.signature.document.is_none());
        assert_eq!(old.html_body, plain.html_body);

        // 富签名 HTML 无效时安全退回纯文本规则。
        let mut accounts = fx.accounts.clone();
        accounts.push(ComposeAccount {
            id: "acct-broken".into(),
            email: "broken@example.test".into(),
            display_name: "Broken".into(),
            signature: "Fallback".into(),
            rich_signature: Some("<script>alert(1)</script>".into()),
            ..ComposeAccount::default()
        });
        let fallback = open_compose_draft(ComposePartial { account_id: Some("acct-broken".into()), ..ComposePartial::default() }, &accounts, None);
        assert!(fallback.signature.document.is_none());
        assert_eq!(fallback.html_body, signature_html("Fallback"));
    }

    #[test]
    fn restore_only_splits_the_unique_matching_block_before_the_quote_and_strips_stray_markers() {
        let rich = rich_html();
        let canonical = SignatureDocument::from_html(&rich).unwrap();
        let quote_html = "<div class=\"gmail_quote\" data-waftmail-reply-quote=\"1\"><div class=\"gmail_attr\" data-waftmail-quote-attr=\"1\">Alex</div><blockquote type=\"cite\" data-waftmail-quote-body=\"1\"><p>Original</p></blockquote></div>";
        let body = "<p>Hello <a href=\"https://example.test/\">link</a></p>";
        let wrapped = AccountProfile::wrap_signature("draft:one", &canonical.html());
        let saved = format!("{body}{wrapped}{quote_html}");

        // 匹配当前 draft：在引用之前拆出，正文和引用都不动。
        let (rest, state) = ComposeSignature::restore("draft:one", &saved);
        assert_eq!(state.document.as_ref(), Some(&canonical));
        assert!(state.follows_account);
        assert_eq!(rest, format!("{body}{quote_html}"));
        let (editor, quote) = extract_compose_quoted_reply(&rest, None);
        assert_eq!(editor, body);
        assert_eq!(quote.unwrap().text, "Original");

        // 不同 draft id：不当作本封签名，内部标记不残留，正文与引用仍在。
        let (rest, state) = ComposeSignature::restore("draft:two", &saved);
        assert!(state.document.is_none());
        assert!(!state.follows_account);
        assert!(!rest.contains("waftmail-signature"));
        assert!(rest.starts_with(body));
        assert!(rest.ends_with(quote_html));
        // 没有实际 draft id 时也不拆出、不残留标记。
        let (rest, state) = ComposeSignature::restore("", &saved);
        assert!(state.document.is_none());
        assert!(!rest.contains("waftmail-signature"));

        // 没有标记的普通正文/引用：原样保留。
        let plain_body = format!("{body}{quote_html}");
        let (rest, state) = ComposeSignature::restore("draft:one", &plain_body);
        assert_eq!(rest, plain_body);
        assert!(state.document.is_none());

        // 重复块或未闭合标记：不拆出，标记不残留。
        let twice = format!("{body}{wrapped}{wrapped}{quote_html}");
        let (rest, state) = ComposeSignature::restore("draft:one", &twice);
        assert!(state.document.is_none());
        assert!(!rest.contains("waftmail-signature"));
        let open_end = wrapped.find("-->").unwrap();
        let unpaired = format!("{body}{}{quote_html}", &wrapped[..open_end + 3]);
        let (rest, state) = ComposeSignature::restore("draft:one", &unpaired);
        assert!(state.document.is_none());
        assert!(!rest.contains("waftmail-signature"));

        // 签名块在引用之后：不在引用之前，不拆出。
        let after_quote = format!("{body}{quote_html}{wrapped}");
        let (rest, state) = ComposeSignature::restore("draft:one", &after_quote);
        assert!(state.document.is_none());
        assert!(!rest.contains("waftmail-signature"));

        // 匹配块的内容校验失败：不展示，标记和无效载荷都不留下。
        let bad = format!("{body}{}{quote_html}", AccountProfile::wrap_signature("draft:one", "<script>alert(1)</script>"));
        let (rest, state) = ComposeSignature::restore("draft:one", &bad);
        assert!(state.document.is_none());
        assert!(!rest.contains("waftmail-signature"));
        assert!(!rest.contains("script"));
        assert_eq!(rest, format!("{body}{quote_html}"));

        // 图片头校验失败（不是有效 PNG）：同样不展示、不残留。
        let tampered = format!(
            "{body}{}{quote_html}",
            AccountProfile::wrap_signature("draft:one", "<p><img src=\"data:image/png;base64,AAAA\"></p>")
        );
        let (rest, state) = ComposeSignature::restore("draft:one", &tampered);
        assert!(state.document.is_none());
        assert!(!rest.contains("waftmail-signature"));
        assert_eq!(rest, format!("{body}{quote_html}"));
    }

    #[test]
    fn signature_in_the_middle_of_authored_text_does_not_move_to_the_end_on_reopen() {
        let wrapped = AccountProfile::wrap_signature("draft:one", "<p>Middle</p>");
        let saved = format!("<p>Before</p>{wrapped}<p>After</p>");
        let (body, state) = ComposeSignature::restore("draft:one", &saved);
        assert!(state.document.is_none());
        assert_eq!(body, "<p>Before</p><p>Middle</p><p>After</p>");
    }

    #[test]
    fn the_request_binds_the_signature_to_its_actual_draft_id_and_never_leaks_stray_markers() {
        let rich = rich_html();
        let canonical = SignatureDocument::from_html(&rich).unwrap();
        let signature = ComposeSignature::initial(Some(&rich), true);
        assert_eq!(signature.document.as_ref(), Some(&canonical));
        let draft_id = "draft:actual-id";
        let (html, text) = signature.request_body(draft_id, "<p>Body</p>", "Body");
        let (prefix, payload, suffix) = AccountProfile::split_signature(draft_id, &html).unwrap();
        assert_eq!((prefix, payload, suffix), ("<p>Body</p>", canonical.html().as_str(), ""));
        assert_eq!(AccountProfile::split_signature("draft:other", &html), None);
        assert_eq!(text, format!("Body\n\n{}", canonical.text()));
        assert_eq!(html.matches(OPEN_PREFIX).count(), 1);

        // 编辑器正文里若混入内部标记，请求前清除，只保留本封自己的块。
        let stray = "<p>hi</p><!--waftmail-signature:v1:deadbeef--><p>tail</p>";
        let (html, _) = signature.request_body(draft_id, stray, "hi\ntail");
        let (prefix, payload, suffix) = AccountProfile::split_signature(draft_id, &html).unwrap();
        assert_eq!(prefix, "<p>hi</p><p>tail</p>");
        assert_eq!(payload, canonical.html());
        assert_eq!(suffix, "");
        assert_eq!(html.matches(OPEN_PREFIX).count(), 1);

        // 没有实际 draft id 时不输出未绑定标记或原始图片数据。
        let (html, text) = signature.request_body("", "<p>Body</p>", "Body");
        assert_eq!((html.as_str(), text.as_str()), ("<p>Body</p>", "Body"));

        // 普通正文中的字面标签/表格不因清标记而丢失。
        let ordinary = "<p>&lt;!--waftmail-signature:v1:x--&gt;</p><table><tr><td>A</td></tr></table>";
        let (html, _) = signature.request_body(draft_id, ordinary, "text");
        assert!(html.starts_with(ordinary), "{html}");
    }

    #[test]
    fn table_logo_and_image_only_signatures_survive_save_restore_and_plain_literal_stays_literal() {
        let logo_only = format!("<p><img src=\"data:image/png;base64,{PNG_BASE64}\"></p>");
        let literal_doc = SignatureDocument::from_plain("<b>A</b>\r\nB");
        let fx = fixture(
            "shapes",
            &[("acct-logo", "Logo", Some(logo_only.clone())), ("acct-literal", "Best,\nAlex", Some(literal_doc.html()))],
        );
        // 图片独占：text() 为空也不能丢，保存重开后 Logo 仍在。
        let draft = open_compose_draft(ComposePartial { account_id: Some("acct-logo".into()), ..ComposePartial::default() }, &fx.accounts, None);
        let doc = draft.signature.document.as_ref().expect("image-only signature kept");
        assert_eq!(doc.text(), "");
        let request = saved_request(&draft, "", "");
        let (_, payload, _) = AccountProfile::split_signature(&draft.draft_id, &request.html_body).unwrap();
        assert!(payload.contains(&format!("data:image/png;base64,{PNG_BASE64}")));
        assert_eq!(request.text_body, "");
        let reopened = open_compose_draft(ComposePartial::from_request(request), &fx.accounts, None);
        let doc = reopened.signature.document.as_ref().expect("image-only signature restored");
        assert_eq!(doc.text(), "");
        assert!(doc.html().contains(PNG_BASE64));

        // 旧纯文本签名中的字面标签不被解析成 HTML。
        let literal = open_compose_draft(ComposePartial { account_id: Some("acct-literal".into()), ..ComposePartial::default() }, &fx.accounts, None);
        let doc = literal.signature.document.as_ref().expect("rich document from plain literal");
        assert_eq!(doc.text(), "<b>A</b>\nB");
        assert!(!doc.html().contains("<b>"));
        assert!(doc.html().contains("&lt;b&gt;A&lt;/b&gt;"));

        // 表格与 Logo 的规范 HTML 经 Core → 窗口 → 请求 → 草稿重开保持一致。
        let rich = rich_html();
        let canonical = SignatureDocument::from_html(&rich).unwrap();
        let fx2 = fixture("table", &[("acct-t", "Best,\nAlex", Some(rich))]);
        let draft = open_compose_draft(ComposePartial { account_id: Some("acct-t".into()), ..ComposePartial::default() }, &fx2.accounts, None);
        let req = saved_request(&draft, "<p>Body</p>", "Body");
        let (_, payload, _) = AccountProfile::split_signature(&draft.draft_id, &req.html_body).unwrap();
        assert_eq!(payload, canonical.html());
        assert!(payload.contains("<table><tbody><tr>"));
        assert!(payload.contains("<strong>甲</strong>"));
        assert!(payload.contains("乙"));
        assert!(payload.contains(PNG_BASE64));
        assert!(req.text_body.starts_with("Body\n\n甲\t乙\n"), "{}", req.text_body);
        let reopened = open_compose_draft(ComposePartial::from_request(req), &fx2.accounts, None);
        assert_eq!(reopened.signature.document.as_ref(), Some(&canonical));
    }

    #[test]
    fn ai_rewrite_and_version_switches_keep_one_signature_and_never_send_it_to_ai() {
        let rich = rich_html();
        let fx = fixture(
            "ai",
            &[("acct-a", "Best,\nAlex", Some(rich.clone())), ("acct-plain", "Best,\nAlex", None)],
        );
        let draft = open_compose_draft(ComposePartial { account_id: Some("acct-a".into()), ..ComposePartial::default() }, &fx.accounts, None);
        let canonical = SignatureDocument::from_html(&rich).unwrap();
        // AI 的输入是编辑器正文，不含富签名或 Logo。
        assert!(!draft.html_body.contains(PNG_BASE64));
        assert!(!draft.html_body.contains("甲"));

        // 富签名账号：AI 重写只换正文，不再向正文拼接纯文本签名；预览保持不变。
        let rewritten = ai_rewrite_html(true, "<p>Revised</p>", "Best,\nAlex");
        assert_eq!(rewritten, "<p>Revised</p>");
        assert_eq!(draft.signature.document.as_ref(), Some(&canonical));
        let (html, _) = request_body_with_quote(&draft.signature, &draft.draft_id, &rewritten, "Revised", draft.quoted_reply.as_ref());
        let (prefix, payload, suffix) = AccountProfile::split_signature(&draft.draft_id, &html).unwrap();
        assert_eq!(prefix, "<p>Revised</p>");
        assert_eq!(payload, canonical.html());
        assert_eq!(suffix, "");
        // 版本切换（另一版正文）：仍只有一份签名，Logo 不丢。
        let (html, _) = request_body_with_quote(&draft.signature, &draft.draft_id, "<p>Version 2</p>", "Version 2", None);
        assert_eq!(html.matches(OPEN_PREFIX).count(), 1);
        assert!(html.contains(PNG_BASE64));

        // 旧纯文本账号：保持原规则，AI 重写仍拼接纯文本签名。
        let plain = open_compose_draft(ComposePartial { account_id: Some("acct-plain".into()), ..ComposePartial::default() }, &fx.accounts, None);
        assert!(plain.signature.document.is_none());
        assert_eq!(
            ai_rewrite_html(false, "<p>Revised</p>", "Best,\nAlex"),
            format!("<p>Revised</p>{}", signature_html("Best,\nAlex"))
        );
        // previous_version 的正文：富签名不在编辑器里，不误剥正文末尾与纯文本签名相同的文字；旧规则照旧剥掉。
        assert_eq!(ai_previous_text(true, "  Thanks\nBest,\nAlex  ", "Best,\nAlex"), "Thanks\nBest,\nAlex");
        assert_eq!(ai_previous_text(false, "Thanks\n\nBest,\nAlex", "Best,\nAlex"), "Thanks");
    }

    #[test]
    fn undo_send_and_retry_restore_the_same_single_signature() {
        let rich = rich_html();
        let fx = fixture("undo", &[("acct-a", "Best,\nAlex", Some(rich.clone()))]);
        let canonical = SignatureDocument::from_html(&rich).unwrap();
        let draft = open_compose_draft(ComposePartial { account_id: Some("acct-a".into()), ..ComposePartial::default() }, &fx.accounts, None);
        let sent = saved_request(&draft, "<p>Body</p>", "Body");
        // 撤销发送：delivery_id 就是请求的 draft_id，重开时同一块只还原一次。
        let mut undone = ComposePartial::from_request(sent.clone());
        undone.draft_id = sent.draft_id.clone();
        let reopened = open_compose_draft(undone, &fx.accounts, None);
        assert_eq!(reopened.signature.document.as_ref(), Some(&canonical));
        assert_eq!(reopened.draft_id, draft.draft_id);
        let (editor, _) = extract_compose_quoted_reply(&reopened.html_body, None);
        assert_eq!(editor, "<p>Body</p>");
        let retried = saved_request(&reopened, &editor, "Body");
        assert_eq!(retried.html_body, sent.html_body);
        assert_eq!(retried.text_body, sent.text_body);
        assert_eq!(retried.html_body.matches(OPEN_PREFIX).count(), 1);
        // 发送失败后在同一窗口重试：请求仍是同一块，不叠加。
        assert_eq!(saved_request(&reopened, &editor, "Body").html_body, sent.html_body);
        // 再次打开同一草稿：同样只有一份，Logo 仍在。
        let reopened_again = open_compose_draft(ComposePartial::from_request(sent), &fx.accounts, None);
        assert_eq!(reopened_again.signature.document.as_ref(), Some(&canonical));
        assert!(reopened_again.signature.document.as_ref().unwrap().html().contains(PNG_BASE64));
    }
}
