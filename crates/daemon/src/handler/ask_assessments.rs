use super::HandlerError;
use crate::state::AppState;
use mxr_core::asks::{AskAssessment, ASKS_POLICY_VERSION};
use mxr_core::{AccountId, Envelope, ThreadId};
use mxr_store::DeskMessage;
use mxr_todo::asks::{assess, AskInput, Predecessor};
use std::collections::HashMap;
use std::sync::Arc;

pub(super) async fn promise_source(
    state: &AppState,
    envelope: &Envelope,
) -> Result<Option<AskAssessment>, HandlerError> {
    let _config = state.assessment_config_gate.read().await;
    let account = &envelope.account_id;
    let threads = std::slice::from_ref(&envelope.thread_id);
    let ids = std::slice::from_ref(&envelope.id);
    for _ in 0..3 {
        let revision = state
            .store
            .assessment_thread_revisions(account, threads)
            .await?;
        let mut stored = state.store.asks_for_messages(account, ids).await?;
        let answer = if let Some(answer) = stored.remove(&envelope.id) {
            Some(answer)
        } else {
            let messages = state
                .store
                .desk_messages_in_threads(account, threads)
                .await?;
            let senders =
                super::sender_context::Senders::load_raw(state, account, &messages).await?;
            let own = super::sender_context::self_matcher(state, account).await?;
            let prepared = prepare(state, account, &messages, &senders, &own).await?;
            state
                .store
                .asks_for_messages(account, ids)
                .await?
                .remove(&envelope.id)
                .or_else(|| {
                    prepared
                        .into_iter()
                        .find(|answer| answer.message_id == envelope.id)
                })
        };
        if revision
            == state
                .store
                .assessment_thread_revisions(account, threads)
                .await?
        {
            return Ok(answer);
        }
    }
    Err("The promise source changed while reading it. Try recording it again.".into())
}

