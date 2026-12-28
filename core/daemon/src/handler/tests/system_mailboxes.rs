use super::desk::{request, Fixture};
use super::*;
use chrono::{Duration, Utc};
use mxr_core::id::{AccountId, LabelId, ThreadId};
use mxr_core::types::{EventSource, Label, LabelKind, MessageDirection};

struct Accounts {
    fx: Fixture,
    first: AccountId,
    second: AccountId,
    disabled: AccountId,
    first_inbox: LabelId,
    second_inbox: LabelId,
}

async fn label(fx: &Fixture, account: &AccountId, name: &str, kind: LabelKind) -> LabelId {
    let id = LabelId::from_scoped_provider_id(account, "test", name);
    let role = (kind == LabelKind::System)
        .then(|| mxr_core::Role::from_system_label_name(name))
        .flatten();
    fx.state
        .store
        .upsert_label(&Label {
            id: id.clone(),
            account_id: account.clone(),
            name: name.into(),
            kind,
            color: None,
            provider_id: name.into(),
            unread_count: 0,
            total_count: 0,
            role,
        })
        .await
        .unwrap();
    id
}

async fn mail(
    fx: &Fixture,
    account: &AccountId,
    label: &LabelId,
    minutes_ago: i64,
    tag: &str,
) -> mxr_core::id::MessageId {
    let envelope = crate::test_fixtures::TestEnvelopeBuilder::new()
        .account_id(account.clone())
        .thread_id(ThreadId::new())
        .provider_id(format!("sysbox-{tag}"))
        .subject(tag.to_string())
        .date(Utc::now() - Duration::minutes(minutes_ago))
        .build();
    let store = &fx.state.store;
    store
        .upsert_envelope_with_direction(&envelope, MessageDirection::Inbound)
        .await
        .unwrap();
    store
        .set_message_labels(&envelope.id, std::slice::from_ref(label), EventSource::Sync)
        .await
        .unwrap();
    envelope.id
}

async fn accounts() -> Accounts {
    let fx = Fixture::new().await;
    let first = fx.account.clone();
    let first_inbox = fx.inbox.clone();
    let mut extra = Vec::new();
    for enabled in [true, false] {
        let account = AccountId::new();
        let mut record = crate::test_fixtures::test_account_with_id(account.clone());
        record.enabled = enabled;
        fx.state.store.insert_account(&record).await.unwrap();
        extra.push(account);
    }
    let (second, disabled) = (extra[0].clone(), extra[1].clone());
    let second_inbox = label(&fx, &second, "INBOX", LabelKind::System).await;
    let disabled_inbox = label(&fx, &disabled, "INBOX", LabelKind::System).await;
    let first_sent = label(&fx, &first, "Sent", LabelKind::System).await;

    mail(&fx, &first, &first_inbox, 10, "first-newest").await;
    mail(&fx, &second, &second_inbox, 20, "second-middle").await;
    mail(&fx, &first, &first_inbox, 30, "first-oldest").await;
    mail(&fx, &disabled, &disabled_inbox, 5, "disabled-newest").await;
    mail(&fx, &first, &first_sent, 1, "first-sent").await;
    Accounts {
        fx,
        first,
        second,
        disabled,
        first_inbox,
        second_inbox,
    }
}

fn list_envelopes(
    account_id: Option<AccountId>,
    label_id: Option<LabelId>,
    label_role: Option<&str>,
) -> Request {
    Request::ListEnvelopes {
        label_id,
        account_id,
        limit: 50,
        offset: 0,
        label_role: label_role.map(str::to_string),
    }
}

fn list_threads(
    account_id: Option<AccountId>,
    label_id: Option<LabelId>,
    label_role: Option<&str>,
) -> Request {
    Request::ListThreads {
        account_id,
        label_id,
        limit: 50,
        offset: 0,
        sort: None,
        label_role: label_role.map(str::to_string),
        thread_ids: Vec::new(),
        category_id: None,
        saved_search: None,
        subscription_sender: None,
        subscriptions: false,
    }
}

