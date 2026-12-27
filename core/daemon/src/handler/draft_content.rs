use super::{HandlerError, HandlerResult};
use crate::state::AppState;
use mail_parser::{MessageParser, PartKind};
use mxr_core::types::{
    Address, AttachmentDisposition, Draft, DraftContent, DraftStatus, InlineAsset, ReplyHeaders,
    ServerDraftSnapshot,
};
use mxr_core::AttachmentId;
use mxr_protocol::ResponseData;

pub(super) fn require_portable(draft: &Draft) -> Result<(), HandlerError> {
    if !draft.attachments.is_empty() || !draft.inline_assets.is_empty() {
        return Err(HandlerError::PortableDraft);
    }
    Ok(())
}

fn validate_header_text(field: &str, value: &str) -> Result<(), HandlerError> {
    if value.bytes().any(|b| matches!(b, b'\r' | b'\n' | b'\0')) {
        return Err(HandlerError::InvalidRequest(format!(
            "{field} contains forbidden control characters"
        )));
    }
    Ok(())
}

fn validate_draft_address(field: &str, address: &Address) -> Result<(), HandlerError> {
    if let Some(name) = address.name.as_deref() {
        validate_header_text(field, name)?;
    }
    validate_header_text(field, &address.email)?;
    let valid_email = !address.email.is_empty()
        && !address
            .email
            .bytes()
            .any(|b| b.is_ascii_control() || b.is_ascii_whitespace())
        && !address.email.chars().any(char::is_whitespace)
        && address
            .email
            .split_once('@')
            .is_some_and(|(local, domain)| {
                !local.is_empty() && !domain.is_empty() && !domain.contains('@')
            });
    if !valid_email {
        return Err(HandlerError::InvalidRequest(format!(
            "{field} contains an invalid email address"
        )));
    }
    Ok(())
}

fn validate_draft_headers(draft: &Draft) -> Result<(), HandlerError> {
    validate_header_text("Subject", &draft.subject)?;
    if let Some(from) = draft.from.as_ref() {
        validate_draft_address("From", from)?;
    }
    for address in &draft.to {
        validate_draft_address("To", address)?;
    }
    for address in &draft.cc {
        validate_draft_address("Cc", address)?;
    }
    for address in &draft.bcc {
        validate_draft_address("Bcc", address)?;
    }
    if let Some(reply_headers) = draft.reply_headers.as_ref() {
        validate_header_text("In-Reply-To", &reply_headers.in_reply_to)?;
        for reference in &reply_headers.references {
            validate_header_text("References", reference)?;
        }
    }
    Ok(())
}

pub(super) fn validate_draft_content(draft: &Draft) -> Result<(), crate::handler::HandlerError> {
    validate_draft_headers(draft)?;
    let mut seen = std::collections::HashSet::new();
    for asset in &draft.inline_assets {
        if let Some(metadata) = draft
            .managed_attachments
            .iter()
            .flatten()
            .find(|part| part.content_id.as_deref() == Some(asset.cid.as_str()))
        {
            super::draft_attachments::preview(metadata)?;
        } else {
            mxr_outbound::attachments::validate_cid(&asset.cid)
                .map_err(|error| crate::handler::HandlerError::Message(error.to_string()))?;
        }
        if !seen.insert(asset.cid.as_str()) {
            return Err(crate::handler::HandlerError::Message(
                mxr_outbound::attachments::InlineAssetError::DuplicateCid(asset.cid.clone())
                    .to_string(),
            ));
        }
    }

    let DraftContent::Html { html, .. } = &draft.content else {
        return Ok(());
    };
    mxr_outbound::html::validate_html(html)
        .map_err(|error| crate::handler::HandlerError::Message(error.to_string()))?;

    Ok(())
}

pub(super) fn materialize_text_alternative(draft: &Draft) -> std::borrow::Cow<'_, Draft> {
    let DraftContent::Html { html, text } = &draft.content else {
        return std::borrow::Cow::Borrowed(draft);
    };
    if text.as_ref().is_some_and(|text| !text.trim().is_empty()) {
        return std::borrow::Cow::Borrowed(draft);
    }
    let mut owned = draft.clone();
    owned.content = DraftContent::html(
        html.clone(),
        Some(mxr_outbound::html::generate_text_alternative(html)),
    );
    std::borrow::Cow::Owned(owned)
}

