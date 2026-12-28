use super::{
    find_label_by_name, materialize_attachment_file, open_local_file,
    populate_envelope_label_provider_ids, HandlerError, HandlerResult,
};
use crate::state::AppState;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use mxr_core::i18n::SendableCalendarPartstat;
use mxr_core::id::{AccountId, AttachmentId, LabelId, MessageId, ThreadId};
use mxr_core::types::{
    Account, Address, BodyPartSource, CalendarAttendee, CalendarMetadata, CalendarPartstat,
    CalendarReplyMessage, Envelope, HtmlImageAsset, HtmlImageAssetStatus, HtmlImageSourceKind,
    InlineCalendarReply, MessageBody, MessageFlags, Role,
};
use mxr_html_worker::Job;
use mxr_protocol::{
    AttachmentChunk, AttachmentTransferMetadata, BodyFailure, CalendarInviteActionData,
    CalendarInviteData, CalendarInviteResponsePreview, CalendarInviteResponseResult, ResponseData,
    SystemMailboxCount, MAX_ATTACHMENT_CHUNK_BYTES, THREADS_BY_ID_MAX,
};
use scraper::{Html, Selector};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

const MAX_REMOTE_ASSET_BYTES: u64 = 25 * 1024 * 1024;

fn resolve_account_id(
    state: &AppState,
    account_id: Option<&AccountId>,
) -> Result<AccountId, String> {
    account_id
        .cloned()
        .or_else(|| state.default_account_id_opt())
        .ok_or_else(|| "No sync-capable accounts configured".to_string())
}

fn sync_account_matches_config_key(account: &Account, config_key: &str) -> bool {
    account
        .sync_backend
        .as_ref()
        .is_some_and(|backend| backend.config_key == config_key)
}

async fn resolve_local_account_id(
    state: &AppState,
    account_id: Option<&AccountId>,
) -> Result<Option<AccountId>, String> {
    if let Some(account_id) = account_id {
        return Ok(Some(account_id.clone()));
    }

    if let Some(account_id) = state.default_account_id_opt() {
        return Ok(Some(account_id));
    }

    let accounts = state
        .store
        .list_cached_mail_accounts()
        .await
        .map_err(|e| e.to_string())?;
    let config = state.config_snapshot();
    if let Some(default_key) = config.general.default_account.as_deref() {
        if let Some(account) = accounts
            .iter()
            .find(|account| sync_account_matches_config_key(account, default_key))
        {
            return Ok(Some(account.id.clone()));
        }
    }

    Ok(accounts
        .iter()
        .find(|account| account.sync_backend.is_some())
        .or_else(|| accounts.first())
        .map(|account| account.id.clone()))
}

async fn resolve_role_scope(
    state: &AppState,
    account_id: Option<&AccountId>,
    label_role: Option<&str>,
) -> Result<Option<(Role, Vec<AccountId>)>, String> {
    let Some(wire) = label_role else {
        return Ok(None);
    };
    let role = Role::from_system_mailbox_wire_name(wire)
        .ok_or_else(|| format!("unknown mailbox role: {wire}"))?;
    Ok(Some((
        role,
        enabled_accounts_in_scope(state, account_id).await?,
    )))
}

async fn enabled_accounts_in_scope(
    state: &AppState,
    account_id: Option<&AccountId>,
) -> Result<Vec<AccountId>, String> {
    let enabled = state
        .store
        .list_cached_mail_accounts()
        .await
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|account| account.id);
    Ok(match account_id {
        Some(account_id) => enabled.filter(|id| id == account_id).collect(),
        None => enabled.collect(),
    })
}

pub(super) async fn system_mailbox_counts(
    state: &AppState,
    account_id: Option<&AccountId>,
) -> HandlerResult {
    let accounts = enabled_accounts_in_scope(state, account_id).await?;
    let mailboxes = state
        .store
        .system_mailbox_counts(&accounts)
        .await?
        .into_iter()
        .filter_map(|(role, unread, total)| {
            Some(SystemMailboxCount {
                role: role.system_mailbox_wire_name()?.to_string(),
                unread,
                total,
            })
        })
        .collect();
    Ok(ResponseData::SystemMailboxCounts { mailboxes })
}

pub(super) async fn list_envelopes(
    state: &AppState,
    label_id: Option<&LabelId>,
    account_id: Option<&AccountId>,
    limit: u32,
    offset: u32,
    label_role: Option<&str>,
) -> HandlerResult {
    let result = if let Some((role, accounts)) =
        resolve_role_scope(state, account_id, label_role).await?
    {
        tracing::debug!(role = ?role, accounts = accounts.len(), limit, offset, "listing envelopes by role");
        state
            .store
            .list_envelopes_by_role(&accounts, role, limit, offset)
            .await
    } else if let Some(label_id) = label_id {
        tracing::debug!(label_id = %label_id, limit, offset, "listing envelopes by label");
        state
            .store
            .list_envelopes_by_label(label_id, limit, offset)
            .await
    } else {
        let Some(default_account_id) = resolve_local_account_id(state, account_id).await? else {
            return Ok(ResponseData::Envelopes {
                envelopes: Vec::new(),
            });
        };
        state
            .store
            .list_envelopes_by_account(&default_account_id, limit, offset)
            .await
    };

    let mut envelopes = result?;
    let visible_accounts = state
        .store
        .list_cached_mail_accounts()
        .await?
        .into_iter()
        .map(|account| account.id)
        .collect::<HashSet<_>>();
    envelopes.retain(|envelope| visible_accounts.contains(&envelope.account_id));

    tracing::debug!(
        count = envelopes.len(),
        by_label = label_id.is_some(),
        "listed envelopes"
    );
    Ok(ResponseData::Envelopes { envelopes })
}

pub(super) async fn list_envelopes_by_ids(
    state: &AppState,
    message_ids: &[MessageId],
) -> HandlerResult {
    let envelopes = state.store.list_envelopes_by_ids(message_ids).await?;
    Ok(ResponseData::Envelopes { envelopes })
}

pub(super) async fn get_envelope(state: &AppState, message_id: &MessageId) -> HandlerResult {
    match state.store.get_envelope(message_id).await? {
        Some(mut envelope) => {
            if let Ok(labels) = state
                .store
                .list_labels_by_account(&envelope.account_id)
                .await
            {
                let _ = populate_envelope_label_provider_ids(state, &mut envelope, &labels).await;
            }
            Ok(ResponseData::Envelope { envelope })
        }
        None => Err(format!("Envelope not found: {message_id}").into()),
    }
}

pub(super) async fn get_body(state: &AppState, message_id: &MessageId) -> HandlerResult {
    let body = load_body_for_message(state, message_id).await?;
    Ok(ResponseData::Body { body })
}

pub(super) async fn get_invite(state: &AppState, message_id: &MessageId) -> HandlerResult {
    let invite = state
        .store
        .get_calendar_invite_for_message(message_id)
        .await?
        .ok_or_else(|| format!("Calendar invite not found: {message_id}"))?;
    Ok(ResponseData::Invite {
        invite: CalendarInviteData {
            id: invite.id,
            account_id: invite.account_id,
            message_id: invite.message_id,
            metadata: invite.metadata,
            created_at: invite.created_at,
            updated_at: invite.updated_at,
        },
    })
}

