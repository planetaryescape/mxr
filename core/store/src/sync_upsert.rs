//! Batched persistence for a page of synced messages.
//!
//! The per-message path (`upsert_envelope_with_direction` → `insert_body`
//! → `set_message_labels` → `set_message_keywords`) opens and commits
//! around eight transactions per message. Every one of those goes through
//! the single writer connection, so an initial sync of tens of thousands
//! of messages spends most of its time committing. This module runs the
//! same statements, in the same per-message order, sharing one
//! transaction across a chunk of messages.

use crate::body::insert_body_tx;
use crate::keywords::replace_message_keywords_tx;
use crate::message::{find_place_tx, record_location_labels_and_replace_tx, write_envelope_tx};
use mxr_core::id::{LabelId, MessageId, ThreadId};
use mxr_core::types::{Envelope, MessageBody, MessageDirection};
use mxr_core::ArrivalEvidence;

/// One synced message, with everything the store needs to persist it.
///
/// Deliberately not `Clone`: sync builds one of these per message in a
/// page, and copying a page's worth of bodies is what the batched path
/// exists to avoid.
#[derive(Debug)]
pub struct SyncUpsert {
    pub envelope: Envelope,
    pub direction: MessageDirection,
    pub body: MessageBody,
    pub label_ids: Vec<LabelId>,
    /// The provider's receipt time and verdict, stored with the message.
    pub arrival: ArrivalEvidence,
}

impl SyncUpsert {
    /// Point this message's in-memory ids at `stored_id`.
    ///
    /// The store resolves an envelope by `(account_id, provider_id)` and keeps
    /// the id already on disk, so a message whose id derivation changed
    /// between releases comes back under its old id. Everything written after
    /// the envelope — body, attachments, labels, keywords — and everything the
    /// caller does with the envelope afterwards (search index, reply pairs,
    /// the upserted-id list) has to use that id, or it writes against a
    /// `messages` row that does not exist.
    fn retarget(&mut self, stored_id: MessageId) {
        if self.envelope.id == stored_id {
            return;
        }
        self.envelope.id = stored_id.clone();
        self.body.set_message_id(stored_id);
    }
}

/// Messages per transaction. Bounds how long one commit holds the writer
/// lock (other writers — mutations, contacts refresh — queue behind it)
/// while still amortising the commit cost over hundreds of messages.
const UPSERT_CHUNK: usize = 500;

impl super::Store {
    /// Persist a page of synced messages.
    ///
    /// Equivalent to calling the per-message store functions in order, but
    /// batched. A chunk is all-or-nothing: a failure leaves the sync cursor
    /// unadvanced and the page is re-synced.
    ///
    /// Takes the page by mutable reference because the store decides each
    /// message's id: an envelope that matches an existing row by
    /// `(account_id, provider_id)` keeps the stored id, and the entry is
    /// rewritten in place so the caller's own follow-up work — search index,
    /// reply pairs, semantic ingest — uses the same id the rows are under.
    ///
    /// Returns the threads this page emptied out of: a message that moved to
    /// another thread leaves its old one behind, and only the row's prior
    /// `thread_id` names it. Callers report those alongside the threads the
    /// page landed in, so clients drop metadata they cached for a thread that
    /// no longer holds the message.
    pub async fn apply_sync_upserts(
        &self,
        upserts: &mut [SyncUpsert],
    ) -> Result<Vec<ThreadId>, sqlx::Error> {
        self.apply_sync_upserts_with(upserts, |_, _| {}).await
    }

