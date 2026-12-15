use std::path::PathBuf;
use std::sync::Arc;

use chrono::Utc;
use mail_parser::MessageParser;
use mxr_config::SafetyPolicy;
use mxr_core::id::{AccountId, DraftId};
use mxr_core::types::{
    Address, Draft, DraftConflictResolution, DraftConflictSnapshot, DraftContent, DraftStatus,
    DraftSyncState, MailboxDraftPayload, ReplyHeaders, ServerDraftLink, ServerDraftSnapshot,
};
use mxr_core::{MailSendProvider, MailSyncProvider, MxrError};
use mxr_protocol::{DaemonEvent, ResponseData};
use sha2::{Digest, Sha256};

use crate::handler::{HandlerError, HandlerResult};
use crate::state::AppState;

use super::draft_content::{
    checked_draft, draft_from_server_snapshot, get_draft, is_remote_attachment_part,
    materialize_text_alternative, persist_reply_thread_id, prune_provider_draft_cache,
    remote_attachment_disposition, remove_provider_draft_cache, set_private_directory_permissions,
};
use super::draft_sender::resolve_from_address;

pub(crate) enum DraftSyncBackend {
    Mailbox(Arc<dyn MailSyncProvider>),
    Send(Arc<dyn MailSendProvider>),
}

impl DraftSyncBackend {
    async fn resolve_reply_thread_id(&self, draft: &Draft) -> Option<String> {
        let headers = draft.reply_headers.as_ref()?;
        if let Some(existing) = headers.thread_id.as_deref().filter(|id| !id.is_empty()) {
            return Some(existing.to_string());
        }
        let result = match self {
            Self::Mailbox(provider) => provider.resolve_mailbox_reply_thread_id(draft).await,
            Self::Send(sender) => sender.resolve_reply_thread_id(draft).await,
        };
        match result {
            Ok(thread_id) => thread_id,
            Err(error) => {
                tracing::warn!(draft_id = %draft.id, %error, "could not resolve provider thread for reply draft");
                None
            }
        }
    }

    async fn save_draft(
        &self,
        resolved_draft: &Draft,
        from: &Address,
        message_id_header: &str,
        revision_token: &str,
    ) -> mxr_core::provider::Result<Option<ServerDraftLink>> {
        match self {
            Self::Mailbox(provider) => {
                let rfc822 = mxr_outbound::email::build_draft_rfc2822_async(
                    resolved_draft,
                    from,
                    message_id_header,
                    Some(revision_token),
                )
                .await
                .map_err(|error| MxrError::Provider(error.to_string()))?;
                let thread_id = resolved_draft
                    .reply_headers
                    .as_ref()
                    .and_then(|headers| headers.thread_id.as_deref());
                let payload = MailboxDraftPayload {
                    local_draft_id: &resolved_draft.id,
                    rfc822: &rfc822,
                    message_id_header,
                    revision_token,
                    thread_id,
                };
                provider.save_mailbox_draft(&payload).await
            }
            Self::Send(sender) => {
                let Some(provider_draft_id) = sender.save_draft(resolved_draft, from).await? else {
                    return Ok(None);
                };
                let revision = sender
                    .fetch_draft_revision(&provider_draft_id)
                    .await
                    .ok()
                    .flatten();
                Ok(Some(ServerDraftLink {
                    provider_draft_id,
                    revision,
                }))
            }
        }
    }

    async fn update_draft(
        &self,
        provider_draft_id: &str,
        previous_revision: Option<&str>,
        resolved_draft: &Draft,
        from: &Address,
        message_id_header: &str,
        revision_token: &str,
    ) -> mxr_core::provider::Result<ServerDraftLink> {
        match self {
            Self::Mailbox(provider) => {
                let rfc822 = mxr_outbound::email::build_draft_rfc2822_async(
                    resolved_draft,
                    from,
                    message_id_header,
                    Some(revision_token),
                )
                .await
                .map_err(|error| MxrError::Provider(error.to_string()))?;
                let thread_id = resolved_draft
                    .reply_headers
                    .as_ref()
                    .and_then(|headers| headers.thread_id.as_deref());
                let payload = MailboxDraftPayload {
                    local_draft_id: &resolved_draft.id,
                    rfc822: &rfc822,
                    message_id_header,
                    revision_token,
                    thread_id,
                };
                provider
                    .update_mailbox_draft(provider_draft_id, previous_revision, &payload)
                    .await
            }
            Self::Send(sender) => {
                sender
                    .update_draft(provider_draft_id, resolved_draft, from)
                    .await?;
                let revision = sender
                    .fetch_draft_revision(provider_draft_id)
                    .await
                    .ok()
                    .flatten();
                Ok(ServerDraftLink {
                    provider_draft_id: provider_draft_id.to_string(),
                    revision,
                })
            }
        }
    }

    async fn fetch_draft_revision(
        &self,
        provider_draft_id: &str,
    ) -> mxr_core::provider::Result<Option<String>> {
        match self {
            Self::Mailbox(provider) => {
                provider
                    .fetch_mailbox_draft_revision(provider_draft_id)
                    .await
            }
            Self::Send(sender) => sender.fetch_draft_revision(provider_draft_id).await,
        }
    }

    async fn fetch_draft(
        &self,
        provider_draft_id: &str,
    ) -> mxr_core::provider::Result<Option<ServerDraftSnapshot>> {
        match self {
            Self::Mailbox(provider) => provider.fetch_mailbox_draft(provider_draft_id).await,
            Self::Send(sender) => sender.fetch_draft(provider_draft_id).await,
        }
    }

    async fn delete_draft(&self, provider_draft_id: &str) -> mxr_core::provider::Result<()> {
        match self {
            Self::Mailbox(provider) => provider.delete_mailbox_draft(provider_draft_id).await,
            Self::Send(sender) => sender.delete_draft(provider_draft_id).await,
        }
    }
}

pub(crate) fn resolve_draft_sync_backend(
    state: &AppState,
    account_id: &AccountId,
) -> Option<DraftSyncBackend> {
    if state.is_restore_pending() {
        return None;
    }
    if let Ok(provider) = state.get_provider(Some(account_id)) {
        if provider.supports_mailbox_drafts() {
            return Some(DraftSyncBackend::Mailbox(provider));
        }
    }
    if let Ok(sender) = state.send_provider_for_account(account_id) {
        if sender.supports_server_drafts() {
            return Some(DraftSyncBackend::Send(sender));
        }
    }
    None
}

pub(crate) fn is_permanent_quota_error(error: &str) -> bool {
    error.to_ascii_uppercase().contains("OVERQUOTA")
}

fn provider_writes_allowed(state: &AppState) -> bool {
    !state.is_restore_pending()
        && state.config_snapshot().general.safety_policy != SafetyPolicy::ReadOnly
}

