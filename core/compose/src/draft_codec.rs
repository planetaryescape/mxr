//! Bidirectional codec between a stored [`Draft`] and the editor-facing
//! compose-file format (YAML frontmatter + markdown body).
//!
//! Before this module the mapping was open-coded in the daemon, web, and TUI
//! crates (each with its own `format_addresses` and inline `ComposeFrontmatter`
//! construction). Centralizing it here lets every surface load a stored draft
//! into `$EDITOR` and round-trip the edit back to the *same* [`DraftId`] — the
//! basis for editing a draft in place instead of creating a new one and
//! discarding the old.
//!
//! [`DraftId`]: mxr_core::id::DraftId

use crate::frontmatter::{
    parse_compose_file, render_compose_file, ComposeError, ComposeFrontmatter,
};
use chrono::{DateTime, Utc};
use mxr_core::types::{Address, Draft, DraftContent, ReplyHeaders};
use std::path::PathBuf;

fn format_display_name(name: &str) -> String {
    let trimmed = name.trim();
    let needs_quotes = trimmed.bytes().any(|b| {
        matches!(
            b,
            b',' | b';'
                | b':'
                | b'<'
                | b'>'
                | b'"'
                | b'\\'
                | b'('
                | b')'
                | b'@'
                | b'.'
                | b'['
                | b']'
        )
    });
    if !needs_quotes {
        return trimmed.to_string();
    }
    let mut quoted = String::with_capacity(trimmed.len() + 2);
    quoted.push('"');
    for ch in trimmed.chars() {
        if matches!(ch, '"' | '\\') {
            quoted.push('\\');
        }
        quoted.push(ch);
    }
    quoted.push('"');
    quoted
}

