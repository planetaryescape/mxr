use crate::{test_fixtures::*, Store};
use mxr_core::{AccountId, MessageDirection, ThreadId};

async fn revisions(
    store: &Store,
    account: &AccountId,
    thread: &ThreadId,
) -> std::collections::HashMap<ThreadId, i64> {
    store
        .assessment_thread_revisions(account, std::slice::from_ref(thread))
        .await
        .unwrap()
}

async fn acknowledge_all(store: &Store, account: &AccountId) {
    let mut after = None;
    loop {
        let page = store
            .dirty_assessment_threads(account, after.as_deref())
            .await
            .unwrap();
        let Some(last) = page.last() else { break };
        after = Some(last.as_str());
        let expected = store
            .assessment_thread_revisions(account, &page)
            .await
            .unwrap();
        assert!(store
            .save_assessment_batch(account, &expected, &[])
            .await
            .unwrap());
    }
}

#[tokio::test]
async fn settled_accounts_check_both_dirty_threads_and_new_sender_revisions() {
    let store = Store::in_memory().await.unwrap();
    let account = test_account();
    store.insert_account(&account).await.unwrap();
    let previous = store.assessment_input_revision().await.unwrap();
    let mut other = test_account();
    other.email = "other@example.com".into();
    other.name = "Other".into();
    store.insert_account(&other).await.unwrap();
    let mail = TestEnvelopeBuilder::new()
        .account_id(account.id.clone())
        .build();
    store
        .upsert_envelope_with_direction(&mail, MessageDirection::Inbound)
        .await
        .unwrap();
    assert!(store
        .assessment_changes_since(&account.id, previous)
        .await
        .unwrap());
    assert!(!store
        .assessment_changes_since(&other.id, previous)
        .await
        .unwrap());
    acknowledge_all(&store, &account.id).await;
    let settled = store.assessment_input_revision().await.unwrap();
    assert!(!store
        .assessment_changes_since(&account.id, settled)
        .await
        .unwrap());
    sqlx::query("INSERT INTO assessment_sender_inputs (account_id, email, revision) VALUES (?1, lower(?2), ?3) ON CONFLICT(account_id, email) DO UPDATE SET revision = excluded.revision")
        .bind(account.id.as_str()).bind(&mail.from.email).bind(settled + 1).execute(store.writer()).await.unwrap();
    assert!(store
        .assessment_changes_since(&account.id, settled)
        .await
        .unwrap());
    assert_eq!(
        store
            .dirty_assessment_threads(&account.id, None)
            .await
            .unwrap(),
        vec![mail.thread_id.clone()]
    );
    assert_eq!(
        store
            .dirty_assessment_threads_since(&account.id, None, settled)
            .await
            .unwrap(),
        vec![mail.thread_id]
    );
    assert!(store
        .dirty_assessment_threads_since(&account.id, None, settled + 1)
        .await
        .unwrap()
        .is_empty());
}

async fn mail_from(
    store: &Store,
    owner: &AccountId,
    from: &str,
    direction: MessageDirection,
) -> ThreadId {
    let mut mail = TestEnvelopeBuilder::new().account_id(owner.clone()).build();
    mail.provider_id = mail.id.as_str();
    mail.from.email = from.into();
    store
        .upsert_envelope_with_direction(&mail, direction)
        .await
        .unwrap();
    mail.thread_id
}

