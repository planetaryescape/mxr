use crate::test_fixtures::*;
use mxr_core::id::*;
use mxr_core::types::*;

async fn insert_outbound_from(
    store: &crate::Store,
    account: &AccountId,
    provider_id: &str,
    from: &str,
) {
    let mut envelope = TestEnvelopeBuilder::new()
        .account_id(account.clone())
        .build();
    envelope.provider_id = provider_id.into();
    envelope.from = Address {
        name: None,
        email: from.into(),
    };
    envelope.to = vec![Address {
        name: None,
        email: "bob@example.com".into(),
    }];
    store
        .upsert_envelope_with_direction(&envelope, MessageDirection::Outbound)
        .await
        .unwrap();
}

async fn bob_outbound_total(store: &crate::Store, account: &AccountId) -> i64 {
    sqlx::query_scalar(
        "SELECT total_outbound FROM contacts WHERE account_id = ? AND email = 'bob@example.com'",
    )
    .bind(account.as_str())
    .fetch_one(store.reader())
    .await
    .unwrap()
}

#[tokio::test]
async fn refresh_zeroes_a_contact_whose_mail_changed_direction() {
    let store = crate::Store::in_memory().await.unwrap();
    let account = test_account();
    store.insert_account(&account).await.unwrap();
    insert_outbound_from(&store, &account.id, "alias-sent", "alias@example.com").await;

    store.refresh_contacts().await.unwrap();
    assert_eq!(bob_outbound_total(&store, &account.id).await, 1);

    let owned = OwnedAddresses::new(Some("me@example.com"), []);
    store
        .reclassify_account_directions(&account.id, &owned, true)
        .await
        .unwrap();
    store.refresh_contacts().await.unwrap();
    store.refresh_contacts().await.unwrap();

    assert_eq!(bob_outbound_total(&store, &account.id).await, 0);
}

#[tokio::test]
async fn refresh_rewrites_only_contacts_whose_mail_changed() {
    let store = crate::Store::in_memory().await.unwrap();
    let account = test_account();
    store.insert_account(&account).await.unwrap();
    insert_outbound_from(&store, &account.id, "first-sent", "me@example.com").await;
    let mut carol = TestEnvelopeBuilder::new()
        .account_id(account.id.clone())
        .build();
    carol.provider_id = "carol-sent".into();
    carol.to = vec![Address {
        name: None,
        email: "carol@example.com".into(),
    }];
    store
        .upsert_envelope_with_direction(&carol, MessageDirection::Outbound)
        .await
        .unwrap();
    store.refresh_contacts().await.unwrap();
    let version_of = |email: &'static str| {
        let store = &store;
        let account = account.id.clone();
        async move {
            sqlx::query_scalar::<_, i64>(
                "SELECT refreshed_at FROM contacts WHERE account_id = ? AND email = ?",
            )
            .bind(account.as_str())
            .bind(email)
            .fetch_one(store.reader())
            .await
            .unwrap()
        }
    };
    let version = || version_of("bob@example.com");
    sqlx::query("UPDATE contacts SET refreshed_at = 1")
        .execute(store.writer())
        .await
        .unwrap();

    let settled = store.change_feed().seq();
    store.refresh_contacts().await.unwrap();
    assert_eq!(store.change_feed().seq(), settled, "nothing changed");
    assert_eq!(version().await, 1, "an unchanged contact keeps its version");

    insert_outbound_from(&store, &account.id, "second-sent", "me@example.com").await;
    store.refresh_contacts().await.unwrap();
    assert_eq!(bob_outbound_total(&store, &account.id).await, 2);
    assert!(version().await > 1, "new mail moves the contact's version");
    assert_eq!(
        version_of("carol@example.com").await,
        1,
        "a contact whose mail did not change keeps its version"
    );
}

