use super::desk::{request, Fixture, ME};
use super::*;
use crate::handler::mode_cache::ModeView;
use chrono::Duration;
use mxr_core::id::ThreadId;

async fn now_built_at(fx: &Fixture) -> chrono::DateTime<chrono::Utc> {
    built_at(request(fx, Request::GetNow { account_id: None }).await)
}

fn built_at(data: ResponseData) -> chrono::DateTime<chrono::Utc> {
    match data {
        ResponseData::Now { now } => now.generated_at,
        other => panic!("expected Now, got {other:?}"),
    }
}

fn cached_now_built_at(fx: &Fixture) -> Option<chrono::DateTime<chrono::Utc>> {
    fx.state
        .mode_cache
        .cached(&fx.state, &ModeView::Now { account_id: None })
        .map(built_at)
}

#[tokio::test]
async fn a_second_read_is_answered_from_the_cache() {
    let fx = Fixture::new().await;
    let first = now_built_at(&fx).await;
    assert_eq!(now_built_at(&fx).await, first);
}

#[tokio::test]
async fn a_change_through_the_daemon_shows_on_the_next_read() {
    let fx = Fixture::new().await;
    let first = now_built_at(&fx).await;
    let hint = Request::SetHintSeen {
        hint: "todo.runway".into(),
        seen: true,
    };
    assert!(!request_is_read_only(&hint));
    request(&fx, hint).await;
    assert_ne!(now_built_at(&fx).await, first);
}

#[tokio::test]
async fn new_mail_stored_outside_a_request_shows_on_the_next_read() {
    let fx = Fixture::new().await;
    let first = now_built_at(&fx).await;
    fx.message(
        &ThreadId::new(),
        "maya@example.com",
        ME,
        Duration::minutes(5),
        None,
    )
    .await;
    assert_ne!(now_built_at(&fx).await, first);
}

async fn store_new_mail(fx: &Fixture) {
    fx.message(
        &ThreadId::new(),
        "maya@example.com",
        ME,
        Duration::minutes(5),
        None,
    )
    .await;
}

#[tokio::test]
async fn a_view_built_during_a_write_in_flight_is_never_served_again() {
    let fx = Fixture::new().await;
    fx.state.mode_cache.hold_write(true);
    store_new_mail(&fx).await;
    let unsettled = now_built_at(&fx).await;
    assert_eq!(cached_now_built_at(&fx), None, "not served");
    assert_ne!(now_built_at(&fx).await, unsettled, "the next read builds");

    fx.state.mode_cache.hold_write(false);
    let settled = now_built_at(&fx).await;
    assert_eq!(cached_now_built_at(&fx), Some(settled));
    assert_eq!(
        now_built_at(&fx).await,
        settled,
        "the settled build is served"
    );
}

#[test]
fn requests_that_mark_something_seen_always_run() {
    let updates = |mark_seen| Request::GetUpdatesDigest {
        account_id: None,
        cut: None,
        mark_seen,
        expired: false,
    };
    let reading = |mark_visit| Request::GetReadingEdition {
        account_id: None,
        mark_visit,
    };
    let arrivals = |mark_seen| Request::GetArrivals {
        account_id: None,
        mark_seen,
        since: None,
    };
    let todos = |mark_seen| Request::GetTodoRunway {
        account_id: None,
        mark_seen,
    };
    assert!(ModeView::of(&updates(false)).is_some());
    assert!(ModeView::of(&updates(true)).is_none());
    assert!(ModeView::of(&reading(false)).is_some());
    assert!(ModeView::of(&reading(true)).is_none());
    assert!(ModeView::of(&arrivals(false)).is_some());
    assert!(ModeView::of(&arrivals(true)).is_none());
    assert!(ModeView::of(&todos(false)).is_some());
    assert!(ModeView::of(&todos(true)).is_none());
}

#[tokio::test]
async fn arrivals_and_todo_runway_cache_read_only_requests() {
    let fx = Fixture::new().await;
    let first_arrivals = match request(
        &fx,
        Request::GetArrivals {
            account_id: None,
            mark_seen: false,
            since: None,
        },
    )
    .await
    {
        ResponseData::Arrivals { arrivals } => arrivals.generated_at,
        other => panic!("expected Arrivals, got {other:?}"),
    };
    let second_arrivals = match request(
        &fx,
        Request::GetArrivals {
            account_id: None,
            mark_seen: false,
            since: None,
        },
    )
    .await
    {
        ResponseData::Arrivals { arrivals } => arrivals.generated_at,
        other => panic!("expected Arrivals, got {other:?}"),
    };
    assert_eq!(second_arrivals, first_arrivals);

    let first_todos = match request(
        &fx,
        Request::GetTodoRunway {
            account_id: None,
            mark_seen: false,
        },
    )
    .await
    {
        ResponseData::TodoRunway { runway } => runway.generated_at,
        other => panic!("expected TodoRunway, got {other:?}"),
    };
    let second_todos = match request(
        &fx,
        Request::GetTodoRunway {
            account_id: None,
            mark_seen: false,
        },
    )
    .await
    {
        ResponseData::TodoRunway { runway } => runway.generated_at,
        other => panic!("expected TodoRunway, got {other:?}"),
    };
    assert_eq!(second_todos, first_todos);
}

#[tokio::test]
async fn shared_snapshot_is_reused_within_five_seconds() {
    let fx = Fixture::new().await;
    let _ = now_built_at(&fx).await;
    let accounts = crate::handler::mailbox_accounts::scoped_cached_accounts(&fx.state, None)
        .await
        .expect("accounts");
    let offset = chrono::Local::now().offset().to_string();
    let changes = fx.state.store.change_feed().seq();
    let now_sec = chrono::Utc::now().timestamp();
    assert!(
        fx.state
            .mode_cache
            .shared_snapshot(None, &accounts, &offset, now_sec + 1, changes)
            .is_some(),
        "wall-clock snapshot should be reused across adjacent seconds"
    );
    assert!(
        fx.state
            .mode_cache
            .shared_snapshot(None, &accounts, &offset, now_sec + 10, changes)
            .is_none(),
        "snapshot should not be reused past 5s skew"
    );
}