async fn envelope_subjects(a: &Accounts, req: Request) -> Vec<String> {
    let ResponseData::Envelopes { envelopes } = request(&a.fx, req).await else {
        panic!("expected envelopes")
    };
    envelopes.into_iter().map(|e| e.subject).collect()
}

async fn thread_subjects(a: &Accounts, req: Request) -> Vec<String> {
    let ResponseData::Threads { threads, .. } = request(&a.fx, req).await else {
        panic!("expected threads")
    };
    threads.into_iter().map(|t| t.subject).collect()
}

#[tokio::test]
async fn role_without_account_lists_every_enabled_account_newest_first() {
    let a = accounts().await;
    let expected = vec!["first-newest", "second-middle", "first-oldest"];
    let req = list_envelopes(None, Some(a.first_inbox.clone()), Some("inbox"));
    assert_eq!(envelope_subjects(&a, req).await, expected);
    let req = list_threads(None, Some(a.first_inbox.clone()), Some("inbox"));
    assert_eq!(thread_subjects(&a, req).await, expected);
}

async fn scope_to_first(a: &Accounts) {
    let mut config = a.fx.state.config_snapshot();
    config.agent_surfaces.profiles.insert(
        "mcp".into(),
        mxr_config::AgentProfileConfig {
            safety_policy: mxr_config::SafetyPolicy::Full,
            allowed_accounts: vec![a.first.as_str()],
            allow_send: true,
            allow_destructive: true,
            allowed_destructive_actions: vec![],
        },
    );
    a.fx.state.set_config_for_test(config).await;
}

async fn scoped_check(a: &Accounts, req: &Request) -> Result<(), String> {
    let config = a.fx.state.config_snapshot();
    enforce_client_profile(&a.fx.state, &config, ::mxr_protocol::ClientKind::Mcp, req).await
}

#[tokio::test]
async fn scoped_profiles_cannot_use_the_role_path_to_reach_other_accounts() {
    let a = accounts().await;
    scope_to_first(&a).await;
    for req in [
        list_envelopes(None, None, Some("inbox")),
        list_threads(None, None, Some("all_mail")),
        Request::ListLabels {
            account_id: None,
            all_accounts: true,
        },
    ] {
        assert!(scoped_check(&a, &req).await.is_err(), "{req:?}");
    }
    assert!(scoped_check(
        &a,
        &list_envelopes(Some(a.second.clone()), None, Some("inbox"))
    )
    .await
    .is_err());
    assert!(scoped_check(
        &a,
        &list_threads(Some(a.first.clone()), None, Some("inbox"))
    )
    .await
    .is_ok());
}

#[tokio::test]
async fn a_disabled_accounts_message_in_a_shared_thread_never_reaches_a_merged_row() {
    let a = accounts().await;
    let shared = ThreadId::new();
    let visible = crate::test_fixtures::TestEnvelopeBuilder::new()
        .account_id(a.second.clone())
        .thread_id(shared.clone())
        .provider_id("shared-visible")
        .subject("Visible".to_string())
        .snippet("visible snippet".to_string())
        .date(Utc::now() - Duration::minutes(40))
        .build();
    let hidden = crate::test_fixtures::TestEnvelopeBuilder::new()
        .account_id(a.disabled.clone())
        .thread_id(shared.clone())
        .provider_id("shared-hidden")
        .subject("Aaa hidden".to_string())
        .snippet("hidden snippet".to_string())
        .date(Utc::now() - Duration::minutes(1))
        .build();
    let store = &a.fx.state.store;
    for env in [&visible, &hidden] {
        store
            .upsert_envelope_with_direction(env, MessageDirection::Inbound)
            .await
            .unwrap();
    }
    store
        .set_message_labels(
            &visible.id,
            std::slice::from_ref(&a.second_inbox),
            EventSource::Sync,
        )
        .await
        .unwrap();
    let ResponseData::Threads { threads, .. } = request(
        &a.fx,
        list_threads(None, Some(a.first_inbox.clone()), Some("inbox")),
    )
    .await
    else {
        panic!("expected threads")
    };
    let thread = threads.iter().find(|t| t.id == shared).unwrap();
    assert_eq!(thread.subject, "Visible");
    assert_eq!(thread.snippet, "visible snippet");
    assert_eq!(thread.account_id, a.second);
    assert_eq!(thread.message_count, 1);
    assert_eq!(thread.message_ids, vec![visible.id.clone()]);
}

