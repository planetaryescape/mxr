use crate::{test_fixtures::*, Store};
use mxr_core::asks::*;
use mxr_core::{AccountId, MessageDirection};

pub(super) fn answer(account: &AccountId, message: &mxr_core::Envelope) -> AskAssessment {
    AskAssessment {
        account_id: account.clone(),
        message_id: message.id.clone(),
        policy_version: ASKS_POLICY_VERSION.into(),
        input_fingerprint: "fingerprint".into(),
        pending_body: true,
        context_token: crate::asks_context_token().unwrap(),
        calendar: None,
        html: None,
        attachments: Vec::new(),
        llm_verdict: None,
        facts: AskFacts {
            zones: vec![],
            recipient_role: RecipientRole::Unknown,
            owner_authored: true,
            owner_names: vec![],
            owner_addresses: vec![],
            predecessor: None,
            owner_replied_afterwards: false,
            amounts: vec![],
            dates: vec![],
            references: vec![],
            template_key: "template".into(),
        },
        units: vec![],
    }
}

#[tokio::test]
async fn sent_asks_persist_without_inbound_home_and_stale_answers_read_pending() {
    let store = Store::in_memory().await.unwrap();
    let account = test_account();
    store.insert_account(&account).await.unwrap();
    let message = TestEnvelopeBuilder::new()
        .account_id(account.id.clone())
        .build();
    store
        .upsert_envelope_with_direction(&message, MessageDirection::Outbound)
        .await
        .unwrap();
    let revisions = store
        .assessment_thread_revisions(&account.id, std::slice::from_ref(&message.thread_id))
        .await
        .unwrap();
    let ask = answer(&account.id, &message);
    assert!(store
        .save_asks_batch(&account.id, &revisions, std::slice::from_ref(&ask))
        .await
        .unwrap());
    let rows = store
        .asks_for_messages(&account.id, std::slice::from_ref(&message.id))
        .await
        .unwrap();
    assert_eq!(rows.get(&message.id), Some(&ask));
    let freshness = store
        .ask_freshness_for_messages(&account.id, std::slice::from_ref(&message.id))
        .await
        .unwrap();
    assert_eq!(
        freshness.get(&message.id),
        Some(&crate::asks::AskFreshness {
            input_fingerprint: ask.input_fingerprint.clone(),
            pending_body: ask.pending_body,
        })
    );
    assert!(store
        .assessments(&account.id, mxr_core::assessment::CLASSIFIER_POLICY_VERSION)
        .await
        .unwrap()
        .is_empty());
    assert!(store
        .assessment_versions(std::slice::from_ref(&account.id))
        .await
        .unwrap()
        .is_empty());
    sqlx::query("UPDATE messages SET subject = 'changed' WHERE id = ?")
        .bind(message.id.as_str())
        .execute(store.writer())
        .await
        .unwrap();
    assert!(store
        .asks_for_messages(&account.id, std::slice::from_ref(&message.id))
        .await
        .unwrap()
        .is_empty());
    assert!(store
        .ask_freshness_for_messages(&account.id, std::slice::from_ref(&message.id))
        .await
        .unwrap()
        .is_empty());
    assert!(!store
        .save_asks_batch(&account.id, &revisions, &[ask])
        .await
        .unwrap());
}

