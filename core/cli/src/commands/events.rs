#![cfg_attr(
    test,
    expect(
        clippy::unwrap_used,
        reason = "tests unwrap fixture setup for direct failures"
    )
)]

use crate::cli::OutputFormat;
use crate::ipc_client::IpcClient;
use crate::output::resolve_format;
use mxr_protocol::DaemonEvent;

pub fn event_matches_type(event: &DaemonEvent, event_type: Option<&str>) -> bool {
    let Some(event_type) = event_type else {
        return true;
    };

    match event_type {
        "sync" => matches!(
            event,
            DaemonEvent::SyncCompleted { .. }
                | DaemonEvent::SyncError { .. }
                | DaemonEvent::DraftSyncUpdated { .. }
        ),
        "message" => matches!(
            event,
            DaemonEvent::NewMessages { .. } | DaemonEvent::PeopleAndTodosArrived { .. }
        ),
        "snooze" => matches!(event, DaemonEvent::MessageUnsnoozed { .. }),
        "operation" => matches!(
            event,
            DaemonEvent::OperationStarted { .. }
                | DaemonEvent::OperationProgress { .. }
                | DaemonEvent::OperationCompleted { .. }
                | DaemonEvent::OperationFailed { .. }
                | DaemonEvent::OperationCancelled { .. }
        ),
        "mutation" => matches!(event, DaemonEvent::MutationReconciliationFailed { .. }),
        "gist" => matches!(event, DaemonEvent::ThreadGistReady { .. }),
        "modes" => matches!(
            event,
            DaemonEvent::ModesChanged { .. } | DaemonEvent::ImportantBreakthrough { .. }
        ),
        "assistant" => matches!(event, DaemonEvent::AssistantUpdated { .. }),
        "error" => matches!(
            event,
            DaemonEvent::SyncError { .. }
                | DaemonEvent::OperationFailed { .. }
                | DaemonEvent::MutationReconciliationFailed { .. }
        ),
        _ => false,
    }
}

pub fn render_event(event: &DaemonEvent, format: OutputFormat) -> anyhow::Result<String> {
    Ok(match format {
        OutputFormat::Json | OutputFormat::Jsonl => serde_json::to_string(event)?,
        _ => match event {
            DaemonEvent::ServerStopping {
                boot_id,
                deadline_at,
            } => format!("server stopping boot_id={boot_id} deadline_at={deadline_at}"),
            DaemonEvent::SyncCompleted {
                account_id,
                messages_synced,
            } => format!(
                "sync account={account_id} messages_synced={messages_synced}"
            ),
            DaemonEvent::SyncError { account_id, error } => {
                format!("error account={account_id} {error}")
            }
            DaemonEvent::NewMessages { envelopes, total } => {
                format!(
                    "message new_messages={} shown={}",
                    (*total).max(envelopes.len()),
                    envelopes.len()
                )
            }
            DaemonEvent::PeopleAndTodosArrived { account_id, items } => {
                format!("message people_and_todos={} account={account_id}", items.len())
            }
            DaemonEvent::MessageUnsnoozed { message_id } => {
                format!("snooze message_unsnoozed={message_id}")
            }
            DaemonEvent::ImportantBreakthrough {
                message_id,
                level,
                reason,
                ..
            } => {
                format!("modes important_breakthrough={message_id} level={level} {reason}")
            }
            DaemonEvent::ReminderTriggered { sent_message_id } => {
                format!("reminder reminder_triggered={sent_message_id}")
            }
            DaemonEvent::ReplyLaterReturned { message_id } => {
                format!("reminder reply_later_returned={message_id}")
            }
            DaemonEvent::LabelCountsUpdated { counts } => {
                format!("sync label_counts_updated={}", counts.len())
            }
            DaemonEvent::DraftSyncUpdated {
                draft_id, state, ..
            } => {
                format!("draft sync_updated draft_id={draft_id} state={}", state.as_db_str())
            }
            DaemonEvent::OperationStarted {
                operation_id,
                operation,
                message,
                ..
            } => format!("operation started id={operation_id} operation={operation} {message}"),
            DaemonEvent::OperationProgress {
                operation_id,
                operation,
                current,
                total,
                message,
                ..
            } => {
                let total = total.map_or_else(|| "?".into(), |value| value.to_string());
                format!(
                    "operation progress id={operation_id} operation={operation} current={current} total={total} {message}"
                )
            }
            DaemonEvent::OperationCompleted {
                operation_id,
                operation,
                message,
                ..
            } => format!("operation completed id={operation_id} operation={operation} {message}"),
            DaemonEvent::OperationFailed {
                operation_id,
                operation,
                error,
                retryable,
                ..
            } => {
                format!("operation failed id={operation_id} operation={operation} retryable={retryable} {error}")
            }
            DaemonEvent::OperationCancelled {
                operation_id,
                operation,
                message,
                ..
            } => format!("operation cancelled id={operation_id} operation={operation} {message}"),
            DaemonEvent::MutationReconciliationFailed {
                client_correlation_id,
                error_summary,
            } => format!(
                "mutation reconciliation_failed correlation_id={client_correlation_id} {error_summary}"
            ),
            DaemonEvent::EventsLagged { skipped } => {
                format!("events lagged skipped={skipped}")
            }
            DaemonEvent::ThreadGistReady { gist } => format!(
                "gist ready thread={} asks={}",
                gist.thread_id,
                gist.ask.is_some()
            ),
            DaemonEvent::ModesChanged { account_id } => format!(
                "modes changed account={}",
                account_id
                    .as_ref()
                    .map_or_else(|| "all".to_string(), ToString::to_string)
            ),
            DaemonEvent::AccountAddressesChanged { account_id } => {
                format!("account addresses changed account={account_id}")
            }
            DaemonEvent::ContactsRefreshed => "contacts refreshed".to_string(),
            DaemonEvent::MailChanged => "mail changed".to_string(),
            DaemonEvent::Unknown => "unknown event".to_string(),
            DaemonEvent::AssistantUpdated {
                conversation_id,
                status,
                progress,
            } => {
                let progress = match progress {
                    Some(mxr_protocol::AssistantProgressData::Thinking { step }) => {
                        format!(" thinking step={step}")
                    }
                    Some(mxr_protocol::AssistantProgressData::Calling { tool, .. }) => {
                        format!(" calling {tool}")
                    }
                    Some(mxr_protocol::AssistantProgressData::Writing { text }) => {
                        format!(" writing chars={}", text.chars().count())
                    }
                    Some(mxr_protocol::AssistantProgressData::Summarizing) => {
                        " summarizing".to_string()
                    }
                    None => String::new(),
                };
                format!("assistant conversation={conversation_id} status={status:?}{progress}")
            }
        },
    })
}

