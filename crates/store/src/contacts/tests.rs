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