#[tokio::test]
async fn batches_reject_wrong_account_policy_and_unobserved_message_atomically() {
    let store = Store::in_memory().await.unwrap();
    let account = test_account();
    store.insert_account(&account).await.unwrap();
    let message = TestEnvelopeBuilder::new()
        .account_id(account.id.clone())
        .build();
    store.upsert_envelope(&message).await.unwrap();
    let revisions = store
        .assessment_thread_revisions(&account.id, std::slice::from_ref(&message.thread_id))
        .await
        .unwrap();
    let mut ask = answer(&account.id, &message);
    ask.account_id = AccountId::new();
    assert!(store
        .save_asks_batch(&account.id, &revisions, &[ask.clone()])
        .await
        .is_err());
    ask.account_id = account.id.clone();
    ask.policy_version = "r2-1".into();
    assert!(store
        .save_asks_batch(&account.id, &revisions, &[ask.clone()])
        .await
        .is_err());
    ask.policy_version = ASKS_POLICY_VERSION.into();
    ask.message_id = mxr_core::MessageId::new();
    assert!(store
        .save_asks_batch(&account.id, &revisions, &[ask])
        .await
        .is_err());
    assert!(store
        .asks_for_messages(&account.id, std::slice::from_ref(&message.id))
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn rejected_asks_roll_back_home_and_dirty_acknowledgement_together() {
    use mxr_core::assessment::*;
    let store = Store::in_memory().await.unwrap();
    let account = test_account();
    store.insert_account(&account).await.unwrap();
    let message = TestEnvelopeBuilder::new()
        .account_id(account.id.clone())
        .build();
    store.upsert_envelope(&message).await.unwrap();
    let revisions = store
        .assessment_thread_revisions(&account.id, std::slice::from_ref(&message.thread_id))
        .await
        .unwrap();
    let mut ask = answer(&account.id, &message);
    ask.account_id = AccountId::new();
    let home = MailAssessment {
        message_id: message.id.clone(),
        account_id: account.id.clone(),
        policy_version: CLASSIFIER_POLICY_VERSION.into(),
        input_fingerprint: "home".into(),
        home: "messages".into(),
        also: None,
        who: "person".into(),
        facts: AssessmentFacts {
            sender_shape: "person".into(),
            has_list_id: false,
            has_unsubscribe: false,
            auto_generated: false,
            bulk: false,
            templated_sender: false,
            written_to: false,
            body_cached: false,
            recipients: 1,
            addressed: true,
        },
        deciding: AssessmentClaim {
            rule: "person".into(),
            reason: "person".into(),
            source: "rule".into(),
            evidence: vec![],
        },
        overridden: vec![],
        not_sure: None,
        fallback: false,
        pending_body: true,
    };
    assert!(store
        .save_assessment_facets(&account.id, &revisions, &[home], &[ask])
        .await
        .is_err());
    assert!(store
        .assessments(&account.id, CLASSIFIER_POLICY_VERSION)
        .await
        .unwrap()
        .is_empty());
    assert_eq!(
        store
            .dirty_assessment_threads(&account.id, None)
            .await
            .unwrap(),
        [message.thread_id]
    );
}

#[tokio::test]
async fn projection_outbox_survives_restart_and_rejects_same_fingerprint_new_generation_ack() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("mail.db");
    let account = test_account();
    let message = TestEnvelopeBuilder::new()
        .account_id(account.id.clone())
        .build();
    let mut ask = answer(&account.id, &message);
    ask.pending_body = false;
    let ticket = {
        let store = Store::new(&path).await.unwrap();
        store.insert_account(&account).await.unwrap();
        store.upsert_envelope(&message).await.unwrap();
        let revisions = store
            .assessment_thread_revisions(&account.id, std::slice::from_ref(&message.thread_id))
            .await
            .unwrap();
        store
            .save_assessment_facets(&account.id, &revisions, &[], std::slice::from_ref(&ask))
            .await
            .unwrap();
        assert!(store
            .dirty_assessment_threads(&account.id, None)
            .await
            .unwrap()
            .is_empty());
        store
            .pending_asks_projections(&account.id)
            .await
            .unwrap()
            .remove(0)
    };
    let store = Store::new(&path).await.unwrap();
    assert_eq!(
        store
            .pending_asks_projections(&account.id)
            .await
            .unwrap()
            .len(),
        1
    );
    sqlx::query("UPDATE messages SET subject = 'new input' WHERE id = ?")
        .bind(message.id.as_str())
        .execute(store.writer())
        .await
        .unwrap();
    assert!(store
        .acknowledge_asks_projections(std::slice::from_ref(&ticket))
        .await
        .unwrap()
        .is_empty());
    let revisions = store
        .assessment_thread_revisions(&account.id, std::slice::from_ref(&message.thread_id))
        .await
        .unwrap();
    store
        .save_assessment_facets(&account.id, &revisions, &[], std::slice::from_ref(&ask))
        .await
        .unwrap();
    assert!(store
        .acknowledge_asks_projections(std::slice::from_ref(&ticket))
        .await
        .unwrap()
        .is_empty());
    let current = store
        .pending_asks_projections(&account.id)
        .await
        .unwrap()
        .remove(0);
    assert!(current.revision > ticket.revision);
    assert_eq!(
        store
            .acknowledge_asks_projections(&[ticket, current.clone()])
            .await
            .unwrap(),
        std::collections::HashSet::from([message.id.clone()])
    );
    assert!(store
        .acknowledge_asks_projections(&[current])
        .await
        .unwrap()
        .is_empty());
    store
        .save_assessment_facets(&account.id, &revisions, &[], &[ask])
        .await
        .unwrap();
    assert!(store
        .pending_asks_projections(&account.id)
        .await
        .unwrap()
        .is_empty());
}

fn unit(answer: &str) -> AskUnit {
    serde_json::from_value(serde_json::json!({
        "zone": 0,
        "span": {"start": 0, "end": 1},
        "votes": [],
        "tags": null,
        "document": {"kind": "other", "status": "due", "required_fields_present": false},
        "answer": answer,
    }))
    .unwrap()
}

#[tokio::test]
async fn uncertain_asks_are_the_newest_settled_answers_with_a_not_sure_unit() {
    let store = Store::in_memory().await.unwrap();
    let account = test_account();
    store.insert_account(&account).await.unwrap();
    let start = chrono::Utc::now() - chrono::Duration::days(10);
    let mut messages = Vec::new();
    let mut readings = Vec::new();
    for (day, reading, pending_body, flags) in [
        (0, "not_sure", false, mxr_core::MessageFlags::empty()),
        (1, "not_sure", true, mxr_core::MessageFlags::empty()),
        (2, "nothing", false, mxr_core::MessageFlags::empty()),
        (3, "not_sure", false, mxr_core::MessageFlags::TRASH),
        (4, "not_sure", false, mxr_core::MessageFlags::empty()),
        (5, "not_sure", false, mxr_core::MessageFlags::empty()),
    ] {
        let mut message = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .flags(flags)
            .build();
        message.date = start + chrono::Duration::days(day);
        message.provider_id = format!("uncertain-{day}");
        message.message_id_header = Some(format!("<uncertain-{day}@example.com>"));
        store.upsert_envelope(&message).await.unwrap();
        messages.push(message);
        readings.push((reading, pending_body));
    }
    let owners = messages[5].id.clone();
    let threads: Vec<_> = messages.iter().map(|m| m.thread_id.clone()).collect();
    let revisions = store
        .assessment_thread_revisions(&account.id, &threads)
        .await
        .unwrap();
    let asks: Vec<_> = messages
        .iter()
        .zip(&readings)
        .map(|(message, (reading, pending_body))| {
            let mut ask = answer(&account.id, message);
            ask.pending_body = *pending_body;
            ask.units = vec![unit("nothing"), unit(reading)];
            ask.facts.owner_authored = message.id == owners;
            ask
        })
        .collect();
    assert!(store
        .save_asks_batch(&account.id, &revisions, &asks)
        .await
        .unwrap());

    let found: Vec<_> =
        store
            .uncertain_asks(Some(&account.id))
            .await
            .unwrap()
            .into_iter()
            .map(|ask| {
                assert_eq!(ask.from.email, messages[0].from.email);
                assert!(messages
                    .iter()
                    .any(|m| m.id == ask.asks.message_id
                        && m.date.timestamp() == ask.date.timestamp()));
                (ask.thread_id, ask.asks.message_id)
            })
            .collect();
    assert_eq!(
        found,
        [
            (messages[4].thread_id.clone(), messages[4].id.clone()),
            (messages[0].thread_id.clone(), messages[0].id.clone()),
        ]
    );
    sqlx::query(
        "INSERT INTO todos (id, account_id, source_message_id, kind, verb, title, state, origin, reason, rules_version, dedup_key, created_at, updated_at)
         VALUES ('t1', ?1, ?2, 'bill', 'pay', 'Pay council tax', 'open', 'rule', 'due', 1, 'k1', 1, 1)",
    )
    .bind(account.id.as_str())
    .bind(messages[4].id.as_str())
    .execute(store.writer())
    .await
    .unwrap();
    for (state, expected) in [
        ("open", vec![messages[0].id.clone()]),
        ("done", vec![messages[0].id.clone()]),
        ("dismissed", vec![messages[0].id.clone()]),
        (
            "expired",
            vec![messages[4].id.clone(), messages[0].id.clone()],
        ),
    ] {
        sqlx::query("UPDATE todos SET state = ?1 WHERE id = 't1'")
            .bind(state)
            .execute(store.writer())
            .await
            .unwrap();
        let offered: Vec<_> = store
            .uncertain_asks(Some(&account.id))
            .await
            .unwrap()
            .into_iter()
            .map(|ask| ask.asks.message_id)
            .collect();
        assert_eq!(offered, expected, "{state}");
    }
    assert!(store
        .uncertain_asks(Some(&AccountId::new()))
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn uncertain_asks_walk_mail_newest_first_and_never_scan_every_assessment() {
    let store = Store::in_memory().await.unwrap();
    let plan: Vec<(i64, i64, i64, String)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "EXPLAIN QUERY PLAN {}",
        super::UNCERTAIN_ASKS
    )))
    .bind(Option::<&str>::None)
    .bind(ASKS_POLICY_VERSION)
    .bind("context")
    .bind(48_i64)
    .fetch_all(store.reader())
    .await
    .unwrap();
    let steps: Vec<&str> = plan
        .iter()
        .map(|(_, _, _, detail)| detail.as_str())
        .collect();
    assert_eq!(
        steps.first().copied(),
        Some("SCAN m USING INDEX idx_messages_date"),
        "{steps:#?}"
    );
    for step in &steps {
        assert!(
            !(["SCAN a", "SCAN s"]
                .iter()
                .any(|scan| *step == *scan || step.starts_with(&format!("{scan} ")))
                || *step == "USE TEMP B-TREE FOR ORDER BY"),
            "the uncertain asks must not read every assessment or sort every match: {steps:#?}"
        );
    }
}

