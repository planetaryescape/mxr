use mxr_protocol::{DaemonEvent, ResponseData, SequencedDaemonEvent};
use parking_lot::Mutex;
use std::collections::VecDeque;

pub(crate) const EVENT_CHANGE_LOG_CAPACITY: usize = 4_096;
pub(crate) const DEFAULT_EVENT_CHANGES_LIMIT: u32 = 256;
pub(crate) const MAX_EVENT_CHANGES_LIMIT: u32 = 1_024;

struct Inner {
    latest_seq: u64,
    entries: VecDeque<SequencedDaemonEvent>,
    capacity: usize,
}

pub(crate) struct EventChangeLog {
    inner: Mutex<Inner>,
}

impl Default for EventChangeLog {
    fn default() -> Self {
        Self::with_capacity(EVENT_CHANGE_LOG_CAPACITY)
    }
}

impl EventChangeLog {
    pub(crate) fn with_capacity(capacity: usize) -> Self {
        let capacity = capacity.max(1);
        Self {
            inner: Mutex::new(Inner {
                latest_seq: 0,
                entries: VecDeque::with_capacity(capacity.min(256)),
                capacity,
            }),
        }
    }

    pub(crate) fn record_and_broadcast(
        &self,
        boot_id: &str,
        event: DaemonEvent,
        broadcast: impl FnOnce(u64, DaemonEvent),
    ) -> u64 {
        let mut inner = self.inner.lock();
        let seq = inner.latest_seq.saturating_add(1);
        inner.latest_seq = seq;
        if inner.entries.len() == inner.capacity {
            inner.entries.pop_front();
        }
        let cursor = format_cursor(boot_id, seq);
        inner.entries.push_back(SequencedDaemonEvent {
            seq,
            cursor,
            event: event.clone(),
        });
        broadcast(seq, event);
        seq
    }

    pub(crate) fn changes(
        &self,
        boot_id: &str,
        since: Option<&str>,
        limit: Option<u32>,
    ) -> ResponseData {
        let inner = self.inner.lock();
        let latest_seq = inner.latest_seq;
        let current_cursor = format_cursor(boot_id, latest_seq);
        let Some(since) = since else {
            return ResponseData::EventChanges {
                cursor: current_cursor,
                boot_id: boot_id.to_owned(),
                events: Vec::new(),
                reset_required: false,
                has_more: false,
            };
        };

        let Some((since_boot_id, since_seq)) = parse_cursor(since) else {
            return ResponseData::EventChanges {
                cursor: current_cursor,
                boot_id: boot_id.to_owned(),
                events: Vec::new(),
                reset_required: true,
                has_more: false,
            };
        };

        if since_boot_id != boot_id || since_seq > latest_seq {
            return ResponseData::EventChanges {
                cursor: current_cursor,
                boot_id: boot_id.to_owned(),
                events: Vec::new(),
                reset_required: true,
                has_more: false,
            };
        }

        if since_seq == latest_seq {
            return ResponseData::EventChanges {
                cursor: current_cursor,
                boot_id: boot_id.to_owned(),
                events: Vec::new(),
                reset_required: false,
                has_more: false,
            };
        }

        let Some(oldest_seq) = inner.entries.front().map(|entry| entry.seq) else {
            return ResponseData::EventChanges {
                cursor: current_cursor,
                boot_id: boot_id.to_owned(),
                events: Vec::new(),
                reset_required: true,
                has_more: false,
            };
        };

        let next_needed = since_seq.saturating_add(1);
        if next_needed < oldest_seq {
            return ResponseData::EventChanges {
                cursor: current_cursor,
                boot_id: boot_id.to_owned(),
                events: Vec::new(),
                reset_required: true,
                has_more: false,
            };
        }

        let start = (next_needed - oldest_seq) as usize;
        let page_limit = limit
            .unwrap_or(DEFAULT_EVENT_CHANGES_LIMIT)
            .clamp(1, MAX_EVENT_CHANGES_LIMIT) as usize;
        let available = inner.entries.len().saturating_sub(start);
        let count = available.min(page_limit);
        let events: Vec<SequencedDaemonEvent> =
            inner.entries.range(start..start + count).cloned().collect();
        let has_more = start + count < inner.entries.len();
        let cursor = events
            .last()
            .map(|entry| entry.cursor.clone())
            .unwrap_or(current_cursor);

        ResponseData::EventChanges {
            cursor,
            boot_id: boot_id.to_owned(),
            events,
            reset_required: false,
            has_more,
        }
    }
}

