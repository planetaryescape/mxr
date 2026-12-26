use crate::pool::tests::store_at_version;
use crate::test_fixtures::{test_account, TestEnvelopeBuilder};
use crate::Store;
use chrono::{DateTime, Duration, Utc};
use mxr_core::id::{AccountId, LabelId, MessageId, ThreadId};
use mxr_core::types::{EventSource, Label, LabelKind, MessageFlags, Role, SortOrder};
use sqlx::SqlitePool;

const BEFORE_REPAIR: u32 = 137;

type PageRow = (String, String, String, i64);

async fn account(store: &Store) -> AccountId {
    let account = test_account();
    store.insert_account(&account).await.unwrap();
    account.id
}

async fn label(store: &Store, account: &AccountId, name: &str, role: Option<Role>) -> LabelId {
    let label = Label {
        id: LabelId::new(),
        account_id: account.clone(),
        name: name.to_string(),
        kind: LabelKind::System,
        color: None,
        provider_id: name.to_string(),
        unread_count: 0,
        total_count: 0,
        role,
    };
    store.upsert_label(&label).await.unwrap();
    label.id
}

async fn message(
    store: &Store,
    account: &AccountId,
    thread: &ThreadId,
    date: DateTime<Utc>,
    flags: MessageFlags,
    labels: &[&LabelId],
) -> MessageId {
    let mut envelope = TestEnvelopeBuilder::new()
        .account_id(account.clone())
        .build();
    envelope.provider_id = format!("p-{}", envelope.id);
    envelope.thread_id = thread.clone();
    envelope.date = date;
    envelope.flags = flags;
    store.upsert_envelope(&envelope).await.unwrap();
    let labels = labels.iter().map(|id| (*id).clone()).collect::<Vec<_>>();
    store
        .set_message_labels(&envelope.id, &labels, EventSource::Sync)
        .await
        .unwrap();
    envelope.id
}

async fn star(store: &Store, id: &MessageId, starred: bool) {
    store
        .set_starred(id, starred, EventSource::User)
        .await
        .unwrap();
}