#[tokio::test]
async fn named_threads_come_back_in_order_with_every_message_and_without_unknown_ids() {
    let a = accounts().await;
    let inbox = a.first_inbox.clone();
    let older = mail(&a.fx, &a.first, &inbox, 90, "older").await;
    let newer = mail(&a.fx, &a.second, &a.second_inbox, 5, "newer").await;
    let thread_of = |id: &mxr_core::id::MessageId| {
        let (store, id) = (a.fx.state.store.clone(), id.clone());
        async move { store.get_envelope(&id).await.unwrap().unwrap().thread_id }
    };
    let (first, second) = (thread_of(&older).await, thread_of(&newer).await);

    let hidden = crate::test_fixtures::TestEnvelopeBuilder::new()
        .account_id(a.disabled.clone())
        .thread_id(first.clone())
        .provider_id("named-hidden")
        .build();
    a.fx.state
        .store
        .upsert_envelope_with_direction(&hidden, MessageDirection::Inbound)
        .await
        .unwrap();

    let named = |thread_ids: Vec<ThreadId>| Request::ListThreads {
        account_id: None,
        label_id: None,
        limit: 1,
        offset: 7,
        sort: None,
        label_role: None,
        thread_ids,
        category_id: None,
        saved_search: None,
        subscription_sender: None,
        subscriptions: false,
    };
    let ResponseData::Threads { threads, .. } = request(
        &a.fx,
        named(vec![first.clone(), ThreadId::new(), second.clone()]),
    )
    .await
    else {
        panic!("expected threads")
    };
    let got: Vec<_> = threads
        .into_iter()
        .map(|thread| (thread.id, thread.message_ids))
        .collect();
    assert_eq!(got, vec![(first, vec![older]), (second, vec![newer])]);
}