pub(crate) fn format_cursor(boot_id: &str, seq: u64) -> String {
    format!("{boot_id}:{seq}")
}

pub(crate) fn parse_cursor(raw: &str) -> Option<(&str, u64)> {
    let (boot_id, seq_str) = raw.rsplit_once(':')?;
    if boot_id.is_empty() || seq_str.is_empty() || !seq_str.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let seq = seq_str.parse::<u64>().ok()?;
    Some((boot_id, seq))
}

pub(crate) fn remote_event_visible(owner_client_id: &str, event: &DaemonEvent) -> bool {
    match event {
        DaemonEvent::AssistantUpdated {
            conversation_id, ..
        } => conversation_id.starts_with(&format!("asst_remote_{owner_client_id}_")),
        _ => true,
    }
}

pub(crate) fn sanitize_remote_event(mut event: DaemonEvent) -> DaemonEvent {
    match &mut event {
        DaemonEvent::SyncError { error, .. } | DaemonEvent::OperationFailed { error, .. } => {
            *error = "Remote operation failed; inspect host diagnostics".into();
        }
        DaemonEvent::OperationStarted { message, .. }
        | DaemonEvent::OperationProgress { message, .. }
        | DaemonEvent::OperationCompleted { message, .. }
        | DaemonEvent::OperationCancelled { message, .. } => {
            *message = "Remote operation state changed".into();
        }
        DaemonEvent::MutationReconciliationFailed { error_summary, .. } => {
            *error_summary =
                "Remote change could not be reconciled; refresh mail and inspect host diagnostics"
                    .into();
        }
        _ => (),
    }
    event
}

pub(crate) fn sanitize_remote_events(
    owner_client_id: &str,
    events: &mut Vec<SequencedDaemonEvent>,
) {
    events.retain(|entry| remote_event_visible(owner_client_id, &entry.event));
    for entry in events.iter_mut() {
        entry.event = sanitize_remote_event(entry.event.clone());
    }
}

#[cfg(test)]
mod tests {
    #![expect(clippy::panic, reason = "unit tests assert enum variants directly")]
    use super::*;
    use crate::state::AppState;
    use mxr_core::{AccountId, RemoteCapability, RemoteSecret};
    use mxr_protocol::{AssistantStatusData, Request};
    use std::sync::Arc;

    fn sync_event(n: u32) -> DaemonEvent {
        DaemonEvent::SyncCompleted {
            account_id: AccountId::new(),
            messages_synced: n,
        }
    }

    #[test]
    fn monotonic_seq_and_initial_cursor() {
        let log = EventChangeLog::with_capacity(16);
        let ResponseData::EventChanges {
            cursor,
            boot_id,
            events,
            reset_required,
            has_more,
        } = log.changes("boot-a", None, None)
        else {
            panic!("expected EventChanges");
        };
        assert_eq!(boot_id, "boot-a");
        assert_eq!(cursor, "boot-a:0");
        assert!(events.is_empty());
        assert!(!reset_required);
        assert!(!has_more);

        let mut broadcast_seqs = Vec::new();
        for n in 1..=3 {
            let seq = log.record_and_broadcast("boot-a", sync_event(n), |s, _| {
                broadcast_seqs.push(s);
            });
            assert_eq!(seq, u64::from(n));
        }
        assert_eq!(broadcast_seqs, vec![1, 2, 3]);

        let ResponseData::EventChanges {
            cursor,
            events,
            reset_required,
            has_more,
            ..
        } = log.changes("boot-a", Some("boot-a:0"), None)
        else {
            panic!("expected EventChanges");
        };
        assert!(!reset_required);
        assert!(!has_more);
        assert_eq!(cursor, "boot-a:3");
        let seqs: Vec<u64> = events.iter().map(|e| e.seq).collect();
        assert_eq!(seqs, vec![1, 2, 3]);
        assert_eq!(events[2].cursor, "boot-a:3");

        let ResponseData::EventChanges {
            cursor,
            events,
            reset_required,
            has_more,
            ..
        } = log.changes("boot-a", Some("boot-a:3"), None)
        else {
            panic!("expected EventChanges");
        };
        assert!(!reset_required);
        assert!(!has_more);
        assert!(events.is_empty());
        assert_eq!(cursor, "boot-a:3");
    }