pub(super) async fn list_invites(
    state: &AppState,
    account_id: Option<&AccountId>,
    limit: u32,
) -> HandlerResult {
    let records = state.store.list_calendar_invites(limit, account_id).await?;
    let mut address_cache: std::collections::HashMap<AccountId, Vec<String>> =
        std::collections::HashMap::new();
    let mut invites = Vec::with_capacity(records.len());
    for invite in records {
        let mut metadata = invite.metadata;
        let addresses = match address_cache.get(&invite.account_id) {
            Some(addresses) => addresses.clone(),
            None => {
                let addresses = state
                    .owned_addresses(&invite.account_id)
                    .await?
                    .iter()
                    .map(str::to_string)
                    .collect::<Vec<_>>();
                address_cache.insert(invite.account_id.clone(), addresses.clone());
                addresses
            }
        };
        if let Some((email, partstat)) =
            mxr_mail_parse::matching_attendee_lenient(&metadata, &addresses).map(|a| {
                (
                    a.email.clone(),
                    a.partstat.as_deref().and_then(CalendarPartstat::parse),
                )
            })
        {
            metadata.viewer_attendee_email = Some(email);
            metadata.viewer_partstat = partstat;
        }
        invites.push(CalendarInviteData {
            id: invite.id,
            account_id: invite.account_id,
            message_id: invite.message_id,
            metadata,
            created_at: invite.created_at,
            updated_at: invite.updated_at,
        });
    }
    Ok(ResponseData::Invites { invites })
}

pub(super) async fn backfill_invites(
    state: &AppState,
    account_id: Option<&AccountId>,
) -> HandlerResult {
    let rehydrated = rehydrate_attachment_only_invites(state, account_id, 500).await;
    let backfilled = state
        .store
        .backfill_calendar_invites_from_bodies(account_id)
        .await?;
    let normalised = normalise_missing_utc_invites(state, account_id, 500).await;
    Ok(ResponseData::CalendarInviteBackfill {
        backfilled: backfilled + normalised,
        rehydrated,
    })
}

pub(crate) async fn normalise_missing_utc_invites(
    state: &AppState,
    account_id: Option<&AccountId>,
    limit: u32,
) -> u64 {
    let rows = match state
        .store
        .list_calendar_invites_missing_utc(account_id, limit)
        .await
    {
        Ok(rows) => rows,
        Err(error) => {
            tracing::warn!("normalise_missing_utc_invites: query failed: {error}");
            return 0;
        }
    };
    let mut updated = 0u64;
    for row in rows {
        let mut calendar = row.metadata;
        if let Some(reparsed) = calendar
            .raw_ics
            .as_deref()
            .and_then(mxr_mail_parse::calendar_metadata_from_text)
        {
            if calendar.tzid.is_none() {
                calendar.tzid = reparsed.tzid;
            }
            if !calendar.all_day {
                calendar.all_day = reparsed.all_day;
            }
            if calendar.starts_at_utc.is_none() {
                calendar.starts_at_utc = reparsed.starts_at_utc;
            }
            if calendar.ends_at_utc.is_none() {
                calendar.ends_at_utc = reparsed.ends_at_utc;
            }
        }
        if calendar.starts_at_utc.is_none() {
            calendar.starts_at_utc = mxr_core::calendar_time::calendar_start_utc(&calendar);
        }
        if calendar.ends_at_utc.is_none() {
            calendar.ends_at_utc = mxr_core::calendar_time::calendar_end_utc(&calendar);
        }
        if calendar.starts_at_utc.is_none() {
            continue;
        }
        match state
            .store
            .update_calendar_invite_times(
                &row.message_id,
                calendar.tzid.as_deref(),
                calendar.all_day,
                calendar.starts_at_utc,
                calendar.ends_at_utc,
            )
            .await
        {
            Ok(true) => updated += 1,
            Ok(false) => {}
            Err(error) => {
                tracing::warn!(
                    message_id = %row.message_id,
                    "normalise_missing_utc_invites: update failed: {error}"
                );
            }
        }
    }
    updated
}

static UNREHYDRATABLE_CALENDAR_ATTACHMENTS: std::sync::OnceLock<
    std::sync::Mutex<std::collections::HashSet<(MessageId, String)>>,
> = std::sync::OnceLock::new();

fn unrehydratable_calendar_cache(
) -> &'static std::sync::Mutex<std::collections::HashSet<(MessageId, String)>> {
    UNREHYDRATABLE_CALENDAR_ATTACHMENTS
        .get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()))
}

pub(crate) async fn rehydrate_attachment_only_invites(
    state: &AppState,
    account_id: Option<&AccountId>,
    limit: u32,
) -> u64 {
    let page_size = limit.clamp(1, 100);
    let mut offset = 0u32;
    let mut attempted = 0u32;
    let mut rehydrated: u64 = 0;
    let mut rate_limited_accounts: std::collections::HashSet<AccountId> =
        std::collections::HashSet::new();
    let mut rehydrated_msgs: std::collections::HashSet<MessageId> =
        std::collections::HashSet::new();

    loop {
        if attempted >= limit {
            break;
        }
        let candidates = match state
            .store
            .list_unparsed_calendar_attachments(account_id, page_size, offset)
            .await
        {
            Ok(rows) => rows,
            Err(error) => {
                tracing::warn!("backfill_invites: list unparsed attachments failed: {error}");
                break;
            }
        };
        let page_len = candidates.len();
        if page_len == 0 {
            break;
        }
        let mut remaining_in_page = 0u32;
        for (acc_id, message_id, msg_provider_id, att_provider_id, local_path) in candidates {
            if attempted >= limit {
                break;
            }
            if rehydrated_msgs.contains(&message_id) {
                continue;
            }
            let att_key = (message_id.clone(), att_provider_id.clone());
            let already_failed = unrehydratable_calendar_cache()
                .lock()
                .ok()
                .is_some_and(|set| set.contains(&att_key));
            if already_failed {
                remaining_in_page += 1;
                continue;
            }
            attempted += 1;
            let parsed = if let Some(path) = local_path.as_deref() {
                match tokio::fs::read(path).await {
                    Ok(bytes) => mxr_mail_parse::calendar_metadata_from_bytes(&bytes),
                    Err(_) => None,
                }
            } else {
                None
            };
            if let Some(calendar) = parsed {
                if state
                    .store
                    .update_calendar_invite_metadata(&message_id, &calendar)
                    .await
                    .is_ok()
                {
                    rehydrated_msgs.insert(message_id);
                    rehydrated += 1;
                    continue;
                }
            }
            if rate_limited_accounts.contains(&acc_id) {
                remaining_in_page += 1;
                continue;
            }
            let Some(provider) = state.sync_provider_for_account(&acc_id) else {
                remaining_in_page += 1;
                continue;
            };
            let mut hit_transient_error = false;
            match provider
                .fetch_attachment(&msg_provider_id, &att_provider_id)
                .await
            {
                Ok(bytes) => {
                    if let Some(calendar) = mxr_mail_parse::calendar_metadata_from_bytes(&bytes) {
                        if let Err(error) = state
                            .store
                            .update_calendar_invite_metadata(&message_id, &calendar)
                            .await
                        {
                            tracing::warn!(message_id = %message_id, "backfill_invites: persist failed: {error}");
                            hit_transient_error = true;
                        } else {
                            rehydrated_msgs.insert(message_id);
                            rehydrated += 1;
                            continue;
                        }
                    }
                }
                Err(mxr_core::MxrError::RateLimited { .. }) => {
                    tracing::warn!(account_id = %acc_id, message_id = %message_id, "backfill_invites: rate limited while fetching attachment");
                    rate_limited_accounts.insert(acc_id);
                    remaining_in_page += 1;
                    continue;
                }
                Err(_) => {
                    hit_transient_error = true;
                }
            }
            match provider.fetch_message(&msg_provider_id).await {
                Ok(Some(mut synced)) if synced.body.metadata.calendar.is_some() => {
                    if let Ok(Some(envelope)) = state.store.get_envelope(&message_id).await {
                        keep_stored_sent_flag(&mut synced.envelope, &envelope);
                    }
                    if let Err(error) = state.sync_engine.persist_synced_message(&synced).await {
                        tracing::warn!(message_id = %message_id, "backfill_invites: persist failed: {error}");
                        remaining_in_page += 1;
                        continue;
                    }
                    rehydrated_msgs.insert(message_id);
                    rehydrated += 1;
                }
                Ok(_) => {
                    remaining_in_page += 1;
                    if !hit_transient_error {
                        if let Ok(mut set) = unrehydratable_calendar_cache().lock() {
                            if set.len() >= 4_096 {
                                set.clear();
                            }
                            set.insert(att_key);
                        }
                    }
                }
                Err(mxr_core::MxrError::RateLimited { .. }) => {
                    tracing::warn!(account_id = %acc_id, message_id = %message_id, "backfill_invites: rate limited while fetching message");
                    rate_limited_accounts.insert(acc_id);
                    remaining_in_page += 1;
                }
                Err(error) => {
                    tracing::warn!(message_id = %message_id, "backfill_invites: provider fetch failed: {error}");
                    remaining_in_page += 1;
                }
            }
        }
        if page_len < page_size as usize {
            break;
        }
        offset = offset.saturating_add(remaining_in_page);
    }
    tracing::info!(
        rehydrated,
        "backfill_invites: re-hydrated attachment-only invites"
    );
    rehydrated
}