#[tokio::test]
async fn threads_changed_since_a_settled_revision_match_the_full_scan_page_by_page() {
    let store = Store::in_memory().await.unwrap();
    let account = test_account();
    store.insert_account(&account).await.unwrap();
    let mut other = test_account();
    other.email = "other@example.com".into();
    other.name = "Other".into();
    store.insert_account(&other).await.unwrap();
    for _ in 0..120 {
        mail_from(
            &store,
            &account.id,
            "Busy@Example.com",
            MessageDirection::Inbound,
        )
        .await;
    }
    mail_from(
        &store,
        &account.id,
        "quiet@example.com",
        MessageDirection::Inbound,
    )
    .await;
    mail_from(
        &store,
        &account.id,
        "busy@example.com",
        MessageDirection::Outbound,
    )
    .await;
    mail_from(
        &store,
        &other.id,
        "busy@example.com",
        MessageDirection::Inbound,
    )
    .await;
    acknowledge_all(&store, &account.id).await;
    acknowledge_all(&store, &other.id).await;
    let settled = store.assessment_input_revision().await.unwrap();
    assert!(store
        .dirty_assessment_threads_since(&account.id, None, settled)
        .await
        .unwrap()
        .is_empty());

    let arrived = mail_from(
        &store,
        &account.id,
        "busy@example.com",
        MessageDirection::Inbound,
    )
    .await;
    let sent = mail_from(
        &store,
        &account.id,
        "quiet@example.com",
        MessageDirection::Outbound,
    )
    .await;

    let mut after: Option<String> = None;
    let mut pages = 0;
    let mut seen = Vec::new();
    loop {
        let full = store
            .dirty_assessment_threads(&account.id, after.as_deref())
            .await
            .unwrap();
        let since = store
            .dirty_assessment_threads_since(&account.id, after.as_deref(), settled)
            .await
            .unwrap();
        assert_eq!(since, full);
        let Some(last) = full.last() else { break };
        after = Some(last.as_str());
        seen.extend(full);
        pages += 1;
    }
    assert_eq!(pages, 2);
    assert_eq!(seen.len(), 123);
    assert!(seen.contains(&arrived) && seen.contains(&sent));
    assert!(store
        .dirty_assessment_threads_since(&other.id, None, settled)
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn dirty_pages_keep_oversized_threads_whole_and_resume_at_the_next_thread() {
    assert_dirty_page(512 * 1024 + 1, 1).await;
}

#[tokio::test]
async fn dirty_pages_defer_the_next_thread_only_when_it_exceeds_the_remaining_budget() {
    assert_dirty_page(0, 2).await;
    assert_dirty_page(1, 1).await;
}

async fn assert_dirty_page(html_bytes: usize, first_page_len: usize) {
    let store = Store::in_memory().await.unwrap();
    let account = test_account();
    store.insert_account(&account).await.unwrap();
    let mut expected = Vec::new();
    for _ in 0..2 {
        let mut mail = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .build();
        mail.provider_id = mail.id.as_str();
        store
            .upsert_envelope_with_direction(&mail, MessageDirection::Inbound)
            .await
            .unwrap();
        store
            .insert_body(&mxr_core::MessageBody {
                message_id: mail.id,
                text_plain: Some("x".repeat(512 * 1024)),
                text_html: Some("y".repeat(html_bytes)),
                attachments: vec![],
                fetched_at: mail.date,
                metadata: Default::default(),
            })
            .await
            .unwrap();
        expected.push(mail.thread_id);
    }
    expected.sort_by_key(ThreadId::as_str);
    let first = store
        .dirty_assessment_threads(&account.id, None)
        .await
        .unwrap();
    assert_eq!(first, expected[..first_page_len]);
    let second = store
        .dirty_assessment_threads(&account.id, Some(&first.last().unwrap().as_str()))
        .await
        .unwrap();
    assert_eq!(second, expected[first_page_len..]);
}

#[tokio::test]
async fn unstamped_assessment_migration_preserves_existing_thread_generations() {
    let store = Store::in_memory().await.unwrap();
    let account = test_account();
    store.insert_account(&account).await.unwrap();
    let mut messages = Vec::new();
    for _ in 0..2 {
        let mail = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .build();
        store
            .upsert_envelope_with_direction(&mail, MessageDirection::Inbound)
            .await
            .unwrap();
        messages.push(mail);
    }
    acknowledge_all(&store, &account.id).await;
    sqlx::query("UPDATE messages SET subject = 'changed evidence' WHERE id = ?")
        .bind(messages[0].id.as_str())
        .execute(store.writer())
        .await
        .unwrap();
    let snapshot =
        "SELECT thread_id, revision, dirty FROM assessment_thread_inputs ORDER BY thread_id";
    let before: Vec<(String, i64, i64)> = sqlx::query_as(snapshot)
        .fetch_all(store.reader())
        .await
        .unwrap();
    assert_eq!(before.len(), 2);
    assert!(before.iter().all(|(_, revision, _)| *revision > 0));
    assert!(before.iter().any(|(_, _, dirty)| *dirty == 0));
    assert!(before.iter().any(|(_, _, dirty)| *dirty == 1));
    sqlx::query("DELETE FROM schema_migrations WHERE version = 97")
        .execute(store.writer())
        .await
        .unwrap();
    store.run_migrations().await.unwrap();
    let after: Vec<(String, i64, i64)> = sqlx::query_as(snapshot)
        .fetch_all(store.reader())
        .await
        .unwrap();
    assert_eq!(after, before);
    let stamps: i64 =
        sqlx::query_scalar("SELECT count(*) FROM schema_migrations WHERE version = 97")
            .fetch_one(store.reader())
            .await
            .unwrap();
    assert_eq!(stamps, 1);
}

#[tokio::test]
async fn idle_batch_checks_stale_generations_without_acquiring_the_writer() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(&dir.path().join("idle.db")).await.unwrap();
    let account = test_account();
    store.insert_account(&account).await.unwrap();
    let mail = TestEnvelopeBuilder::new()
        .account_id(account.id.clone())
        .build();
    store
        .upsert_envelope_with_direction(&mail, MessageDirection::Inbound)
        .await
        .unwrap();
    acknowledge_all(&store, &account.id).await;
    let old = revisions(&store, &account.id, &mail.thread_id).await;
    let tx = store.writer().begin_with("BEGIN IMMEDIATE").await.unwrap();
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(1),
        store.save_assessment_batch(&account.id, &old, &[]),
    )
    .await
    .expect("idle CAS must use the separate reader pool")
    .unwrap();
    assert!(result);
    tx.rollback().await.unwrap();
    sqlx::query("UPDATE messages SET subject = 'changed' WHERE id = ?")
        .bind(mail.id.as_str())
        .execute(store.writer())
        .await
        .unwrap();
    acknowledge_all(&store, &account.id).await;
    let tx = store.writer().begin_with("BEGIN IMMEDIATE").await.unwrap();
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(1),
        store.save_assessment_batch(&account.id, &old, &[]),
    )
    .await
    .expect("stale settled CAS must reject through the reader pool")
    .unwrap();
    assert!(
        !result,
        "empty answers do not waive the store's generation contract"
    );
    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn a_screener_decision_reassesses_only_the_threads_its_sender_is_in() {
    let store = Store::in_memory().await.unwrap();
    let account = test_account();
    store.insert_account(&account).await.unwrap();
    let address = |email: &str| mxr_core::types::Address {
        name: None,
        email: email.into(),
    };
    let mut threads = Vec::new();
    for (from, to, cc) in [
        ("Sam@Example.com", "me@example.com", None),
        ("me@example.com", "sam@example.com", None),
        (
            "other@example.com",
            "me@example.com",
            Some("sam@example.com"),
        ),
        ("other@example.com", "me@example.com", None),
    ] {
        let mut mail = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .build();
        mail.provider_id = mail.id.as_str();
        mail.from = address(from);
        mail.to = vec![address(to)];
        mail.cc = cc.map(address).into_iter().collect();
        store
            .upsert_envelope_with_direction(&mail, MessageDirection::Unknown)
            .await
            .unwrap();
        threads.push(mail.thread_id);
    }
    acknowledge_all(&store, &account.id).await;
    let mut involved = threads[..3].to_vec();
    involved.sort_by_key(ThreadId::as_str);

    let mut decision = crate::ScreenerDecision {
        account_id: account.id.clone(),
        sender_email: "sam@example.com".into(),
        disposition: crate::ScreenerDisposition::Allow,
        route_label: None,
        decided_at: chrono::Utc::now(),
    };
    store.set_screener_decision(&decision).await.unwrap();
    let dirty = store
        .dirty_assessment_threads(&account.id, None)
        .await
        .unwrap();
    assert_eq!(dirty, involved, "a new decision");

    acknowledge_all(&store, &account.id).await;
    decision.disposition = crate::ScreenerDisposition::Deny;
    store.set_screener_decision(&decision).await.unwrap();
    let dirty = store
        .dirty_assessment_threads(&account.id, None)
        .await
        .unwrap();
    assert_eq!(dirty, involved, "a changed decision");

    acknowledge_all(&store, &account.id).await;
    store
        .delete_screener_decision(&account.id, "sam@example.com")
        .await
        .unwrap();
    let dirty = store
        .dirty_assessment_threads(&account.id, None)
        .await
        .unwrap();
    assert_eq!(dirty, involved, "a cleared decision");
}