    pub async fn apply_sync_upserts_with(
        &self,
        upserts: &mut [SyncUpsert],
        adjust: impl Fn(&MessageId, &mut SyncUpsert) + Send + Sync,
    ) -> Result<Vec<ThreadId>, sqlx::Error> {
        let mut vacated_threads = Vec::new();
        let _cleanup = self.lock_message_cleanup().await;
        for chunk in upserts.chunks_mut(UPSERT_CHUNK) {
            let mut tx = self.writer().begin_with("BEGIN IMMEDIATE").await?;
            for upsert in chunk {
                let incoming_provider_id = upsert.envelope.provider_id.clone();
                let place = find_place_tx(&mut tx, &upsert.envelope).await?;
                adjust(&place.id, upsert);
                let stored =
                    write_envelope_tx(&mut tx, &upsert.envelope, upsert.direction, place).await?;
                let first_inbox: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM labels WHERE account_id=? AND role='inbox' AND id IN (SELECT value FROM json_each(?)))")
                    .bind(upsert.envelope.account_id.as_str()).bind(crate::encode_json(&upsert.label_ids)?).fetch_one(&mut *tx).await?;
                let arrived_live = upsert.arrival.is_live && !stored.existed;
                upsert.arrival.is_live &= !stored.existed
                    && first_inbox
                    && upsert.direction == MessageDirection::Inbound
                    && !upsert.envelope.flags.contains(mxr_core::MessageFlags::READ);
                vacated_threads.extend(stored.vacated_thread_id);
                upsert.retarget(stored.id);
                upsert.envelope.thread_id = stored.thread_id;
                sqlx::query("DELETE FROM pending_message_forgets WHERE message_id = ?")
                    .bind(upsert.envelope.id.as_str())
                    .execute(&mut *tx)
                    .await?;
                insert_body_tx(&mut tx, &upsert.body).await?;
                crate::message_arrivals::record_message_arrival_tx(
                    &mut tx,
                    &upsert.envelope.id,
                    &upsert.envelope.account_id,
                    &upsert.envelope.from.email,
                    &upsert.arrival,
                    arrived_live,
                )
                .await?;
                let (_effective_labels, location_count) = record_location_labels_and_replace_tx(
                    &mut tx,
                    &upsert.envelope.account_id,
                    &incoming_provider_id,
                    &upsert.envelope.id,
                    &upsert.label_ids,
                    mxr_core::EventSource::Sync,
                )
                .await?;
                if location_count > 1 {
                    upsert.envelope.label_provider_ids =
                        crate::message::message_label_provider_ids_tx(&mut tx, &upsert.envelope.id)
                            .await?;
                }
                replace_message_keywords_tx(
                    &mut tx,
                    &upsert.envelope.id,
                    &upsert.envelope.keywords,
                )
                .await?;
            }
            tx.commit().await?;
        }
        Ok(vacated_threads)
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "tests unwrap fixture setup for direct failures"
    )]

    use super::*;
    use crate::test_fixtures::{test_account, TestEnvelopeBuilder};
    use crate::Store;
    use mxr_core::id::{AttachmentId, MessageId};
    use mxr_core::types::{
        Account, AttachmentDisposition, AttachmentMeta, CalendarMetadata, EventSource, Label,
        LabelKind, MessageFlags, MessageMetadata,
    };
    use std::collections::BTreeSet;

    fn label(account: &Account, name: &str) -> Label {
        Label {
            id: mxr_core::id::LabelId::from_scoped_provider_id(&account.id, "fake", name),
            account_id: account.id.clone(),
            name: name.to_string(),
            kind: LabelKind::User,
            color: None,
            provider_id: name.to_string(),
            unread_count: 0,
            total_count: 0,
            role: None,
        }
    }

    /// A message that exercises every write the batched path performs:
    /// attachments, a List-Id promoted onto `messages`, a calendar invite,
    /// labels, and keywords.
    fn upsert(
        account: &Account,
        index: usize,
        label_ids: Vec<mxr_core::id::LabelId>,
    ) -> SyncUpsert {
        let mut envelope = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .flags(MessageFlags::READ)
            .build();
        envelope.id =
            MessageId::from_scoped_provider_id(&account.id, "fake", &format!("m-{index}"));
        envelope.provider_id = format!("m-{index}");
        envelope.subject = format!("Subject {index}");
        envelope.label_provider_ids = vec!["work".to_string()];
        envelope.keywords = BTreeSet::from([format!("$Keyword{index}"), "$Forwarded".to_string()]);

        let metadata = MessageMetadata {
            list_id: Some(format!("list-{index}.example")),
            calendar: Some(CalendarMetadata {
                uid: Some(format!("invite-{index}")),
                method: Some("REQUEST".to_string()),
                summary: Some("Standup".to_string()),
                ..Default::default()
            }),
            ..Default::default()
        };

        let body = MessageBody {
            message_id: envelope.id.clone(),
            text_plain: Some(format!("Body {index}")),
            text_html: Some(format!("<p>Body {index}</p>")),
            attachments: vec![AttachmentMeta {
                id: AttachmentId::from_provider_id("fake", &format!("att-{index}")),
                message_id: envelope.id.clone(),
                filename: format!("file-{index}.pdf"),
                mime_type: "application/pdf".to_string(),
                disposition: AttachmentDisposition::Attachment,
                content_id: None,
                content_location: None,
                size_bytes: 42,
                local_path: None,
                provider_id: format!("att-{index}"),
            }],
            fetched_at: chrono::Utc::now(),
            metadata,
        };

        SyncUpsert {
            envelope,
            direction: MessageDirection::Inbound,
            body,
            label_ids,
            arrival: Default::default(),
        }
    }

    #[tokio::test]
    async fn mail_first_seen_outside_inbox_never_becomes_a_live_alert_on_refetch() {
        let account = test_account();
        let store = Store::in_memory().await.expect("synthetic store");
        store.insert_account(&account).await.expect("account");
        let mut inbox = label(&account, "INBOX");
        inbox.role = Some(mxr_core::Role::Inbox);
        store.upsert_label(&inbox).await.expect("inbox");
        let mut page = [upsert(&account, 1, vec![])];
        page[0].envelope.flags.remove(MessageFlags::READ);
        page[0].arrival.is_live = true;
        store
            .apply_sync_upserts(&mut page)
            .await
            .expect("first non-inbox arrival");
        assert!(
            !store
                .message_arrival(&page[0].envelope.id)
                .await
                .expect("arrival")
                .expect("stored")
                .is_live
        );
        page[0].label_ids = vec![inbox.id.clone()];
        page[0].arrival.is_live = true;
        store
            .apply_sync_upserts(&mut page)
            .await
            .expect("later inbox refetch");
        assert!(
            !store
                .message_arrival(&page[0].envelope.id)
                .await
                .expect("arrival")
                .expect("stored")
                .is_live
        );
        let mut fresh = [upsert(&account, 2, vec![inbox.id])];
        fresh[0].envelope.flags.remove(MessageFlags::READ);
        fresh[0].arrival.is_live = true;
        store
            .apply_sync_upserts(&mut fresh)
            .await
            .expect("new unread Inbox mail");
        assert!(
            store
                .message_arrival(&fresh[0].envelope.id)
                .await
                .expect("arrival")
                .expect("stored")
                .is_live
        );
    }

    /// Background model work keys off `arrived_live`: any mail a live page
    /// stores first, read or outside the Inbox included. A backfilled message
    /// stays backfill when a later live page refetches it.
    #[tokio::test]
    async fn only_mail_a_live_page_stores_first_arrived_live() {
        let account = test_account();
        let store = Store::in_memory().await.expect("synthetic store");
        store.insert_account(&account).await.expect("account");

        let mut backfilled = [upsert(&account, 1, vec![])];
        store
            .apply_sync_upserts(&mut backfilled)
            .await
            .expect("backfill page");
        backfilled[0].arrival.is_live = true;
        store
            .apply_sync_upserts(&mut backfilled)
            .await
            .expect("live refetch");
        let backfilled_id = &backfilled[0].envelope.id;
        assert!(!store.message_arrived_live(backfilled_id).await.unwrap());

        let mut read_outside_inbox = [upsert(&account, 2, vec![])];
        read_outside_inbox[0].arrival.is_live = true;
        store
            .apply_sync_upserts(&mut read_outside_inbox)
            .await
            .expect("live page");
        let live_id = &read_outside_inbox[0].envelope.id;
        assert!(store.message_arrived_live(live_id).await.unwrap());
        assert!(
            !store
                .message_arrival(live_id)
                .await
                .unwrap()
                .unwrap()
                .is_live,
            "read mail outside the Inbox is no live alert"
        );
    }

    /// A synced message whose id was deleted earlier (an IMAP UID reused
    /// under the same folder) is live again, so the cleanup owed to the
    /// deleted message is dropped with the upsert.
    #[tokio::test]
    async fn a_synced_message_cancels_cleanup_owed_to_its_id() {
        let account = test_account();
        let store = Store::in_memory().await.unwrap();
        store.insert_account(&account).await.unwrap();
        store
            .apply_sync_upserts(&mut [upsert(&account, 1, vec![])])
            .await
            .unwrap();
        store
            .delete_messages_and_derived(&account.id, &["m-1".to_string()])
            .await
            .unwrap();
        assert_eq!(
            store.list_pending_message_forgets(10).await.unwrap().len(),
            1
        );

        store
            .apply_sync_upserts(&mut [upsert(&account, 1, vec![])])
            .await
            .unwrap();

        assert!(store
            .list_pending_message_forgets(10)
            .await
            .unwrap()
            .is_empty());
    }

    /// Sync storing messages waits while a cleanup holds the lock between
    /// its live check and its removal.
    #[tokio::test]
    async fn sync_upserts_wait_for_a_cleanup_in_progress() {
        let account = test_account();
        let store = std::sync::Arc::new(Store::in_memory().await.unwrap());
        store.insert_account(&account).await.unwrap();
        let cleanup = store.lock_message_cleanup().await;
        let sync_store = store.clone();
        let sync_account = account.clone();
        let sync = tokio::spawn(async move {
            sync_store
                .apply_sync_upserts(&mut [upsert(&sync_account, 1, vec![])])
                .await
                .unwrap();
        });
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(!sync.is_finished(), "sync stored a message mid-cleanup");
        drop(cleanup);
        sync.await.unwrap();
    }

    /// The batched path must leave exactly the rows the per-message store
    /// calls leave — that equivalence is what lets sync use it for every
    /// provider.
    #[tokio::test]
    async fn batched_upserts_match_the_per_message_path() {
        let account = test_account();
        let batched = Store::in_memory().await.unwrap();
        let per_message = Store::in_memory().await.unwrap();
        let work = label(&account, "work");

        for store in [&batched, &per_message] {
            store.insert_account(&account).await.unwrap();
            store.upsert_label(&work).await.unwrap();
        }

        let mut upserts: Vec<SyncUpsert> = (0..3)
            .map(|index| upsert(&account, index, vec![work.id.clone()]))
            .collect();

        batched.apply_sync_upserts(&mut upserts).await.unwrap();
        for item in &upserts {
            per_message
                .upsert_envelope_with_direction(&item.envelope, item.direction)
                .await
                .unwrap();
            per_message.insert_body(&item.body).await.unwrap();
            per_message
                .set_message_labels(&item.envelope.id, &item.label_ids, EventSource::Sync)
                .await
                .unwrap();
            per_message
                .set_message_keywords(&item.envelope.id, &item.envelope.keywords)
                .await
                .unwrap();
        }

        for item in &upserts {
            let id = &item.envelope.id;
            assert_eq!(
                format!("{:?}", batched.get_envelope(id).await.unwrap()),
                format!("{:?}", per_message.get_envelope(id).await.unwrap()),
                "envelope rows differ"
            );
            assert_eq!(
                format!("{:?}", batched.get_body(id).await.unwrap()),
                format!("{:?}", per_message.get_body(id).await.unwrap()),
                "body/attachment rows differ"
            );
            assert_eq!(
                batched.get_message_keywords(id).await.unwrap(),
                per_message.get_message_keywords(id).await.unwrap(),
                "keyword rows differ"
            );
            assert_eq!(
                batched
                    .get_calendar_invite_for_message(id)
                    .await
                    .unwrap()
                    .map(|invite| invite.metadata),
                per_message
                    .get_calendar_invite_for_message(id)
                    .await
                    .unwrap()
                    .map(|invite| invite.metadata),
                "calendar invite rows differ"
            );
        }
        assert_eq!(
            batched.count_message_labels().await.unwrap(),
            per_message.count_message_labels().await.unwrap(),
        );
    }

    /// A row written before 0.4.52 lives under an unscoped id, so a re-sync
    /// computes a different `MessageId` for the same
    /// `(account_id, provider_id)`. The natural key is UNIQUE, so the stored
    /// id wins: the page must land under the id already on disk, with every
    /// dependent row attached to it, and nothing left under the incoming id.
    #[tokio::test]
    async fn a_legacy_row_under_a_different_id_keeps_its_id_and_takes_the_new_page() {
        let account = test_account();
        let work = label(&account, "work");
        let store = Store::in_memory().await.unwrap();
        store.insert_account(&account).await.unwrap();
        store.upsert_label(&work).await.unwrap();

        let mut legacy = vec![upsert(&account, 0, Vec::new())];
        let legacy_id = MessageId::from_provider_id("fake", &legacy[0].envelope.provider_id);
        legacy[0].envelope.id = legacy_id.clone();
        legacy[0].body.message_id = legacy_id.clone();
        legacy[0].body.attachments.clear();
        store.apply_sync_upserts(&mut legacy).await.unwrap();

        let mut current = vec![upsert(&account, 0, vec![work.id.clone()])];
        let incoming_id = current[0].envelope.id.clone();
        assert_ne!(incoming_id, legacy_id, "the two derivations must differ");
        current[0].envelope.subject = "Subject 0 resynced".to_string();
        store.apply_sync_upserts(&mut current).await.unwrap();

        assert_eq!(
            store.count_messages_by_account(&account.id).await.unwrap(),
            1,
            "the re-sync must update the legacy row, not add a second one"
        );
        assert_eq!(current[0].envelope.id, legacy_id);
        assert_eq!(current[0].body.message_id, legacy_id);
        assert!(current[0]
            .body
            .attachments
            .iter()
            .all(|attachment| attachment.message_id == legacy_id));

        assert!(store.get_envelope(&incoming_id).await.unwrap().is_none());
        let envelope = store
            .get_envelope(&legacy_id)
            .await
            .unwrap()
            .expect("legacy row");
        assert_eq!(envelope.subject, "Subject 0 resynced");
        let body = store.get_body(&legacy_id).await.unwrap().expect("body");
        assert_eq!(body.text_plain.as_deref(), Some("Body 0"));
        assert_eq!(body.attachments.len(), 1);
        assert_eq!(body.attachments[0].message_id, legacy_id);
        assert_eq!(store.count_message_labels().await.unwrap(), 1);
        assert!(!store
            .get_message_keywords(&legacy_id)
            .await
            .unwrap()
            .is_empty());
        assert!(store.get_body(&incoming_id).await.unwrap().is_none());
    }

    /// Re-running a page (the provider resends it after a failed chunk) must
    /// replace rather than duplicate.
    #[tokio::test]
    async fn re_applying_a_page_is_idempotent() {
        let account = test_account();
        let store = Store::in_memory().await.unwrap();
        store.insert_account(&account).await.unwrap();
        let work = label(&account, "work");
        store.upsert_label(&work).await.unwrap();

        let mut upserts: Vec<SyncUpsert> = (0..2)
            .map(|index| upsert(&account, index, vec![work.id.clone()]))
            .collect();
        store.apply_sync_upserts(&mut upserts).await.unwrap();
        store.apply_sync_upserts(&mut upserts).await.unwrap();

        assert_eq!(
            store.count_messages_by_account(&account.id).await.unwrap(),
            2
        );
        assert_eq!(store.count_message_labels().await.unwrap(), 2);
        let body = store
            .get_body(&upserts[0].envelope.id)
            .await
            .unwrap()
            .expect("body");
        assert_eq!(body.attachments.len(), 1);
    }

    #[tokio::test]
    async fn batch_sync_records_inbox_departures_without_inventing_historical_archives() {
        let account = test_account();
        let store = Store::in_memory().await.unwrap();
        store.insert_account(&account).await.unwrap();
        let inbox = label(&account, "INBOX");
        store.upsert_label(&inbox).await.unwrap();
        let mut page = [
            upsert(&account, 1, vec![inbox.id.clone()]),
            upsert(&account, 2, vec![]),
        ];
        store.apply_sync_upserts(&mut page).await.unwrap();
        let ids: Vec<_> = page.iter().map(|item| item.envelope.id.clone()).collect();
        assert!(store
            .externally_filed_messages(None, &ids)
            .await
            .unwrap()
            .is_empty());
        page[0].label_ids.clear();
        store.apply_sync_upserts(&mut page).await.unwrap();
        let filed = store
            .externally_filed_messages(Some(&account.id), &ids)
            .await
            .unwrap();
        assert_eq!(filed.len(), 1);
        assert!(filed.contains_key(&ids[0]));
        assert!(!filed.contains_key(&ids[1]));
        page[0].label_ids.push(inbox.id);
        store.apply_sync_upserts(&mut page).await.unwrap();
        assert!(store
            .externally_filed_messages(None, &ids)
            .await
            .unwrap()
            .is_empty());
    }

    #[tokio::test]
    async fn legacy_gmail_imap_row_reconciles_on_move_and_local_label_removal_persists() {
        let store = Store::in_memory().await.unwrap();
        let account = test_account();
        store.insert_account(&account).await.unwrap();
        let inbox = label(&account, "INBOX");
        let work = label(&account, "Work");
        store.upsert_label(&inbox).await.unwrap();
        store.upsert_label(&work).await.unwrap();

        let legacy_id = MessageId::from_scoped_provider_id(&account.id, "imap", "INBOX:42");
        let mut legacy_env = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .build();
        legacy_env.id = legacy_id.clone();
        legacy_env.provider_id = "INBOX:42".to_string();
        legacy_env.message_id_header = Some("<gm-legacy@example.com>".to_string());
        legacy_env.from.email = "alice@example.com".to_string();
        legacy_env.subject = "Legacy Gmail IMAP".to_string();
        store.upsert_envelope(&legacy_env).await.unwrap();
        store
            .set_message_labels(
                &legacy_id,
                std::slice::from_ref(&inbox.id),
                EventSource::Sync,
            )
            .await
            .unwrap();

        let moved_gm_id = MessageId::from_scoped_provider_id(&account.id, "imap:gm", "987654321");
        let mut moved_env = legacy_env.clone();
        moved_env.id = moved_gm_id;
        moved_env.provider_id = "Work:99".to_string();
        let mut page = vec![SyncUpsert {
            envelope: moved_env,
            direction: MessageDirection::Inbound,
            body: mxr_core::types::MessageBody {
                message_id: legacy_id.clone(),
                text_plain: Some("body".to_string()),
                text_html: None,
                attachments: vec![],
                fetched_at: chrono::Utc::now(),
                metadata: MessageMetadata::default(),
            },
            label_ids: vec![work.id.clone()],
            arrival: ArrivalEvidence::default(),
        }];
        store.apply_sync_upserts(&mut page).await.unwrap();
        assert_eq!(page[0].envelope.id, legacy_id);
        assert_eq!(page[0].envelope.provider_id, "Work:99");
        assert_eq!(page[0].label_ids, vec![work.id.clone()]);

        store
            .remove_message_label(&legacy_id, &inbox.id, EventSource::User)
            .await
            .unwrap();

        store.apply_sync_upserts(&mut page).await.unwrap();
        let labels_after_resync = store.get_message_label_ids(&legacy_id).await.unwrap();
        assert_eq!(labels_after_resync, vec![work.id.clone()]);

        let archive = label(&account, "Archive");
        store.upsert_label(&archive).await.unwrap();
        let mut second_move_env = legacy_env.clone();
        second_move_env.id =
            MessageId::from_scoped_provider_id(&account.id, "imap:gm", "987654321");
        second_move_env.provider_id = "Archive:105".to_string();
        second_move_env.thread_id = ThreadId::new();
        let mut second_page = vec![SyncUpsert {
            envelope: second_move_env,
            direction: MessageDirection::Inbound,
            body: mxr_core::types::MessageBody {
                message_id: legacy_id.clone(),
                text_plain: Some("body".to_string()),
                text_html: None,
                attachments: vec![],
                fetched_at: chrono::Utc::now(),
                metadata: MessageMetadata::default(),
            },
            label_ids: vec![archive.id.clone()],
            arrival: ArrivalEvidence::default(),
        }];
        store.apply_sync_upserts(&mut second_page).await.unwrap();
        assert_eq!(second_page[0].envelope.id, legacy_id);
        assert_eq!(second_page[0].envelope.thread_id, legacy_env.thread_id);

        sqlx::query("DELETE FROM labels WHERE id = ?")
            .bind(work.id.as_str())
            .execute(store.writer())
            .await
            .unwrap();
        let deleted = store
            .delete_messages_and_derived(&account.id, &["INBOX:42".to_string()])
            .await
            .unwrap();
        assert_eq!(deleted.retained_message_ids, vec![legacy_id.clone()]);
        assert_eq!(
            store.get_message_label_ids(&legacy_id).await.unwrap(),
            vec![archive.id]
        );
    }

    #[tokio::test]
    async fn secondary_copy_preserves_primary_flags_and_distinct_msgid_collision_stays_separate() {
        let store = Store::in_memory().await.unwrap();
        let account = test_account();
        store.insert_account(&account).await.unwrap();
        let inbox = label(&account, "INBOX");
        let work = label(&account, "Work");
        store.upsert_label(&inbox).await.unwrap();
        store.upsert_label(&work).await.unwrap();

        let shared_id =
            MessageId::from_scoped_provider_id(&account.id, "imap:msgid", "dup@example.com");
        let mut inbox_env = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .flags(MessageFlags::empty())
            .build();
        inbox_env.id = shared_id.clone();
        inbox_env.provider_id = "INBOX:10".to_string();
        inbox_env.message_id_header = Some("<dup@example.com>".to_string());
        inbox_env.from.email = "alice@example.com".to_string();
        inbox_env.subject = "Original".to_string();
        store.upsert_envelope(&inbox_env).await.unwrap();
        store
            .set_location_message_labels(
                &account.id,
                "INBOX:10",
                &shared_id,
                std::slice::from_ref(&inbox.id),
                EventSource::Sync,
            )
            .await
            .unwrap();

        let mut work_copy = inbox_env.clone();
        work_copy.provider_id = "Work:20".to_string();
        work_copy.flags = MessageFlags::READ;
        store.upsert_envelope(&work_copy).await.unwrap();
        let stored_primary = store.get_envelope(&shared_id).await.unwrap().unwrap();
        assert_eq!(stored_primary.provider_id, "INBOX:10");
        assert!(!stored_primary.flags.contains(MessageFlags::READ));

        let mut distinct = inbox_env.clone();
        distinct.provider_id = "INBOX:11".to_string();
        distinct.from.email = "bob@example.com".to_string();
        distinct.subject = "Different message".to_string();
        let distinct_id = store.upsert_envelope(&distinct).await.unwrap();
        assert_ne!(distinct_id, shared_id);
        assert_eq!(
            store
                .get_envelope(&shared_id)
                .await
                .unwrap()
                .unwrap()
                .subject,
            "Original"
        );
        assert_eq!(
            store
                .get_envelope(&distinct_id)
                .await
                .unwrap()
                .unwrap()
                .subject,
            "Different message"
        );
    }

    #[tokio::test]
    async fn a_reused_folder_number_never_turns_one_message_into_another() {
        let store = Store::in_memory().await.unwrap();
        let account = test_account();
        store.insert_account(&account).await.unwrap();
        let inbox = label(&account, "INBOX");
        store.upsert_label(&inbox).await.unwrap();
        let mail = |name: &str, uid: u32| {
            let id = MessageId::from_scoped_provider_id(
                &account.id,
                "imap:msgid",
                &format!("{name}@example.com"),
            );
            let mut envelope = TestEnvelopeBuilder::new()
                .account_id(account.id.clone())
                .build();
            envelope.id = id.clone();
            envelope.provider_id = format!("INBOX:{uid}");
            envelope.subject = name.into();
            envelope.message_id_header = Some(format!("<{name}@example.com>"));
            SyncUpsert {
                envelope,
                direction: MessageDirection::Inbound,
                body: MessageBody {
                    message_id: id,
                    text_plain: Some(name.into()),
                    text_html: None,
                    attachments: Vec::new(),
                    fetched_at: chrono::Utc::now(),
                    metadata: MessageMetadata::default(),
                },
                label_ids: vec![inbox.id.clone()],
                arrival: Default::default(),
            }
        };
        let read = async |id: &MessageId| {
            let stored = store.get_envelope(id).await.unwrap().unwrap();
            (stored.subject, stored.provider_id)
        };
        let mut before = [mail("invoice", 1), mail("holiday", 2)];
        store.apply_sync_upserts(&mut before).await.unwrap();
        let [invoice, holiday] = before.map(|upsert| upsert.envelope.id);

        store
            .apply_sync_upserts(&mut [mail("holiday", 1)])
            .await
            .unwrap();

        assert_eq!(read(&holiday).await, ("holiday".into(), "INBOX:1".into()));
        let (subject, provider_id) = read(&invoice).await;
        assert_eq!(subject, "invoice");
        assert_ne!(provider_id, "INBOX:1", "that number is another message now");

        store
            .apply_sync_upserts(&mut [mail("invoice", 3)])
            .await
            .unwrap();

        assert_eq!(read(&invoice).await, ("invoice".into(), "INBOX:3".into()));
        assert_eq!(read(&holiday).await, ("holiday".into(), "INBOX:1".into()));
    }
}