#[tokio::test]
async fn an_already_zeroed_contact_is_not_rewritten() {
    let store = crate::Store::in_memory().await.unwrap();
    let account = test_account();
    store.insert_account(&account).await.unwrap();
    insert_outbound_from(&store, &account.id, "alias-sent", "alias@example.com").await;
    store.refresh_contacts().await.unwrap();
    let owned = OwnedAddresses::new(Some("me@example.com"), []);
    store
        .reclassify_account_directions(&account.id, &owned, true)
        .await
        .unwrap();
    store.refresh_contacts().await.unwrap();
    store.refresh_contacts().await.unwrap();
    assert_eq!(bob_outbound_total(&store, &account.id).await, 0);

    let settled = store.change_feed().seq();
    store.refresh_contacts().await.unwrap();
    assert_eq!(store.change_feed().seq(), settled, "nothing changed");
}

async fn store_mail(
    store: &crate::Store,
    account: &AccountId,
    provider_id: &str,
    from: &str,
    to: &[&str],
    direction: MessageDirection,
) -> String {
    let mut envelope = TestEnvelopeBuilder::new()
        .account_id(account.clone())
        .build();
    envelope.provider_id = provider_id.into();
    envelope.from = Address {
        name: Some(format!("{from} name")),
        email: from.into(),
    };
    envelope.to = to
        .iter()
        .map(|email| Address {
            name: None,
            email: (*email).into(),
        })
        .collect();
    store
        .upsert_envelope_with_direction(&envelope, direction)
        .await
        .unwrap();
    sqlx::query_scalar("SELECT id FROM messages WHERE account_id = ? AND provider_id = ?")
        .bind(account.as_str())
        .bind(provider_id)
        .fetch_one(store.reader())
        .await
        .unwrap()
}

type ContactSnapshot = Vec<(
    String,
    Option<String>,
    i64,
    i64,
    Option<i64>,
    Option<i64>,
    i64,
    i64,
    i64,
    Option<f64>,
    i64,
    Option<String>,
)>;

async fn contacts_snapshot(store: &crate::Store) -> ContactSnapshot {
    sqlx::query_as(
        "SELECT email, display_name, first_seen_at, last_seen_at, last_inbound_at,
                last_outbound_at, total_inbound, total_outbound, replied_count,
                cadence_days_p50, is_list_sender, list_id
         FROM contacts ORDER BY account_id, email",
    )
    .fetch_all(store.reader())
    .await
    .unwrap()
}

#[tokio::test]
async fn a_refresh_rewrites_only_queued_addresses_and_a_rebuild_repairs_the_rest() {
    let store = crate::Store::in_memory().await.unwrap();
    let account = test_account();
    store.insert_account(&account).await.unwrap();
    store_mail(
        &store,
        &account.id,
        "to-bob",
        "me@example.com",
        &["bob@example.com"],
        MessageDirection::Outbound,
    )
    .await;
    store_mail(
        &store,
        &account.id,
        "to-carol",
        "me@example.com",
        &["carol@example.com"],
        MessageDirection::Outbound,
    )
    .await;
    store.refresh_contacts().await.unwrap();
    assert!(!store.contacts_refresh_pending().await.unwrap());
    sqlx::query("UPDATE contacts SET total_outbound = 99 WHERE email = 'carol@example.com'")
        .execute(store.writer())
        .await
        .unwrap();

    store_mail(
        &store,
        &account.id,
        "to-bob-again",
        "me@example.com",
        &["bob@example.com"],
        MessageDirection::Outbound,
    )
    .await;
    assert!(store.contacts_refresh_pending().await.unwrap());
    store.refresh_contacts().await.unwrap();
    let carol_total = || async {
        sqlx::query_scalar::<_, i64>(
            "SELECT total_outbound FROM contacts WHERE email = 'carol@example.com'",
        )
        .fetch_one(store.reader())
        .await
        .unwrap()
    };
    assert_eq!(bob_outbound_total(&store, &account.id).await, 2);
    assert_eq!(
        carol_total().await,
        99,
        "an address nobody queued is not recomputed"
    );

    store.rebuild_contacts().await.unwrap();
    assert_eq!(carol_total().await, 1, "a rebuild recomputes every address");
    assert!(!store.contacts_refresh_pending().await.unwrap());
}

