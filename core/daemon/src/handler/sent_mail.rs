use crate::state::AppState;
use mxr_core::types::{
    Address, Draft, Envelope, MessageBody, MessageDirection, MessageFlags, MessageMetadata,
    SendReceipt, UnsubscribeMethod,
};

pub(super) async fn clear_reply_later_for_reply_parent(state: &AppState, draft: &Draft) {
    let Some(reply_headers) = draft.reply_headers.as_ref() else {
        return;
    };
    let parent = match state
        .store
        .list_envelopes_by_message_id_header(&draft.account_id, &reply_headers.in_reply_to)
        .await
    {
        Ok(mut envelopes) => envelopes.pop(),
        Err(error) => {
            tracing::warn!(%error, "failed to resolve reply parent for reply-later clear");
            return;
        }
    };
    let Some(parent) = parent else {
        return;
    };
    if let Err(error) = state
        .store
        .clear_reply_later(&parent.id, chrono::Utc::now())
        .await
    {
        tracing::warn!(
            message_id = %parent.id,
            error = %error,
            "failed to clear reply-later flag after reply send"
        );
    }
}

async fn append_sent_to_server(
    state: &AppState,
    draft: &Draft,
    from: &Address,
    receipt: &SendReceipt,
) -> Result<Option<String>, String> {
    let provider = state.get_provider(Some(&draft.account_id))?;
    let attachments = mxr_outbound::attachments::load_attachment_paths_async(&draft.attachments)
        .await
        .map_err(|error| format!("failed to load attachments for Sent APPEND: {error}"))?;
    let inline_assets = mxr_outbound::attachments::load_inline_assets_async(&draft.inline_assets)
        .await
        .map_err(|error| format!("failed to load inline assets for Sent APPEND: {error}"))?;
    let message = mxr_outbound::email::build_message_with_id_and_parts(
        draft,
        from,
        false,
        &attachments,
        &inline_assets,
        &receipt.rfc2822_message_id,
    )
    .map_err(|error| format!("failed to render message for Sent APPEND: {error}"))?;
    provider
        .append_sent(&message.formatted(), receipt.sent_at)
        .await
        .map_err(|error| error.to_string())
}

fn sent_body_parts(draft: &Draft) -> (String, Option<String>) {
    let sent = mxr_outbound::render::render_draft(draft);
    match &draft.content {
        mxr_core::types::DraftContent::Markdown { .. } => {
            let plain = mxr_outbound::html::generate_text_alternative(&sent.html);
            let plain = plain.trim().to_string();
            let plain = if plain.is_empty() { sent.plain } else { plain };
            (plain, Some(sent.html))
        }
        mxr_core::types::DraftContent::Html { .. } => (sent.plain, Some(sent.html)),
    }
}