#[cfg(test)]
async fn next_envelope_page(
    store: &mxr_store::Store,
    after: &mut Option<MessageId>,
    page_size: u32,
) -> Result<Vec<mxr_core::Envelope>, sqlx::Error> {
    let page = store
        .list_envelopes_for_reindex(after.as_ref(), page_size)
        .await?;
    if let Some(last) = page.last() {
        *after = Some(last.id.clone());
    }
    Ok(page)
}

#[cfg(test)]
mod backfill_paging_tests {
    use super::*;
    use crate::test_fixtures::TestEnvelopeBuilder;

    #[tokio::test]
    async fn keyset_pages_visit_every_envelope_exactly_once() {
        let state = AppState::in_memory().await.unwrap();
        let account = state.default_account_id();
        let mut expected = Vec::new();
        for n in 0..7 {
            let envelope = TestEnvelopeBuilder::new()
                .account_id(account.clone())
                .provider_id(format!("page-{n}"))
                .build();
            state.store.upsert_envelope(&envelope).await.unwrap();
            expected.push(envelope.id.as_str());
        }
        expected.sort();

        let mut after = None;
        let mut visited = Vec::new();
        loop {
            let page = next_envelope_page(&state.store, &mut after, 3)
                .await
                .unwrap();
            if page.is_empty() {
                break;
            }
            visited.extend(page.iter().map(|envelope| envelope.id.as_str()));
        }

        assert_eq!(visited, expected);
    }
}

pub(super) async fn respond_invite(
    state: &AppState,
    message_id: &MessageId,
    action: CalendarInviteActionData,
    dry_run: bool,
) -> HandlerResult {
    let preview = build_invite_response_preview(state, message_id, action).await?;
    if dry_run {
        return Ok(ResponseData::InviteResponsePreview { preview });
    }

    let account_id = preview_account_id(state, message_id).await?;
    // The reply's From must be the same identity as the ATTENDEE we RSVP as:
    // when the invite was addressed to an owned alias, respond from that alias
    // (RFC 6047 — ATTENDEE and From should agree). Route through the shared
    // choke point so the address is validated as owned before it reaches the
    // provider, and named with the account's display name.
    let from = crate::handler::draft_sender::resolve_from_address(
        state,
        &account_id,
        Some(&Address {
            name: None,
            email: preview.attendee_email.clone(),
        }),
    )
    .await?;
    let sender = state.send_provider_for_account(&account_id)?;
    let rfc2822_message_id = mxr_outbound::email::generate_message_id(&from);
    let reply = CalendarReplyMessage {
        to: Address {
            name: None,
            email: preview.organizer_email.clone(),
        },
        subject: preview.subject.clone(),
        body_text: preview.body_text.clone(),
        ics: preview.ics.clone(),
    };
    let receipt = sender
        .send_calendar_reply(&reply, &from, &rfc2822_message_id)
        .await?;
    state
        .store
        .update_calendar_invite_partstat(message_id, &preview.attendee_email, action.partstat())
        .await?;

    Ok(ResponseData::InviteResponseSent {
        result: CalendarInviteResponseResult {
            message_id: message_id.clone(),
            action,
            provider_message_id: receipt.provider_message_id,
            rfc2822_message_id: receipt.rfc2822_message_id,
        },
    })
}

pub(super) async fn prepare_invite_response(
    state: &AppState,
    message_id: &MessageId,
    action: CalendarInviteActionData,
) -> HandlerResult {
    let preview = build_invite_response_preview(state, message_id, action).await?;
    Ok(ResponseData::InviteResponsePreview { preview })
}

pub(super) async fn mark_invite_answered(
    state: &AppState,
    message_id: &MessageId,
    attendee_email: &str,
    partstat: CalendarPartstat,
) -> HandlerResult {
    state
        .store
        .update_calendar_invite_partstat(message_id, attendee_email, partstat.as_ical())
        .await?;
    Ok(ResponseData::Acknowledged)
}

pub(super) async fn validate_and_rebuild_inline_reply(
    state: &AppState,
    account_id: &AccountId,
    from: &Address,
    reply: &InlineCalendarReply,
) -> Result<InlineCalendarReply, String> {
    let action = match reply.partstat {
        CalendarPartstat::Accepted => CalendarInviteActionData::Accept,
        CalendarPartstat::Tentative => CalendarInviteActionData::Tentative,
        CalendarPartstat::Declined => CalendarInviteActionData::Decline,
        other => {
            return Err(format!(
                "invalid invite reply: {other:?} is not a sendable RSVP response"
            ))
        }
    };

    let source_account = preview_account_id(state, &reply.source_message_id).await?;
    if &source_account != account_id {
        return Err(format!(
            "invalid invite reply: source message {} does not belong to the sending account",
            reply.source_message_id
        ));
    }

    let preview = build_invite_response_preview(state, &reply.source_message_id, action).await?;

    if !preview.attendee_email.eq_ignore_ascii_case(&from.email) {
        return Err(format!(
            "invalid invite reply: ATTENDEE {} does not match the send From {}",
            preview.attendee_email, from.email
        ));
    }

    Ok(InlineCalendarReply {
        source_message_id: reply.source_message_id.clone(),
        attendee_email: preview.attendee_email,
        partstat: reply.partstat,
        ics_body: preview.ics,
    })
}