    #[test]
    fn ring_buffer_wraparound_requires_reset_when_evicted() {
        let log = EventChangeLog::with_capacity(4);
        for n in 1..=5 {
            log.record_and_broadcast("boot-wrap", sync_event(n), |_, _| {});
        }

        let ResponseData::EventChanges {
            cursor,
            events,
            reset_required,
            has_more,
            ..
        } = log.changes("boot-wrap", Some("boot-wrap:0"), None)
        else {
            panic!("expected EventChanges");
        };
        assert!(reset_required);
        assert!(!has_more);
        assert!(events.is_empty());
        assert_eq!(cursor, "boot-wrap:5");

        let ResponseData::EventChanges {
            cursor,
            events,
            reset_required,
            has_more,
            ..
        } = log.changes("boot-wrap", Some("boot-wrap:1"), None)
        else {
            panic!("expected EventChanges");
        };
        assert!(!reset_required);
        assert!(!has_more);
        assert_eq!(cursor, "boot-wrap:5");
        let seqs: Vec<u64> = events.iter().map(|e| e.seq).collect();
        assert_eq!(seqs, vec![2, 3, 4, 5]);
    }

    #[test]
    fn boot_id_mismatch_and_malformed_cursor_require_reset() {
        let log = EventChangeLog::with_capacity(8);
        log.record_and_broadcast("boot-new", sync_event(1), |_, _| {});

        for invalid in [
            "boot-old:0",
            "boot-old:1",
            "boot-new:99",
            "not-a-cursor",
            ":1",
            "boot-new:",
            "boot-new:+1",
            "boot-new:-1",
        ] {
            let ResponseData::EventChanges {
                cursor,
                boot_id,
                events,
                reset_required,
                has_more,
            } = log.changes("boot-new", Some(invalid), None)
            else {
                panic!("expected EventChanges");
            };
            assert!(reset_required, "cursor `{invalid}` should require reset");
            assert!(!has_more);
            assert!(events.is_empty());
            assert_eq!(boot_id, "boot-new");
            assert_eq!(cursor, "boot-new:1");
        }
    }

    #[test]
    fn pagination_advances_cursor_and_reports_has_more() {
        let log = EventChangeLog::with_capacity(16);
        for n in 1..=5 {
            log.record_and_broadcast("boot-page", sync_event(n), |_, _| {});
        }

        let ResponseData::EventChanges {
            cursor: cursor1,
            events: page1,
            reset_required: reset1,
            has_more: more1,
            ..
        } = log.changes("boot-page", Some("boot-page:0"), Some(2))
        else {
            panic!("expected EventChanges");
        };
        assert!(!reset1);
        assert!(more1);
        assert_eq!(cursor1, "boot-page:2");
        assert_eq!(page1.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![1, 2]);

        let ResponseData::EventChanges {
            cursor: cursor2,
            events: page2,
            reset_required: reset2,
            has_more: more2,
            ..
        } = log.changes("boot-page", Some(&cursor1), Some(2))
        else {
            panic!("expected EventChanges");
        };
        assert!(!reset2);
        assert!(more2);
        assert_eq!(cursor2, "boot-page:4");
        assert_eq!(page2.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![3, 4]);

        let ResponseData::EventChanges {
            cursor: cursor3,
            events: page3,
            reset_required: reset3,
            has_more: more3,
            ..
        } = log.changes("boot-page", Some(&cursor2), Some(2))
        else {
            panic!("expected EventChanges");
        };
        assert!(!reset3);
        assert!(!more3);
        assert_eq!(cursor3, "boot-page:5");
        assert_eq!(page3.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![5]);
    }