pub(super) async fn checked_draft(
    state: &AppState,
    id: &mxr_core::DraftId,
    expected: Option<i64>,
) -> Result<Draft, crate::handler::HandlerError> {
    let Some(draft) = state.store.get_draft(id).await? else {
        return Err(missing_draft(state, id).await?);
    };
    if expected.is_none() || expected != draft.revision {
        return Err(crate::handler::HandlerError::DraftConflict {
            expected,
            current: draft.revision,
        });
    }
    let status = state.store.get_draft_status(id).await?;
    if status == Some(DraftStatus::Sent) {
        return Err(crate::handler::HandlerError::DraftSent);
    }
    if status != Some(DraftStatus::Draft) {
        return Err("draft is sending or has been sent and cannot be changed".into());
    }
    Ok(draft)
}

pub(super) async fn get_draft(state: &AppState, draft_id: &mxr_core::DraftId) -> HandlerResult {
    match state.store.get_draft(draft_id).await? {
        Some(draft) => Ok(ResponseData::Draft { draft }),
        None => Err(missing_draft(state, draft_id).await?),
    }
}

pub(super) async fn missing_draft(
    state: &AppState,
    draft_id: &mxr_core::DraftId,
) -> Result<crate::handler::HandlerError, crate::handler::HandlerError> {
    let outcome = state.store.get_draft_send_outcome(draft_id).await?;
    let sent = outcome.is_some_and(|outcome| outcome.state == mxr_core::SendOutcomeState::Accepted);
    Ok(if sent {
        crate::handler::HandlerError::DraftSent
    } else {
        crate::handler::HandlerError::DraftNotFound(draft_id.clone())
    })
}

pub(super) async fn draft_from_server_snapshot(
    state: &AppState,
    existing: &Draft,
    snapshot: &ServerDraftSnapshot,
) -> Result<Draft, String> {
    let parsed = MessageParser::default()
        .parse(&snapshot.raw_rfc822)
        .ok_or_else(|| "provider draft contains invalid RFC 5322 MIME".to_string())?;
    let raw_headers = mxr_mail_parse::extract_raw_header_block(&snapshot.raw_rfc822)
        .ok_or_else(|| "provider draft is missing an RFC 5322 header block".to_string())?;
    let headers = mxr_mail_parse::parse_headers_from_raw(&raw_headers, None)
        .map_err(|error| error.to_string())?;

    let text = parsed.body_text(0).map(std::borrow::Cow::into_owned);
    let html = parsed.body_html(0).map(std::borrow::Cow::into_owned);
    let content = match (&existing.content, html, text) {
        (DraftContent::Html { .. }, Some(html), text) => DraftContent::html(html, text),
        (_, _, Some(text)) => DraftContent::markdown(text),
        (_, Some(html), None) => DraftContent::html(html, None),
        _ => DraftContent::markdown(String::new()),
    };

    let revision_dir = state
        .attachment_dir()
        .join("provider-drafts")
        .join(existing.id.as_str())
        .join(uuid::Uuid::now_v7().to_string());
    let mut attachments = Vec::new();
    let mut managed_attachments = Vec::new();
    let mut inline_assets = Vec::new();
    for (index, part) in parsed.root().parts().enumerate() {
        let disposition = remote_attachment_disposition(&part);
        if !is_remote_attachment_part(&part, disposition) {
            continue;
        }
        tokio::fs::create_dir_all(&revision_dir)
            .await
            .map_err(|error| error.to_string())?;
        set_private_directory_permissions(&revision_dir)
            .await
            .map_err(|error| error.to_string())?;
        let attachment_id =
            AttachmentId::from_provider_id("provider-draft", &format!("{}:{index}", existing.id));
        let decoded = part.decoded();
        let filename = part
            .attachment_name()
            .map_or_else(|| format!("attachment-{index}"), str::to_string);
        if disposition != AttachmentDisposition::Inline {
            use sha2::{Digest, Sha256};
            let digest: String = Sha256::digest(&decoded)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            if let Some(resource) = existing
                .managed_attachments
                .iter()
                .flatten()
                .find(|resource| {
                    resource.filename == filename
                        && resource.length_bytes == decoded.len() as u64
                        && resource.sha256 == digest
                        && !managed_attachments
                            .iter()
                            .any(|seen: &mxr_core::DraftAttachment| seen.id == resource.id)
                })
            {
                managed_attachments.push(resource.clone());
                continue;
            }
        }
        let path = revision_dir.join(super::sanitized_attachment_filename(
            &filename,
            &attachment_id,
        ));
        tokio::fs::write(&path, &decoded)
            .await
            .map_err(|error| error.to_string())?;
        super::set_private_file_permissions(&path)
            .await
            .map_err(|error| error.to_string())?;

        let content_id = part.content_id().and_then(normalize_remote_content_id);
        if matches!(disposition, AttachmentDisposition::Inline) {
            if let Some(cid) = content_id {
                inline_assets.push(InlineAsset { cid, path });
                continue;
            }
        }
        attachments.push(path);
    }

    let reply_headers = headers.in_reply_to.map(|in_reply_to| ReplyHeaders {
        in_reply_to,
        references: headers.references,
        thread_id: existing
            .reply_headers
            .as_ref()
            .and_then(|reply| reply.thread_id.clone()),
    });
    Ok(Draft {
        revision: existing.revision,
        id: existing.id.clone(),
        account_id: existing.account_id.clone(),
        from: headers.from.or_else(|| existing.from.clone()),
        reply_headers,
        intent: existing.intent,
        to: headers.to,
        cc: headers.cc,
        bcc: headers.bcc,
        subject: headers.subject,
        content,
        attachments,
        managed_attachments: Some(managed_attachments),
        inline_assets,
        inline_calendar_reply: existing.inline_calendar_reply.clone(),
        created_at: existing.created_at,
        updated_at: chrono::Utc::now(),
    })
}