async fn page_rows(pool: &SqlitePool) -> Vec<PageRow> {
    sqlx::query_as(
        "SELECT role, account_id, thread_id, latest_date FROM thread_role_pages
         ORDER BY role, account_id, thread_id",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

async fn thread_roles(store: &Store, thread: &ThreadId) -> Vec<(String, i64)> {
    sqlx::query_as(
        "SELECT role, latest_date FROM thread_role_pages WHERE thread_id = ? ORDER BY role",
    )
    .bind(thread.as_str())
    .fetch_all(store.reader())
    .await
    .unwrap()
}

async fn listed(store: &Store, account: &AccountId, role: Role) -> Vec<ThreadId> {
    store
        .list_threads_by_role(
            std::slice::from_ref(account),
            role,
            100,
            0,
            SortOrder::DateDesc,
        )
        .await
        .unwrap()
        .into_iter()
        .map(|thread| thread.id)
        .collect()
}

async fn rows_as_the_triggers_write_them(store: &Store) -> Vec<PageRow> {
    sqlx::raw_sql("UPDATE messages SET date = date - 1; UPDATE messages SET date = date + 1;")
        .execute(store.writer())
        .await
        .unwrap();
    page_rows(store.writer()).await
}

#[tokio::test]
async fn removing_a_star_keeps_the_conversation_in_inbox_and_all_mail() {
    let store = Store::in_memory().await.unwrap();
    let account = account(&store).await;
    let inbox = label(&store, &account, "INBOX", Some(Role::Inbox)).await;
    let thread = ThreadId::new();
    let now = Utc::now();
    let id = message(
        &store,
        &account,
        &thread,
        now,
        MessageFlags::empty(),
        &[&inbox],
    )
    .await;
    let before = thread_roles(&store, &thread).await;

    star(&store, &id, true).await;
    assert_eq!(
        listed(&store, &account, Role::Starred).await,
        std::slice::from_ref(&thread)
    );
    star(&store, &id, false).await;

    for role in [Role::Inbox, Role::AllMail] {
        assert_eq!(
            listed(&store, &account, role).await,
            std::slice::from_ref(&thread),
            "{role:?}"
        );
    }
    assert!(listed(&store, &account, Role::Starred).await.is_empty());
    assert_eq!(thread_roles(&store, &thread).await, before);
}

#[tokio::test]
async fn a_conversation_with_another_star_stays_starred_at_that_messages_date() {
    let store = Store::in_memory().await.unwrap();
    let account = account(&store).await;
    let inbox = label(&store, &account, "INBOX", Some(Role::Inbox)).await;
    let thread = ThreadId::new();
    let newest = Utc::now();
    let older = newest - Duration::hours(3);
    let starred = MessageFlags::STARRED;
    message(&store, &account, &thread, older, starred, &[&inbox]).await;
    let id = message(&store, &account, &thread, newest, starred, &[&inbox]).await;

    star(&store, &id, false).await;

    assert_eq!(
        thread_roles(&store, &thread).await,
        [
            ("all_mail".to_string(), newest.timestamp()),
            ("inbox".to_string(), newest.timestamp()),
            ("starred".to_string(), older.timestamp()),
        ]
    );
}

#[tokio::test]
async fn upgrading_restores_the_conversations_the_old_trigger_hid() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("mxr.db");
    let store = store_at_version(&path, BEFORE_REPAIR).await;
    let account = account(&store).await;
    let inbox = label(&store, &account, "INBOX", Some(Role::Inbox)).await;
    let sent = label(&store, &account, "SENT", None).await;
    let now = Utc::now();
    let none = MessageFlags::empty();
    let starred = MessageFlags::STARRED;

    let hidden = ThreadId::new();
    let id = message(&store, &account, &hidden, now, starred, &[&inbox, &sent]).await;
    let older = now - Duration::hours(1);
    message(&store, &account, &hidden, older, none, &[&inbox]).await;
    star(&store, &id, false).await;

    let still_starred = ThreadId::new();
    let id = message(&store, &account, &still_starred, now, starred, &[&inbox]).await;
    message(&store, &account, &still_starred, older, starred, &[&inbox]).await;
    star(&store, &id, false).await;

    let too_old = ThreadId::new();
    let id = message(&store, &account, &too_old, now, starred, &[&inbox]).await;
    star(&store, &id, false).await;
    message(&store, &account, &too_old, older, none, &[&inbox]).await;

    assert!(thread_roles(&store, &hidden).await.is_empty());
    assert_eq!(
        thread_roles(&store, &still_starred).await,
        [("starred".to_string(), older.timestamp())]
    );
    assert_eq!(
        thread_roles(&store, &too_old).await,
        [
            ("all_mail".to_string(), older.timestamp()),
            ("inbox".to_string(), older.timestamp()),
        ]
    );
    store.writer().close().await;

    let store = Store::new(&path).await.unwrap();
    let repaired = page_rows(store.writer()).await;
    let in_inbox = listed(&store, &account, Role::Inbox).await;
    let in_all_mail = listed(&store, &account, Role::AllMail).await;
    for thread in [&hidden, &still_starred, &too_old] {
        assert!(in_inbox.contains(thread) && in_all_mail.contains(thread));
    }
    assert_eq!(listed(&store, &account, Role::Sent).await, [hidden]);
    assert_eq!(
        listed(&store, &account, Role::Starred).await,
        [still_starred]
    );
    assert_eq!(repaired, rows_as_the_triggers_write_them(&store).await);
}

#[tokio::test]
async fn upgrading_a_healthy_mailbox_changes_no_row() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("mxr.db");
    let store = store_at_version(&path, BEFORE_REPAIR).await;
    let now = Utc::now();
    for _ in 0..2 {
        let account = account(&store).await;
        let inbox = label(&store, &account, "INBOX", Some(Role::Inbox)).await;
        let trash = label(&store, &account, "Trash", None).await;
        for minutes in 0..12 {
            let date = now - Duration::minutes(minutes);
            let flags = if minutes % 3 == 0 {
                MessageFlags::STARRED
            } else {
                MessageFlags::empty()
            };
            let home = if minutes % 4 == 0 { &trash } else { &inbox };
            let thread = ThreadId::new();
            message(&store, &account, &thread, date, flags, &[home]).await;
            let reply = date - Duration::days(2);
            message(&store, &account, &thread, reply, flags, &[&inbox]).await;
        }
    }

    let forged = page_rows(store.writer()).await[0].2.clone();
    sqlx::query("UPDATE messages SET sort_date = 0 WHERE thread_id = ?")
        .bind(&forged)
        .execute(store.writer())
        .await
        .unwrap();
    sqlx::query("UPDATE thread_role_pages SET latest_date = 0 WHERE thread_id = ?")
        .bind(&forged)
        .execute(store.writer())
        .await
        .unwrap();
    let before = page_rows(store.writer()).await;
    store.writer().close().await;

    let store = Store::new(&path).await.unwrap();
    assert_eq!(page_rows(store.writer()).await, before);
}