fn emit_draft_sync_event(
    state: &AppState,
    account_id: &AccountId,
    draft_id: &DraftId,
    sync_state: DraftSyncState,
) {
    crate::chimes::emit_daemon_event(
        state,
        DaemonEvent::DraftSyncUpdated {
            account_id: account_id.clone(),
            draft_id: draft_id.clone(),
            state: sync_state,
        },
    );
}

fn normalize_newlines(value: &str) -> String {
    value.replace("\r\n", "\n").trim_end().to_string()
}

fn normalize_address(addr: &Address) -> (String, String) {
    (
        addr.email.trim().to_ascii_lowercase(),
        addr.name
            .as_deref()
            .map(str::trim)
            .unwrap_or_default()
            .to_string(),
    )
}

async fn hash_file_bytes(path: &std::path::Path) -> Result<String, String> {
    let bytes = tokio::fs::read(path).await.map_err(|error| {
        format!(
            "failed to read draft attachment {}: {error}",
            path.display()
        )
    })?;
    let digest: String = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Ok(digest)
}

pub(crate) async fn draft_content_fingerprint(
    resolved_draft: &Draft,
    default_from: Option<&Address>,
) -> Result<String, String> {
    let mut attachments = Vec::new();
    for path in &resolved_draft.attachments {
        let filename = path
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or_default()
            .to_string();
        let digest = hash_file_bytes(path).await?;
        attachments.push((filename, digest));
    }
    attachments.sort();

    let mut inline_assets = Vec::new();
    for asset in &resolved_draft.inline_assets {
        let digest = hash_file_bytes(&asset.path).await?;
        inline_assets.push((asset.cid.clone(), digest));
    }
    inline_assets.sort();

    let (body_kind, plain_text, html_text) = match &resolved_draft.content {
        DraftContent::Markdown { source } => ("text", normalize_newlines(source), String::new()),
        DraftContent::Html { html, text } => (
            "html",
            text.as_deref().map(normalize_newlines).unwrap_or_default(),
            normalize_newlines(html),
        ),
    };

    let reply = resolved_draft.reply_headers.as_ref().map(|headers| {
        let in_reply_to = mxr_outbound::email::normalize_message_id_bare(&headers.in_reply_to);
        let mut refs: Vec<String> = headers
            .references
            .iter()
            .map(|r| mxr_outbound::email::normalize_message_id_bare(r))
            .filter(|r| !r.is_empty())
            .collect();
        if !in_reply_to.is_empty() && !refs.iter().any(|r| r == &in_reply_to) {
            refs.push(in_reply_to.clone());
        }
        (in_reply_to, refs)
    });

    let canonical = serde_json::json!({
        "from": resolved_draft
            .from
            .as_ref()
            .or(default_from)
            .map(normalize_address),
        "to": resolved_draft.to.iter().map(normalize_address).collect::<Vec<_>>(),
        "cc": resolved_draft.cc.iter().map(normalize_address).collect::<Vec<_>>(),
        "bcc": resolved_draft.bcc.iter().map(normalize_address).collect::<Vec<_>>(),
        "subject": resolved_draft.subject.trim(),
        "body_kind": body_kind,
        "plain_text": plain_text,
        "html_text": html_text,
        "reply": reply,
        "attachments": attachments,
        "inline_assets": inline_assets,
    });
    let encoded = serde_json::to_vec(&canonical).map_err(|error| error.to_string())?;
    Ok(Sha256::digest(&encoded)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

async fn ensure_draft_message_id_header(
    state: &AppState,
    draft: &Draft,
    from: &Address,
) -> Result<String, String> {
    if let Some(existing) = state
        .store
        .get_draft_message_id_header(&draft.id)
        .await
        .map_err(|error| error.to_string())?
    {
        return Ok(existing);
    }
    let generated = mxr_outbound::email::generate_message_id(from);
    state
        .store
        .set_draft_message_id_header(&draft.id, &generated)
        .await
        .map_err(|error| error.to_string())?;
    Ok(generated)
}

pub(crate) async fn auto_sync_intent_for_save(
    state: &AppState,
    draft: &Draft,
    is_new: bool,
) -> (bool, Option<String>) {
    if !provider_writes_allowed(state) {
        return (false, None);
    }
    if !is_new
        && state
            .store
            .is_restored_draft(&draft.id)
            .await
            .unwrap_or(true)
    {
        return (false, None);
    }
    let Some(backend) = resolve_draft_sync_backend(state, &draft.account_id) else {
        return (false, None);
    };
    if matches!(backend, DraftSyncBackend::Send(_)) {
        if is_new {
            return (false, None);
        }
        let already_linked = state
            .store
            .get_provider_draft_id(&draft.id)
            .await
            .ok()
            .flatten()
            .is_some();
        if !already_linked {
            return (false, None);
        }
    }
    let message_id_header = if is_new
        || state
            .store
            .get_draft_message_id_header(&draft.id)
            .await
            .ok()
            .flatten()
            .is_none()
    {
        match resolve_from_address(state, &draft.account_id, draft.from.as_ref()).await {
            Ok(from) => Some(mxr_outbound::email::generate_message_id(&from)),
            Err(_) => resolve_from_address(state, &draft.account_id, None)
                .await
                .ok()
                .map(|from| mxr_outbound::email::generate_message_id(&from)),
        }
    } else {
        None
    };
    (true, message_id_header)
}

pub(crate) fn notify_draft_queued_for_auto_sync(
    state: &AppState,
    account_id: &AccountId,
    draft_id: &DraftId,
) {
    emit_draft_sync_event(state, account_id, draft_id, DraftSyncState::Syncing);
    state.notify_draft_sync();
}

fn conflict_eml_path(state: &AppState, draft_id: &DraftId) -> PathBuf {
    state
        .attachment_dir()
        .join("provider-drafts")
        .join(draft_id.as_str())
        .join("conflict.eml")
}

async fn write_conflict_eml(
    state: &AppState,
    draft_id: &DraftId,
    raw_rfc822: &[u8],
) -> Result<(), String> {
    let path = conflict_eml_path(state, draft_id);
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|error| error.to_string())?;
        set_private_directory_permissions(parent)
            .await
            .map_err(|error| error.to_string())?;
    }
    tokio::fs::write(&path, raw_rfc822)
        .await
        .map_err(|error| error.to_string())?;
    super::set_private_file_permissions(&path)
        .await
        .map_err(|error| error.to_string())?;
    Ok(())
}

async fn remove_conflict_eml(state: &AppState, draft_id: &DraftId) {
    let path = conflict_eml_path(state, draft_id);
    let _ = tokio::fs::remove_file(&path).await;
}