#[tokio::test]
async fn a_sent_message_does_not_reassess_the_other_threads_you_wrote_in() {
    let store = Store::in_memory().await.unwrap();
    let account = test_account();
    store.insert_account(&account).await.unwrap();
    let send = |from: &str, to: &str| {
        let mut mail = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .build();
        mail.provider_id = mail.id.as_str();
        mail.from.email = from.into();
        mail.to = vec![mxr_core::types::Address {
            name: None,
            email: to.into(),
        }];
        mail
    };
    for (mail, direction) in [
        (
            send("me@example.com", "other@example.com"),
            MessageDirection::Outbound,
        ),
        (
            send("sam@example.com", "me@example.com"),
            MessageDirection::Inbound,
        ),
    ] {
        store
            .upsert_envelope_with_direction(&mail, direction)
            .await
            .unwrap();
    }
    let from_sam = store
        .dirty_assessment_threads(&account.id, None)
        .await
        .unwrap()[1]
        .clone();
    acknowledge_all(&store, &account.id).await;

    let sent = send("me@example.com", "sam@example.com");
    store
        .upsert_envelope_with_direction(&sent, MessageDirection::Outbound)
        .await
        .unwrap();

    let dirty = store
        .dirty_assessment_threads(&account.id, None)
        .await
        .unwrap();
    assert_eq!(
        dirty,
        vec![from_sam, sent.thread_id],
        "only the sent thread and the recipient's own mail"
    );
}

