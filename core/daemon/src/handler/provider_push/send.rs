use super::{reassert_waiting, reindex_waiting, sync_now};
use crate::handler::folder_copy::copy_in;
use crate::handler::mailbox::keep_stored_sent_flag;
use crate::handler::provider_call::{is_gone, PROVIDER_MUTATION_TIMEOUT};
use crate::handler::LabelRefs;
use crate::state::AppState;
use mxr_core::{Envelope, Label, MailSyncProvider, Mutation, MxrError};
use mxr_protocol::DaemonEvent;
use mxr_store::{MessageChange, ProviderPush, PushEnd, QueuedPush};

const GIVE_UP_AFTER: u32 = 8;

enum Attempt {
    Sent,
    Gone,
    Failed { error: MxrError, read_sent: bool },
}

impl From<MxrError> for Attempt {
    fn from(error: MxrError) -> Self {
        Self::Failed {
            error,
            read_sent: false,
        }
    }
}

enum Verdict {
    Gone,
    Refused,
    Later,
}

pub(super) async fn send_rows(
    state: &AppState,
    provider: &dyn MailSyncProvider,
    rows: &[QueuedPush],
) -> Result<Option<(QueuedPush, MxrError)>, String> {
    let Some(first) = rows.first() else {
        return Ok(None);
    };
    let account = &first.push.account_id;
    let labels = state
        .store
        .list_labels_by_account(account)
        .await
        .map_err(|e| e.to_string())?;
    let started = if provider.mutates_labels_in_place() {
        rows.to_vec()
    } else {
        state
            .store
            .start_pushes(rows)
            .await
            .map_err(|e| e.to_string())?
    };
    let mut synced = false;
    let mut ended = Vec::new();
    let mut refused = Vec::new();
    let mut unconfirmed = Vec::new();
    let mut stopped = None;
    for queued in started {
        let (error, read_sent) = match attempt(state, provider, &queued.push, &mut synced).await {
            Attempt::Sent => {
                let here = local_change(provider, &labels, &queued.push);
                ended.push((queued, PushEnd::Sent(Box::new(here))));
                continue;
            }
            Attempt::Gone => {
                ended.push((queued, PushEnd::Gone));
                continue;
            }
            Attempt::Failed { error, read_sent } => (error, read_sent),
        };
        let mut verdict = verdict(&error);
        let (summary, told) = match verdict {
            Verdict::Later => (
                "The mail server never confirmed a change made here; it is not sent again",
                &mut unconfirmed,
            ),
            _ => (
                "The mail server did not take a change made here",
                &mut refused,
            ),
        };
        let mut strikes = queued.strikes(None);
        if matches!(verdict, Verdict::Later) && counts_as_a_strike(&error) {
            strikes = queued.strikes(last_synced(state, &queued).await?);
            if strikes >= GIVE_UP_AFTER {
                verdict = Verdict::Refused;
            }
        }
        match verdict {
            Verdict::Gone => {
                report(
                    state,
                    &queued,
                    "The mail server no longer has a message changed here",
                    &error,
                )
                .await;
                ended.push((queued, PushEnd::Gone));
            }
            Verdict::Refused => {
                report(state, &queued, summary, &error).await;
                told.push(error.to_string());
                let end = if queued.push.back_to.is_some() {
                    PushEnd::Gone
                } else {
                    PushEnd::Refused { read_sent }
                };
                ended.push((queued, end));
            }
            Verdict::Later => {
                if queued.attempts == 0 {
                    report(
                        state,
                        &queued,
                        "The mail server did not take a change yet; it will be sent again",
                        &error,
                    )
                    .await;
                }
                state
                    .store
                    .fail_push(&queued, &error.to_string(), strikes)
                    .await
                    .map_err(|e| e.to_string())?;
                stopped = Some((queued, error));
                break;
            }
        }
    }
    let changed_here = state
        .store
        .finish_pushes(&ended)
        .await
        .map_err(|e| e.to_string())?;
    if changed_here {
        reindex_waiting(state).await;
    }
    if provider.mutates_labels_in_place() {
        show_what_the_server_has(state, provider, &ended).await;
    }
    tell(state, &refused, |what| {
        format!("the mail server did not take {what}, so your mail shows what the server has")
    });
    tell(state, &unconfirmed, |what| {
        format!(
            "the mail server did not confirm {what}, so mxr stopped sending it and the server \
             may not match what you see here"
        )
    });
    Ok(stopped)
}