#[tokio::test]
async fn superseded_asks_go_once_the_current_answer_is_projected() {
    let store = Store::in_memory().await.unwrap();
    let account = test_account();
    store.insert_account(&account).await.unwrap();
    let mut messages = Vec::new();
    for index in 0..3 {
        let mut message = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .build();
        message.provider_id = format!("fake-{index}");
        message.message_id_header = Some(format!("<prune-{index}@example.com>"));
        store.upsert_envelope(&message).await.unwrap();
        messages.push(message);
    }
    let threads: Vec<_> = messages.iter().map(|m| m.thread_id.clone()).collect();
    let revisions = store
        .assessment_thread_revisions(&account.id, &threads)
        .await
        .unwrap();
    let answers: Vec<_> = messages.iter().map(|m| answer(&account.id, m)).collect();
    assert!(store
        .save_asks_batch(&account.id, &revisions, &answers)
        .await
        .unwrap());
    sqlx::query(
        "INSERT INTO mail_assessments
         SELECT message_id, account_id, 'asks-r2c-3', input_fingerprint, input_revision, assessment_json
         FROM mail_assessments WHERE policy_version = ?",
    )
    .bind(ASKS_POLICY_VERSION)
    .execute(store.writer())
    .await
    .unwrap();
    let [projected, pending, unanswered] = [&messages[0], &messages[1], &messages[2]];
    sqlx::query("DELETE FROM asks_projection_outbox WHERE message_id != ?")
        .bind(pending.id.as_str())
        .execute(store.writer())
        .await
        .unwrap();
    sqlx::query("DELETE FROM mail_assessments WHERE message_id = ? AND policy_version = ?")
        .bind(unanswered.id.as_str())
        .bind(ASKS_POLICY_VERSION)
        .execute(store.writer())
        .await
        .unwrap();
    let view_revision = || async {
        sqlx::query_scalar::<_, i64>(
            "SELECT COALESCE(sum(revision), 0) FROM conversation_view_inputs",
        )
        .fetch_one(store.reader())
        .await
        .unwrap()
    };
    let before = view_revision().await;

    let mut after = None;
    let mut deleted = 0;
    loop {
        let (rows, next) = store.prune_superseded_asks(after, 1).await.unwrap();
        deleted += rows;
        let Some(next) = next else { break };
        after = Some(next);
    }

    assert_eq!(deleted, 1);
    let remaining: Vec<(String, String)> = sqlx::query_as(
        "SELECT message_id, policy_version FROM mail_assessments ORDER BY message_id, policy_version",
    )
    .fetch_all(store.reader())
    .await
    .unwrap();
    let has = |message: &mxr_core::Envelope, version: &str| {
        remaining
            .iter()
            .any(|(id, v)| *id == message.id.as_str() && v.as_str() == version)
    };
    assert!(!has(projected, "asks-r2c-3"));
    assert!(has(projected, ASKS_POLICY_VERSION));
    assert!(has(pending, "asks-r2c-3"), "projection may still read it");
    assert!(
        has(unanswered, "asks-r2c-3"),
        "no current answer replaces it yet"
    );
    let orphan_summaries: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM ask_view_summaries s WHERE NOT EXISTS (
             SELECT 1 FROM mail_assessments a
             WHERE a.message_id = s.message_id AND a.policy_version = s.policy_version)",
    )
    .fetch_one(store.reader())
    .await
    .unwrap();
    assert_eq!(orphan_summaries, 0);
    assert_eq!(
        view_revision().await,
        before,
        "superseded rows change no view"
    );
}