async fn preview_account_id(state: &AppState, message_id: &MessageId) -> Result<AccountId, String> {
    state
        .store
        .get_calendar_invite_for_message(message_id)
        .await
        .map_err(|e| e.to_string())?
        .map(|invite| invite.account_id)
        .ok_or_else(|| format!("Calendar invite not found: {message_id}"))
}

async fn build_invite_response_preview(
    state: &AppState,
    message_id: &MessageId,
    action: CalendarInviteActionData,
) -> Result<CalendarInviteResponsePreview, String> {
    let invite = state
        .store
        .get_calendar_invite_for_message(message_id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("Calendar invite not found: {message_id}"))?;
    let account = state
        .store
        .get_account(&invite.account_id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "Account not found for calendar invite".to_string())?;

    let mut calendar = invite.metadata;
    if calendar
        .warnings
        .iter()
        .any(|warning| warning.contains("could not be parsed"))
    {
        return Err("Calendar invite has fatal parser warnings; cannot answer safely".to_string());
    }
    if !calendar
        .method
        .as_deref()
        .is_some_and(|method| method.eq_ignore_ascii_case("REQUEST"))
    {
        return Err("Only METHOD:REQUEST invites can be answered".to_string());
    }
    let organizer = calendar
        .organizer
        .as_ref()
        .ok_or_else(|| "Calendar invite has no organizer".to_string())?;
    let organizer_email = organizer.email.clone();
    let uid = calendar
        .uid
        .as_deref()
        .ok_or_else(|| "Calendar invite has no UID".to_string())?
        .to_string();
    if state
        .store
        .calendar_invite_has_different_organizer(
            &invite.account_id,
            message_id,
            &uid,
            calendar.recurrence_id.as_deref(),
            &organizer_email,
        )
        .await
        .map_err(|e| e.to_string())?
    {
        calendar.warnings.push(
            "calendar invite has same UID as another invite with a different organizer".into(),
        );
    }
    if state
        .store
        .calendar_invite_has_newer_sequence(
            &invite.account_id,
            message_id,
            &uid,
            calendar.recurrence_id.as_deref(),
            calendar.sequence,
        )
        .await
        .map_err(|e| e.to_string())?
    {
        return Err("Calendar invite has a newer update; answer the latest invite".to_string());
    }
    let account_emails = state
        .owned_addresses(&invite.account_id)
        .await
        .map_err(|e| e.to_string())?
        .iter()
        .map(str::to_string)
        .collect::<Vec<_>>();
    let attendee = mxr_mail_parse::matching_attendee_strict(&calendar, &account_emails)
        .map_err(|err| err.to_string())?;

    let partstat = match action {
        CalendarInviteActionData::Accept => SendableCalendarPartstat::Accepted,
        CalendarInviteActionData::Tentative => SendableCalendarPartstat::Tentative,
        CalendarInviteActionData::Decline => SendableCalendarPartstat::Declined,
    };
    let subject = format!(
        "{}{}",
        state.locale.invite_subject_prefix_for(partstat),
        calendar.summary.as_deref().unwrap_or("calendar invite"),
    );
    let body_text = state.locale.invite_body_for(partstat, &account.email);
    let ics = build_reply_ics(&calendar, &uid, organizer_email.as_str(), attendee, action);

    Ok(CalendarInviteResponsePreview {
        message_id: message_id.clone(),
        action,
        attendee_email: attendee.email.clone(),
        organizer_email,
        subject,
        body_text,
        ics,
        warnings: calendar.warnings,
    })
}

fn build_reply_ics(
    calendar: &CalendarMetadata,
    uid: &str,
    organizer_email: &str,
    attendee: &CalendarAttendee,
    action: CalendarInviteActionData,
) -> String {
    let now = chrono::Utc::now().format("%Y%m%dT%H%M%SZ");
    let cn = attendee
        .name
        .as_deref()
        .map(|name| format!(";CN={}", escape_param(name)))
        .unwrap_or_default();
    let mut lines = vec![
        "BEGIN:VCALENDAR".to_string(),
        "PRODID:-//mxr//calendar email//EN".to_string(),
        "VERSION:2.0".to_string(),
        "METHOD:REPLY".to_string(),
        "BEGIN:VEVENT".to_string(),
        format!("UID:{}", escape_text(uid)),
        format!("DTSTAMP:{now}"),
    ];
    if let Some(sequence) = calendar.sequence {
        lines.push(format!("SEQUENCE:{sequence}"));
    }
    if let Some(recurrence_id) = calendar.recurrence_id.as_deref() {
        lines.push(format!("RECURRENCE-ID:{}", escape_text(recurrence_id)));
    }
    if let Some(summary) = calendar.summary.as_deref() {
        lines.push(format!("SUMMARY:{}", escape_text(summary)));
    }
    lines.push(format!("ORGANIZER:mailto:{organizer_email}"));
    lines.push(format!(
        "ATTENDEE{cn};PARTSTAT={}:mailto:{}",
        action.partstat(),
        attendee.email
    ));
    lines.push("END:VEVENT".to_string());
    lines.push("END:VCALENDAR".to_string());
    lines
        .into_iter()
        .map(|line| fold_ics_line(&line))
        .collect::<Vec<_>>()
        .join("\r\n")
        + "\r\n"
}

fn fold_ics_line(line: &str) -> String {
    const MAX_OCTETS: usize = 75;
    if line.len() <= MAX_OCTETS {
        return line.to_string();
    }
    let mut out = String::with_capacity(line.len() + (line.len() / MAX_OCTETS) * 3);
    let mut rest = line;
    let mut limit = MAX_OCTETS;
    while rest.len() > limit {
        let mut cut = limit;
        while cut > 0 && !rest.is_char_boundary(cut) {
            cut -= 1;
        }
        if cut == 0 {
            cut = rest.chars().next().map_or(rest.len(), char::len_utf8);
        }
        out.push_str(&rest[..cut]);
        out.push_str("\r\n ");
        rest = &rest[cut..];
        limit = MAX_OCTETS - 1;
    }
    out.push_str(rest);
    out
}

fn escape_text(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace(';', "\\;")
        .replace(',', "\\,")
        .replace('\n', "\\n")
}

fn escape_param(value: &str) -> String {
    value.replace('"', "'")
}

mod inline_images;
pub(super) use inline_images::read_inline_image;

pub(super) async fn get_html_image_assets(
    state: &AppState,
    message_id: &MessageId,
    allow_remote: bool,
) -> HandlerResult {
    let body = load_body_for_message(state, message_id).await?;
    let Some(html) = body.text_html.as_deref() else {
        return Ok(ResponseData::HtmlImageAssets {
            message_id: message_id.clone(),
            assets: Vec::new(),
        });
    };

    let mut assets = Vec::new();
    for source in collect_html_image_sources(html) {
        assets
            .push(resolve_html_image_asset(state, message_id, &body, &source, allow_remote).await);
    }

    Ok(ResponseData::HtmlImageAssets {
        message_id: message_id.clone(),
        assets,
    })
}