pub(super) async fn ingest_sent_message(
    state: &AppState,
    draft: &Draft,
    from: &Address,
    receipt: &SendReceipt,
    file_on_server: bool,
) -> Result<mxr_core::MessageId, String> {
    let (provider_namespace, mut provider_id_value, mut sent_label_provider_ids): (
        &str,
        String,
        Vec<String>,
    ) = if let Some(provider_msg_id) = receipt.provider_message_id.as_deref() {
        let account = state
            .store
            .get_account(&draft.account_id)
            .await
            .map_err(|error| error.to_string())?;
        let is_jmap = account.as_ref().is_some_and(|acct| {
            acct.send_backend
                .as_ref()
                .is_some_and(|backend| backend.provider_kind == mxr_core::ProviderKind::Jmap)
                || acct
                    .sync_backend
                    .as_ref()
                    .is_some_and(|backend| backend.provider_kind == mxr_core::ProviderKind::Jmap)
        });
        if is_jmap {
            let sent_label = state
                .store
                .list_labels_by_account(&draft.account_id)
                .await
                .map_err(|error| error.to_string())?
                .into_iter()
                .find(|label| label.role == Some(mxr_core::Role::Sent))
                .map_or_else(|| "Sent".to_string(), |label| label.provider_id);
            ("jmap", provider_msg_id.to_string(), vec![sent_label])
        } else {
            (
                "gmail",
                provider_msg_id.to_string(),
                vec!["SENT".to_string()],
            )
        }
    } else {
        let appended = if file_on_server {
            append_sent_to_server(state, draft, from, receipt).await
        } else {
            Ok(None)
        };
        match appended {
            Ok(Some(mailbox_uid)) => {
                let sent_folder = mailbox_uid
                    .rsplit_once(':')
                    .map_or_else(|| "SENT".to_string(), |(mailbox, _)| mailbox.to_string());
                ("imap", mailbox_uid, vec![sent_folder])
            }
            Ok(None) => {
                let imap = state
                    .store
                    .get_account(&draft.account_id)
                    .await
                    .map_err(|error| error.to_string())?
                    .and_then(|account| account.sync_backend)
                    .is_some_and(|backend| backend.provider_kind == mxr_core::ProviderKind::Imap);
                (
                    if imap { "imap" } else { "smtp-local" },
                    receipt.rfc2822_message_id.clone(),
                    vec!["SENT".to_string()],
                )
            }
            Err(error) => {
                tracing::warn!(
                    %error,
                    "failed to APPEND sent message to the server Sent folder; keeping a local-only copy"
                );
                (
                    "smtp-local",
                    receipt.rfc2822_message_id.clone(),
                    vec!["SENT".to_string()],
                )
            }
        }
    };
    let derived_id = if provider_namespace == "imap" {
        mxr_provider_imap::parse::derive_imap_message_id(
            &draft.account_id,
            &provider_id_value,
            None,
            Some(&receipt.rfc2822_message_id),
        )
    } else {
        mxr_core::MessageId::from_scoped_provider_id(
            &draft.account_id,
            provider_namespace,
            &provider_id_value,
        )
    };

    if provider_namespace == "imap" && provider_id_value == receipt.rfc2822_message_id {
        if let Some(stored) = state
            .store
            .get_envelope(&derived_id)
            .await
            .map_err(|error| error.to_string())?
        {
            if let Ok((folder, _)) =
                mxr_provider_imap::folders::parse_provider_id(&stored.provider_id)
            {
                provider_id_value = stored.provider_id;
                sent_label_provider_ids = vec![folder];
            }
        }
    }

    let (sent_text, sent_html) = sent_body_parts(draft);

    let snippet: String = sent_text
        .chars()
        .filter(|c| !c.is_control())
        .take(200)
        .collect();

    let mut envelope = Envelope {
        id: derived_id,
        account_id: draft.account_id.clone(),
        provider_id: provider_id_value,
        thread_id: reply_parent_thread_id(state, draft)
            .await
            .unwrap_or_default(),
        message_id_header: Some(receipt.rfc2822_message_id.clone()),
        in_reply_to: draft.reply_headers.as_ref().map(|h| h.in_reply_to.clone()),
        references: draft
            .reply_headers
            .as_ref()
            .map(|h| h.references.clone())
            .unwrap_or_default(),
        from: from.clone(),
        to: draft.to.clone(),
        cc: draft.cc.clone(),
        bcc: draft.bcc.clone(),
        subject: draft.subject.clone(),
        date: receipt.sent_at,
        flags: MessageFlags::SENT | MessageFlags::READ,
        snippet: snippet.clone(),
        has_attachments: !draft.attachments.is_empty()
            || (draft.intent == mxr_core::DraftIntent::Forward && !draft.inline_assets.is_empty()),
        size_bytes: draft.content.byte_len() as u64,
        unsubscribe: UnsubscribeMethod::None,
        link_count: 0,
        body_word_count: 0,
        label_provider_ids: sent_label_provider_ids,
        keywords: std::collections::BTreeSet::new(),
    };
    let thread_id = envelope.thread_id.clone();

    let stored_id = state
        .store
        .upsert_envelope_with_direction(&envelope, MessageDirection::Outbound)
        .await
        .map_err(|e| e.to_string())?;
    envelope.id = stored_id.clone();

    let body = MessageBody {
        message_id: stored_id.clone(),
        text_plain: Some(sent_text),
        text_html: sent_html,
        attachments: if draft.intent == mxr_core::DraftIntent::Forward {
            super::forward::sent_attachments(state, draft, &stored_id).await?
        } else {
            Vec::new()
        },
        fetched_at: receipt.sent_at,
        metadata: MessageMetadata::default(),
    };
    state
        .store
        .insert_body(&body)
        .await
        .map_err(|e| e.to_string())?;

    let sent_label_ids = state
        .store
        .find_labels_by_provider_ids(&draft.account_id, &envelope.label_provider_ids)
        .await
        .map_err(|error| error.to_string())?;
    if !sent_label_ids.is_empty() {
        state
            .store
            .set_message_labels(&stored_id, &sent_label_ids, mxr_core::EventSource::User)
            .await
            .map_err(|error| error.to_string())?;
    } else {
        envelope.label_provider_ids = state
            .store
            .get_envelope(&stored_id)
            .await
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "Sent message disappeared before indexing".to_string())?
            .label_provider_ids;
    }

    let mut search_entries = vec![mxr_search::SearchIndexEntry {
        envelope: envelope.clone(),
        body: Some(body),
        reply_later: false,
    }];
    let native_threading = state
        .sync_provider_for_account(&draft.account_id)
        .is_some_and(|provider| provider.capabilities().sync.native_threading);
    let mut cleared_reindex = Vec::new();
    let mut read_marks = Vec::new();
    match state
        .store
        .sync_answered_flags_for_batch(
            &draft.account_id,
            std::slice::from_ref(&envelope),
            native_threading,
        )
        .await
    {
        Ok(answered_ids) => {
            match state.store.search_reindex_marks(&answered_ids).await {
                Ok(marks) => read_marks = marks,
                Err(error) => {
                    tracing::warn!(%error, "failed to read reindex marks; leaving them pending");
                }
            }
            for answered_id in answered_ids {
                if answered_id == stored_id {
                    match state.store.get_envelope(&stored_id).await {
                        Ok(Some(refreshed)) => {
                            search_entries[0].envelope = refreshed;
                            cleared_reindex.push(stored_id.clone());
                        }
                        Ok(None) => {}
                        Err(error) => {
                            tracing::warn!(
                                message_id = %stored_id,
                                error = %error,
                                "failed to reload sent envelope after ANSWERED sync"
                            );
                        }
                    }
                    continue;
                }
                let parent_env = match state.store.get_envelope(&answered_id).await {
                    Ok(Some(parent_env)) => parent_env,
                    Ok(None) => continue,
                    Err(error) => {
                        tracing::warn!(
                            message_id = %answered_id,
                            error = %error,
                            "failed to reload answered parent envelope for search reindex"
                        );
                        continue;
                    }
                };
                let parent_body = match state.store.get_body(&answered_id).await {
                    Ok(parent_body) => parent_body,
                    Err(error) => {
                        tracing::warn!(
                            message_id = %answered_id,
                            error = %error,
                            "failed to reload answered parent body for search reindex; leaving pending"
                        );
                        continue;
                    }
                };
                let reply_later = match state.store.is_reply_later(&answered_id).await {
                    Ok(reply_later) => reply_later,
                    Err(error) => {
                        tracing::warn!(
                            message_id = %answered_id,
                            error = %error,
                            "failed to load reply_later flag for answered parent; leaving pending"
                        );
                        continue;
                    }
                };
                search_entries.push(mxr_search::SearchIndexEntry {
                    envelope: parent_env,
                    body: parent_body,
                    reply_later,
                });
                cleared_reindex.push(answered_id);
            }
        }
        Err(error) => {
            tracing::warn!(
                message_id = %stored_id,
                error = %error,
                "failed to sync ANSWERED flags after sent message ingest"
            );
        }
    }

    state
        .search
        .apply_batch(mxr_search::SearchUpdateBatch {
            entries: search_entries,
            removed_message_ids: Vec::new(),
        })
        .await
        .map_err(|e| e.to_string())?;

    read_marks.retain(|mark| cleared_reindex.contains(&mark.message_id));
    if let Err(error) = state.store.clear_search_reindex_pending(&read_marks).await {
        tracing::warn!(
            error = %error,
            count = read_marks.len(),
            "failed to clear search_reindex_pending after sent message ingest"
        );
    }

    if state.config_snapshot().llm.enabled {
        let summary_store = state.store.clone();
        let summary_llm = state.llm.clone();
        let allow_cloud_relationship_data =
            state.config_snapshot().llm.allow_cloud_relationship_data;
        let summary_thread_id = thread_id.clone();
        tokio::spawn(async move {
            if let Err(error) = crate::handler::summarize::summarize_thread_cached(
                summary_store,
                summary_llm,
                allow_cloud_relationship_data,
                &summary_thread_id,
            )
            .await
            {
                tracing::warn!(%summary_thread_id, error = %error, "post-send summary refresh failed");
            }
        });
    }

    Ok(stored_id)
}