pub(super) fn remote_attachment_disposition(
    headers: &mail_parser::MessagePart<'_>,
) -> AttachmentDisposition {
    match headers.content_disposition() {
        Some(disposition) if disposition.is_attachment() => AttachmentDisposition::Attachment,
        Some(disposition) if disposition.is_inline() => AttachmentDisposition::Inline,
        _ => AttachmentDisposition::Unspecified,
    }
}

pub(super) fn is_remote_attachment_part(
    part: &mail_parser::MessagePart<'_>,
    disposition: AttachmentDisposition,
) -> bool {
    if part.is_multipart() {
        return false;
    }
    matches!(
        disposition,
        AttachmentDisposition::Attachment | AttachmentDisposition::Inline
    ) || (!part.is_message()
        && (matches!(part.kind(), PartKind::Binary | PartKind::InlineBinary)
            || part.attachment_name().is_some()))
}

fn normalize_remote_content_id(value: &str) -> Option<String> {
    let value = value.trim().trim_start_matches('<').trim_end_matches('>');
    (!value.is_empty()).then(|| value.to_string())
}

pub(super) async fn remove_provider_draft_cache(state: &AppState, draft_id: &mxr_core::DraftId) {
    let path = state
        .attachment_dir()
        .join("provider-drafts")
        .join(draft_id.as_str());
    if let Err(error) = tokio::fs::remove_dir_all(&path).await {
        if error.kind() != std::io::ErrorKind::NotFound {
            tracing::warn!(%draft_id, %error, "failed to remove provider draft attachment cache");
        }
    }
}

pub(super) async fn prune_provider_draft_cache(
    state: &AppState,
    draft_id: &mxr_core::DraftId,
    draft: &Draft,
) {
    let root = state
        .attachment_dir()
        .join("provider-drafts")
        .join(draft_id.as_str());
    let keep = draft
        .attachments
        .first()
        .or_else(|| draft.inline_assets.first().map(|asset| &asset.path))
        .and_then(|path| path.parent())
        .map(std::path::Path::to_path_buf);

    let Some(keep) = keep else {
        remove_provider_draft_cache(state, draft_id).await;
        return;
    };
    let Ok(mut entries) = tokio::fs::read_dir(&root).await else {
        return;
    };
    while let Ok(Some(entry)) = entries.next_entry().await {
        let path = entry.path();
        if path != keep {
            if let Err(error) = tokio::fs::remove_dir_all(&path).await {
                tracing::warn!(%draft_id, %error, "failed to prune stale provider draft attachment cache");
            }
        }
    }
}

#[cfg(unix)]
pub(super) async fn set_private_directory_permissions(
    path: &std::path::Path,
) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    tokio::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).await
}

#[cfg(not(unix))]
pub(super) async fn set_private_directory_permissions(
    _path: &std::path::Path,
) -> std::io::Result<()> {
    Ok(())
}