fn conflict_snapshot_from_raw(
    snapshot: &ServerDraftSnapshot,
) -> Result<DraftConflictSnapshot, String> {
    let parsed = MessageParser::default()
        .parse(&snapshot.raw_rfc822)
        .ok_or_else(|| "provider draft contains invalid RFC 5322 MIME".to_string())?;
    let raw_headers = mxr_mail_parse::extract_raw_header_block(&snapshot.raw_rfc822)
        .ok_or_else(|| "provider draft is missing an RFC 5322 header block".to_string())?;
    let headers = mxr_mail_parse::parse_headers_from_raw(&raw_headers, None)
        .map_err(|error| error.to_string())?;
    let mut attachment_names = Vec::new();
    for (index, part) in parsed.root().parts().enumerate() {
        let disposition = remote_attachment_disposition(&part);
        if is_remote_attachment_part(&part, disposition) {
            attachment_names.push(
                part.attachment_name()
                    .map_or_else(|| format!("attachment-{index}"), str::to_string),
            );
        }
    }
    Ok(DraftConflictSnapshot {
        remote_revision: Some(snapshot.revision.clone()),
        remote_deleted: false,
        remote_sent: false,
        detected_at: Utc::now(),
        subject: Some(headers.subject),
        to: headers.to,
        cc: headers.cc,
        bcc: headers.bcc,
        body_text: parsed.body_text(0).map(std::borrow::Cow::into_owned),
        body_html: parsed.body_html(0).map(std::borrow::Cow::into_owned),
        attachment_names,
    })
}

async fn draft_was_sent_remotely_checked(
    state: &AppState,
    account_id: &AccountId,
    message_id_header: Option<&str>,
) -> Result<bool, String> {
    let Some(message_id_header) = message_id_header.filter(|value| !value.trim().is_empty()) else {
        return Ok(false);
    };
    if let Ok(envelopes) = state
        .store
        .list_envelopes_by_message_id_header(account_id, message_id_header)
        .await
    {
        if !envelopes.is_empty() {
            let sent_label_ids: std::collections::HashSet<mxr_core::LabelId> = state
                .store
                .list_labels_by_account(account_id)
                .await
                .unwrap_or_default()
                .into_iter()
                .filter(|label| {
                    label.role == Some(mxr_core::Role::Sent)
                        || label.name.eq_ignore_ascii_case("SENT")
                })
                .map(|label| label.id)
                .collect();
            for envelope in envelopes {
                if let Ok(label_ids) = state.store.get_message_label_ids(&envelope.id).await {
                    if label_ids
                        .iter()
                        .any(|label_id| sent_label_ids.contains(label_id))
                    {
                        return Ok(true);
                    }
                }
            }
        }
    }
    match state.get_provider(Some(account_id)) {
        Ok(provider) => provider
            .has_sent_message_id(message_id_header)
            .await
            .map_err(|error| error.to_string()),
        Err(error) => Err(format!(
            "sync provider unavailable to confirm native send status: {error}"
        )),
    }
}