async fn show_what_the_server_has(
    state: &AppState,
    provider: &dyn MailSyncProvider,
    ended: &[(QueuedPush, PushEnd)],
) {
    let refused: Vec<&QueuedPush> = ended
        .iter()
        .filter(|(_, end)| matches!(end, PushEnd::Refused { .. }))
        .map(|(queued, _)| queued)
        .collect();
    for queued in &refused {
        if let Err(error) = read_again(state, provider, &queued.push).await {
            tracing::warn!(message_id = %queued.push.message_id, %error,
                "could not read a message again after the mail server refused a change to it");
            break;
        }
    }
    if !refused.is_empty() {
        reassert_waiting(state, provider).await;
    }
}

async fn read_again(
    state: &AppState,
    provider: &dyn MailSyncProvider,
    push: &ProviderPush,
) -> Result<(), MxrError> {
    let stored = state
        .store
        .get_envelope(&push.message_id)
        .await
        .map_err(|error| MxrError::Store(error.to_string()))?;
    let Some(stored) = stored else {
        return Ok(());
    };
    let fetched = tokio::time::timeout(
        PROVIDER_MUTATION_TIMEOUT,
        provider.fetch_message(&stored.provider_id),
    )
    .await
    .map_err(|_| MxrError::Provider("no answer".into()))??;
    let Some(mut fetched) = fetched.filter(|fetched| fetched.envelope.id == stored.id) else {
        return Ok(());
    };
    keep_stored_sent_flag(&mut fetched.envelope, &stored);
    state.sync_engine.persist_synced_message(&fetched).await
}

async fn attempt(
    state: &AppState,
    provider: &dyn MailSyncProvider,
    push: &ProviderPush,
    synced: &mut bool,
) -> Attempt {
    if push.back_to.is_some() && !*synced {
        if let Err(error) = sync_now(state, provider).await {
            return error.into();
        }
        *synced = true;
    }
    match send(state, provider, push).await {
        Attempt::Failed {
            error: MxrError::Conflict(_),
            ..
        } if !*synced => {
            if let Err(error) = sync_now(state, provider).await {
                return error.into();
            }
            *synced = true;
            send(state, provider, push).await
        }
        attempt => attempt,
    }
}

async fn send(state: &AppState, provider: &dyn MailSyncProvider, push: &ProviderPush) -> Attempt {
    let envelope = match state.store.get_envelope(&push.message_id).await {
        Ok(Some(envelope)) => envelope,
        Ok(None) => return Attempt::Gone,
        Err(error) => return MxrError::Store(error.to_string()).into(),
    };
    let (add, remove) = match &push.back_to {
        Some(labels) => (
            missing_from(labels, &envelope.label_provider_ids),
            missing_from(&envelope.label_provider_ids, labels),
        ),
        None => (push.add.clone(), push.remove.clone()),
    };
    let provider_message_id = if provider.mutates_labels_in_place() {
        envelope.provider_id.clone()
    } else {
        match copy_in(
            state,
            &envelope.account_id,
            &envelope.id,
            &envelope.provider_id,
            &remove,
        )
        .await
        {
            Ok(id) => id,
            Err(error) => return MxrError::Store(error.to_string()).into(),
        }
    };
    let mutation_id = uuid::Uuid::now_v7().to_string();
    if let Some(read) = push.read {
        let mutation = Mutation::SetRead {
            provider_message_id: provider_message_id.clone(),
            read,
        };
        if let Err(error) = send_one(provider, &mutation_id, &envelope, &mutation).await {
            return error.into();
        }
    }
    if !add.is_empty() || !remove.is_empty() {
        let mutation = Mutation::ModifyLabels {
            provider_message_id,
            add,
            remove,
        };
        if let Err(error) = send_one(provider, &mutation_id, &envelope, &mutation).await {
            return Attempt::Failed {
                error,
                read_sent: push.read.is_some(),
            };
        }
    }
    Attempt::Sent
}