pub(super) async fn download_attachment(
    state: &AppState,
    message_id: &MessageId,
    attachment_id: &AttachmentId,
    destination: Option<&std::path::Path>,
) -> HandlerResult {
    let file = match destination {
        Some(path) => {
            super::materialize_attachment_to_path(state, message_id, attachment_id, path).await?
        }
        None => materialize_attachment_file(state, message_id, attachment_id).await?,
    };
    Ok(ResponseData::AttachmentFile { file })
}

pub(super) async fn open_attachment(
    state: &AppState,
    message_id: &MessageId,
    attachment_id: &AttachmentId,
) -> HandlerResult {
    let file = materialize_attachment_file(state, message_id, attachment_id).await?;
    open_local_file(&file.path).map_err(|e| e.to_string())?;
    Ok(ResponseData::AttachmentFile { file })
}

pub(super) async fn attachment_transfer_metadata(
    state: &AppState,
    message_id: &MessageId,
    attachment_id: &AttachmentId,
) -> HandlerResult {
    materialize_attachment_file(state, message_id, attachment_id).await?;
    let body = state
        .store
        .get_body(message_id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("message body {message_id} not found"))?;
    let attachment = body
        .attachments
        .iter()
        .find(|item| &item.id == attachment_id)
        .ok_or_else(|| format!("attachment {attachment_id} not found in message {message_id}"))?;
    let path = attachment
        .local_path
        .as_deref()
        .ok_or_else(|| "attachment cache path missing".to_string())?;
    let mut file = tokio::fs::File::open(path)
        .await
        .map_err(|e| e.to_string())?;
    let length_bytes = file.metadata().await.map_err(|e| e.to_string())?.len();
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        use tokio::io::AsyncReadExt;
        let read = file.read(&mut buffer).await.map_err(|e| e.to_string())?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let sha256: String = hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Ok(ResponseData::AttachmentTransferMetadata {
        metadata: AttachmentTransferMetadata {
            message_id: message_id.clone(),
            attachment_id: attachment.id.clone(),
            filename: attachment.filename.clone(),
            mime_type: attachment.mime_type.clone(),
            length_bytes,
            sha256,
            max_chunk_bytes: MAX_ATTACHMENT_CHUNK_BYTES,
        },
    })
}

pub(super) async fn read_attachment_chunk(
    state: &AppState,
    message_id: &MessageId,
    attachment_id: &AttachmentId,
    offset: u64,
    length: u32,
) -> HandlerResult {
    if length == 0 || length > MAX_ATTACHMENT_CHUNK_BYTES {
        return Err(
            format!("chunk length must be between 1 and {MAX_ATTACHMENT_CHUNK_BYTES}").into(),
        );
    }
    let end = offset
        .checked_add(u64::from(length))
        .ok_or_else(|| "chunk range overflow".to_string())?;
    materialize_attachment_file(state, message_id, attachment_id).await?;
    let body = state
        .store
        .get_body(message_id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("message body {message_id} not found"))?;
    let attachment = body
        .attachments
        .iter()
        .find(|item| &item.id == attachment_id)
        .ok_or_else(|| format!("attachment {attachment_id} not found in message {message_id}"))?;
    let path = attachment
        .local_path
        .as_deref()
        .ok_or_else(|| "attachment cache path missing".to_string())?;
    let mut file = tokio::fs::File::open(path)
        .await
        .map_err(|e| e.to_string())?;
    let file_length = file.metadata().await.map_err(|e| e.to_string())?.len();
    if end > file_length {
        return Err("chunk range exceeds attachment length".into());
    }
    use tokio::io::{AsyncReadExt, AsyncSeekExt};
    file.seek(std::io::SeekFrom::Start(offset))
        .await
        .map_err(|e| e.to_string())?;
    let mut bytes = vec![0; length as usize];
    file.read_exact(&mut bytes)
        .await
        .map_err(|e| e.to_string())?;
    Ok(ResponseData::AttachmentChunk {
        chunk: AttachmentChunk {
            message_id: message_id.clone(),
            attachment_id: attachment_id.clone(),
            offset,
            data_base64: STANDARD.encode(bytes),
        },
    })
}

fn collect_html_image_sources(html: &str) -> Vec<String> {
    IMAGE_SOURCES.call(html, &()).unwrap_or_default()
}

pub(crate) static IMAGE_SOURCES: Job<(), Vec<String>> =
    Job::new("daemon.image_sources", |html, ()| {
        if !mxr_reader::within_budget(html) {
            return Vec::new();
        }
        static IMG_SELECTOR: std::sync::OnceLock<Selector> = std::sync::OnceLock::new();
        let selector =
            IMG_SELECTOR.get_or_init(|| Selector::parse("img").expect("valid img selector"));

        let document = Html::parse_fragment(html);
        let mut seen = HashSet::new();
        let mut sources = Vec::new();
        for image in document.select(selector) {
            let Some(src) = image.value().attr("src").map(str::trim) else {
                continue;
            };
            if src.is_empty() || !seen.insert(src.to_string()) {
                continue;
            }
            sources.push(src.to_string());
        }
        sources
    });

async fn load_body_for_message(
    state: &AppState,
    message_id: &MessageId,
) -> Result<MessageBody, String> {
    let body = if let Some(body) = state
        .store
        .get_body(message_id)
        .await
        .map_err(|error| error.to_string())?
    {
        normalize_body_if_needed(state, message_id, body).await?
    } else {
        hydrate_body_from_provider(state, message_id).await?
    };
    enrich_calendar_viewer_fields(state, message_id, body).await
}

async fn enrich_calendar_viewer_fields(
    state: &AppState,
    message_id: &MessageId,
    mut body: MessageBody,
) -> Result<MessageBody, String> {
    let Some(calendar) = body.metadata.calendar.as_mut() else {
        return Ok(body);
    };

    let envelope = state
        .store
        .get_envelope(message_id)
        .await
        .map_err(|err| err.to_string())?;
    let Some(envelope) = envelope else {
        return Ok(body);
    };

    let addresses = state
        .owned_addresses(&envelope.account_id)
        .await
        .map_err(|err| err.to_string())?
        .iter()
        .map(str::to_string)
        .collect::<Vec<_>>();

    if let Some((email, partstat)) = mxr_mail_parse::matching_attendee_lenient(calendar, &addresses)
        .map(|a| {
            (
                a.email.clone(),
                a.partstat.as_deref().and_then(CalendarPartstat::parse),
            )
        })
    {
        calendar.viewer_attendee_email = Some(email);
        calendar.viewer_partstat = partstat;
    }

    if let Some(uid) = calendar.uid.as_deref() {
        let earlier = state
            .store
            .calendar_invite_has_earlier_sequence(
                &envelope.account_id,
                message_id,
                uid,
                calendar.recurrence_id.as_deref(),
                calendar.sequence,
            )
            .await
            .map_err(|err| err.to_string())?;
        calendar.is_update = earlier;
    }

    Ok(body)
}