pub(super) async fn reply_parent_thread_id(
    state: &AppState,
    draft: &Draft,
) -> Option<mxr_core::ThreadId> {
    let in_reply_to = draft.reply_headers.as_ref()?.in_reply_to.as_str();
    state
        .store
        .list_envelopes_by_message_id_header(&draft.account_id, in_reply_to)
        .await
        .ok()?
        .into_iter()
        .next()
        .map(|envelope| envelope.thread_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sent_body_parts_strips_markdown_signs_from_plain_copy_and_keeps_html() {
        let draft = Draft {
            revision: None,
            id: mxr_core::DraftId::new(),
            account_id: mxr_core::AccountId::new(),
            from: None,
            intent: mxr_core::DraftIntent::New,
            reply_headers: None,
            to: vec![],
            cc: vec![],
            bcc: vec![],
            subject: "Hi".into(),
            content: mxr_core::DraftContent::markdown("Hi **Pat**, see *this*."),
            attachments: vec![],
            managed_attachments: None,
            inline_assets: vec![],
            inline_calendar_reply: None,
            created_at: chrono::DateTime::UNIX_EPOCH,
            updated_at: chrono::DateTime::UNIX_EPOCH,
        };
        let (plain, html) = sent_body_parts(&draft);
        assert!(
            !plain.contains("**"),
            "plain text must not show markdown signs: {plain}"
        );
        assert!(plain.contains("Hi Pat, see this."), "{plain}");
        let html = html.expect("markdown sent copy should store rendered html");
        assert!(html.contains("<strong>Pat</strong>"), "{html}");
        assert!(html.contains("<em>this</em>"), "{html}");
    }
}