fn missing_from(wanted: &[String], there: &[String]) -> Vec<String> {
    wanted
        .iter()
        .filter(|label| !there.contains(label))
        .cloned()
        .collect()
}

async fn send_one(
    provider: &dyn MailSyncProvider,
    mutation_id: &str,
    message: &Envelope,
    mutation: &Mutation,
) -> Result<(), MxrError> {
    tokio::time::timeout(
        PROVIDER_MUTATION_TIMEOUT,
        provider.apply_mutation_to(mutation_id, message, mutation),
    )
    .await
    .unwrap_or_else(|_| {
        Err(MxrError::Provider(format!(
            "no answer after {}s",
            PROVIDER_MUTATION_TIMEOUT.as_secs()
        )))
    })
}

fn verdict(error: &MxrError) -> Verdict {
    match error {
        MxrError::Unsupported(_) | MxrError::Refused(_) => Verdict::Refused,
        MxrError::NotFound(_) => Verdict::Gone,
        MxrError::Provider(message) if is_gone(message) => Verdict::Gone,
        _ => Verdict::Later,
    }
}

fn counts_as_a_strike(error: &MxrError) -> bool {
    !matches!(
        error,
        MxrError::RateLimited { .. } | MxrError::ProviderAuth(_) | MxrError::Store(_)
    )
}

async fn last_synced(
    state: &AppState,
    queued: &QueuedPush,
) -> Result<Option<chrono::DateTime<chrono::Utc>>, String> {
    Ok(state
        .store
        .get_sync_runtime_status(&queued.push.account_id)
        .await
        .map_err(|e| e.to_string())?
        .and_then(|status| status.last_success_at))
}

async fn report(state: &AppState, queued: &QueuedPush, summary: &str, error: &MxrError) {
    tracing::warn!(message_id = %queued.push.message_id, %error, "{summary}");
    if let Err(error) = state
        .store
        .insert_event(
            "warn",
            "mutation",
            summary,
            Some(&queued.push.account_id),
            Some(&format!("message={} error={error}", queued.push.message_id)),
        )
        .await
    {
        tracing::warn!(%error, "could not record a mail server refusal");
    }
}

fn tell(state: &AppState, errors: &[String], summary: impl Fn(&str) -> String) {
    let Some(error) = errors.first() else {
        return;
    };
    let what = match errors.len() {
        1 => "a change".to_string(),
        count => format!("{count} changes"),
    };
    crate::chimes::emit_daemon_event(
        state,
        DaemonEvent::MutationReconciliationFailed {
            client_correlation_id: format!("provider-push:{}", uuid::Uuid::now_v7()),
            error_summary: format!("{}: {error}", summary(&what)),
        },
    );
}

pub(super) fn local_change(
    provider: &dyn MailSyncProvider,
    labels: &[Label],
    push: &ProviderPush,
) -> MessageChange {
    let ids = |refs: &[String]| {
        if !provider.mutates_labels_in_place() {
            return Vec::new();
        }
        refs.iter()
            .filter_map(|reference| LabelRefs::ProviderIds.find(labels, reference))
            .map(|label| label.id.clone())
            .collect()
    };
    MessageChange {
        message_id: push.message_id.clone(),
        account_id: push.account_id.clone(),
        read: push.read,
        starred: None,
        add: ids(&push.add),
        remove: ids(&push.remove),
        log: None,
        push: None,
    }
}