async fn busy_sender(store: &Store, account: &AccountId) -> crate::UnsettledSender {
    let unsettled = store
        .unsettled_assessment_senders(account, 10)
        .await
        .unwrap();
    assert_eq!(unsettled.len(), 1, "{unsettled:?}");
    assert_eq!(unsettled[0].email, "busy@example.com");
    unsettled[0].clone()
}

async fn settle(store: &Store, account: &AccountId, sender: &crate::UnsettledSender, facts: &str) {
    assert_eq!(
        store
            .settle_assessment_senders(
                account,
                &[(sender.email.clone(), sender.revision, facts.to_string())],
            )
            .await
            .unwrap(),
        1
    );
}

#[tokio::test]
async fn a_sender_with_the_same_facts_gets_its_last_revision_back() {
    let store = Store::in_memory().await.unwrap();
    let account = test_account();
    store.insert_account(&account).await.unwrap();
    let first = mail_from(
        &store,
        &account.id,
        "Busy@Example.com",
        MessageDirection::Inbound,
    )
    .await;
    let sender = busy_sender(&store, &account.id).await;
    settle(&store, &account.id, &sender, "known").await;
    acknowledge_all(&store, &account.id).await;
    assert!(store
        .unsettled_assessment_senders(&account.id, 10)
        .await
        .unwrap()
        .is_empty());
    let settled = revisions(&store, &account.id, &first).await;

    let second = mail_from(
        &store,
        &account.id,
        "busy@example.com",
        MessageDirection::Inbound,
    )
    .await;
    assert!(revisions(&store, &account.id, &first).await[&first] > settled[&first]);
    let touched = store
        .unsettled_thread_senders(&account.id, std::slice::from_ref(&first))
        .await
        .unwrap();
    assert_eq!(touched, vec![busy_sender(&store, &account.id).await]);
    assert!(touched[0].revision > sender.revision);
    assert_eq!(
        store
            .settle_assessment_senders(
                &account.id,
                &[(sender.email.clone(), sender.revision, "known".into())],
            )
            .await
            .unwrap(),
        0,
        "an observation from before the newest change settles nothing"
    );
    let views = store.change_feed().seq();
    settle(&store, &account.id, &touched[0], "known").await;

    assert_eq!(revisions(&store, &account.id, &first).await, settled);
    assert!(store.change_feed().seq() > views);
    assert_eq!(
        store
            .dirty_assessment_threads(&account.id, None)
            .await
            .unwrap(),
        vec![second]
    );
    assert!(store
        .unsettled_assessment_senders(&account.id, 10)
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn a_sender_with_new_facts_keeps_every_thread_stale() {
    let store = Store::in_memory().await.unwrap();
    let account = test_account();
    store.insert_account(&account).await.unwrap();
    let first = mail_from(
        &store,
        &account.id,
        "busy@example.com",
        MessageDirection::Inbound,
    )
    .await;
    let sender = busy_sender(&store, &account.id).await;
    settle(&store, &account.id, &sender, "known").await;
    acknowledge_all(&store, &account.id).await;
    let second = mail_from(
        &store,
        &account.id,
        "busy@example.com",
        MessageDirection::Inbound,
    )
    .await;
    let stale = revisions(&store, &account.id, &first).await;
    let touched = busy_sender(&store, &account.id).await;
    let views = store.change_feed().seq();
    settle(&store, &account.id, &touched, "templated").await;

    assert_eq!(revisions(&store, &account.id, &first).await, stale);
    assert_eq!(store.change_feed().seq(), views);
    let mut dirty = store
        .dirty_assessment_threads(&account.id, None)
        .await
        .unwrap();
    dirty.sort_by_key(ThreadId::as_str);
    let mut both = vec![first, second];
    both.sort_by_key(ThreadId::as_str);
    assert_eq!(dirty, both);
    assert!(store
        .unsettled_assessment_senders(&account.id, 10)
        .await
        .unwrap()
        .is_empty());

    acknowledge_all(&store, &account.id).await;
    mail_from(
        &store,
        &account.id,
        "busy@example.com",
        MessageDirection::Inbound,
    )
    .await;
    let again = busy_sender(&store, &account.id).await;
    settle(&store, &account.id, &again, "templated").await;
    assert_eq!(
        store
            .dirty_assessment_threads(&account.id, None)
            .await
            .unwrap()
            .len(),
        1,
        "the new facts are now the known ones"
    );
}

#[tokio::test]
async fn senders_from_before_the_facts_column_are_recorded_without_a_new_revision() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mxr.db");
    let old = crate::pool::tests::store_at_version(&path, 126).await;
    let account = test_account();
    old.insert_account(&account).await.unwrap();
    let thread = mail_from(
        &old,
        &account.id,
        "busy@example.com",
        MessageDirection::Inbound,
    )
    .await;
    acknowledge_all(&old, &account.id).await;
    let settled = revisions(&old, &account.id, &thread).await;
    old.writer().close().await;

    let store = Store::new(&path).await.unwrap();
    assert!(store
        .unsettled_thread_senders(&account.id, std::slice::from_ref(&thread))
        .await
        .unwrap()
        .is_empty());
    let known = busy_sender(&store, &account.id).await;
    let other = mail_from(
        &store,
        &account.id,
        "other@example.com",
        MessageDirection::Inbound,
    )
    .await;
    let first: Vec<_> = store
        .unsettled_assessment_senders(&account.id, 1)
        .await
        .unwrap()
        .into_iter()
        .map(|sender| sender.email)
        .collect();
    assert_eq!(first, ["other@example.com"], "changed senders come first");
    settle(&store, &account.id, &known, "known").await;

    assert_eq!(revisions(&store, &account.id, &thread).await, settled);
    assert_eq!(
        store
            .dirty_assessment_threads(&account.id, None)
            .await
            .unwrap(),
        vec![other]
    );
}

#[tokio::test]
async fn sender_history_is_read_from_the_indexes_alone() {
    let store = Store::in_memory().await.unwrap();
    let desk = crate::desk::CONVERSATION_THREADS
        .replace("?1", "'a'")
        .replace("?3", "0")
        .replace("?4", "0")
        .replace("?5", "'p'");
    for (query, step) in [
        (
            "SELECT effective_revision FROM assessment_effective_thread_inputs".to_string(),
            "m USING COVERING INDEX idx_assessment_thread_senders (account_id=? AND thread_id=?)",
        ),
        (
            desk.clone(),
            "home USING COVERING INDEX idx_mail_assessments_second_home (account_id=? AND policy_version=? AND <expr>=?)",
        ),
        (
            desk,
            "m USING COVERING INDEX idx_assessment_sender (account_id=? AND <expr>=?)",
        ),
        (
            super::UNSETTLED_SENDERS.replace("?1", "'a'").replace("?2", "9"),
            "assessment_sender_inputs USING INDEX idx_assessment_sender_unsettled (account_id=?)",
        ),
        (
            super::UNSETTLED_THREAD_SENDERS
                .replace("?1", "'a'")
                .replace("?2", "'[]'"),
            "m USING COVERING INDEX idx_assessment_thread_senders (account_id=? AND thread_id=?)",
        ),
        (
            super::SENDER_SPELLINGS
                .replace("?1", "'a'")
                .replace("?2", "'[]'"),
            "m USING INDEX idx_assessment_sender (account_id=? AND <expr>=?)",
        ),
    ] {
        let plan: Vec<(i64, i64, i64, String)> =
            sqlx::query_as(sqlx::AssertSqlSafe(format!("EXPLAIN QUERY PLAN {query}")))
                .fetch_all(store.reader())
                .await
                .unwrap();
        assert!(
            plan.iter().any(|(_, _, _, detail)| detail.contains(step)),
            "{step} is not in {plan:#?}"
        );
    }
}

#[tokio::test]
async fn assessment_report_and_batch_lookups_avoid_account_scans() {
    let store = Store::in_memory().await.unwrap();
    let account = test_account();
    store.insert_account(&account).await.unwrap();
    for idx in 0..40 {
        let mut message = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .build();
        message.provider_id = format!("rep-{idx}");
        store.upsert_envelope(&message).await.unwrap();
        sqlx::query(
            "INSERT INTO mail_assessments
                (message_id, account_id, policy_version, input_fingerprint, input_revision, assessment_json)
             VALUES (?1, ?2, 'old-policy', 'fp', 1, '{}')",
        )
        .bind(message.id.as_str())
        .bind(account.id.as_str())
        .execute(store.writer())
        .await
        .unwrap();
    }
    sqlx::raw_sql("ANALYZE")
        .execute(store.writer())
        .await
        .unwrap();

    let report_plan: Vec<(i64, i64, i64, String)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "EXPLAIN QUERY PLAN SELECT a.assessment_json FROM messages m LEFT JOIN mail_assessments a ON a.message_id = m.id AND +a.account_id = m.account_id AND a.policy_version = 'unseen-policy' WHERE +m.account_id IN (SELECT value FROM json_each('[\"{}\"]')) AND m.direction != 'outbound' ORDER BY m.date DESC, m.id DESC LIMIT 100",
        account.id.as_str()
    )))
    .fetch_all(store.reader())
    .await
    .unwrap();
    assert!(
        report_plan
            .iter()
            .any(|(_, _, _, d)| d.contains("idx_messages_date_id")),
        "expected date_id index scan: {report_plan:#?}"
    );
    assert!(
        !report_plan
            .iter()
            .any(|(_, _, _, d)| d.contains("USE TEMP B-TREE FOR ORDER BY")),
        "unexpected sort temp b-tree: {report_plan:#?}"
    );

    let batch_plan: Vec<(i64, i64, i64, String)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "EXPLAIN QUERY PLAN SELECT a.assessment_json FROM (SELECT DISTINCT value FROM json_each('[\"m1\"]')) wanted CROSS JOIN mail_assessments a ON a.message_id = wanted.value AND a.policy_version = 'unseen-policy' AND +a.account_id = '{}' ORDER BY a.message_id",
        account.id.as_str()
    )))
    .fetch_all(store.reader())
    .await
    .unwrap();
    assert!(
        batch_plan
            .iter()
            .any(|(_, _, _, d)| d.contains("sqlite_autoindex_mail_assessments_1")),
        "expected primary key lookup: {batch_plan:#?}"
    );
}

