//! Account boundaries and batch semantics of the asks lookups.
use super::tests::answer;
use crate::{
    test_fixtures::{test_account, TestEnvelopeBuilder},
    Store,
};
use sqlx::Row;

#[tokio::test]
async fn facet_lookups_use_message_ids_when_account_or_policy_is_new_to_sqlite() {
    let store = Store::in_memory().await.unwrap();
    let account = test_account();
    store.insert_account(&account).await.unwrap();
    for n in 0..64 {
        let mut message = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .build();
        message.provider_id = format!("sample-{n}");
        store.upsert_envelope(&message).await.unwrap();
    }
    sqlx::raw_sql(
        "INSERT INTO mail_assessments
            (message_id, account_id, policy_version, input_fingerprint, input_revision, assessment_json)
         SELECT id, account_id, policy, 'sample', 1, '{}' FROM messages
         CROSS JOIN (SELECT 'previous' AS policy UNION ALL SELECT 'asks-previous');
         ANALYZE;",
    )
    .execute(store.writer())
    .await
    .unwrap();

    for id in [account.id, test_account().id] {
        let plan: Vec<String> = sqlx::query(sqlx::AssertSqlSafe(format!(
            "EXPLAIN QUERY PLAN {}",
            super::FACETS_FOR_MESSAGES
        )))
        .bind(id.as_str())
        .bind(mxr_core::assessment::CLASSIFIER_POLICY_VERSION)
        .bind(mxr_core::asks::ASKS_POLICY_VERSION)
        .bind(r#"["sample"]"#)
        .fetch_all(store.reader())
        .await
        .unwrap()
        .iter()
        .map(|row| row.get("detail"))
        .collect();
        for (table, key) in [
            ("m", "(id=?)"),
            ("a", "(message_id=?"),
            ("s", "(message_id=?"),
        ] {
            let search = format!("SEARCH {table} ");
            assert!(
                plan.iter()
                    .any(|step| step.starts_with(&search) && step.contains(key)),
                "expected an ID lookup for {table}: {plan:#?}"
            );
        }
    }
}

#[tokio::test]
async fn requested_ids_keep_batch_set_semantics_and_account_policy_boundaries() {
    let store = Store::in_memory().await.unwrap();
    let account = test_account();
    let other = test_account();
    store.insert_account(&account).await.unwrap();
    store.insert_account(&other).await.unwrap();
    let first = TestEnvelopeBuilder::new()
        .account_id(account.id.clone())
        .build();
    let mut second = TestEnvelopeBuilder::new()
        .account_id(account.id.clone())
        .build();
    second.provider_id = "second".into();
    let foreign = TestEnvelopeBuilder::new()
        .account_id(other.id.clone())
        .build();
    for message in [&first, &second, &foreign] {
        store.upsert_envelope(message).await.unwrap();
    }
    for (own, messages) in [
        (&account.id, vec![&first, &second]),
        (&other.id, vec![&foreign]),
    ] {
        let threads = messages
            .iter()
            .map(|m| m.thread_id.clone())
            .collect::<Vec<_>>();
        let revisions = store
            .assessment_thread_revisions(own, &threads)
            .await
            .unwrap();
        let answers = messages.iter().map(|m| answer(own, m)).collect::<Vec<_>>();
        assert!(store
            .save_asks_batch(own, &revisions, &answers)
            .await
            .unwrap());
    }
    let requested = [
        second.id.clone(),
        first.id.clone(),
        foreign.id.clone(),
        first.id.clone(),
        mxr_core::MessageId::new(),
    ];
    let found = store
        .asks_for_messages(&account.id, &requested)
        .await
        .unwrap();
    assert_eq!(found.len(), 2);
    assert_eq!(found[&first.id], answer(&account.id, &first));
    assert_eq!(found[&second.id], answer(&account.id, &second));
    let (homes, summaries) = store
        .assessment_facets_for_messages(&account.id, &requested)
        .await
        .unwrap();
    assert!(homes.is_empty());
    assert_eq!(summaries.len(), 2);
    for message in [&first, &second] {
        assert_eq!(
            summaries[&message.id].input_fingerprint,
            answer(&account.id, message).input_fingerprint
        );
    }
    assert!(store
        .asks_for_messages(&account.id, &[])
        .await
        .unwrap()
        .is_empty());
    sqlx::query(
        "UPDATE mail_assessments SET policy_version = 'retired-policy' WHERE message_id = ?",
    )
    .bind(first.id.as_str())
    .execute(store.writer())
    .await
    .unwrap();
    let found = store
        .asks_for_messages(&account.id, &requested)
        .await
        .unwrap();
    assert_eq!(found.len(), 1);
    assert!(found.contains_key(&second.id));
    let (_, summaries) = store
        .assessment_facets_for_messages(&account.id, &requested)
        .await
        .unwrap();
    assert_eq!(summaries.len(), 1);
    assert!(summaries.contains_key(&second.id));
}

#[tokio::test]
async fn assessment_facets_for_messages_returns_all_rows_across_sqlite_bind_chunks() {
    let store = Store::in_memory().await.unwrap();
    let account = test_account();
    store.insert_account(&account).await.unwrap();
    let total = crate::SQLITE_BIND_CHUNK + 45;
    let mut messages = Vec::with_capacity(total);
    let mut threads = Vec::with_capacity(total);
    for idx in 0..total {
        let mut message = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .build();
        message.provider_id = format!("chunked-{idx}");
        store.upsert_envelope(&message).await.unwrap();
        threads.push(message.thread_id.clone());
        messages.push(message);
    }
    let revisions = store
        .assessment_thread_revisions(&account.id, &threads)
        .await
        .unwrap();
    let answers: Vec<_> = messages.iter().map(|m| answer(&account.id, m)).collect();
    assert!(store
        .save_asks_batch(&account.id, &revisions, &answers)
        .await
        .unwrap());
    let ids: Vec<_> = messages.iter().map(|m| m.id.clone()).collect();

    let (homes, summaries) = store
        .assessment_facets_for_messages(&account.id, &ids)
        .await
        .unwrap();

    assert!(homes.is_empty());
    assert_eq!(summaries.len(), total);
    assert_eq!(
        summaries[&messages[0].id].input_fingerprint,
        answers[0].input_fingerprint
    );
    assert_eq!(
        summaries[&messages[total - 1].id].input_fingerprint,
        answers[total - 1].input_fingerprint
    );
    let (empty_homes, empty_summaries) = store
        .assessment_facets_for_messages(&account.id, &[])
        .await
        .unwrap();
    assert!(empty_homes.is_empty());
    assert!(empty_summaries.is_empty());
}

#[tokio::test]
async fn assessment_lookups_keep_primary_key_plans_under_stale_stat4() {
    let store = Store::in_memory().await.unwrap();
    let account = test_account();
    store.insert_account(&account).await.unwrap();
    for idx in 0..40 {
        let mut message = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .build();
        message.provider_id = format!("stat4-{idx}");
        store.upsert_envelope(&message).await.unwrap();
        let revision = store
            .assessment_thread_revisions(&account.id, std::slice::from_ref(&message.thread_id))
            .await
            .unwrap();
        let rev = revision[&message.thread_id];
        sqlx::query(
            "INSERT INTO mail_assessments
                (message_id, account_id, policy_version, input_fingerprint, input_revision, assessment_json)
             VALUES (?1, ?2, 'old-policy', 'fp', ?3, '{}')",
        )
        .bind(message.id.as_str())
        .bind(account.id.as_str())
        .bind(rev)
        .execute(store.writer())
        .await
        .unwrap();
    }
    sqlx::raw_sql("ANALYZE")
        .execute(store.writer())
        .await
        .unwrap();

    for (name, sql) in [
        (
            "ASKS_FOR_MESSAGES",
            super::ASKS_FOR_MESSAGES
                .replace("?1", &format!("'{}'", account.id.as_str()))
                .replace("?2", "'unseen-policy'")
                .replace("?3", "'[\"m1\"]'"),
        ),
        (
            "ASK_FRESHNESS_FOR_MESSAGES",
            super::ASK_FRESHNESS_FOR_MESSAGES
                .replace("?1", &format!("'{}'", account.id.as_str()))
                .replace("?2", "'unseen-policy'")
                .replace("?3", "'[\"m1\"]'"),
        ),
    ] {
        let plan: Vec<(i64, i64, i64, String)> =
            sqlx::query_as(sqlx::AssertSqlSafe(format!("EXPLAIN QUERY PLAN {sql}")))
                .fetch_all(store.reader())
                .await
                .unwrap();
        assert!(
            plan.iter()
                .any(|(_, _, _, d)| d.contains("sqlite_autoindex_messages_1")),
            "{name} lost messages primary key lookup: {plan:#?}"
        );
        assert!(
            plan.iter()
                .any(|(_, _, _, d)| d.contains("sqlite_autoindex_mail_assessments_1")),
            "{name} lost mail_assessments primary key lookup: {plan:#?}"
        );
        assert!(
            !plan
                .iter()
                .any(|(_, _, _, d)| d.contains("idx_mail_assessments_account")
                    || d.contains("idx_messages_sender_history")),
            "{name} fell back to account-wide index scan: {plan:#?}"
        );
    }
}

#[tokio::test]
async fn prune_superseded_asks_handles_lower_and_higher_versions_and_skips_clean_store() {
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
    assert!(store
        .save_asks_batch(&account.id, &revisions, &[answer(&account.id, &message)])
        .await
        .unwrap());
    sqlx::query("DELETE FROM asks_projection_outbox")
        .execute(store.writer())
        .await
        .unwrap();

    assert_eq!(
        store.prune_superseded_asks(None, 100).await.unwrap(),
        (0, None)
    );

    for old_policy in ["asks-r2c-01", "asks-r2c-99"] {
        sqlx::query(
            "INSERT INTO mail_assessments
                (message_id, account_id, policy_version, input_fingerprint, input_revision, assessment_json)
             VALUES (?1, ?2, ?3, 'old', 1, '{}')",
        )
        .bind(message.id.as_str())
        .bind(account.id.as_str())
        .bind(old_policy)
        .execute(store.writer())
        .await
        .unwrap();
    }

    let (deleted, next) = store.prune_superseded_asks(None, 100).await.unwrap();
    assert_eq!(deleted, 2);
    assert!(next.is_some());
    assert_eq!(
        store.prune_superseded_asks(None, 100).await.unwrap(),
        (0, None)
    );
}

#[tokio::test]
async fn asks_llm_candidates_uses_indexed_lookups_after_analyze() {
    let store = Store::in_memory().await.unwrap();
    let account = test_account();
    store.insert_account(&account).await.unwrap();
    let now = chrono::Utc::now();
    for idx in 0..64 {
        let sender = format!("sender-{idx}@example.com");
        let mut message = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .build();
        message.from.email = sender.clone();
        message.provider_id = format!("asks-llm-plan-{idx}");
        store.upsert_envelope(&message).await.unwrap();
        let revision = store
            .assessment_thread_revisions(&account.id, std::slice::from_ref(&message.thread_id))
            .await
            .unwrap()[&message.thread_id];
        sqlx::query(
            "INSERT INTO thread_role_pages (role, account_id, thread_id, latest_date)
             VALUES ('inbox', ?1, ?2, ?3)",
        )
        .bind(account.id.as_str())
        .bind(message.thread_id.as_str())
        .bind(now.timestamp())
        .execute(store.writer())
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO mail_assessments
                (message_id, account_id, policy_version, input_fingerprint, input_revision, assessment_json)
             VALUES (?1, ?2, ?3, 'fp', ?4, '{\"home\":\"messages\",\"who\":\"person\"}')",
        )
        .bind(message.id.as_str())
        .bind(account.id.as_str())
        .bind(mxr_core::assessment::CLASSIFIER_POLICY_VERSION)
        .bind(revision)
        .execute(store.writer())
        .await
        .unwrap();
        store
            .save_asks_batch(
                &account.id,
                &std::collections::HashMap::from([(message.thread_id.clone(), revision)]),
                &[answer(&account.id, &message)],
            )
            .await
            .unwrap();
        store
            .upsert_contact(&mxr_core::ContactRow {
                account_id: account.id.clone(),
                email: sender,
                display_name: None,
                first_seen_at: now,
                last_seen_at: now,
                last_inbound_at: Some(now),
                last_outbound_at: None,
                total_inbound: 1,
                total_outbound: 0,
                replied_count: 0,
                cadence_days_p50: None,
            })
            .await
            .unwrap();
    }
    sqlx::raw_sql("ANALYZE")
        .execute(store.writer())
        .await
        .unwrap();

    for policy in [mxr_core::asks::ASKS_POLICY_VERSION, "asks-unseen-policy"] {
        let plan: Vec<String> = sqlx::query(sqlx::AssertSqlSafe(format!(
            "EXPLAIN QUERY PLAN {}",
            super::ASKS_LLM_CANDIDATES
        )))
        .bind(account.id.as_str())
        .bind(policy)
        .bind((now - chrono::Duration::days(90)).timestamp())
        .bind("ctx")
        .bind(i64::from(
            (mxr_core::MessageFlags::SPAM | mxr_core::MessageFlags::TRASH).bits(),
        ))
        .bind(mxr_core::assessment::CLASSIFIER_POLICY_VERSION)
        .bind(24_i64)
        .bind(Option::<i64>::None)
        .bind(Option::<&str>::None)
        .fetch_all(store.reader())
        .await
        .unwrap()
        .iter()
        .map(|row| row.get("detail"))
        .collect();

        assert!(
            plan.iter().any(|step| step.contains(
                "SEARCH c USING INDEX sqlite_autoindex_contacts_1 (account_id=? AND email=?)"
            )),
            "contacts join lost primary key lookup for {policy}: {plan:#?}"
        );
        assert!(
            plan.iter().any(|step| step.contains("SEARCH i USING INDEX sqlite_autoindex_assessment_thread_inputs_1 (account_id=? AND thread_id=?)")),
            "assessment_effective_thread_inputs lost primary key lookup for {policy}: {plan:#?}"
        );
        assert!(
            plan.iter().any(|step| step.contains("SEARCH a USING INDEX sqlite_autoindex_mail_assessments_1 (message_id=? AND policy_version=?)")),
            "mail_assessments outer join lost primary key lookup for {policy}: {plan:#?}"
        );
        assert!(
            !plan.iter().any(|step| step == "SCAN i"
                || step.contains("idx_contacts_outbound_count")
                || step.contains("idx_mail_assessments_account")),
            "asks_llm_candidates fell back to a table or account-wide index scan for {policy}: {plan:#?}"
        );
    }
}