async fn normalize_body_if_needed(
    state: &AppState,
    message_id: &MessageId,
    body: MessageBody,
) -> Result<MessageBody, String> {
    let envelope = if stored_body_needs_provider_repair(&body, None) {
        state
            .store
            .get_envelope(message_id)
            .await
            .map_err(|error| error.to_string())?
    } else {
        None
    };

    if !stored_body_needs_provider_repair(&body, envelope.as_ref()) {
        return Ok(body);
    }

    if stored_body_has_authoritative_best_effort_summary(&body) {
        let Some(envelope) = envelope else {
            let mut normalized = body;
            normalized.ensure_best_effort_readable();
            return Ok(normalized);
        };

        return state
            .sync_engine
            .repair_body(&envelope, &body)
            .await
            .map_err(|error| error.to_string());
    }

    if let Ok(rehydrated) = hydrate_body_from_provider(state, message_id).await {
        return Ok(rehydrated);
    }

    let Some(envelope) = envelope else {
        let mut normalized = body;
        normalized.mark_best_effort_summary_source();
        normalized.ensure_best_effort_readable();
        return Ok(normalized);
    };

    let mut normalized = body;
    normalized.mark_best_effort_summary_source();

    state
        .sync_engine
        .repair_body(&envelope, &normalized)
        .await
        .map_err(|error| error.to_string())
}

fn stored_body_needs_provider_repair(body: &MessageBody, envelope: Option<&Envelope>) -> bool {
    if body.text_html.is_some() {
        return false;
    }

    if body.text_plain.is_none() || body.is_legacy_best_effort_plain_summary() {
        return true;
    }

    if body.metadata.text_plain_source != Some(BodyPartSource::BestEffortSummary) {
        return false;
    }

    best_effort_summary_looks_suspicious(body, envelope)
}

fn stored_body_has_authoritative_best_effort_summary(body: &MessageBody) -> bool {
    body.text_plain.is_none() && body.text_html.is_none() && body.metadata.calendar.is_some()
}

fn best_effort_summary_looks_suspicious(body: &MessageBody, envelope: Option<&Envelope>) -> bool {
    let snippet_suggests_body = envelope.is_some_and(|envelope| {
        let snippet = envelope.snippet.trim();
        !snippet.is_empty()
            && body
                .text_plain
                .as_deref()
                .is_none_or(|summary| !summary.contains(snippet))
    });

    if snippet_suggests_body {
        return true;
    }

    let Some(raw_headers) = body.metadata.raw_headers.as_deref() else {
        return false;
    };
    let raw_headers = raw_headers.to_ascii_lowercase();
    raw_headers.contains("content-type: multipart/alternative")
        || raw_headers.contains("content-type: text/plain")
        || raw_headers.contains("content-type: text/html")
}

/// The plain IMAP fetch carries no Gmail labels, so it can miss a SENT the
/// store has.
pub(super) fn keep_stored_sent_flag(
    fetched: &mut mxr_core::types::Envelope,
    stored: &mxr_core::types::Envelope,
) {
    if stored.flags.contains(MessageFlags::SENT) {
        fetched.flags.insert(MessageFlags::SENT);
    }
}

async fn hydrate_body_from_provider(
    state: &AppState,
    message_id: &MessageId,
) -> Result<MessageBody, String> {
    let envelope = state
        .store
        .get_envelope(message_id)
        .await
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("Envelope not found: {message_id}"))?;
    let provider = state
        .sync_provider_for_account(&envelope.account_id)
        .ok_or_else(|| {
            format!(
                "Sync provider not found for account {}",
                envelope.account_id
            )
        })?;
    let mut synced = provider
        .fetch_message(&envelope.provider_id)
        .await
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("Body not available for {message_id}"))?;

    if synced.envelope.id != envelope.id {
        return Err(format!(
            "Provider body hydrate returned mismatched message id for {message_id}"
        ));
    }
    keep_stored_sent_flag(&mut synced.envelope, &envelope);

    state
        .sync_engine
        .persist_synced_message(&synced)
        .await
        .map_err(|error| error.to_string())?;

    let mut body = synced.body;
    body.ensure_best_effort_readable();
    Ok(body)
}

async fn resolve_html_image_asset(
    state: &AppState,
    message_id: &MessageId,
    body: &MessageBody,
    source: &str,
    allow_remote: bool,
) -> HtmlImageAsset {
    let (kind, normalized_source) = classify_html_image_source(source);

    match kind {
        HtmlImageSourceKind::DataUri => {
            match materialize_data_uri_asset(state, message_id, normalized_source.as_str()).await {
                Ok((path, mime_type)) => HtmlImageAsset {
                    source: source.to_string(),
                    kind,
                    status: HtmlImageAssetStatus::Ready,
                    mime_type,
                    path: Some(path),
                    detail: None,
                },
                Err(detail) => HtmlImageAsset {
                    source: source.to_string(),
                    kind,
                    status: HtmlImageAssetStatus::Failed,
                    mime_type: None,
                    path: None,
                    detail: Some(detail),
                },
            }
        }
        HtmlImageSourceKind::Remote => {
            if !allow_remote {
                return HtmlImageAsset {
                    source: source.to_string(),
                    kind,
                    status: HtmlImageAssetStatus::Blocked,
                    mime_type: None,
                    path: None,
                    detail: Some("remote content disabled".into()),
                };
            }

            match materialize_remote_asset(state, message_id, normalized_source.as_str()).await {
                Ok((path, mime_type)) => HtmlImageAsset {
                    source: source.to_string(),
                    kind,
                    status: HtmlImageAssetStatus::Ready,
                    mime_type,
                    path: Some(path),
                    detail: None,
                },
                Err(detail) => HtmlImageAsset {
                    source: source.to_string(),
                    kind,
                    status: HtmlImageAssetStatus::Failed,
                    mime_type: None,
                    path: None,
                    detail: Some(detail),
                },
            }
        }
        HtmlImageSourceKind::Cid
        | HtmlImageSourceKind::ContentLocation
        | HtmlImageSourceKind::File => {
            let attachment =
                match find_html_image_attachment(body, normalized_source.as_str(), kind) {
                    Some(attachment) => attachment,
                    None => {
                        return HtmlImageAsset {
                            source: source.to_string(),
                            kind,
                            status: HtmlImageAssetStatus::Missing,
                            mime_type: None,
                            path: None,
                            detail: Some("no matching inline attachment".into()),
                        };
                    }
                };

            match materialize_attachment_file(state, message_id, &attachment.id).await {
                Ok(file) => HtmlImageAsset {
                    source: source.to_string(),
                    kind,
                    status: HtmlImageAssetStatus::Ready,
                    mime_type: Some(attachment.mime_type.clone()),
                    path: Some(PathBuf::from(file.path)),
                    detail: None,
                },
                Err(error) => HtmlImageAsset {
                    source: source.to_string(),
                    kind,
                    status: HtmlImageAssetStatus::Failed,
                    mime_type: Some(attachment.mime_type.clone()),
                    path: None,
                    detail: Some(error.to_string()),
                },
            }
        }
    }
}

fn classify_html_image_source(source: &str) -> (HtmlImageSourceKind, String) {
    let trimmed = source.trim();
    if trimmed.starts_with("data:") {
        return (HtmlImageSourceKind::DataUri, trimmed.to_string());
    }
    if let Some(remote) = normalize_remote_source(trimmed) {
        return (HtmlImageSourceKind::Remote, remote);
    }
    if let Some(cid) = trimmed.strip_prefix("cid:") {
        return (HtmlImageSourceKind::Cid, normalize_content_id(cid));
    }
    if trimmed.contains('/') || trimmed.contains('\\') {
        return (HtmlImageSourceKind::ContentLocation, trimmed.to_string());
    }
    (HtmlImageSourceKind::File, trimmed.to_string())
}