pub async fn run(event_type: Option<String>, format: Option<OutputFormat>) -> anyhow::Result<()> {
    let fmt = resolve_format(format);
    let mut client = IpcClient::connect().await?;

    loop {
        let event = client.next_event().await?;
        if event_matches_type(&event, event_type.as_deref()) {
            println!("{}", render_event(&event, fmt.clone())?);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::test_envelope;

    /// A pre-0.6.25 daemon emits `NewMessages` without a `total` field. The
    /// serde default fills in 0, which is a smaller number than the sample the
    /// event actually carried — rendering it verbatim told the user
    /// `new_messages=0 shown=3`. Build the legacy wire shape by dropping the
    /// field from a current event so the test breaks if the default ever stops
    /// being 0.
    #[test]
    fn legacy_new_messages_event_reports_the_sample_size() {
        let event = DaemonEvent::NewMessages {
            envelopes: vec![test_envelope(), test_envelope(), test_envelope()],
            total: 3,
        };
        let mut wire = serde_json::to_value(&event).unwrap();
        assert!(
            wire.as_object_mut().unwrap().remove("total").is_some(),
            "the current event must carry `total` for this test to mean anything"
        );

        let legacy: DaemonEvent = serde_json::from_value(wire).unwrap();
        assert!(
            matches!(legacy, DaemonEvent::NewMessages { total: 0, .. }),
            "an absent `total` must decode as the serde default"
        );

        let rendered = render_event(&legacy, OutputFormat::Table).unwrap();
        assert_eq!(rendered, "message new_messages=3 shown=3");
    }

    #[test]
    fn draft_sync_updated_matches_sync_filter() {
        let event = DaemonEvent::DraftSyncUpdated {
            account_id: mxr_core::AccountId::new(),
            draft_id: mxr_core::DraftId::new(),
            state: mxr_core::DraftSyncState::Synced,
        };
        assert!(event_matches_type(&event, Some("sync")));
        assert!(!event_matches_type(&event, Some("message")));
    }
}