#[tokio::test]
async fn asks_llm_candidates_use_contact_and_thread_input_indexes_without_scanning_all_threads() {
    let store = Store::in_memory().await.unwrap();
    let account = test_account();
    store.insert_account(&account).await.unwrap();
    for index in 0..32 {
        let mut message = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .build();
        message.provider_id = format!("cand-{index}");
        message.from.email = format!("sender-{index}@example.com");
        store.upsert_envelope(&message).await.unwrap();
        sqlx::query(
            "INSERT INTO contacts (account_id, email, display_name, first_seen_at, last_seen_at,
               last_inbound_at, last_outbound_at, total_inbound, total_outbound, replied_count,
               cadence_days_p50, is_list_sender, list_id, refreshed_at)
             VALUES (?1, ?2, NULL, 0, 0, NULL, NULL, 1, 0, 0, NULL, 0, NULL, 0)",
        )
        .bind(account.id.as_str())
        .bind(format!("sender-{index}@example.com"))
        .execute(store.writer())
        .await
        .unwrap();
    }
    sqlx::raw_sql("ANALYZE;")
        .execute(store.writer())
        .await
        .unwrap();

    let plan: Vec<(i64, i64, i64, String)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "EXPLAIN QUERY PLAN {}",
        super::ASKS_LLM_CANDIDATES
    )))
    .bind(account.id.as_str())
    .bind(ASKS_POLICY_VERSION)
    .bind(0_i64)
    .bind("context")
    .bind(i64::from(
        (mxr_core::MessageFlags::SPAM | mxr_core::MessageFlags::TRASH).bits(),
    ))
    .bind(mxr_core::assessment::CLASSIFIER_POLICY_VERSION)
    .bind(24_i64)
    .bind(Option::<i64>::None)
    .bind(Option::<&str>::None)
    .fetch_all(store.reader())
    .await
    .unwrap();
    let steps: Vec<&str> = plan
        .iter()
        .map(|(_, _, _, detail)| detail.as_str())
        .collect();
    assert!(
        steps.iter().any(|step| step.starts_with(
            "SEARCH c USING INDEX sqlite_autoindex_contacts_1 (account_id=? AND email=?)"
        )),
        "contacts join must use primary key lookup by (account_id, email): {steps:#?}"
    );
    assert!(
        steps.iter().any(|step| {
            step.starts_with(
                "SEARCH i USING INDEX sqlite_autoindex_assessment_thread_inputs_1 (account_id=? AND thread_id=?)",
            )
        }),
        "assessment_effective_thread_inputs must be driven from shortlist by (account_id, thread_id): {steps:#?}"
    );
    assert!(
        !steps
            .iter()
            .any(|step| *step == "SCAN i" || step.starts_with("SCAN i ")),
        "must not full-scan assessment_effective_thread_inputs: {steps:#?}"
    );
}