/// Render a list of addresses back into a `"Name <email>, email"` header
/// string suitable for a compose-file `to:`/`cc:`/`bcc:` field.
pub fn format_addresses(addresses: &[Address]) -> String {
    addresses
        .iter()
        .map(|address| match address.name.as_deref() {
            Some(name) if !name.trim().is_empty() => {
                format!("{} <{}>", format_display_name(name), address.email)
            }
            _ => address.email.clone(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Parse a compose-file `from:` field into the optional per-message From
/// override. An empty/whitespace field is `Ok(None)` (send from the account
/// primary). A non-empty field that does not yield a syntactically valid
/// address is a hard [`ComposeError::InvalidFrom`] naming the offending value
/// — never a silent fall-through to the primary, which would send from the
/// wrong identity. The daemon separately validates that the resulting address
/// is one the account *owns* before sending.
pub fn parse_from_field(from: &str) -> Result<Option<Address>, ComposeError> {
    if crate::contains_header_control_chars(from) {
        return Err(ComposeError::InvalidFrom(from.trim().to_string()));
    }
    let trimmed = from.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let mut addresses = crate::parse_strict_address_list("from", trimmed)
        .map_err(|_| ComposeError::InvalidFrom(trimmed.to_string()))?;
    if addresses.len() != 1 {
        return Err(ComposeError::InvalidFrom(trimmed.to_string()));
    }
    Ok(addresses.pop())
}

fn validate_frontmatter_headers(frontmatter: &ComposeFrontmatter) -> Result<(), ComposeError> {
    if crate::contains_header_control_chars(&frontmatter.subject) {
        return Err(ComposeError::InvalidFrontmatter(
            "Subject contains forbidden control characters".into(),
        ));
    }
    if frontmatter
        .in_reply_to
        .as_deref()
        .is_some_and(crate::contains_header_control_chars)
    {
        return Err(ComposeError::InvalidFrontmatter(
            "In-Reply-To contains forbidden control characters".into(),
        ));
    }
    if frontmatter
        .references
        .iter()
        .any(|reference| crate::contains_header_control_chars(reference))
    {
        return Err(ComposeError::InvalidFrontmatter(
            "References contains forbidden control characters".into(),
        ));
    }
    Ok(())
}

/// Build editor frontmatter from a stored draft. `from` is the sending
/// account's address — the [`Draft`] stores only an `account_id`, so the
/// caller resolves the email and passes it in. A draft that already carries a
/// per-message From override renders that instead, so re-opening the draft in
/// `$EDITOR` shows (and preserves) the chosen sender.
pub fn frontmatter_from_draft(draft: &Draft, from: &str) -> ComposeFrontmatter {
    ComposeFrontmatter {
        to: format_addresses(&draft.to),
        cc: format_addresses(&draft.cc),
        bcc: format_addresses(&draft.bcc),
        subject: draft.subject.clone(),
        from: draft
            .from
            .as_ref()
            .map(|address| format_addresses(std::slice::from_ref(address)))
            .filter(|rendered| !rendered.trim().is_empty())
            .unwrap_or_else(|| from.to_string()),
        in_reply_to: draft
            .reply_headers
            .as_ref()
            .map(|headers| headers.in_reply_to.clone()),
        intent: draft.intent,
        references: draft
            .reply_headers
            .as_ref()
            .map(|headers| headers.references.clone())
            .unwrap_or_default(),
        thread_id: draft
            .reply_headers
            .as_ref()
            .and_then(|headers| headers.thread_id.clone()),
        attach: draft
            .attachments
            .iter()
            .map(|attachment| attachment.display().to_string())
            .chain(
                draft
                    .managed_attachments
                    .iter()
                    .flatten()
                    .map(|resource| format!("mxr-resource:{}/{}", resource.id, resource.filename)),
            )
            .collect(),
        signature: None,
        forward_source: None,
    }
}

/// Render a stored draft into the editor-facing compose-file text
/// (frontmatter + markdown body). No context block: an edit reopens the
/// user's own content, not a quoted original.
///
/// Refuses HTML drafts. The compose file is markdown, and round-tripping a
/// designed HTML document through it would destroy exactly the markup the
/// caller supplied it to preserve. Failing loudly beats silently mangling.
pub fn draft_to_compose_file(draft: &Draft, from: &str) -> Result<String, ComposeError> {
    if let Some(source) = crate::forward::stored_source(draft) {
        let mut frontmatter = frontmatter_from_draft(draft, from);
        frontmatter.forward_source = Some(source);
        let raw_body = draft.content.analysis_text();
        let body = if raw_body.starts_with(crate::body_regions::FORWARD_HEADER) {
            format!("\n\n{raw_body}")
        } else {
            raw_body.to_owned()
        };
        return render_compose_file(&frontmatter, &body, None);
    }
    let body = draft
        .content
        .markdown_source()
        .ok_or(ComposeError::HtmlDraftNotEditable)?;
    let frontmatter = frontmatter_from_draft(draft, from);
    render_compose_file(&frontmatter, body, None)
}

/// Re-assemble an edited compose file back into a [`Draft`], preserving the
/// original `id`, `account_id`, `created_at`, and `inline_calendar_reply`,
/// and stamping `updated_at`. This is what makes "edit in place" possible:
/// the same [`DraftId`] round-trips instead of a new one being minted.
///
/// [`DraftId`]: mxr_core::id::DraftId
pub fn apply_edited_compose_file(
    existing: &Draft,
    content: &str,
    updated_at: DateTime<Utc>,
) -> Result<Draft, ComposeError> {
    let (frontmatter, body) = parse_compose_file(content)?;
    if let Some(source) = &frontmatter.forward_source {
        if source.draft_id != existing.id || source.account_id != existing.account_id {
            return Err(ComposeError::InvalidFrontmatter(
                "Forward session identity changed; reopen the draft".into(),
            ));
        }
        validate_frontmatter_headers(&frontmatter)?;
        let mut draft = existing.clone();
        draft.from = parse_from_field(&frontmatter.from)?;
        draft.to = crate::parse_strict_address_list("to", &frontmatter.to)
            .map_err(ComposeError::InvalidFrontmatter)?;
        draft.cc = crate::parse_strict_address_list("cc", &frontmatter.cc)
            .map_err(ComposeError::InvalidFrontmatter)?;
        draft.bcc = crate::parse_strict_address_list("bcc", &frontmatter.bcc)
            .map_err(ComposeError::InvalidFrontmatter)?;
        draft.subject = frontmatter.subject.clone();
        draft.attachments = frontmatter.attach.iter().map(PathBuf::from).collect();
        draft.content = DraftContent::markdown(body);
        draft.updated_at = updated_at;
        crate::forward::apply(&mut draft, &frontmatter)?;
        return Ok(draft);
    }
    if existing.content.is_html() {
        return Err(ComposeError::HtmlDraftNotEditable);
    }
    validate_frontmatter_headers(&frontmatter)?;
    let from = parse_from_field(&frontmatter.from)?;
    let to = crate::parse_strict_address_list("to", &frontmatter.to)
        .map_err(ComposeError::InvalidFrontmatter)?;
    let cc = crate::parse_strict_address_list("cc", &frontmatter.cc)
        .map_err(ComposeError::InvalidFrontmatter)?;
    let bcc = crate::parse_strict_address_list("bcc", &frontmatter.bcc)
        .map_err(ComposeError::InvalidFrontmatter)?;

    let reply_headers = frontmatter
        .in_reply_to
        .as_ref()
        .map(|in_reply_to| ReplyHeaders {
            in_reply_to: in_reply_to.clone(),
            references: frontmatter.references.clone(),
            thread_id: frontmatter.thread_id.clone(),
        })
        .or_else(|| existing.reply_headers.clone());

    let mut managed_attachments = Vec::new();
    let mut attachments = Vec::new();
    for attachment in &frontmatter.attach {
        if let Some(token) = attachment.strip_prefix("mxr-resource:") {
            let id = token.split('/').next().unwrap_or_default();
            let resource = existing
                .managed_attachments
                .iter()
                .flatten()
                .find(|resource| resource.id.as_str() == id)
                .ok_or_else(|| {
                    ComposeError::InvalidFrontmatter(
                        "Managed attachment is not owned by this saved draft".into(),
                    )
                })?;
            managed_attachments.push(resource.clone());
        } else {
            attachments.push(PathBuf::from(attachment));
        }
    }
    Ok(Draft {
        revision: existing.revision,
        id: existing.id.clone(),
        account_id: existing.account_id.clone(),
        from,
        reply_headers,
        intent: if frontmatter.intent == mxr_core::DraftIntent::New {
            existing.intent
        } else {
            frontmatter.intent
        },
        to,
        cc,
        bcc,
        subject: frontmatter.subject,
        content: DraftContent::markdown(body),
        managed_attachments: Some(managed_attachments),
        attachments,
        inline_assets: existing.inline_assets.clone(),
        inline_calendar_reply: existing.inline_calendar_reply.clone(),
        created_at: existing.created_at,
        updated_at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mxr_core::id::{AccountId, DraftId};
    use mxr_core::types::DraftIntent;

    fn sample_draft() -> Draft {
        Draft {
            revision: Some(1),
            id: DraftId::new(),
            account_id: AccountId::new(),
            from: None,
            reply_headers: None,
            intent: DraftIntent::New,
            to: vec![
                Address {
                    name: Some("Alice Example".into()),
                    email: "alice@example.com".into(),
                },
                Address {
                    name: None,
                    email: "bob@example.com".into(),
                },
            ],
            cc: vec![],
            bcc: vec![],
            subject: "Q4 plan".into(),
            content: DraftContent::markdown("Body line one.\n\nBody line two."),
            managed_attachments: None,
            attachments: vec![],
            inline_assets: vec![],
            inline_calendar_reply: None,
            created_at: DateTime::from_timestamp(1_700_000_000, 0).unwrap(),
            updated_at: DateTime::from_timestamp(1_700_000_000, 0).unwrap(),
        }
    }

    #[test]
    fn managed_resource_editor_roundtrip_and_explicit_removal() {
        let mut draft = sample_draft();
        let resource = mxr_core::DraftAttachment {
            id: mxr_core::DraftAttachmentId::new(),
            draft_id: draft.id.clone(),
            account_id: draft.account_id.clone(),
            filename: "notes.txt".into(),
            mime_type: "text/plain".into(),
            content_id: None,
            content_location: None,
            length_bytes: 3,
            sha256: "a".repeat(64),
        };
        draft.attachments.clear();
        draft.managed_attachments = Some(vec![resource.clone()]);
        let rendered = draft_to_compose_file(&draft, "me@example.com").unwrap();
        assert!(rendered.contains(&format!("mxr-resource:{}/notes.txt", resource.id)));
        let roundtrip = apply_edited_compose_file(&draft, &rendered, Utc::now()).unwrap();
        assert!(roundtrip.attachments.is_empty());
        assert_eq!(roundtrip.managed_attachments, Some(vec![resource]));
        let (mut fm, body) = parse_compose_file(&rendered).unwrap();
        fm.attach.clear();
        let removed = apply_edited_compose_file(
            &draft,
            &render_compose_file(&fm, &body, None).unwrap(),
            Utc::now(),
        )
        .unwrap();
        assert_eq!(removed.managed_attachments, Some(vec![]));
        fm.attach = vec![format!(
            "mxr-resource:{}/forged.txt",
            mxr_core::DraftAttachmentId::new()
        )];
        assert!(apply_edited_compose_file(
            &draft,
            &render_compose_file(&fm, &body, None).unwrap(),
            Utc::now()
        )
        .is_err());
    }

    #[test]
    fn round_trip_preserves_id_created_at_and_content() {
        let original = sample_draft();
        let file = draft_to_compose_file(&original, "me@example.com").unwrap();
        assert!(file.contains("subject: Q4 plan"));
        assert!(file.contains("from: me@example.com"));
        assert!(file.contains("Body line one."));

        let edited = file.replace("Q4 plan", "Q4 plan (revised)");
        let later = DateTime::from_timestamp(1_700_000_999, 0).unwrap();
        let result = apply_edited_compose_file(&original, &edited, later).unwrap();

        assert_eq!(result.id, original.id);
        assert_eq!(result.account_id, original.account_id);
        assert_eq!(result.created_at, original.created_at);
        assert_eq!(result.updated_at, later);
        assert_eq!(result.subject, "Q4 plan (revised)");
        assert_eq!(result.to.len(), 2);
        assert_eq!(result.to[0].email, "alice@example.com");
    }

    #[test]
    fn an_html_draft_cannot_be_overwritten_from_a_markdown_compose_file() {
        let mut draft = sample_draft();
        draft.content = DraftContent::html("<p>designed</p>", None);
        let file = "---\nto: a@example.com\nsubject: Hi\nfrom: me@example.com\n---\n\nBody.";
        let now = DateTime::from_timestamp(1_700_000_500, 0).unwrap();
        let err = apply_edited_compose_file(&draft, file, now).unwrap_err();
        assert!(matches!(err, ComposeError::HtmlDraftNotEditable));
    }

    #[test]
    fn apply_edited_compose_file_and_parse_from_reject_injection_and_smuggling() {
        assert!(parse_from_field("me@example.org\r\nBcc: evil@example.org").is_err());
        assert!(parse_from_field("a@example.org, b@example.org").is_err());
        assert!(parse_from_field("me@example.org Bcc: evil@example.org").is_err());

        let draft = sample_draft();
        let now = DateTime::from_timestamp(1_700_000_500, 0).unwrap();
        let smuggled =
            "---\nto: \"alice@example.org Bcc: evil@example.org\"\nsubject: Hi\nfrom: me@example.com\n---\n\nBody.";
        assert!(apply_edited_compose_file(&draft, smuggled, now).is_err());

        let injected_subject =
            "---\nto: alice@example.org\nsubject: \"Hi\\r\\nBcc: evil@example.org\"\nfrom: me@example.com\n---\n\nBody.";
        assert!(apply_edited_compose_file(&draft, injected_subject, now).is_err());
    }

    #[test]
    fn round_trip_quotes_display_names_with_commas_and_colons() {
        let mut draft = sample_draft();
        draft.from = Some(Address {
            name: Some("Ops: Primary".into()),
            email: "me@example.com".into(),
        });
        draft.to = vec![
            Address {
                name: Some("Doe, Jane".into()),
                email: "jane@example.org".into(),
            },
            Address {
                name: Some("Bob \"Builder\"".into()),
                email: "bob@example.org".into(),
            },
        ];
        let rendered = draft_to_compose_file(&draft, "me@example.com").unwrap();
        let reparsed = apply_edited_compose_file(&draft, &rendered, Utc::now()).unwrap();
        assert_eq!(reparsed.to.len(), 2);
        assert_eq!(reparsed.to[0].name.as_deref(), Some("Doe, Jane"));
        assert_eq!(reparsed.to[0].email, "jane@example.org");
        assert_eq!(reparsed.to[1].email, "bob@example.org");
        assert_eq!(
            reparsed.from.as_ref().map(|a| a.email.as_str()),
            Some("me@example.com")
        );
    }

    #[test]
    fn parse_from_field_empty_and_apply_edited_reject_control_chars_and_wrong_forward_identity() {
        assert_eq!(parse_from_field("   ").expect("blank from"), None);

        let draft = sample_draft();
        let now = DateTime::from_timestamp(1_700_000_600, 0).expect("timestamp");

        let reply_file = "---\nto: alice@example.com\nsubject: \"Re: Q4\"\nfrom: me@example.com\nin-reply-to: \"<m1@example.com>\"\nintent: reply\nreferences:\n  - \"<m1@example.com>\"\nthread-id: th-1\nattach:\n  - /tmp/report.pdf\n---\n\nReply body.";
        let edited_reply = apply_edited_compose_file(&draft, reply_file, now).expect("reply edit");
        assert_eq!(edited_reply.intent, DraftIntent::Reply);
        assert_eq!(
            edited_reply
                .reply_headers
                .as_ref()
                .map(|h| h.in_reply_to.as_str()),
            Some("<m1@example.com>")
        );
        assert_eq!(
            edited_reply.attachments,
            vec![PathBuf::from("/tmp/report.pdf")]
        );

        let bad_in_reply_to = "---\nto: alice@example.com\nsubject: Hi\nfrom: me@example.com\nin-reply-to: \"<m1\\r\\n@example.com>\"\n---\n\nBody.";
        let err_reply = apply_edited_compose_file(&draft, bad_in_reply_to, now)
            .expect_err("control chars in in_reply_to must fail");
        assert!(err_reply.to_string().contains("In-Reply-To"));

        let bad_refs = "---\nto: alice@example.com\nsubject: Hi\nfrom: me@example.com\nreferences:\n  - \"<ref\\n@example.com>\"\n---\n\nBody.";
        let err_refs = apply_edited_compose_file(&draft, bad_refs, now)
            .expect_err("control chars in references must fail");
        assert!(err_refs.to_string().contains("References"));

        let foreign_forward = ComposeFrontmatter {
            to: "alice@example.com".into(),
            subject: "Fwd: Q4".into(),
            from: "me@example.com".into(),
            intent: DraftIntent::Forward,
            forward_source: Some(mxr_core::ForwardSource {
                draft_id: DraftId::new(),
                account_id: AccountId::new(),
                message_id: mxr_core::id::MessageId::new(),
                content: DraftContent::markdown("Original"),
                attachments: vec![],
            }),
            ..Default::default()
        };
        let rendered = render_compose_file(&foreign_forward, "Body", None).expect("render");
        let err_identity = apply_edited_compose_file(&draft, &rendered, now)
            .expect_err("mismatched forward session identity must fail");
        assert!(err_identity
            .to_string()
            .contains("Forward session identity changed"));
    }
}