#[tokio::test]
async fn overlapping_refreshes_process_the_queue_once() {
    let store = crate::Store::in_memory().await.unwrap();
    let account = test_account();
    store.insert_account(&account).await.unwrap();
    store_mail(
        &store,
        &account.id,
        "from-alice",
        "alice@example.com",
        &["me@example.com"],
        MessageDirection::Inbound,
    )
    .await;

    let (first, second) = tokio::join!(store.refresh_contacts(), store.refresh_contacts());
    assert_eq!((first.unwrap(), second.unwrap()), (1, 0));
}

#[tokio::test]
async fn incremental_refreshes_end_where_a_full_rebuild_does() {
    let store = crate::Store::in_memory().await.unwrap();
    let account = test_account();
    store.insert_account(&account).await.unwrap();
    let from_alice = store_mail(
        &store,
        &account.id,
        "from-alice",
        "Alice@Example.com",
        &["me@example.com"],
        MessageDirection::Inbound,
    )
    .await;
    store_mail(
        &store,
        &account.id,
        "from-dave",
        "dave@example.com",
        &["me@example.com"],
        MessageDirection::Inbound,
    )
    .await;
    let to_alice = store_mail(
        &store,
        &account.id,
        "to-alice",
        "alias@example.com",
        &["alice@example.com", "bob@example.com"],
        MessageDirection::Outbound,
    )
    .await;
    store.refresh_contacts().await.unwrap();

    sqlx::query("UPDATE messages SET list_id = 'list.example.com' WHERE id = ?")
        .bind(&from_alice)
        .execute(store.writer())
        .await
        .unwrap();
    store.refresh_contacts().await.unwrap();
    let list_id: Option<String> =
        sqlx::query_scalar("SELECT list_id FROM contacts WHERE email = 'alice@example.com'")
            .fetch_one(store.reader())
            .await
            .unwrap();
    assert_eq!(list_id.as_deref(), Some("list.example.com"));

    sqlx::query(
        "INSERT INTO reply_pairs (reply_message_id, parent_message_id, account_id,
             counterparty_email, direction, parent_received_at, replied_at,
             latency_seconds, created_at)
         VALUES (?, ?, ?, 'Alice@Example.com', 'i_replied', 0, 7200, 7200, 0)",
    )
    .bind(&to_alice)
    .bind(&from_alice)
    .bind(account.id.as_str())
    .execute(store.writer())
    .await
    .unwrap();
    store.refresh_contacts().await.unwrap();
    let replied: i64 =
        sqlx::query_scalar("SELECT replied_count FROM contacts WHERE email = 'alice@example.com'")
            .fetch_one(store.reader())
            .await
            .unwrap();
    assert_eq!(replied, 1, "a new reply pair queues its counterparty");

    sqlx::query(
        "UPDATE messages SET to_addrs = '[{\"email\":\"carol@example.com\"}]' WHERE id = ?",
    )
    .bind(&to_alice)
    .execute(store.writer())
    .await
    .unwrap();
    store.refresh_contacts().await.unwrap();
    let owned = OwnedAddresses::new(Some("me@example.com"), []);
    store
        .reclassify_account_directions(&account.id, &owned, true)
        .await
        .unwrap();
    store.refresh_contacts().await.unwrap();
    store
        .delete_messages_and_derived(&account.id, &["from-dave".to_string()])
        .await
        .unwrap();
    store.refresh_contacts().await.unwrap();
    let incremental = contacts_snapshot(&store).await;
    assert!(
        incremental.iter().all(|row| row.0 != "dave@example.com"),
        "a deleted sender's contact is pruned"
    );

    store.rebuild_contacts().await.unwrap();
    assert_eq!(contacts_snapshot(&store).await, incremental);
}