#[tokio::test]
async fn category_saved_search_and_subscription_thread_queries_include_all_scope_messages_across_pages(
) {
    let a = accounts().await;
    let store = &a.fx.state.store;
    let now = chrono::Utc::now();

    let thread_a = ThreadId::new();
    let thread_b = ThreadId::new();

    let make_msg = |thread_id: &ThreadId,
                    provider_id: &str,
                    from: &str,
                    subject: &str,
                    minutes_ago: i64,
                    unsubscribe: mxr_core::types::UnsubscribeMethod,
                    flags: mxr_core::MessageFlags| {
        let mut env = crate::test_fixtures::TestEnvelopeBuilder::new()
            .account_id(a.first.clone())
            .thread_id(thread_id.clone())
            .provider_id(provider_id)
            .sender_address("Sender", from)
            .subject(subject)
            .date(now - chrono::Duration::minutes(minutes_ago))
            .flags(flags)
            .build();
        env.unsubscribe = unsubscribe;
        env
    };

    let unsub = mxr_core::types::UnsubscribeMethod::HttpLink {
        url: "https://example.test/unsub".into(),
    };
    let a_newest = make_msg(
        &thread_a,
        "scope-a-newest",
        "digest@example.test",
        "Quarterly scope report 2",
        1,
        unsub.clone(),
        mxr_core::MessageFlags::empty(),
    );
    let b_middle = make_msg(
        &thread_b,
        "scope-b-middle",
        "digest@example.test",
        "Quarterly scope report B",
        5,
        unsub.clone(),
        mxr_core::MessageFlags::empty(),
    );
    let a_unrelated = make_msg(
        &thread_a,
        "scope-a-unrelated",
        "colleague@example.test",
        "Side note",
        8,
        mxr_core::types::UnsubscribeMethod::None,
        mxr_core::MessageFlags::empty(),
    );
    let a_older = make_msg(
        &thread_a,
        "scope-a-older",
        "digest@example.test",
        "Quarterly scope report 1",
        15,
        unsub.clone(),
        mxr_core::MessageFlags::empty(),
    );
    let a_trashed = make_msg(
        &thread_a,
        "scope-a-trashed",
        "digest@example.test",
        "Quarterly scope report old",
        20,
        unsub,
        mxr_core::MessageFlags::TRASH,
    );

    for env in [&a_newest, &b_middle, &a_unrelated, &a_older, &a_trashed] {
        store
            .upsert_envelope_with_direction(env, MessageDirection::Inbound)
            .await
            .unwrap();
        store
            .set_message_labels(
                &env.id,
                std::slice::from_ref(&a.first_inbox),
                EventSource::Sync,
            )
            .await
            .unwrap();
    }
    crate::handler::search_reindex::reindex_messages_in_search(
        &a.fx.state,
        &[
            a_newest.id.clone(),
            b_middle.id.clone(),
            a_unrelated.id.clone(),
            a_older.id.clone(),
            a_trashed.id.clone(),
        ],
    )
    .await
    .unwrap();

    let category = store.create_personal_category("Reports").await.unwrap();
    let versions = store
        .category_membership_versions(
            Some(&a.first),
            &[a_newest.id.clone(), b_middle.id.clone(), a_older.id.clone()],
            std::slice::from_ref(&category.id),
        )
        .await
        .unwrap();
    let changes: Vec<_> = versions
        .into_iter()
        .map(|before| mxr_store::CategoryMembershipChange {
            before,
            assigned: true,
        })
        .collect();
    store
        .apply_category_membership_changes(&changes)
        .await
        .unwrap();

    let ResponseData::Threads {
        threads: cat_page_1,
        scope_message_ids: cat_scope_1,
        ..
    } = request(
        &a.fx,
        Request::ListThreads {
            account_id: Some(a.first.clone()),
            label_id: None,
            limit: 1,
            offset: 0,
            sort: Some(mxr_core::types::SortOrder::DateDesc),
            label_role: None,
            thread_ids: Vec::new(),
            category_id: Some(category.id.clone()),
            saved_search: None,
            subscription_sender: None,
            subscriptions: false,
        },
    )
    .await
    else {
        panic!("expected category threads")
    };
    assert_eq!(cat_page_1.len(), 1);
    assert_eq!(cat_page_1[0].id, thread_a);
    let cat_scope_1 = cat_scope_1.unwrap();
    assert!(cat_scope_1.contains(&a_newest.id));
    assert!(cat_scope_1.contains(&a_older.id));
    assert!(!cat_scope_1.contains(&a_unrelated.id));

    let ResponseData::Threads {
        threads: cat_page_2,
        scope_message_ids: cat_scope_2,
        ..
    } = request(
        &a.fx,
        Request::ListThreads {
            account_id: Some(a.first.clone()),
            label_id: None,
            limit: 1,
            offset: 1,
            sort: Some(mxr_core::types::SortOrder::DateDesc),
            label_role: None,
            thread_ids: Vec::new(),
            category_id: Some(category.id),
            saved_search: None,
            subscription_sender: None,
            subscriptions: false,
        },
    )
    .await
    else {
        panic!("expected second category page")
    };
    assert_eq!(cat_page_2.len(), 1);
    assert_eq!(cat_page_2[0].id, thread_b);
    assert_eq!(cat_scope_2.unwrap(), vec![b_middle.id.clone()]);

    store
        .insert_saved_search(&mxr_core::types::SavedSearch {
            id: mxr_core::id::SavedSearchId::new(),
            name: "Quarterly".into(),
            query: "Quarterly".into(),
            account_id: Some(a.first.clone()),
            search_mode: mxr_core::types::SearchMode::Lexical,
            sort: mxr_core::types::SortOrder::DateDesc,
            icon: None,
            position: 0,
            created_at: now,
        })
        .await
        .unwrap();
    let ResponseData::Threads {
        threads: search_page_1,
        scope_message_ids: search_scope_1,
        has_more: search_more_1,
        ..
    } = request(
        &a.fx,
        Request::ListThreads {
            account_id: Some(a.first.clone()),
            label_id: None,
            limit: 1,
            offset: 0,
            sort: Some(mxr_core::types::SortOrder::DateDesc),
            label_role: None,
            thread_ids: Vec::new(),
            category_id: None,
            saved_search: Some("Quarterly".into()),
            subscription_sender: None,
            subscriptions: false,
        },
    )
    .await
    else {
        panic!("expected saved search threads")
    };
    assert_eq!(search_page_1.len(), 1);
    assert_eq!(search_page_1[0].id, thread_a);
    assert_eq!(search_more_1, Some(true));
    let search_scope_1 = search_scope_1.unwrap();
    assert!(search_scope_1.contains(&a_newest.id));
    assert!(search_scope_1.contains(&a_older.id));
    assert!(!search_scope_1.contains(&a_unrelated.id));

    let ResponseData::Threads {
        threads: search_page_2,
        scope_message_ids: search_scope_2,
        has_more: search_more_2,
        ..
    } = request(
        &a.fx,
        Request::ListThreads {
            account_id: Some(a.first.clone()),
            label_id: None,
            limit: 1,
            offset: 1,
            sort: Some(mxr_core::types::SortOrder::DateDesc),
            label_role: None,
            thread_ids: Vec::new(),
            category_id: None,
            saved_search: Some("Quarterly".into()),
            subscription_sender: None,
            subscriptions: false,
        },
    )
    .await
    else {
        panic!("expected second saved search page")
    };
    assert_eq!(search_page_2.len(), 1);
    assert_eq!(search_page_2[0].id, thread_b);
    assert_eq!(search_scope_2.unwrap(), vec![b_middle.id.clone()]);
    assert_eq!(search_more_2, Some(false));

    let ResponseData::Threads {
        threads: sub_page_1,
        scope_message_ids: sub_scope_1,
        ..
    } = request(
        &a.fx,
        Request::ListThreads {
            account_id: Some(a.first.clone()),
            label_id: None,
            limit: 1,
            offset: 0,
            sort: Some(mxr_core::types::SortOrder::DateDesc),
            label_role: None,
            thread_ids: Vec::new(),
            category_id: None,
            saved_search: None,
            subscription_sender: Some("digest@example.test".into()),
            subscriptions: true,
        },
    )
    .await
    else {
        panic!("expected subscription sender threads")
    };
    assert_eq!(sub_page_1.len(), 1);
    assert_eq!(sub_page_1[0].id, thread_a);
    let sub_scope_1 = sub_scope_1.unwrap();
    assert!(sub_scope_1.contains(&a_newest.id));
    assert!(sub_scope_1.contains(&a_older.id));
    assert!(!sub_scope_1.contains(&a_unrelated.id));
    assert!(!sub_scope_1.contains(&a_trashed.id));

    let ResponseData::Threads {
        threads: all_sub_page_2,
        scope_message_ids: all_sub_scope_2,
        ..
    } = request(
        &a.fx,
        Request::ListThreads {
            account_id: Some(a.first.clone()),
            label_id: None,
            limit: 1,
            offset: 1,
            sort: Some(mxr_core::types::SortOrder::DateDesc),
            label_role: None,
            thread_ids: Vec::new(),
            category_id: None,
            saved_search: None,
            subscription_sender: None,
            subscriptions: true,
        },
    )
    .await
    else {
        panic!("expected all-subscriptions second page")
    };
    assert_eq!(all_sub_page_2.len(), 1);
    assert_eq!(all_sub_page_2[0].id, thread_b);
    assert_eq!(all_sub_scope_2.unwrap(), vec![b_middle.id]);
}
