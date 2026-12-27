use super::desk::{request, Fixture, ME};
use super::*;
use crate::handler::mode_cache::ModeView;
use chrono::Duration;
use mxr_core::id::ThreadId;
use mxr_protocol::{DaemonEvent, ModeKindData, RailEntryData};
use std::sync::Mutex as StdMutex;
use tracing_subscriber::layer::{Context, SubscriberExt};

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
async fn a_shared_snapshot_serves_the_present_and_no_other_time() {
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
        "a build for another moment never gets it"
    );
}

const OLD: std::time::Duration = std::time::Duration::from_secs(120);
const TOO_OLD: std::time::Duration = std::time::Duration::from_secs(16 * 60);

#[tokio::test]
async fn an_old_view_is_served_at_once_and_rebuilt_behind_it() {
    let fx = Fixture::new().await;
    let first = now_built_at(&fx).await;
    fx.state.mode_cache.age(OLD);
    assert_eq!(now_built_at(&fx).await, first, "the reader does not wait");
    fx.state.mode_cache.refresh(&fx.state).await;
    let rebuilt = now_built_at(&fx).await;
    assert_ne!(rebuilt, first);
    fx.state.mode_cache.refresh(&fx.state).await;
    assert_eq!(now_built_at(&fx).await, rebuilt, "once is enough");
}

#[tokio::test]
async fn an_old_view_never_hides_a_change() {
    let fx = Fixture::new().await;
    let first = now_built_at(&fx).await;
    fx.state.mode_cache.age(OLD);
    store_new_mail(&fx).await;
    assert_ne!(now_built_at(&fx).await, first);
}

#[tokio::test]
async fn a_view_nobody_rebuilt_for_a_quarter_hour_is_built_before_it_is_served() {
    let fx = Fixture::new().await;
    let first = now_built_at(&fx).await;
    fx.state.mode_cache.age(TOO_OLD);
    assert_ne!(now_built_at(&fx).await, first);
}

#[tokio::test]
async fn clients_hear_about_a_rebuild_only_when_it_says_something_new() {
    let fx = Fixture::new().await;
    store_new_mail(&fx).await;
    let mut events = fx.state.event_tx.subscribe();
    let mut told = || {
        let mut told = false;
        while let Ok(message) = events.try_recv() {
            told |= matches!(
                message.payload,
                IpcPayload::Event(DaemonEvent::ModesChanged { .. })
            );
        }
        told
    };
    now_built_at(&fx).await;
    told();
    fx.state.mode_cache.age(OLD);
    now_built_at(&fx).await;
    fx.state.mode_cache.refresh(&fx.state).await;
    assert!(!told(), "the same content");

    let ResponseData::Now { mut now } = request(&fx, Request::GetNow { account_id: None }).await
    else {
        panic!("expected Now");
    };
    now.item_count += 1;
    fx.state.mode_cache.serve_instead(ResponseData::Now { now });
    fx.state.mode_cache.age(OLD);
    request(&fx, Request::GetNow { account_id: None }).await;
    fx.state.mode_cache.refresh(&fx.state).await;
    assert!(told(), "different content");
}

#[derive(Clone, Default)]
struct Queries(Arc<StdMutex<Vec<String>>>);

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Queries {
    fn on_event(&self, event: &tracing::Event<'_>, _: Context<'_, S>) {
        struct Operation(Option<String>);
        impl tracing::field::Visit for Operation {
            fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
                if field.name() == "operation" {
                    self.0 = Some(value.to_string());
                }
            }
            fn record_debug(&mut self, _: &tracing::field::Field, _: &dyn std::fmt::Debug) {}
        }
        let mut operation = Operation(None);
        event.record(&mut operation);
        self.0.lock().unwrap().extend(operation.0);
    }
}

async fn messages_entry(fx: &Fixture) -> RailEntryData {
    match request(fx, Request::GetRail { account_id: None }).await {
        ResponseData::Rail { rail } => rail
            .entries
            .into_iter()
            .find(|entry| entry.id == "messages")
            .expect("Messages in the rail"),
        other => panic!("expected the rail, got {other:?}"),
    }
}

async fn messages_done(fx: &Fixture, thread: &ThreadId) {
    request(
        fx,
        Request::SetModeDone {
            thread_ids: vec![thread.clone()],
            mode: ModeKindData::Messages,
            dry_run: false,
            todo_ids: Vec::new(),
            sender: None,
        },
    )
    .await;
}

async fn talk(fx: &Fixture, from: &str, days: i64) -> ThreadId {
    let thread = ThreadId::new();
    fx.message(&thread, ME, from, Duration::days(days + 1), None)
        .await;
    fx.message(&thread, from, ME, Duration::days(days), None)
        .await;
    thread
}

async fn queries_after_a_done(people: usize) -> Vec<String> {
    let fx = Fixture::new().await;
    let mut threads = Vec::new();
    for n in 0..people {
        threads.push(talk(&fx, &format!("person{n}@example.com"), 40).await);
    }
    messages_entry(&fx).await;
    messages_done(&fx, &threads[0]).await;

    let _every_thread_registers_reads = tracing::Dispatch::new(tracing_subscriber::registry());
    let queries = Queries::default();
    let subscriber = tracing_subscriber::registry().with(queries.clone());
    let counting = tracing::subscriber::set_default(subscriber);
    let entry = messages_entry(&fx).await;
    drop(counting);
    assert_eq!(entry.quiet, Some(people as u32 - 1), "right straight away");
    let queries = queries.0.lock().unwrap().clone();
    assert!(!queries.is_empty());
    queries
}

#[tokio::test]
async fn the_rail_after_a_done_reads_no_assessment_again_and_no_more_for_a_bigger_inbox() {
    let few = queries_after_a_done(4).await;
    let many = queries_after_a_done(60).await;
    for again in ["assessment.facets_for_messages", "desk.messages_in_threads"] {
        assert!(!many.iter().any(|query| query == again), "{many:?}");
    }
    assert_eq!(few.len(), many.len(), "{few:?}\n{many:?}");
}

#[tokio::test]
async fn the_quiet_count_is_the_threads_that_messages_places_as_quiet() {
    let fx = Fixture::new().await;
    let mut threads = Vec::new();
    for (n, days) in [1, 5, 40, 60, 80, 100].into_iter().enumerate() {
        threads.push(talk(&fx, &format!("person{n}@example.com"), days).await);
    }
    for thread in &threads[2..4] {
        messages_done(&fx, thread).await;
    }
    fx.message(
        &threads[3],
        "person3@example.com",
        ME,
        Duration::days(35),
        None,
    )
    .await;

    let placed =
        crate::handler::modes::place_threads(&fx.state, &fx.account, &threads, chrono::Utc::now())
            .await
            .unwrap();
    let quiet = placed.iter().filter(|placement| placement.quiet).count();
    assert!(quiet > 1, "the mailbox has quiet threads");
    assert_eq!(messages_entry(&fx).await.quiet, Some(quiet as u32));
}
