use crate::event_log::insert_event_refs_on;
use crate::importance::dismiss_importance_for_threads_on;
use crate::label::RECOUNT_LABELS_SQL;
use crate::message::{
    message_label_provider_ids_tx, replace_message_labels_tx,
    sync_location_labels_after_local_mutation_tx,
};
use crate::message_events::insert_message_event_on;
use crate::mode_done::{
    lower_marks_on, mark_before_on, upsert_marks_on, ModeDoneMark, ModeDonePrior,
};
use crate::provider_push::{
    bring_back_push_on, cancel_push_on, queue_push_on, Before, EarlierPush, ProviderPush,
};
use crate::search_reindex_pending::mark_reindex_on;
use crate::undo::{write_undo_entry_on, UndoEntry, UndoEntrySnapshot};
use crate::EventLogRefs;
use chrono::{DateTime, Utc};
use mxr_core::id::{AccountId, LabelId, MessageId, ThreadId};
use mxr_core::types::{EventSource, MessageEvent, MessageEventType, MessageFlags};
use std::collections::{BTreeSet, HashMap};

#[derive(Debug, Clone, Default)]
pub struct MailChange {
    pub messages: Vec<MessageChange>,
    pub marks: Vec<ModeDoneMark>,
    pub mark_priors: Vec<ModeDonePrior>,
    pub dismissed_threads: Vec<ThreadId>,
    pub cancelled_pushes: Vec<MessageId>,
    pub earlier_pushes: Vec<EarlierPush>,
    pub undo: Option<UndoEntry>,
    /// Leave the label counts for the caller to refresh, once for many changes.
    pub counts_later: bool,
}

#[derive(Debug, Clone)]
pub struct MessageChange {
    pub message_id: MessageId,
    pub account_id: AccountId,
    pub read: Option<bool>,
    pub starred: Option<bool>,
    pub add: Vec<LabelId>,
    pub remove: Vec<LabelId>,
    pub log: Option<(String, Option<String>)>,
    pub push: Option<ProviderPush>,
}

impl super::Store {
    pub async fn apply_mail_change(&self, change: &MailChange) -> Result<(), sqlx::Error> {
        let now = Utc::now();
        let mut tx = self.writer().begin_with("BEGIN IMMEDIATE").await?;
        for message_id in &change.cancelled_pushes {
            cancel_push_on(&mut tx, message_id).await?;
        }
        let mut undo = change.undo.clone();
        let mut accounts =
            write_messages_on(&mut tx, &change.messages, &change.marks, undo.as_mut(), now).await?;
        for earlier in &change.earlier_pushes {
            if bring_back_push_on(&mut tx, earlier, now).await? {
                accounts.insert(earlier.push.account_id.as_str());
            }
        }
        upsert_marks_on(&mut tx, &change.marks, now).await?;
        lower_marks_on(&mut tx, &change.mark_priors).await?;
        dismiss_importance_for_threads_on(&mut tx, &change.dismissed_threads, now).await?;
        if let Some(entry) = &undo {
            write_undo_entry_on(&mut tx, entry).await?;
        }
        if !change.counts_later {
            recount_on(&mut tx, accounts).await?;
        }
        tx.commit().await
    }
}

pub(crate) async fn write_messages_on(
    conn: &mut sqlx::SqliteConnection,
    messages: &[MessageChange],
    marks: &[ModeDoneMark],
    mut undo: Option<&mut UndoEntry>,
    now: DateTime<Utc>,
) -> Result<BTreeSet<String>, sqlx::Error> {
    let mut accounts = BTreeSet::new();
    let mut marks_before: HashMap<String, Vec<ModeDonePrior>> = HashMap::new();
    if messages.iter().any(|message| message.push.is_some()) {
        for mark in marks {
            let before =
                mark_before_on(conn, &mark.account_id, &mark.thread_id, &mark.mode).await?;
            marks_before
                .entry(mark.thread_id.as_str())
                .or_default()
                .push(before);
        }
    }
    for message in messages {
        let snapshot = undo.as_mut().and_then(|entry| {
            entry
                .snapshots
                .iter_mut()
                .find(|snapshot| snapshot.message_id == message.message_id)
        });
        if let Some(snapshot) = snapshot {
            snapshot_now(conn, snapshot).await?;
        }
        let written = write_message(conn, message, now).await?;
        accounts.insert(message.account_id.as_str());
        if let Some(push) = &message.push {
            let mut before = written.before;
            if !marks_before.is_empty() {
                let thread: Option<String> =
                    sqlx::query_scalar("SELECT thread_id FROM messages WHERE id = ?")
                        .bind(message.message_id.as_str())
                        .fetch_optional(&mut *conn)
                        .await?;
                before.marks = thread
                    .and_then(|thread| marks_before.get(&thread).cloned())
                    .unwrap_or_default();
            }
            let waiting = queue_push_on(conn, push, before, now).await?;
            if let Some(snapshot) = undo.as_mut().and_then(|entry| {
                entry
                    .snapshots
                    .iter_mut()
                    .find(|snapshot| snapshot.message_id == message.message_id)
            }) {
                snapshot.waiting = waiting;
            }
        }
        if let Some((summary, details)) = &message.log {
            let message_id = message.message_id.as_str();
            insert_event_refs_on(
                conn,
                "info",
                "mutation",
                summary,
                EventLogRefs {
                    account_id: Some(&message.account_id),
                    message_id: Some(message_id.as_str()),
                    rule_id: None,
                },
                details.as_deref(),
            )
            .await?;
        }
    }
    Ok(accounts)
}