fn normalize_remote_source(source: &str) -> Option<String> {
    if source.starts_with("http://") || source.starts_with("https://") {
        return Some(source.to_string());
    }
    source
        .strip_prefix("//")
        .map(|rest| format!("https://{rest}"))
}

fn normalize_content_id(value: &str) -> String {
    value
        .trim()
        .trim_start_matches('<')
        .trim_end_matches('>')
        .to_string()
}

fn find_html_image_attachment<'a>(
    body: &'a MessageBody,
    source: &str,
    kind: HtmlImageSourceKind,
) -> Option<&'a mxr_core::types::AttachmentMeta> {
    match kind {
        HtmlImageSourceKind::Cid => body.attachments.iter().find(|attachment| {
            attachment
                .content_id
                .as_deref()
                .map(normalize_content_id)
                .is_some_and(|content_id| content_id.eq_ignore_ascii_case(source))
        }),
        HtmlImageSourceKind::ContentLocation => body.attachments.iter().find(|attachment| {
            attachment
                .content_location
                .as_deref()
                .is_some_and(|location| locations_match(location, source))
                || filename_matches(&attachment.filename, source)
        }),
        HtmlImageSourceKind::File => body
            .attachments
            .iter()
            .find(|attachment| filename_matches(&attachment.filename, source)),
        HtmlImageSourceKind::DataUri | HtmlImageSourceKind::Remote => None,
    }
}

fn locations_match(left: &str, right: &str) -> bool {
    left == right
        || normalize_location_tail(left)
            .zip(normalize_location_tail(right))
            .is_some_and(|(left_tail, right_tail)| left_tail.eq_ignore_ascii_case(&right_tail))
}

fn normalize_location_tail(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(url) = url::Url::parse(trimmed) {
        return url
            .path_segments()
            .and_then(|mut segments| segments.next_back())
            .map(std::string::ToString::to_string);
    }
    Path::new(trimmed)
        .file_name()
        .and_then(|segment| segment.to_str())
        .map(std::string::ToString::to_string)
}

fn filename_matches(filename: &str, source: &str) -> bool {
    Path::new(filename)
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case(source))
}

async fn materialize_data_uri_asset(
    state: &AppState,
    message_id: &MessageId,
    source: &str,
) -> Result<(PathBuf, Option<String>), String> {
    let data_url = data_url::DataUrl::process(source).map_err(|error| error.to_string())?;
    let mime_type = Some(data_url.mime_type().to_string());
    let bytes = match data_url.decode_to_vec() {
        Ok((bytes, _)) => bytes,
        Err(error) => decode_base64_data_uri_fallback(source).map_err(|fallback_error| {
            format!("{error}; fallback decode failed: {fallback_error}")
        })?,
    };

    let target_dir = html_image_dir(state, message_id).join("data");
    tokio::fs::create_dir_all(&target_dir)
        .await
        .map_err(|error| error.to_string())?;
    let path = target_dir
        .join(uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_URL, source.as_bytes()).to_string());
    if !path.exists() {
        tokio::fs::write(&path, bytes)
            .await
            .map_err(|error| error.to_string())?;
        set_private_file_permissions(&path)
            .await
            .map_err(|error| error.to_string())?;
    }
    Ok((path, mime_type))
}

fn decode_base64_data_uri_fallback(source: &str) -> Result<Vec<u8>, String> {
    let (header, body) = source
        .split_once(',')
        .ok_or_else(|| "data url is missing body delimiter".to_string())?;
    if !header.to_ascii_lowercase().contains(";base64") {
        return Err("fallback only supports base64 data urls".into());
    }

    let encoded = body
        .split('#')
        .next()
        .unwrap_or(body)
        .chars()
        .filter(|character| !character.is_ascii_whitespace())
        .collect::<String>();

    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD
        .decode(&encoded)
        .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(&encoded))
        .map_err(|error| error.to_string())
}

async fn materialize_remote_asset(
    state: &AppState,
    message_id: &MessageId,
    source: &str,
) -> Result<(PathBuf, Option<String>), String> {
    let target_dir = html_image_dir(state, message_id).join("remote");
    tokio::fs::create_dir_all(&target_dir)
        .await
        .map_err(|error| error.to_string())?;
    let path = target_dir
        .join(uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_URL, source.as_bytes()).to_string());
    if path.exists() {
        return Ok((path, None));
    }

    let policy = mxr_reading::fetch::FetchPolicy::for_image(MAX_REMOTE_ASSET_BYTES as usize);
    #[cfg(test)]
    let policy = policy.allowing_loopback_for_tests();
    let fetched = mxr_reading::fetch::fetch_bytes(source, &policy)
        .await
        .map_err(|error| format!("remote image fetch failed: {error}"))?;

    tokio::fs::write(&path, fetched.bytes)
        .await
        .map_err(|error| error.to_string())?;
    set_private_file_permissions(&path)
        .await
        .map_err(|error| error.to_string())?;
    Ok((path, Some(fetched.content_type)))
}

#[cfg(unix)]
async fn set_private_file_permissions(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    tokio::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).await
}