pub(super) fn send_command_hash(draft: &Draft) -> Result<String, HandlerError> {
    use sha2::{Digest, Sha256};
    let mut command = materialize_text_alternative(draft).into_owned();
    command.created_at = chrono::DateTime::UNIX_EPOCH;
    command.updated_at = chrono::DateTime::UNIX_EPOCH;
    command.revision = None;
    if command
        .managed_attachments
        .as_ref()
        .is_some_and(Vec::is_empty)
    {
        command.managed_attachments = None;
    }
    let bytes = serde_json::to_vec(&command).map_err(|e| e.to_string())?;
    Ok(Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

pub(super) async fn persist_reply_thread_id(state: &AppState, draft: &Draft) {
    let Some(headers) = draft.reply_headers.as_ref() else {
        return;
    };
    if let Err(error) = state
        .store
        .set_draft_reply_headers(&draft.id, headers, draft.revision.unwrap_or(0))
        .await
    {
        tracing::warn!(draft_id = %draft.id, %error, "could not cache provider thread id on draft");
    }
}

#[cfg(test)]
mod attached_message_tests {
    use super::*;

    #[test]
    fn remote_draft_keeps_attached_messages_with_their_headers() {
        for disposition in ["attachment", "inline"] {
            let raw = format!("MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\ndraft\r\n--b\r\nContent-Type: message/rfc822\r\nContent-Disposition: {disposition}; filename=forward.eml\r\n\r\nSubject: inner\r\n\r\nbody\r\n--b--\r\n");
            let parsed = MessageParser::default().parse(raw.as_bytes()).unwrap();
            let attachments: Vec<_> = parsed
                .root()
                .parts()
                .filter(|part| is_remote_attachment_part(part, remote_attachment_disposition(part)))
                .collect();
            assert_eq!(attachments.len(), 1);
            assert!(attachments[0].is_message());
            assert_eq!(attachments[0].attachment_name(), Some("forward.eml"));
            assert!(attachments[0]
                .decoded()
                .starts_with(b"Subject: inner\r\n\r\nbody"));
        }
    }

    fn clean_draft() -> Draft {
        let now = chrono::Utc::now();
        Draft {
            revision: Some(1),
            id: mxr_core::DraftId::new(),
            account_id: mxr_core::AccountId::new(),
            from: Some(Address {
                name: Some("Sender".into()),
                email: "sender@example.com".into(),
            }),
            reply_headers: Some(ReplyHeaders {
                in_reply_to: "<parent@example.com>".into(),
                references: vec!["<root@example.com>".into()],
                thread_id: None,
            }),
            intent: mxr_core::DraftIntent::New,
            to: vec![Address {
                name: Some("Alice".into()),
                email: "alice@example.com".into(),
            }],
            cc: vec![],
            bcc: vec![],
            subject: "Hello".into(),
            content: DraftContent::markdown("Body"),
            attachments: vec![],
            managed_attachments: None,
            inline_assets: vec![],
            inline_calendar_reply: None,
            created_at: now,
            updated_at: now,
        }
    }

    #[test]
    fn validate_draft_content_rejects_control_chars_and_bad_emails() {
        assert!(validate_draft_content(&clean_draft()).is_ok());

        for bad in ["\r", "\n", "\r\n", "\0"] {
            let mut d = clean_draft();
            d.subject = format!("Hi{bad}Bcc: evil@example.com");
            assert!(validate_draft_content(&d).is_err());

            let mut d = clean_draft();
            d.from = Some(Address {
                name: Some(format!("Me{bad}X-Inject: 1")),
                email: "me@example.com".into(),
            });
            assert!(validate_draft_content(&d).is_err());

            let mut d = clean_draft();
            d.to[0].email = format!("alice@example.com{bad}Bcc: evil@example.com");
            assert!(validate_draft_content(&d).is_err());

            let mut d = clean_draft();
            d.to[0].name = Some(format!("Alice{bad}Bcc: evil@example.com"));
            assert!(validate_draft_content(&d).is_err());

            let mut d = clean_draft();
            d.cc.push(Address {
                name: None,
                email: format!("carol@example.com{bad}"),
            });
            assert!(validate_draft_content(&d).is_err());

            let mut d = clean_draft();
            d.bcc.push(Address {
                name: Some(format!("Secret{bad}")),
                email: "secret@example.com".into(),
            });
            assert!(validate_draft_content(&d).is_err());

            let mut d = clean_draft();
            d.reply_headers = Some(ReplyHeaders {
                in_reply_to: format!("<p@example.com>{bad}"),
                references: vec!["<r@example.com>".into()],
                thread_id: None,
            });
            assert!(validate_draft_content(&d).is_err());

            let mut d = clean_draft();
            d.reply_headers = Some(ReplyHeaders {
                in_reply_to: "<p@example.com>".into(),
                references: vec![format!("<r@example.com>{bad}")],
                thread_id: None,
            });
            assert!(validate_draft_content(&d).is_err());
        }

        for bad_email in [
            "",
            "not-an-email",
            "alice bob@example.com",
            "a\x07@example.com",
        ] {
            let mut d = clean_draft();
            d.to[0].email = bad_email.into();
            assert!(validate_draft_content(&d).is_err());
        }
    }
}
