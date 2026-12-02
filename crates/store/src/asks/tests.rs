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
    assert!(!store.acknowledge_asks_projection(&ticket).await.unwrap());
    let revisions = store
        .assessment_thread_revisions(&account.id, std::slice::from_ref(&message.thread_id))
        .await
        .unwrap();
    store
        .save_assessment_facets(&account.id, &revisions, &[], std::slice::from_ref(&ask))
        .await
        .unwrap();
    assert!(!store.acknowledge_asks_projection(&ticket).await.unwrap());
    let current = store
        .pending_asks_projections(&account.id)
        .await
        .unwrap()
        .remove(0);
    assert!(current.revision > ticket.revision);
    assert!(store.acknowledge_asks_projection(&current).await.unwrap());
    assert!(!store.acknowledge_asks_projection(&current).await.unwrap());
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
            ask
        })
        .collect();
    assert!(store
        .save_asks_batch(&account.id, &revisions, &asks)
        .await
        .unwrap());

    let found: Vec<_> = store
        .uncertain_asks(Some(&account.id))
        .await
        .unwrap()
        .into_iter()
        .map(|(thread, _, ask)| (thread, ask.message_id))
        .collect();
    assert_eq!(
        found,
        [
            (messages[4].thread_id.clone(), messages[4].id.clone()),
            (messages[0].thread_id.clone(), messages[0].id.clone()),
        ]
    );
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