#[cfg(not(unix))]
async fn set_private_file_permissions(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

fn html_image_dir(state: &AppState, message_id: &MessageId) -> PathBuf {
    state
        .attachment_dir()
        .join(super::HTML_ASSETS_DIR)
        .join(message_id.as_str())
}

pub(super) async fn list_bodies(state: &AppState, message_ids: &[MessageId]) -> HandlerResult {
    tracing::debug!(count = message_ids.len(), "ListBodies: fetching bodies");
    let mut found = state
        .store
        .bodies_for_messages(message_ids)
        .await
        .map_err(|error| error.to_string())?;
    let mut bodies = Vec::with_capacity(message_ids.len());
    let mut failures = Vec::new();
    for id in message_ids {
        let Some(mut body) = found.remove(id) else {
            let error = format!("Body not found in local store: {id}");
            tracing::debug!(message_id = %id, error = %error, "ListBodies: body unavailable");
            failures.push(BodyFailure {
                message_id: id.clone(),
                error,
            });
            continue;
        };
        body.ensure_best_effort_readable();
        match enrich_calendar_viewer_fields(state, id, body).await {
            Ok(body) => bodies.push(body),
            Err(error) => {
                tracing::debug!(message_id = %id, error = %error, "ListBodies: body unavailable");
                failures.push(BodyFailure {
                    message_id: id.clone(),
                    error,
                });
            }
        }
    }
    Ok(ResponseData::Bodies { bodies, failures })
}

const MAX_THREAD_WINDOW: u32 = 500;

pub(super) async fn get_thread(
    state: &AppState,
    thread_id: &ThreadId,
    window: Option<&mxr_protocol::ThreadWindow>,
) -> HandlerResult {
    let accounts = enabled_accounts_in_scope(state, None).await?;
    let thread = state
        .store
        .hydrate_threads_in_accounts(std::slice::from_ref(thread_id), &accounts)
        .await?
        .pop()
        .ok_or_else(|| "Thread not found".to_string())?;
    let all_messages = state
        .store
        .get_thread_envelopes(thread_id)
        .await
        .unwrap_or_default()
        .into_iter()
        .filter(|message| accounts.contains(&message.account_id))
        .collect::<Vec<_>>();
    let summary = super::summarize::valid_cached_summary(
        &state.store,
        thread_id,
        &all_messages,
        super::summarize::summary_shares_relationship(state),
    )
    .await;
    let messages = match window {
        None => all_messages,
        Some(window) => {
            let limit = window.limit.clamp(1, MAX_THREAD_WINDOW) as usize;
            let position = |id: &MessageId| {
                all_messages
                    .iter()
                    .position(|message| &message.id == id)
                    .ok_or_else(|| format!("Message not in thread: {id}"))
            };
            let (start, end) = if let Some(focus) = window.focus.as_ref() {
                let end = position(focus)? + 1;
                (end.saturating_sub(limit), end)
            } else if let Some(before) = window.before.as_ref() {
                let end = position(before)?;
                (end.saturating_sub(limit), end)
            } else if let Some(after) = window.after.as_ref() {
                let start = position(after)? + 1;
                (start, (start + limit).min(all_messages.len()))
            } else {
                (all_messages.len().saturating_sub(limit), all_messages.len())
            };
            all_messages[start..end].to_vec()
        }
    };
    Ok(ResponseData::Thread {
        thread,
        messages,
        summary,
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn list_threads(
    state: &AppState,
    account_id: Option<&AccountId>,
    label_id: Option<&LabelId>,
    limit: u32,
    offset: u32,
    sort: Option<mxr_core::types::SortOrder>,
    label_role: Option<&str>,
    category_id: Option<&mxr_core::CategoryId>,
    subscription_sender: Option<&str>,
    subscriptions: bool,
) -> HandlerResult {
    let sort = sort.unwrap_or(mxr_core::types::SortOrder::DateDesc);
    if let Some(category_id) = category_id {
        state.store.get_personal_category(category_id).await?;
        let (threads, scope_message_ids) = state
            .store
            .list_threads_by_category(category_id, account_id, limit, offset, sort)
            .await?;
        return Ok(ResponseData::Threads {
            threads,
            scope_message_ids: Some(scope_message_ids),
            has_more: None,
            degraded: None,
        });
    }
    if subscriptions || subscription_sender.is_some() {
        let (threads, scope_message_ids) = state
            .store
            .list_threads_by_subscription(account_id, subscription_sender, limit, offset, sort)
            .await?;
        return Ok(ResponseData::Threads {
            threads,
            scope_message_ids: Some(scope_message_ids),
            has_more: None,
            degraded: None,
        });
    }
    let threads =
        if let Some((role, accounts)) = resolve_role_scope(state, account_id, label_role).await? {
            state
                .store
                .list_threads_by_role(&accounts, role, limit, offset, sort)
                .await?
        } else {
            state
                .store
                .list_threads(account_id, label_id, limit, offset, sort)
                .await?
        };
    Ok(ResponseData::Threads {
        threads,
        scope_message_ids: None,
        has_more: None,
        degraded: None,
    })
}

pub(super) async fn list_named_threads(
    state: &AppState,
    account_id: Option<&AccountId>,
    thread_ids: &[ThreadId],
) -> HandlerResult {
    if thread_ids.len() > THREADS_BY_ID_MAX {
        return Err(HandlerError::InvalidRequest(format!(
            "at most {THREADS_BY_ID_MAX} threads at once"
        )));
    }
    let accounts = enabled_accounts_in_scope(state, account_id).await?;
    let mut found = state
        .store
        .hydrate_threads_in_accounts(thread_ids, &accounts)
        .await?
        .into_iter()
        .map(|thread| (thread.id.clone(), thread))
        .collect::<HashMap<_, _>>();
    Ok(ResponseData::Threads {
        threads: thread_ids
            .iter()
            .filter_map(|id| found.remove(id))
            .collect(),
        scope_message_ids: None,
        has_more: None,
        degraded: None,
    })
}

pub(super) async fn list_labels(
    state: &AppState,
    account_id: Option<&AccountId>,
    all_accounts: bool,
) -> HandlerResult {
    if all_accounts && account_id.is_none() {
        let mut labels = Vec::new();
        for account in state.store.list_cached_mail_accounts().await? {
            labels.extend(state.store.list_labels_by_account(&account.id).await?);
        }
        return Ok(ResponseData::Labels { labels });
    }
    let Some(account_id) = resolve_local_account_id(state, account_id).await? else {
        return Ok(ResponseData::Labels { labels: Vec::new() });
    };
    let labels = state.store.list_labels_by_account(&account_id).await?;
    Ok(ResponseData::Labels { labels })
}

pub(super) async fn create_label(
    state: &AppState,
    name: &str,
    color: Option<&str>,
    account_id: Option<&AccountId>,
) -> HandlerResult {
    let account_id = resolve_account_id(state, account_id)?;
    let provider = state.get_provider(Some(&account_id))?;
    let mut label = provider.create_label(name, color).await?;
    if label.account_id != account_id {
        label.account_id = account_id;
    }
    state.store.upsert_label(&label).await?;
    Ok(ResponseData::Label { label })
}

pub(super) async fn delete_label(
    state: &AppState,
    name: &str,
    account_id: Option<&AccountId>,
) -> HandlerResult {
    let account_id = resolve_account_id(state, account_id)?;
    let label = find_label_by_name(state, &account_id, name).await?;
    let provider = state.get_provider(Some(&account_id))?;
    provider.delete_label(&label.provider_id).await?;
    state.store.delete_label(&label.id).await?;
    Ok(ResponseData::Ack)
}

pub(super) async fn rename_label(
    state: &AppState,
    old: &str,
    new: &str,
    account_id: Option<&AccountId>,
) -> HandlerResult {
    let account_id = resolve_account_id(state, account_id)?;
    let existing = find_label_by_name(state, &account_id, old).await?;
    let provider = state.get_provider(Some(&account_id))?;
    let mut label = provider.rename_label(&existing.provider_id, new).await?;
    if label.account_id != account_id {
        label.account_id = account_id.clone();
    }
    state.store.replace_label(&existing.id, &label).await?;
    Ok(ResponseData::Label { label })
}

#[cfg(test)]
mod hydration_flag_tests {
    use super::keep_stored_sent_flag;
    use crate::test_fixtures::TestEnvelopeBuilder;
    use mxr_core::types::MessageFlags;

    #[test]
    fn hydration_keeps_the_stored_sent_bit_the_plain_fetch_lacks() {
        let stored = TestEnvelopeBuilder::new()
            .flags(MessageFlags::READ | MessageFlags::SENT)
            .build();
        let mut fetched = TestEnvelopeBuilder::new().flags(MessageFlags::READ).build();

        keep_stored_sent_flag(&mut fetched, &stored);

        assert!(fetched.flags.contains(MessageFlags::SENT));
        assert!(fetched.flags.contains(MessageFlags::READ));
    }
}

#[cfg(test)]
mod image_budget_tests {
    use super::collect_html_image_sources;

    #[test]
    fn image_sources_are_not_collected_from_an_over_budget_document() {
        let over = format!(
            "<table>{}<img src=\"https://example.test/a.png\"></table>",
            "<br>".repeat(200_000)
        );
        assert!(collect_html_image_sources(&over).is_empty());
    }
}