async fn draft_was_sent_remotely(
    state: &AppState,
    account_id: &AccountId,
    message_id_header: Option<&str>,
) -> bool {
    draft_was_sent_remotely_checked(state, account_id, message_id_header)
        .await
        .unwrap_or(false)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LinkedDraftSendCheck {
    Safe,
    BlockedConflict(String),
    Indeterminate(String),
}

fn conflict_send_block_message(conflict: Option<&DraftConflictSnapshot>) -> String {
    if conflict.is_some_and(|c| c.remote_sent) {
        "This draft was already sent from another client; resolve the conflict before sending"
            .to_string()
    } else if conflict.is_some_and(|c| c.remote_deleted) {
        "This linked draft was deleted or sent on another client; resolve the conflict before sending"
            .to_string()
    } else {
        "This draft has an unresolved sync conflict with a remote edit; resolve the conflict before sending"
            .to_string()
    }
}

pub(crate) async fn verify_linked_draft_safe_to_send(
    state: &AppState,
    draft: &Draft,
    rfc2822_message_id: Option<&str>,
) -> Result<LinkedDraftSendCheck, HandlerError> {
    let Some(record) = state.store.get_draft_sync_record(&draft.id).await? else {
        return Ok(LinkedDraftSendCheck::Safe);
    };
    if record.info.state == DraftSyncState::Conflicted {
        return Ok(LinkedDraftSendCheck::BlockedConflict(
            conflict_send_block_message(record.info.conflict.as_ref()),
        ));
    }
    let Some(provider_draft_id) = record.info.provider_draft_id.clone() else {
        return Ok(LinkedDraftSendCheck::Safe);
    };
    let Some(backend) = resolve_draft_sync_backend(state, &draft.account_id) else {
        return Ok(LinkedDraftSendCheck::Indeterminate(
            "Cannot verify linked provider draft before sending because the draft sync provider is unavailable; draft preserved locally".to_string(),
        ));
    };

    let message_id_header = record.message_id_header.as_deref().or(rfc2822_message_id);

    let _provider_guard = state.acquire_provider_operation(&draft.account_id).await;

    match draft_was_sent_remotely_checked(state, &draft.account_id, message_id_header).await {
        Ok(true) => {
            let conflict = DraftConflictSnapshot {
                remote_revision: record.info.provider_draft_revision.clone(),
                remote_deleted: true,
                remote_sent: true,
                detected_at: Utc::now(),
                subject: None,
                to: Vec::new(),
                cc: Vec::new(),
                bcc: Vec::new(),
                body_text: None,
                body_html: None,
                attachment_names: Vec::new(),
            };
            let _ = state
                .store
                .mark_draft_conflicted(&draft.id, None, &conflict)
                .await;
            emit_draft_sync_event(
                state,
                &draft.account_id,
                &draft.id,
                DraftSyncState::Conflicted,
            );
            return Ok(LinkedDraftSendCheck::BlockedConflict(
                conflict_send_block_message(Some(&conflict)),
            ));
        }
        Ok(false) => {}
        Err(error) => {
            return Ok(LinkedDraftSendCheck::Indeterminate(format!(
                "Cannot verify whether linked draft was already sent on another client: {error}; draft preserved locally"
            )));
        }
    }

    let remote_revision = match backend.fetch_draft_revision(&provider_draft_id).await {
        Ok(revision) => revision,
        Err(error) => {
            return Ok(LinkedDraftSendCheck::Indeterminate(format!(
                "Cannot verify linked provider draft {provider_draft_id} before sending: {error}; draft preserved locally"
            )));
        }
    };

    let Some(remote_revision) = remote_revision else {
        let remote_sent =
            draft_was_sent_remotely(state, &draft.account_id, message_id_header).await;
        let conflict = DraftConflictSnapshot {
            remote_revision: None,
            remote_deleted: true,
            remote_sent,
            detected_at: Utc::now(),
            subject: None,
            to: Vec::new(),
            cc: Vec::new(),
            bcc: Vec::new(),
            body_text: None,
            body_html: None,
            attachment_names: Vec::new(),
        };
        let _ = state
            .store
            .mark_draft_conflicted(&draft.id, None, &conflict)
            .await;
        emit_draft_sync_event(
            state,
            &draft.account_id,
            &draft.id,
            DraftSyncState::Conflicted,
        );
        return Ok(LinkedDraftSendCheck::BlockedConflict(
            conflict_send_block_message(Some(&conflict)),
        ));
    };

    if record.info.provider_draft_revision.as_deref() == Some(remote_revision.as_str()) {
        return Ok(LinkedDraftSendCheck::Safe);
    }

    let snapshot = match backend.fetch_draft(&provider_draft_id).await {
        Ok(Some(snapshot)) => snapshot,
        Ok(None) => {
            let remote_sent =
                draft_was_sent_remotely(state, &draft.account_id, message_id_header).await;
            let conflict = DraftConflictSnapshot {
                remote_revision: None,
                remote_deleted: true,
                remote_sent,
                detected_at: Utc::now(),
                subject: None,
                to: Vec::new(),
                cc: Vec::new(),
                bcc: Vec::new(),
                body_text: None,
                body_html: None,
                attachment_names: Vec::new(),
            };
            let _ = state
                .store
                .mark_draft_conflicted(&draft.id, None, &conflict)
                .await;
            emit_draft_sync_event(
                state,
                &draft.account_id,
                &draft.id,
                DraftSyncState::Conflicted,
            );
            return Ok(LinkedDraftSendCheck::BlockedConflict(
                conflict_send_block_message(Some(&conflict)),
            ));
        }
        Err(error) => {
            return Ok(LinkedDraftSendCheck::Indeterminate(format!(
                "Cannot fetch updated provider draft {provider_draft_id} before sending: {error}; draft preserved locally"
            )));
        }
    };

    let default_from = resolve_from_address(state, &draft.account_id, None)
        .await
        .ok();
    let local_hash = match draft_content_fingerprint(draft, default_from.as_ref()).await {
        Ok(hash) => hash,
        Err(error) => {
            return Ok(LinkedDraftSendCheck::Indeterminate(format!(
                "Cannot verify linked draft content before sending: {error}; draft preserved locally"
            )));
        }
    };
    let parsed_remote = match draft_from_server_snapshot(state, draft, &snapshot).await {
        Ok(parsed) => parsed,
        Err(error) => {
            return Ok(LinkedDraftSendCheck::Indeterminate(format!(
                "Cannot parse remote provider draft before sending: {error}; draft preserved locally"
            )));
        }
    };
    let remote_hash = match draft_content_fingerprint(&parsed_remote, default_from.as_ref()).await {
        Ok(hash) => hash,
        Err(error) => {
            return Ok(LinkedDraftSendCheck::Indeterminate(format!(
                "Cannot fingerprint remote provider draft before sending: {error}; draft preserved locally"
            )));
        }
    };
    prune_provider_draft_cache(state, &draft.id, draft).await;

    if remote_hash == local_hash
        || record.synced_content_hash.as_deref() == Some(remote_hash.as_str())
    {
        return Ok(LinkedDraftSendCheck::Safe);
    }

    if let Err(error) = write_conflict_eml(state, &draft.id, &snapshot.raw_rfc822).await {
        return Ok(LinkedDraftSendCheck::Indeterminate(format!(
            "Cannot preserve conflicting remote draft before blocking send: {error}; draft preserved locally"
        )));
    }
    let conflict = match conflict_snapshot_from_raw(&snapshot) {
        Ok(conflict) => conflict,
        Err(error) => {
            return Ok(LinkedDraftSendCheck::Indeterminate(format!(
                "Cannot inspect conflicting remote draft before blocking send: {error}; draft preserved locally"
            )));
        }
    };
    let _ = state
        .store
        .mark_draft_conflicted(&draft.id, Some(snapshot.revision.as_str()), &conflict)
        .await;
    emit_draft_sync_event(
        state,
        &draft.account_id,
        &draft.id,
        DraftSyncState::Conflicted,
    );
    Ok(LinkedDraftSendCheck::BlockedConflict(
        conflict_send_block_message(Some(&conflict)),
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SyncSingleOutcome {
    Skipped,
    Unsupported,
    Synced,
    PulledRemote,
    RemovedLocally,
    Conflicted,
}

async fn apply_reply_thread_if_missing(backend: &DraftSyncBackend, draft: &Draft) -> (Draft, bool) {
    let Some(headers) = draft.reply_headers.as_ref() else {
        return (draft.clone(), false);
    };
    if headers
        .thread_id
        .as_deref()
        .is_some_and(|id| !id.is_empty())
    {
        return (draft.clone(), false);
    }
    let Some(thread_id) = backend.resolve_reply_thread_id(draft).await else {
        return (draft.clone(), false);
    };
    let updated = Draft {
        reply_headers: Some(ReplyHeaders {
            thread_id: Some(thread_id),
            ..headers.clone()
        }),
        ..draft.clone()
    };
    (updated, true)
}

#[allow(clippy::too_many_arguments)]
async fn finalize_upload(
    state: &AppState,
    backend: &DraftSyncBackend,
    draft_id: &DraftId,
    account_id: &AccountId,
    uploaded_local_revision: i64,
    uploaded_hash: &str,
    message_id_header: &str,
    link: ServerDraftLink,
) -> Result<SyncSingleOutcome, String> {
    let current = state
        .store
        .get_draft(draft_id)
        .await
        .map_err(|error| error.to_string())?;
    let Some(current) = current else {
        if let Err(error) = backend.delete_draft(&link.provider_draft_id).await {
            if !matches!(error, MxrError::NotFound(_)) {
                let _ = state
                    .store
                    .enqueue_provider_draft_deletion(
                        account_id,
                        &link.provider_draft_id,
                        Some(message_id_header),
                        "deleted_during_upload",
                    )
                    .await;
            }
        }
        return Ok(SyncSingleOutcome::RemovedLocally);
    };

    let current_status = state
        .store
        .get_draft_status(draft_id)
        .await
        .map_err(|error| error.to_string())?;
    if current_status != Some(DraftStatus::Draft) {
        let _ = state
            .store
            .enqueue_provider_draft_deletion(
                account_id,
                &link.provider_draft_id,
                Some(message_id_header),
                "sent_during_upload",
            )
            .await;
        return Ok(SyncSingleOutcome::Skipped);
    }

    let keep_syncing = current.revision != Some(uploaded_local_revision);
    state
        .store
        .mark_draft_synced(
            draft_id,
            &link.provider_draft_id,
            link.revision.as_deref(),
            uploaded_local_revision,
            uploaded_hash,
            keep_syncing,
        )
        .await
        .map_err(|error| error.to_string())?;

    let final_state = if keep_syncing {
        DraftSyncState::Syncing
    } else {
        DraftSyncState::Synced
    };
    emit_draft_sync_event(state, account_id, draft_id, final_state);
    if keep_syncing {
        state.notify_draft_sync();
    }
    Ok(SyncSingleOutcome::Synced)
}

pub(crate) async fn sync_single_draft_locked(
    state: &AppState,
    draft_id: &DraftId,
    explicit_push: bool,
) -> Result<SyncSingleOutcome, String> {
    if !provider_writes_allowed(state) {
        return Ok(SyncSingleOutcome::Skipped);
    }
    if state
        .store
        .is_restored_draft(draft_id)
        .await
        .map_err(|error| error.to_string())?
    {
        return Ok(SyncSingleOutcome::Skipped);
    }
    let Some(record) = state
        .store
        .get_draft_sync_record(draft_id)
        .await
        .map_err(|error| error.to_string())?
    else {
        return Ok(SyncSingleOutcome::Skipped);
    };
    if record.status != DraftStatus::Draft {
        return Ok(SyncSingleOutcome::Skipped);
    }
    if record.info.state == DraftSyncState::Conflicted {
        if explicit_push {
            return Err(
                "Draft has an unresolved sync conflict; resolve the conflict before pushing"
                    .to_string(),
            );
        }
        return Ok(SyncSingleOutcome::Conflicted);
    }
    let quota_failed_err = (record.info.state == DraftSyncState::Failed)
        .then(|| {
            record
                .info
                .sync_error
                .as_deref()
                .filter(|error| is_permanent_quota_error(error))
        })
        .flatten();
    if let Some(err) = quota_failed_err {
        if record.info.provider_draft_id.is_none() {
            if !explicit_push {
                return Ok(SyncSingleOutcome::Skipped);
            }
            return Err(err.to_string());
        }
    }
    let Some(local) = state
        .store
        .get_draft(draft_id)
        .await
        .map_err(|error| error.to_string())?
    else {
        return Ok(SyncSingleOutcome::Skipped);
    };

    let Some(backend) = resolve_draft_sync_backend(state, &local.account_id) else {
        return Ok(SyncSingleOutcome::Unsupported);
    };

    let from = match resolve_from_address(state, &local.account_id, local.from.as_ref()).await {
        Ok(from) => from,
        Err(error) if local.from.is_some() => resolve_from_address(state, &local.account_id, None)
            .await
            .map_err(|_| error.to_string())?,
        Err(error) => return Err(error.to_string()),
    };
    let message_id_header = ensure_draft_message_id_header(state, &local, &from).await?;
    let resolved_local = super::draft_attachments::resolve(state, &local)
        .await
        .map_err(|error| error.to_string())?;
    let local_hash = draft_content_fingerprint(&resolved_local, Some(&from)).await?;
    let local_revision = local.revision.unwrap_or(1);

    let local_dirty = if record.info.provider_draft_id.is_none() {
        explicit_push
            || matches!(
                record.info.state,
                DraftSyncState::Syncing | DraftSyncState::Failed
            )
    } else if record.info.synced_local_revision == Some(local_revision)
        || record.synced_content_hash.as_deref() == Some(local_hash.as_str())
    {
        false
    } else {
        record.info.synced_local_revision.is_some()
            || matches!(
                record.info.state,
                DraftSyncState::Syncing | DraftSyncState::Failed
            )
            || explicit_push
    };

    let _provider_guard = state.acquire_provider_operation(&local.account_id).await;

    let Some(provider_draft_id) = record.info.provider_draft_id.clone() else {
        if !local_dirty {
            return Ok(SyncSingleOutcome::Skipped);
        }
        let (threaded_draft, thread_resolved) =
            apply_reply_thread_if_missing(&backend, &resolved_local).await;
        let revision_token = uuid::Uuid::now_v7().to_string();
        match backend
            .save_draft(&threaded_draft, &from, &message_id_header, &revision_token)
            .await
        {
            Ok(Some(link)) => {
                if thread_resolved {
                    persist_reply_thread_id(state, &threaded_draft).await;
                }
                return finalize_upload(
                    state,
                    &backend,
                    draft_id,
                    &local.account_id,
                    local_revision,
                    &local_hash,
                    &message_id_header,
                    link,
                )
                .await;
            }
            Ok(None) => {
                let _ = state.store.mark_draft_local_only(draft_id).await;
                return Ok(SyncSingleOutcome::Unsupported);
            }
            Err(error) => {
                let msg = format!("Failed to save draft to provider: {error}");
                let _ = state.store.mark_draft_sync_failed(draft_id, &msg).await;
                emit_draft_sync_event(state, &local.account_id, draft_id, DraftSyncState::Failed);
                return Err(msg);
            }
        }
    };

    let stored_provider_revision = record.info.provider_draft_revision.clone();
    let remote_revision = match backend.fetch_draft_revision(&provider_draft_id).await {
        Ok(rev) => rev,
        Err(error) => {
            let msg = format!("failed to verify provider draft {provider_draft_id}: {error}");
            if local_dirty || explicit_push {
                let _ = state.store.mark_draft_sync_failed(draft_id, &msg).await;
                emit_draft_sync_event(state, &local.account_id, draft_id, DraftSyncState::Failed);
            }
            return Err(msg);
        }
    };

    match remote_revision {
        Some(ref rev) if stored_provider_revision.as_deref() == Some(rev.as_str()) => {
            if quota_failed_err.is_some() && !explicit_push {
                return Ok(SyncSingleOutcome::Skipped);
            }
            if !local_dirty && !explicit_push {
                if record.info.state != DraftSyncState::Synced
                    || record.synced_content_hash.is_none()
                    || record.info.synced_local_revision != Some(local_revision)
                {
                    let _ = state
                        .store
                        .mark_draft_synced(
                            draft_id,
                            &provider_draft_id,
                            Some(rev.as_str()),
                            local_revision,
                            &local_hash,
                            false,
                        )
                        .await;
                    emit_draft_sync_event(
                        state,
                        &local.account_id,
                        draft_id,
                        DraftSyncState::Synced,
                    );
                }
                return Ok(SyncSingleOutcome::Synced);
            }
            push_update_over_linked(
                state,
                &backend,
                draft_id,
                &local,
                &provider_draft_id,
                stored_provider_revision.as_deref(),
                &resolved_local,
                &from,
                local_revision,
                &local_hash,
                &message_id_header,
                explicit_push,
            )
            .await
        }
        Some(ref rev) if stored_provider_revision.is_none() && !local_dirty && !explicit_push => {
            state
                .store
                .mark_draft_synced(
                    draft_id,
                    &provider_draft_id,
                    Some(rev.as_str()),
                    local_revision,
                    &local_hash,
                    false,
                )
                .await
                .map_err(|error| error.to_string())?;
            emit_draft_sync_event(state, &local.account_id, draft_id, DraftSyncState::Synced);
            Ok(SyncSingleOutcome::Synced)
        }
        Some(_) => {
            let snapshot = match backend.fetch_draft(&provider_draft_id).await {
                Ok(Some(snapshot)) => snapshot,
                Ok(None) => {
                    return handle_remote_vanished(
                        state,
                        &backend,
                        draft_id,
                        &local,
                        &resolved_local,
                        &from,
                        local_revision,
                        &local_hash,
                        &message_id_header,
                        local_dirty,
                        explicit_push,
                    )
                    .await;
                }
                Err(error) => {
                    let msg =
                        format!("failed to fetch provider draft {provider_draft_id}: {error}");
                    if local_dirty || explicit_push {
                        let _ = state.store.mark_draft_sync_failed(draft_id, &msg).await;
                        emit_draft_sync_event(
                            state,
                            &local.account_id,
                            draft_id,
                            DraftSyncState::Failed,
                        );
                    }
                    return Err(msg);
                }
            };

            if stored_provider_revision.as_deref() == Some(snapshot.revision.as_str()) {
                if !local_dirty && !explicit_push {
                    return Ok(SyncSingleOutcome::Synced);
                }
                return push_update_over_linked(
                    state,
                    &backend,
                    draft_id,
                    &local,
                    &provider_draft_id,
                    stored_provider_revision.as_deref(),
                    &resolved_local,
                    &from,
                    local_revision,
                    &local_hash,
                    &message_id_header,
                    explicit_push,
                )
                .await;
            }

            let parsed_remote = draft_from_server_snapshot(state, &local, &snapshot).await?;
            let remote_hash = draft_content_fingerprint(&parsed_remote, Some(&from)).await?;

            if record.synced_content_hash.as_deref() == Some(remote_hash.as_str()) {
                prune_provider_draft_cache(state, draft_id, &local).await;
                if local_dirty || explicit_push {
                    return push_update_over_linked(
                        state,
                        &backend,
                        draft_id,
                        &local,
                        &provider_draft_id,
                        Some(snapshot.revision.as_str()),
                        &resolved_local,
                        &from,
                        local_revision,
                        &local_hash,
                        &message_id_header,
                        explicit_push,
                    )
                    .await;
                }
                state
                    .store
                    .mark_draft_synced(
                        draft_id,
                        &provider_draft_id,
                        Some(snapshot.revision.as_str()),
                        local_revision,
                        &local_hash,
                        false,
                    )
                    .await
                    .map_err(|error| error.to_string())?;
                emit_draft_sync_event(state, &local.account_id, draft_id, DraftSyncState::Synced);
                return Ok(SyncSingleOutcome::Synced);
            }

            if remote_hash == local_hash {
                prune_provider_draft_cache(state, draft_id, &local).await;
                state
                    .store
                    .mark_draft_synced(
                        draft_id,
                        &provider_draft_id,
                        Some(snapshot.revision.as_str()),
                        local_revision,
                        &local_hash,
                        false,
                    )
                    .await
                    .map_err(|error| error.to_string())?;
                emit_draft_sync_event(state, &local.account_id, draft_id, DraftSyncState::Synced);
                return Ok(SyncSingleOutcome::Synced);
            }

            if !local_dirty {
                if !state
                    .store
                    .update_draft(&parsed_remote)
                    .await
                    .map_err(|error| error.to_string())?
                {
                    return Err(format!("linked local draft {draft_id} is not editable"));
                }
                let updated_rev = local_revision + 1;
                state
                    .store
                    .mark_draft_synced(
                        draft_id,
                        &provider_draft_id,
                        Some(snapshot.revision.as_str()),
                        updated_rev,
                        &remote_hash,
                        false,
                    )
                    .await
                    .map_err(|error| error.to_string())?;
                prune_provider_draft_cache(state, draft_id, &parsed_remote).await;
                emit_draft_sync_event(state, &local.account_id, draft_id, DraftSyncState::Synced);
                tracing::info!(
                    %draft_id,
                    provider_draft_id,
                    revision = snapshot.revision,
                    "Pulled provider-side draft edit into local draft"
                );
                return Ok(SyncSingleOutcome::PulledRemote);
            }

            prune_provider_draft_cache(state, draft_id, &local).await;
            write_conflict_eml(state, draft_id, &snapshot.raw_rfc822).await?;
            let conflict = conflict_snapshot_from_raw(&snapshot)?;
            state
                .store
                .mark_draft_conflicted(draft_id, Some(snapshot.revision.as_str()), &conflict)
                .await
                .map_err(|error| error.to_string())?;
            emit_draft_sync_event(
                state,
                &local.account_id,
                draft_id,
                DraftSyncState::Conflicted,
            );
            tracing::warn!(
                %draft_id,
                provider_draft_id,
                remote_revision = snapshot.revision,
                "Detected concurrent local and remote draft edit; marked conflicted"
            );
            if explicit_push {
                return Err(
                    "Draft changed remotely since last sync; resolve the conflict before pushing"
                        .to_string(),
                );
            }
            Ok(SyncSingleOutcome::Conflicted)
        }
        None => {
            handle_remote_vanished(
                state,
                &backend,
                draft_id,
                &local,
                &resolved_local,
                &from,
                local_revision,
                &local_hash,
                &message_id_header,
                local_dirty,
                explicit_push,
            )
            .await
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn push_update_over_linked(
    state: &AppState,
    backend: &DraftSyncBackend,
    draft_id: &DraftId,
    local: &Draft,
    provider_draft_id: &str,
    previous_revision: Option<&str>,
    resolved_local: &Draft,
    from: &Address,
    local_revision: i64,
    local_hash: &str,
    message_id_header: &str,
    explicit_push: bool,
) -> Result<SyncSingleOutcome, String> {
    let account_id = &local.account_id;
    let (threaded_draft, thread_resolved) =
        apply_reply_thread_if_missing(backend, resolved_local).await;
    let revision_token = uuid::Uuid::now_v7().to_string();
    match backend
        .update_draft(
            provider_draft_id,
            previous_revision,
            &threaded_draft,
            from,
            message_id_header,
            &revision_token,
        )
        .await
    {
        Ok(link) => {
            if thread_resolved {
                persist_reply_thread_id(state, &threaded_draft).await;
            }
            finalize_upload(
                state,
                backend,
                draft_id,
                account_id,
                local_revision,
                local_hash,
                message_id_header,
                link,
            )
            .await
        }
        Err(MxrError::Conflict(_)) => match backend.fetch_draft(provider_draft_id).await {
            Ok(Some(snapshot)) => {
                write_conflict_eml(state, draft_id, &snapshot.raw_rfc822).await?;
                let conflict = conflict_snapshot_from_raw(&snapshot)?;
                state
                    .store
                    .mark_draft_conflicted(draft_id, Some(snapshot.revision.as_str()), &conflict)
                    .await
                    .map_err(|error| error.to_string())?;
                emit_draft_sync_event(state, account_id, draft_id, DraftSyncState::Conflicted);
                if explicit_push {
                    return Err(
                        "Draft changed remotely during update; resolve the conflict before pushing"
                            .to_string(),
                    );
                }
                Ok(SyncSingleOutcome::Conflicted)
            }
            Ok(None) => {
                handle_remote_vanished(
                    state,
                    backend,
                    draft_id,
                    local,
                    resolved_local,
                    from,
                    local_revision,
                    local_hash,
                    message_id_header,
                    true,
                    explicit_push,
                )
                .await
            }
            Err(error) => {
                let msg = format!("Failed to fetch conflicting remote draft: {error}");
                let _ = state.store.mark_draft_sync_failed(draft_id, &msg).await;
                emit_draft_sync_event(state, account_id, draft_id, DraftSyncState::Failed);
                Err(msg)
            }
        },
        Err(MxrError::NotFound(_)) => {
            handle_remote_vanished(
                state,
                backend,
                draft_id,
                local,
                resolved_local,
                from,
                local_revision,
                local_hash,
                message_id_header,
                true,
                explicit_push,
            )
            .await
        }
        Err(error) => {
            let msg = format!("Failed to update linked provider draft: {error}");
            let _ = state.store.mark_draft_sync_failed(draft_id, &msg).await;
            emit_draft_sync_event(state, account_id, draft_id, DraftSyncState::Failed);
            Err(msg)
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn handle_remote_vanished(
    state: &AppState,
    _backend: &DraftSyncBackend,
    draft_id: &DraftId,
    local: &Draft,
    _resolved_local: &Draft,
    _from: &Address,
    local_revision: i64,
    _local_hash: &str,
    message_id_header: &str,
    local_dirty: bool,
    explicit_push: bool,
) -> Result<SyncSingleOutcome, String> {
    let remote_sent =
        draft_was_sent_remotely(state, &local.account_id, Some(message_id_header)).await;

    if !local_dirty && !explicit_push {
        let deleted = state
            .store
            .delete_draft_at_revision(draft_id, local_revision)
            .await
            .map_err(|error| error.to_string())?;
        if !deleted {
            return Ok(SyncSingleOutcome::Skipped);
        }
        remove_provider_draft_cache(state, draft_id).await;
        emit_draft_sync_event(
            state,
            &local.account_id,
            draft_id,
            DraftSyncState::LocalOnly,
        );
        tracing::info!(
            %draft_id,
            remote_sent,
            "Removed local draft after provider-side deletion or send"
        );
        return Ok(SyncSingleOutcome::RemovedLocally);
    }

    let conflict = DraftConflictSnapshot {
        remote_revision: None,
        remote_deleted: true,
        remote_sent,
        detected_at: Utc::now(),
        subject: None,
        to: Vec::new(),
        cc: Vec::new(),
        bcc: Vec::new(),
        body_text: None,
        body_html: None,
        attachment_names: Vec::new(),
    };
    state
        .store
        .mark_draft_conflicted(draft_id, None, &conflict)
        .await
        .map_err(|error| error.to_string())?;
    emit_draft_sync_event(
        state,
        &local.account_id,
        draft_id,
        DraftSyncState::Conflicted,
    );
    if explicit_push {
        return Err(
            "Linked provider draft was deleted or sent on another client; resolve the conflict first"
                .to_string(),
        );
    }
    Ok(SyncSingleOutcome::Conflicted)
}

pub(crate) async fn drain_pending_provider_draft_deletions(
    state: &AppState,
    account_id: Option<&AccountId>,
) -> Result<u32, String> {
    if !provider_writes_allowed(state) {
        return Ok(0);
    }
    let pending = state
        .store
        .list_pending_provider_draft_deletions(account_id)
        .await
        .map_err(|error| error.to_string())?;
    let mut deleted = 0;
    for item in pending {
        let Some(backend) = resolve_draft_sync_backend(state, &item.account_id) else {
            match state.store.get_account(&item.account_id).await {
                Ok(None) => {
                    let _ = state
                        .store
                        .remove_pending_provider_draft_deletion(&item.id)
                        .await;
                }
                Ok(Some(_)) => {
                    let _ = state
                        .store
                        .record_pending_provider_draft_deletion_error(
                            &item.id,
                            "provider draft backend currently unavailable",
                        )
                        .await;
                }
                Err(error) => {
                    tracing::warn!(
                        deletion_id = %item.id,
                        %error,
                        "failed to verify account for pending draft deletion"
                    );
                }
            }
            continue;
        };
        let _provider_guard = state.acquire_provider_operation(&item.account_id).await;
        match backend.delete_draft(&item.provider_draft_id).await {
            Ok(()) | Err(MxrError::NotFound(_)) => {
                let _ = state
                    .store
                    .remove_pending_provider_draft_deletion(&item.id)
                    .await;
                deleted += 1;
            }
            Err(error) => {
                let err = error.to_string();
                let _ = state
                    .store
                    .record_pending_provider_draft_deletion_error(&item.id, &err)
                    .await;
                tracing::warn!(
                    deletion_id = %item.id,
                    provider_draft_id = %item.provider_draft_id,
                    %error,
                    "pending provider draft deletion failed; will retry"
                );
            }
        }
    }
    Ok(deleted)
}

pub(crate) async fn reconcile_provider_drafts(
    state: &AppState,
    account_id: &AccountId,
) -> Result<u32, String> {
    if !provider_writes_allowed(state) {
        return Ok(0);
    }
    let _ = drain_pending_provider_draft_deletions(state, Some(account_id)).await?;
    let records = state
        .store
        .list_drafts_for_reconcile(account_id)
        .await
        .map_err(|error| error.to_string())?;
    if records.is_empty() {
        return Ok(0);
    }
    if resolve_draft_sync_backend(state, account_id).is_none() {
        return Ok(0);
    }

    let mut removed = 0;
    let mut first_error: Option<String> = None;
    for record in records {
        if record.info.provider_draft_id.is_none()
            && record.info.state == DraftSyncState::Failed
            && record
                .info
                .sync_error
                .as_deref()
                .is_some_and(is_permanent_quota_error)
        {
            continue;
        }
        let _draft_guard = state.acquire_draft_operation(&record.info.draft_id).await;
        match sync_single_draft_locked(state, &record.info.draft_id, false).await {
            Ok(SyncSingleOutcome::RemovedLocally) => removed += 1,
            Ok(_) => {}
            Err(error) => {
                tracing::warn!(
                    draft_id = %record.info.draft_id,
                    %error,
                    "draft reconciliation step failed"
                );
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
        }
    }
    if let Some(error) = first_error {
        return Err(error);
    }
    Ok(removed)
}

pub(crate) async fn process_pending_draft_sync(
    state: &AppState,
    include_failed: bool,
) -> Result<u32, String> {
    if !provider_writes_allowed(state) {
        return Ok(0);
    }
    let mut processed = drain_pending_provider_draft_deletions(state, None).await?;
    let pending = state
        .store
        .list_pending_draft_uploads(None, include_failed)
        .await
        .map_err(|error| error.to_string())?;
    for record in pending {
        if record.info.state == DraftSyncState::Failed
            && record
                .info
                .sync_error
                .as_deref()
                .is_some_and(is_permanent_quota_error)
        {
            continue;
        }
        let _draft_guard = state.acquire_draft_operation(&record.info.draft_id).await;
        match sync_single_draft_locked(state, &record.info.draft_id, false).await {
            Ok(SyncSingleOutcome::Skipped | SyncSingleOutcome::Unsupported) => {}
            Ok(_) => processed += 1,
            Err(error) => {
                tracing::warn!(
                    draft_id = %record.info.draft_id,
                    %error,
                    "background draft sync failed; preserved locally for retry"
                );
            }
        }
    }
    Ok(processed)
}

pub(super) async fn list_draft_sync_statuses(
    state: &AppState,
    account_id: Option<&AccountId>,
) -> HandlerResult {
    let statuses = state.store.list_draft_sync_infos(account_id).await?;
    Ok(ResponseData::DraftSyncStatuses { statuses })
}

pub(super) async fn get_draft_sync_status(state: &AppState, draft_id: &DraftId) -> HandlerResult {
    let status = state
        .store
        .get_draft_sync_info(draft_id)
        .await?
        .ok_or_else(|| MxrError::NotFound(format!("Draft not found: {draft_id}")))?;
    Ok(ResponseData::DraftSyncStatus { status })
}

pub(super) async fn retry_draft_sync(state: &AppState, draft_id: &DraftId) -> HandlerResult {
    let _draft_guard = state.acquire_draft_operation(draft_id).await;
    let record = state
        .store
        .get_draft_sync_record(draft_id)
        .await?
        .ok_or_else(|| MxrError::NotFound(format!("Draft not found: {draft_id}")))?;
    if record.status != DraftStatus::Draft {
        return Err("Draft is sending or has been sent and cannot be synced".into());
    }
    if record.info.state == DraftSyncState::Conflicted {
        return Err("Draft has an unresolved sync conflict; resolve it before retrying".into());
    }
    state.store.mark_draft_syncing(draft_id).await?;
    match sync_single_draft_locked(state, draft_id, true).await {
        Ok(SyncSingleOutcome::Unsupported) => {
            if record.info.provider_draft_id.is_some() {
                state
                    .store
                    .mark_draft_sync_failed(
                        draft_id,
                        "Account does not support provider draft sync",
                    )
                    .await?;
                emit_draft_sync_event(
                    state,
                    &record.info.account_id,
                    draft_id,
                    DraftSyncState::Failed,
                );
            } else {
                state.store.mark_draft_local_only(draft_id).await?;
                emit_draft_sync_event(
                    state,
                    &record.info.account_id,
                    draft_id,
                    DraftSyncState::LocalOnly,
                );
            }
            Err("Account does not support provider draft sync".into())
        }
        Ok(_) => get_draft_sync_status(state, draft_id).await,
        Err(error) => Err(error.into()),
    }
}

pub(super) async fn resolve_draft_conflict(
    state: &AppState,
    draft_id: &DraftId,
    resolution: DraftConflictResolution,
    expected_revision: Option<i64>,
) -> HandlerResult {
    let _draft_guard = state.acquire_draft_operation(draft_id).await;
    let local = checked_draft(state, draft_id, expected_revision).await?;
    let record = state
        .store
        .get_draft_sync_record(draft_id)
        .await?
        .ok_or_else(|| MxrError::NotFound(format!("Draft not found: {draft_id}")))?;
    if record.info.state != DraftSyncState::Conflicted {
        return Err("Draft is not in a conflicted sync state".into());
    }
    let conflict = record
        .info
        .conflict
        .clone()
        .ok_or_else(|| "Draft conflict metadata is missing".to_string())?;

    match resolution {
        DraftConflictResolution::KeepLocal => {
            if conflict.remote_deleted || conflict.remote_sent {
                let from =
                    resolve_from_address(state, &local.account_id, local.from.as_ref()).await?;
                let fresh_msg_id = mxr_outbound::email::generate_message_id(&from);
                state
                    .store
                    .set_draft_message_id_header(draft_id, &fresh_msg_id)
                    .await?;
            }
            let clear_link = conflict.remote_deleted || conflict.remote_sent;
            state
                .store
                .clear_draft_conflict(
                    draft_id,
                    DraftSyncState::Syncing,
                    conflict.remote_revision.as_deref(),
                    clear_link,
                )
                .await?;
            remove_conflict_eml(state, draft_id).await;
            emit_draft_sync_event(state, &local.account_id, draft_id, DraftSyncState::Syncing);
            let _ = sync_single_draft_locked(state, draft_id, false).await;
            get_draft(state, draft_id).await
        }
        DraftConflictResolution::KeepRemote => {
            if conflict.remote_deleted {
                if !state
                    .store
                    .delete_draft_at_revision(draft_id, local.revision.unwrap_or(0))
                    .await?
                {
                    return Err(HandlerError::DraftConflict {
                        expected: expected_revision,
                        current: state
                            .store
                            .get_draft(draft_id)
                            .await?
                            .and_then(|draft| draft.revision),
                    });
                }
                remove_provider_draft_cache(state, draft_id).await;
                emit_draft_sync_event(
                    state,
                    &local.account_id,
                    draft_id,
                    DraftSyncState::LocalOnly,
                );
                return Ok(ResponseData::Ack);
            }

            let conflict_path = conflict_eml_path(state, draft_id);
            let snapshot = if let Ok(raw_rfc822) = tokio::fs::read(&conflict_path).await {
                ServerDraftSnapshot {
                    revision: conflict
                        .remote_revision
                        .clone()
                        .unwrap_or_else(|| "resolved".to_string()),
                    raw_rfc822,
                }
            } else {
                let pid = record.info.provider_draft_id.as_deref().ok_or_else(|| {
                    "Provider draft link missing for conflict resolution".to_string()
                })?;
                let backend = resolve_draft_sync_backend(state, &local.account_id)
                    .ok_or_else(|| "No provider draft backend configured".to_string())?;
                backend
                    .fetch_draft(pid)
                    .await?
                    .ok_or_else(|| "Remote draft no longer exists".to_string())?
            };

            let adopted = draft_from_server_snapshot(state, &local, &snapshot)
                .await
                .map_err(HandlerError::Message)?;
            let adopted = materialize_text_alternative(&adopted).into_owned();
            let default_from = resolve_from_address(state, &local.account_id, None)
                .await
                .ok();
            let adopted_hash = draft_content_fingerprint(&adopted, default_from.as_ref())
                .await
                .map_err(HandlerError::Message)?;
            if !state.store.update_draft(&adopted).await? {
                return Err(HandlerError::DraftConflict {
                    expected: expected_revision,
                    current: state
                        .store
                        .get_draft(draft_id)
                        .await?
                        .and_then(|draft| draft.revision),
                });
            }
            let new_local_rev = local.revision.unwrap_or(1) + 1;
            let pid = record.info.provider_draft_id.as_deref().unwrap_or_default();
            state
                .store
                .mark_draft_synced(
                    draft_id,
                    pid,
                    Some(snapshot.revision.as_str()),
                    new_local_rev,
                    &adopted_hash,
                    false,
                )
                .await?;
            remove_conflict_eml(state, draft_id).await;
            prune_provider_draft_cache(state, draft_id, &adopted).await;
            emit_draft_sync_event(state, &local.account_id, draft_id, DraftSyncState::Synced);
            get_draft(state, draft_id).await
        }
    }
}