#[tokio::test]
async fn known_answers_are_kept_through_a_label_change_and_dropped_when_the_mail_changes() {
    let store = Store::in_memory().await.unwrap();
    let account = test_account();
    store.insert_account(&account).await.unwrap();
    let inbox = mxr_core::Label {
        id: mxr_core::LabelId::from_scoped_provider_id(&account.id, "fake", "INBOX"),
        account_id: account.id.clone(),
        name: "Inbox".into(),
        kind: mxr_core::LabelKind::System,
        color: None,
        provider_id: "INBOX".into(),
        unread_count: 0,
        total_count: 0,
        role: Some(mxr_core::Role::Inbox),
    };
    store.upsert_label(&inbox).await.unwrap();
    let message = TestEnvelopeBuilder::new()
        .account_id(account.id.clone())
        .build();
    store
        .upsert_envelope_with_direction(&message, MessageDirection::Inbound)
        .await
        .unwrap();
    let labels = |ids: Vec<mxr_core::LabelId>| {
        let store = &store;
        let message = &message;
        async move {
            store
                .set_message_labels(&message.id, &ids, mxr_core::types::EventSource::User)
                .await
                .unwrap();
        }
    };
    labels(vec![inbox.id.clone()]).await;
    let revisions = store
        .assessment_thread_revisions(&account.id, std::slice::from_ref(&message.thread_id))
        .await
        .unwrap();
    let ask = answer(&account.id, &message);
    assert!(store
        .save_assessment_facets(&account.id, &revisions, &[], std::slice::from_ref(&ask))
        .await
        .unwrap());

    let ids = [message.id.clone()];
    let asks = || async {
        store
            .assessment_facets_for_messages(&account.id, &ids)
            .await
            .unwrap()
            .1
            .len()
    };
    let kept = || {
        store
            .facets
            .known(
                store.change_feed().facet_inputs(),
                &crate::asks_context_token().unwrap(),
                &account.id,
                &ids,
            )
            .len()
    };
    assert_eq!(asks().await, 1);
    assert_eq!(kept(), 1);

    labels(Vec::new()).await;
    assert_eq!(kept(), 1, "leaving the inbox changes no answer");
    assert_eq!(asks().await, 1);

    sqlx::query("UPDATE messages SET subject = 'new input' WHERE id = ?")
        .bind(message.id.as_str())
        .execute(store.writer())
        .await
        .unwrap();
    assert_eq!(kept(), 0);
    assert_eq!(asks().await, 0, "the old answer is for the old mail");
}