pub(super) async fn prepare(
    state: &AppState,
    account: &AccountId,
    messages: &[DeskMessage],
    senders: &super::sender_context::Senders,
    is_owner: &(dyn Fn(&str) -> bool + Sync),
) -> Result<Vec<AskAssessment>, HandlerError> {
    let timezone =
        mxr_store::AsksTimezone::resolve().map_err(|e| HandlerError::from(e.to_string()))?;
    let context_token = timezone.token().to_string();
    let ids: Vec<_> = messages.iter().map(|m| m.id.clone()).collect();
    let stored = state
        .store
        .ask_freshness_for_messages(account, &ids)
        .await?;
    let trusted_services = state
        .config_snapshot()
        .todo
        .trusted_authentication_services
        .get(&account.as_str())
        .cloned()
        .unwrap_or_default();
    let trusted_services = mxr_store::Store::normalized_receiver_services(&trusted_services);
    let envelopes = state.store.list_envelopes_by_ids(&ids).await?;
    let envelopes: HashMap<_, _> = envelopes.iter().map(|e| (&e.id, e)).collect();
    let owner_addresses: Vec<_> = state
        .owned_addresses(account)
        .await?
        .iter()
        .map(str::to_string)
        .collect();
    let mut answers: Vec<AskAssessment> = Vec::new();
    let mut grouped: HashMap<&ThreadId, Vec<&DeskMessage>> = HashMap::new();
    for message in messages {
        grouped.entry(&message.thread_id).or_default().push(message);
    }
    let mut pending = Vec::new();
    for thread in grouped.values() {
        let mut names: Vec<_> = thread
            .iter()
            .flat_map(|m| {
                std::iter::once(&m.from)
                    .chain(&m.to)
                    .chain(&m.cc)
                    .chain(&m.bcc)
            })
            .filter(|a| is_owner(&a.email))
            .filter_map(|a| a.name.clone())
            .collect();
        names.sort();
        names.dedup();
        let names: Arc<[String]> = names.into();
        let mut ordered = thread.clone();
        ordered.sort_by_key(|m| m.seq);
        let last_owner = ordered
            .iter()
            .filter(|m| is_owner(&m.from.email))
            .map(|m| m.seq)
            .max();
        for (position, message) in ordered.iter().enumerate() {
            if stored.contains_key(&message.id) {
                continue;
            }
            let linked = envelopes
                .get(&message.id)
                .and_then(|e| e.in_reply_to.as_deref());
            let predecessor = linked
                .and_then(|header| {
                    ordered.iter().take(position).rev().find(|p| {
                        envelopes
                            .get(&p.id)
                            .is_some_and(|e| e.message_id_header.as_deref() == Some(header))
                    })
                })
                .or_else(|| position.checked_sub(1).and_then(|p| ordered.get(p)));
            pending.push((
                *message,
                predecessor.copied(),
                last_owner,
                Arc::clone(&names),
            ));
        }
    }
    for batch in pending.chunks(4) {
        let ids: Vec<_> = batch
            .iter()
            .flat_map(|(message, predecessor, _, _)| {
                std::iter::once(message.id.clone()).chain(predecessor.map(|p| p.id.clone()))
            })
            .collect();
        let source_bodies = state.store.asks_source_bodies(account, &ids).await?;
        let downloaded_attachments = state
            .store
            .downloaded_attachments_for_messages(account, &ids)
            .await?;
        let plain_bodies: HashMap<_, _> = source_bodies
            .iter()
            .map(|(id, (plain, html, _))| {
                (
                    id.clone(),
                    mxr_reader::plain_text(plain.as_deref(), html.as_deref()),
                )
            })
            .collect();
        for (message, predecessor, last_owner, names) in batch {
            let body = plain_bodies.get(&message.id);
            let source = source_bodies.get(&message.id);
            let html = source.and_then(|(_, html, _)| html.as_deref());
            let metadata: mxr_core::MessageMetadata = source
                .map(|(_, _, metadata)| serde_json::from_str(metadata))
                .transpose()?
                .unwrap_or_default();
            let signals = senders.signals(message, is_owner);
            let list_mail = message.list_id.is_some()
                || message.evidence.headers.list_id.is_some()
                || (!is_owner(&message.from.email)
                    && super::mail_kind::is_list_or_promotional(&signals));
            let bulk = message.evidence.headers.bulk
                || message.flags.contains(mxr_core::MessageFlags::SPAM);
            let reply_capable = !message.trashed && super::mail_kind::human_response(&signals);
            let calendar = if !is_owner(&message.from.email)
                && !message.flags.contains(mxr_core::MessageFlags::SPAM)
            {
                state.store.invite_awaiting_reply(&message.id).await?
            } else {
                None
            };
            let previous_body = predecessor.and_then(|p| plain_bodies.get(&p.id));
            let replied = last_owner.is_some_and(|seq| seq > message.seq);
            let owned: Vec<_> = std::iter::once(&message.from)
                .chain(&message.to)
                .chain(&message.cc)
                .chain(&message.bcc)
                .map(|a| (a, is_owner(&a.email)))
                .collect();
            let extracted_attachments: Vec<(String, String)> = downloaded_attachments
                .get(&message.id)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|att| {
                            mxr_semantic::extract_attachment_text(att)
                                .map(|text| (att.filename.clone(), text))
                        })
                        .take(6)
                        .collect()
                })
                .unwrap_or_default();
            let attachment_digests: Vec<(&str, String)> = extracted_attachments
                .iter()
                .map(|(filename, text)| {
                    (
                        filename.as_str(),
                        mxr_store::assessment_fingerprint(text),
                    )
                })
                .collect();
            let fingerprint = mxr_store::assessment_fingerprint(&serde_json::json!({
                "policy": ASKS_POLICY_VERSION,
                "message": [message.id, message.from, message.to, message.cc, message.bcc, message.subject, message.date, body, bulk, message.evidence.headers.auto_generated, message.list_id, list_mail, reply_capable],
                "owner": [owned, names.as_ref(), owner_addresses],
                "predecessor": predecessor.map(|p| (&p.id, &p.from, previous_body)),
                "owner_replied_afterwards": replied,
                "context_token": context_token,
                "calendar": calendar,
                "html": [html, &source.map(|(_, _, metadata)| metadata)],
                "attachments": attachment_digests,
                "trusted_authentication_services": trusted_services,
            }).to_string());
            timezone
                .validate_timestamp(message.date)
                .map_err(|e| HandlerError::from(e.to_string()))?;
            let input = AskInput {
                message_id: &message.id,
                account_id: account,
                subject: &message.subject,
                body: body.map(String::as_str),
                from: &message.from,
                to: &message.to,
                cc: &message.cc,
                bcc: &message.bcc,
                list_mail,
                bulk,
                owner_names: names,
                owner_addresses: &owner_addresses,
                is_owner,
                sent: message.date,
                predecessor: predecessor.map(|p| Predecessor {
                    id: &p.id,
                    text: previous_body.map(String::as_str).unwrap_or_default(),
                    same_author: p.from.email.eq_ignore_ascii_case(&message.from.email),
                }),
                owner_replied_afterwards: replied,
                reply_capable,
            };
            let mut answer = assess(&input, &timezone, fingerprint);
            mxr_todo::asks::include_html(
                &mut answer,
                &input,
                html,
                &metadata.auth_results,
                &trusted_services,
                &timezone,
            );
            mxr_todo::asks::include_calendar(&mut answer, calendar);
            let attachment_inputs: Vec<mxr_todo::asks::AttachmentText<'_>> = extracted_attachments
                .iter()
                .map(|(filename, text)| mxr_todo::asks::AttachmentText {
                    filename: filename.as_str(),
                    text: text.as_str(),
                })
                .collect();
            mxr_todo::asks::include_attachments(&mut answer, &input, &attachment_inputs, &timezone);
            answer.context_token = context_token.clone();
            answers.push(answer);
        }
    }
    if mxr_store::asks_context_token().map_err(|e| HandlerError::from(e.to_string()))?
        != context_token
    {
        return Err(HandlerError::from(
            "asks timezone changed during materialization",
        ));
    }
    Ok(answers)
}