    #[tokio::test]
    async fn remote_read_sanitizes_and_filters_event_changes() {
        use sha2::{Digest, Sha256};

        let verifier = |secret: &RemoteSecret| {
            RemoteSecret::new(base16ct::lower::encode_string(&Sha256::digest(
                secret.expose().as_bytes(),
            )))
        };
        let state = Arc::new(AppState::in_memory().await.unwrap());
        let now = chrono::Utc::now().timestamp();
        let mail_secret = RemoteSecret::new("a".repeat(64));
        let cleanup_secret = RemoteSecret::new("b".repeat(64));
        let pairing = state
            .store
            .start_remote_pairing(
                "reader",
                &[RemoteCapability::MailRead],
                &verifier(&mail_secret),
                &verifier(&cleanup_secret),
                now,
            )
            .await
            .unwrap();
        state
            .store
            .approve_remote_pairing(&pairing.request_id, false, now)
            .await
            .unwrap();
        let client = state
            .store
            .claim_remote_pairing(&pairing.request_id, &mail_secret, &cleanup_secret, now)
            .await
            .unwrap();

        let boot = state.remote_lifecycle.boot_id().to_owned();
        let start_cursor = format_cursor(&boot, 0);

        state.publish_event(
            mxr_protocol::ClientKind::Daemon,
            DaemonEvent::SyncError {
                account_id: AccountId::new(),
                error: "secret host db path /Users/bk/private".into(),
            },
        );
        state.publish_event(
            mxr_protocol::ClientKind::Daemon,
            DaemonEvent::OperationProgress {
                operation_id: "op-1".into(),
                operation: "sync".into(),
                account_id: None,
                current: 1,
                total: Some(2),
                message: "internal token leaked".into(),
            },
        );
        state.publish_event(
            mxr_protocol::ClientKind::Daemon,
            DaemonEvent::AssistantUpdated {
                conversation_id: "asst_remote_other-client_conv1".into(),
                status: AssistantStatusData::Running,
                progress: None,
            },
        );
        state.publish_event(
            mxr_protocol::ClientKind::Daemon,
            DaemonEvent::AssistantUpdated {
                conversation_id: format!("asst_remote_{}_conv2", client.client_id),
                status: AssistantStatusData::Idle,
                progress: None,
            },
        );

        let wire = crate::handler::handle_request(
            &state,
            &mxr_protocol::IpcMessage {
                expected_workspace: None,
                id: 1,
                source: mxr_protocol::ClientKind::Cli,
                payload: mxr_protocol::IpcPayload::Request(Request::RemoteRead {
                    expected_workspace: None,
                    client_id: client.client_id.clone(),
                    mail_secret: mail_secret.clone(),
                    request: Box::new(Request::GetEventChanges {
                        since: Some(start_cursor),
                        limit: Some(10),
                    }),
                }),
            },
        )
        .await;
        let mxr_protocol::IpcPayload::Response(mxr_protocol::Response::Ok { data: response }) =
            wire.payload
        else {
            panic!("expected Ok response, got {wire:?}");
        };

        let ResponseData::EventChanges {
            cursor,
            boot_id,
            events,
            reset_required,
            has_more,
        } = response
        else {
            panic!("expected EventChanges");
        };
        assert_eq!(boot_id, boot);
        assert_eq!(cursor, format_cursor(&boot, 4));
        assert!(!reset_required);
        assert!(!has_more);
        assert_eq!(events.len(), 3);

        match &events[0].event {
            DaemonEvent::SyncError { error, .. } => {
                assert_eq!(error, "Remote operation failed; inspect host diagnostics");
            }
            other => panic!("unexpected event 0: {other:?}"),
        }
        match &events[1].event {
            DaemonEvent::OperationProgress { message, .. } => {
                assert_eq!(message, "Remote operation state changed");
            }
            other => panic!("unexpected event 1: {other:?}"),
        }
        match &events[2].event {
            DaemonEvent::AssistantUpdated {
                conversation_id, ..
            } => {
                assert_eq!(
                    conversation_id,
                    &format!("asst_remote_{}_conv2", client.client_id)
                );
            }
            other => panic!("unexpected event 2: {other:?}"),
        }
    }
}