#[tokio::test]
async fn dirty_inbox_assessment_threads_selects_only_dirty_inbox_threads() {
    let store = Store::in_memory().await.unwrap();
    let account = test_account();
    store.insert_account(&account).await.unwrap();
    let inbox_label = mxr_core::types::Label {
        id: mxr_core::id::LabelId::new(),
        account_id: account.id.clone(),
        provider_id: "INBOX".into(),
        name: "Inbox".into(),
        kind: mxr_core::types::LabelKind::System,
        color: None,
        total_count: 0,
        unread_count: 0,
        role: None,
    };
    store.upsert_label(&inbox_label).await.unwrap();

    let mut inbox_dirty = TestEnvelopeBuilder::new()
        .account_id(account.id.clone())
        .build();
    inbox_dirty.provider_id = "inbox-dirty".into();
    let mut inbox_clean = TestEnvelopeBuilder::new()
        .account_id(account.id.clone())
        .build();
    inbox_clean.provider_id = "inbox-clean".into();
    let mut archived_dirty = TestEnvelopeBuilder::new()
        .account_id(account.id.clone())
        .build();
    archived_dirty.provider_id = "archived-dirty".into();
    for mail in [&inbox_dirty, &inbox_clean, &archived_dirty] {
        store.upsert_envelope(mail).await.unwrap();
    }
    store
        .set_message_labels(
            &inbox_dirty.id,
            std::slice::from_ref(&inbox_label.id),
            mxr_core::types::EventSource::Sync,
        )
        .await
        .unwrap();
    store
        .set_message_labels(
            &inbox_clean.id,
            std::slice::from_ref(&inbox_label.id),
            mxr_core::types::EventSource::Sync,
        )
        .await
        .unwrap();
    let clean_rev = revisions(&store, &account.id, &inbox_clean.thread_id).await;
    assert!(store
        .save_assessment_batch(&account.id, &clean_rev, &[])
        .await
        .unwrap());

    let (found, end) = store
        .dirty_inbox_assessment_threads(&account.id, None)
        .await
        .unwrap();
    assert_eq!(found, vec![inbox_dirty.thread_id.clone()]);
    let (rest, end) = store
        .dirty_inbox_assessment_threads(&account.id, end.as_ref())
        .await
        .unwrap();
    assert!(rest.is_empty());
    assert_eq!(end, None);
}