async fn snapshot_now(
    conn: &mut sqlx::SqliteConnection,
    snapshot: &mut UndoEntrySnapshot,
) -> Result<(), sqlx::Error> {
    let stored: Option<(String, i64)> =
        sqlx::query_as("SELECT provider_id, flags FROM messages WHERE id = ?")
            .bind(snapshot.message_id.as_str())
            .fetch_optional(&mut *conn)
            .await?;
    if let Some((provider_id, flags)) = stored {
        snapshot.provider_id = provider_id;
        snapshot.prior_flags_bits = u32::try_from(flags).unwrap_or_default();
        snapshot.prior_label_provider_ids =
            message_label_provider_ids_tx(conn, &snapshot.message_id).await?;
    }
    Ok(())
}

pub(crate) async fn recount_on(
    conn: &mut sqlx::SqliteConnection,
    accounts: BTreeSet<String>,
) -> Result<(), sqlx::Error> {
    for account in accounts {
        sqlx::query(RECOUNT_LABELS_SQL)
            .bind(account)
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

pub(crate) struct Written {
    pub changed: bool,
    pub before: Before,
}

pub(crate) async fn write_message(
    conn: &mut sqlx::SqliteConnection,
    change: &MessageChange,
    now: DateTime<Utc>,
) -> Result<Written, sqlx::Error> {
    let message_id = change.message_id.as_str();
    let stored: Option<i64> = sqlx::query_scalar("SELECT flags FROM messages WHERE id = ?")
        .bind(&message_id)
        .fetch_optional(&mut *conn)
        .await?;
    let Some(stored) = stored else {
        return Ok(Written {
            changed: false,
            before: Before::default(),
        });
    };
    let before = MessageFlags::from_bits_retain(u32::try_from(stored).unwrap_or_default());
    let mut flags = before;
    let mut events = Vec::new();
    for (wanted, flag, on, off) in [
        (
            change.read,
            MessageFlags::READ,
            MessageEventType::Read,
            MessageEventType::Unread,
        ),
        (
            change.starred,
            MessageFlags::STARRED,
            MessageEventType::Starred,
            MessageEventType::Unstarred,
        ),
    ] {
        let Some(wanted) = wanted.filter(|wanted| *wanted != before.contains(flag)) else {
            continue;
        };
        flags.set(flag, wanted);
        events.push(if wanted { on } else { off });
    }
    let flagged = flags != before;
    if flagged {
        sqlx::query("UPDATE messages SET flags = ? WHERE id = ?")
            .bind(i64::from(flags.bits()))
            .bind(&message_id)
            .execute(&mut *conn)
            .await?;
        for event_type in events {
            insert_message_event_on(
                conn,
                &MessageEvent {
                    message_id: change.message_id.clone(),
                    account_id: change.account_id.clone(),
                    event_type,
                    source: EventSource::User,
                    label_id: None,
                    occurred_at: now.timestamp(),
                    metadata_json: None,
                },
            )
            .await?;
        }
    }
    let (gained, lost) = relabel(conn, change).await?;
    let changed = flagged || !gained.is_empty() || !lost.is_empty();
    if changed {
        mark_reindex_on(conn, &message_id).await?;
    }
    let was = |wanted: Option<bool>, flag| {
        wanted
            .map(|_| before.contains(flag))
            .filter(|was| Some(*was) != wanted)
    };
    Ok(Written {
        changed,
        before: Before {
            read: was(change.read, MessageFlags::READ),
            starred: was(change.starred, MessageFlags::STARRED),
            add: lost,
            remove: gained,
            marks: Vec::new(),
        },
    })
}

async fn relabel(
    conn: &mut sqlx::SqliteConnection,
    change: &MessageChange,
) -> Result<(Vec<LabelId>, Vec<LabelId>), sqlx::Error> {
    if change.add.is_empty() && change.remove.is_empty() {
        return Ok(Default::default());
    }
    let stored: Vec<String> =
        sqlx::query_scalar("SELECT label_id FROM message_labels WHERE message_id = ?")
            .bind(change.message_id.as_str())
            .fetch_all(&mut *conn)
            .await?;
    let before = stored
        .iter()
        .map(|id| crate::decode_id(id))
        .collect::<Result<Vec<LabelId>, _>>()?;
    let mut labels: Vec<LabelId> = before
        .iter()
        .filter(|id| !change.remove.contains(id))
        .cloned()
        .collect();
    for id in &change.add {
        if !labels.contains(id) {
            labels.push(id.clone());
        }
    }
    if labels == before {
        return Ok(Default::default());
    }
    replace_message_labels_tx(conn, &change.message_id, &labels, EventSource::User).await?;
    sync_location_labels_after_local_mutation_tx(conn, &change.message_id, &labels).await?;
    let only_in = |these: &[LabelId], those: &[LabelId]| {
        these
            .iter()
            .filter(|id| !those.contains(id))
            .cloned()
            .collect()
    };
    Ok((only_in(&labels, &before), only_in(&before, &labels)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::*;
    use crate::{DeskDismissal, Store, UndoableMutationKind};
    use mxr_core::types::{Label, LabelKind};

    async fn inbox_with(count: usize) -> (Store, Label, Vec<mxr_core::Envelope>) {
        let store = Store::in_memory().await.unwrap();
        let account = test_account();
        store.insert_account(&account).await.unwrap();
        let inbox = Label {
            id: LabelId::from_scoped_provider_id(&account.id, "fake", "INBOX"),
            account_id: account.id.clone(),
            name: "Inbox".into(),
            kind: LabelKind::System,
            color: None,
            provider_id: "INBOX".into(),
            unread_count: 0,
            total_count: 0,
            role: None,
        };
        store.upsert_label(&inbox).await.unwrap();
        let mut mail = Vec::new();
        for index in 0..count {
            let mut envelope = TestEnvelopeBuilder::new()
                .account_id(account.id.clone())
                .build();
            envelope.provider_id = format!("m{index}");
            store.upsert_envelope(&envelope).await.unwrap();
            store
                .set_message_labels(
                    &envelope.id,
                    std::slice::from_ref(&inbox.id),
                    EventSource::Sync,
                )
                .await
                .unwrap();
            store
                .set_read(&envelope.id, false, EventSource::Sync)
                .await
                .unwrap();
            mail.push(envelope);
        }
        store.recalculate_label_counts(&account.id).await.unwrap();
        (store, inbox, mail)
    }

    fn archive(envelope: &mxr_core::Envelope, inbox: &Label) -> MessageChange {
        MessageChange {
            message_id: envelope.id.clone(),
            account_id: envelope.account_id.clone(),
            read: Some(true),
            starred: None,
            add: Vec::new(),
            remove: vec![inbox.id.clone()],
            log: Some(("Archived".into(), None)),
            push: Some(ProviderPush {
                message_id: envelope.id.clone(),
                account_id: envelope.account_id.clone(),
                read: Some(true),
                add: Vec::new(),
                remove: vec!["INBOX".into()],
                back_to: None,
            }),
        }
    }

    fn mark(envelope: &mxr_core::Envelope) -> ModeDoneMark {
        ModeDoneMark {
            account_id: envelope.account_id.clone(),
            thread_id: envelope.thread_id.clone(),
            mode: "updates".into(),
            through: DeskDismissal {
                through_date: 1,
                through_id: *envelope.id.as_uuid(),
                through_count: 1,
                covered: None,
            },
        }
    }

    #[tokio::test]
    async fn undo_records_what_is_stored_when_the_change_is_written() {
        let (store, inbox, mail) = inbox_with(1).await;
        let read_before_it_changed = store.get_envelope(&mail[0].id).await.unwrap().unwrap();
        store
            .set_message_labels(&mail[0].id, &[], EventSource::Sync)
            .await
            .unwrap();
        store
            .set_read(&mail[0].id, true, EventSource::Sync)
            .await
            .unwrap();
        store
            .apply_mail_change(&MailChange {
                messages: vec![archive(&mail[0], &inbox)],
                undo: Some(UndoEntry {
                    mutation_id: "undo-me".into(),
                    kind: UndoableMutationKind::ModeDone,
                    snapshots: vec![UndoEntrySnapshot {
                        message_id: mail[0].id.clone(),
                        account_id: mail[0].account_id.clone(),
                        provider_id: read_before_it_changed.provider_id.clone(),
                        prior_flags_bits: read_before_it_changed.flags.bits(),
                        prior_label_provider_ids: read_before_it_changed.label_provider_ids,
                        uncertain: false,
                        flags_named_as_labels: 0,
                        was_going_to_inbox: false,
                        waiting: None,
                    }],
                    desk: None,
                    applied_at: 0,
                    expires_at: i64::MAX,
                }),
                ..Default::default()
            })
            .await
            .unwrap();

        let entry = store.read_undo_entry("undo-me").await.unwrap().unwrap();
        let snapshot = &entry.snapshots[0];
        assert!(snapshot.prior_label_provider_ids.is_empty());
        assert!(
            MessageFlags::from_bits_retain(snapshot.prior_flags_bits).contains(MessageFlags::READ)
        );
    }

    #[tokio::test]
    async fn a_whole_batch_lands_in_one_commit() {
        let (store, inbox, mail) = inbox_with(40).await;
        let account = mail[0].account_id.clone();
        let before = store.change_feed().seq();

        store
            .apply_mail_change(&MailChange {
                messages: mail.iter().map(|m| archive(m, &inbox)).collect(),
                marks: mail.iter().map(mark).collect(),
                undo: Some(UndoEntry {
                    mutation_id: "undo-me".into(),
                    kind: UndoableMutationKind::ModeDone,
                    snapshots: Vec::new(),
                    desk: None,
                    applied_at: 0,
                    expires_at: i64::MAX,
                }),
                ..Default::default()
            })
            .await
            .unwrap();

        assert_eq!(
            store.change_feed().seq(),
            before + 1,
            "40 messages, their marks, counts and undo are one commit"
        );
        for envelope in &mail {
            let stored = store.get_envelope(&envelope.id).await.unwrap().unwrap();
            assert!(stored.flags.contains(MessageFlags::READ));
            assert!(stored.label_provider_ids.is_empty());
        }
        let labels = store.list_labels_by_account(&account).await.unwrap();
        assert_eq!((labels[0].total_count, labels[0].unread_count), (0, 0));
        assert_eq!(
            store
                .mode_done_marks(&account, "updates")
                .await
                .unwrap()
                .len(),
            40
        );
        assert_eq!(store.queued_pushes(&account, 100).await.unwrap().len(), 40);
        assert!(store.read_undo_entry("undo-me").await.unwrap().is_some());
        assert_eq!(
            store.list_search_reindex_pending(100).await.unwrap().len(),
            40
        );
        assert_eq!(
            store
                .list_events(100, None, Some("mutation"))
                .await
                .unwrap()
                .len(),
            40
        );
    }

    #[tokio::test]
    async fn a_batch_that_fails_part_way_changes_nothing() {
        let (store, inbox, mail) = inbox_with(2).await;
        let account = mail[0].account_id.clone();
        let mut broken = archive(&mail[1], &inbox);
        broken.add = vec![LabelId::new()];

        store
            .apply_mail_change(&MailChange {
                messages: vec![archive(&mail[0], &inbox), broken],
                marks: vec![mark(&mail[0])],
                ..Default::default()
            })
            .await
            .expect_err("a label that does not exist breaks its foreign key");

        let first = store.get_envelope(&mail[0].id).await.unwrap().unwrap();
        assert!(!first.flags.contains(MessageFlags::READ));
        assert_eq!(first.label_provider_ids, ["INBOX"]);
        assert!(store.queued_pushes(&account, 100).await.unwrap().is_empty());
        assert!(store
            .mode_done_marks(&account, "updates")
            .await
            .unwrap()
            .is_empty());
    }
}