#[tokio::test]
async fn dirty_inbox_pages_run_from_the_newest_conversation_to_the_oldest() {
    let store = Store::in_memory().await.unwrap();
    let account = test_account();
    store.insert_account(&account).await.unwrap();
    let inbox = mxr_core::types::Label {
        id: mxr_core::id::LabelId::new(),
        account_id: account.id.clone(),
        provider_id: "INBOX".into(),
        name: "Inbox".into(),
        kind: mxr_core::types::LabelKind::System,
        color: None,
        total_count: 0,
        unread_count: 0,
        role: None,
    };
    store.upsert_label(&inbox).await.unwrap();
    let now = chrono::Utc::now();
    let mut mails = Vec::new();
    for at in 0..130_i64 {
        let mut mail = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .build();
        mail.provider_id = format!("mail-{at}");
        mail.date = now - chrono::Duration::hours(at / 2);
        store.upsert_envelope(&mail).await.unwrap();
        store
            .set_message_labels(
                &mail.id,
                std::slice::from_ref(&inbox.id),
                mxr_core::types::EventSource::Sync,
            )
            .await
            .unwrap();
        mails.push(mail);
    }
    mails.sort_by_key(|mail| (std::cmp::Reverse(mail.date), mail.thread_id.as_str()));
    let expected: Vec<_> = mails.into_iter().map(|mail| mail.thread_id).collect();

    let (mut found, end) = store
        .dirty_inbox_assessment_threads(&account.id, None)
        .await
        .unwrap();
    assert_eq!(found.len(), 100);
    let (rest, _) = store
        .dirty_inbox_assessment_threads(&account.id, end.as_ref())
        .await
        .unwrap();
    found.extend(rest);
    assert_eq!(found, expected);
}
