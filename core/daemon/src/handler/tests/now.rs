use super::desk::{request, Fixture, ME};
use super::*;
use crate::handler::now;
use chrono::{DateTime, Duration, FixedOffset, TimeZone, Utc};
use mxr_core::id::{MessageId, ThreadId};
use mxr_core::types::{Envelope, MessageDirection};
use mxr_protocol::NowData;

fn utc() -> FixedOffset {
    FixedOffset::east_opt(0).unwrap()
}

fn today_at(hour: u32) -> DateTime<Utc> {
    let today = Utc::now().date_naive();
    utc()
        .from_local_datetime(&today.and_hms_opt(hour, 0, 0).unwrap())
        .unwrap()
        .with_timezone(&Utc)
}

async fn now_at(fx: &Fixture, at: DateTime<Utc>) -> NowData {
    now::now_at(&fx.state, None, at, &utc()).await.unwrap()
}

async fn mail(
    fx: &Fixture,
    thread: &ThreadId,
    from: &str,
    subject: &str,
    age: Duration,
) -> Envelope {
    let to = if from == ME {
        "someone@example.com"
    } else {
        ME
    };
    let mut envelope = fx.attention_message(thread, from, to, age, None).await;
    envelope.subject = subject.to_string();
    let direction = if from == ME {
        MessageDirection::Outbound
    } else {
        MessageDirection::Inbound
    };
    fx.store_envelope(&envelope, direction).await;
    envelope
}

async fn owed(fx: &Fixture, who: &str) -> Envelope {
    let thread = ThreadId::new();
    let mine = fx
        .attention_message(&thread, ME, who, Duration::days(3), None)
        .await;
    fx.attention_message(
        &thread,
        who,
        ME,
        Duration::hours(5),
        mine.message_id_header.as_deref(),
    )
    .await
}

async fn todo(fx: &Fixture, message: &MessageId, title: &str) -> String {
    match request(
        fx,
        Request::CreateTodo {
            message_id: message.clone(),
            title: title.into(),
            kind: None,
            due: Some("tomorrow".into()),
            time_zone: None,
            dry_run: false,
        },
    )
    .await
    {
        ResponseData::TodoChange { change } => change.changed[0].id.clone(),
        other => panic!("expected a to-do, got {other:?}"),
    }
}

#[tokio::test]
async fn now_rows_share_the_modes_exact_seen_revisions() {
    let fx = Fixture::new().await;
    let ask = owed(&fx, "alex@example.com").await;
    todo(&fx, &ask.id, "Send the form").await;
    mail(
        &fx,
        &ThreadId::new(),
        "security@google.com",
        "Security alert: new sign-in",
        Duration::hours(20),
    )
    .await;
    let ResponseData::Now { now } = request(&fx, Request::GetNow { account_id: None }).await else {
        panic!("Now")
    };
    let task = &now.due_soon.todos[0].todo;
    assert_eq!(task.unread, Some(true));
    let ResponseData::Todo { todo: mode_task } = request(
        &fx,
        Request::GetTodo {
            todo_id: task.id.clone(),
        },
    )
    .await
    else {
        panic!("task")
    };
    assert_eq!(mode_task.seen_revision, task.seen_revision);
    let lines = &now.updates.as_ref().unwrap().lines;
    assert!(!lines.is_empty());
    let update = &lines[0];
    for (mode, account, id, revision) in [
        (
            mxr_protocol::ModeKindData::Todo,
            &task.account_id,
            &task.id,
            &task.seen_revision,
        ),
        (
            mxr_protocol::ModeKindData::Updates,
            &update.account_id,
            &update.id,
            &update.seen_revision,
        ),
    ] {
        request(
            &fx,
            Request::SetModeRowSeen {
                account_id: account.clone(),
                mode,
                row_id: id.clone(),
                revision: revision.clone().unwrap(),
                dry_run: false,
            },
        )
        .await;
    }
    let ResponseData::Now { now: refreshed } =
        request(&fx, Request::GetNow { account_id: None }).await
    else {
        panic!("Now")
    };
    assert_eq!(refreshed.due_soon.todos[0].todo.unread, Some(false));
    assert_eq!(
        refreshed.due_soon.todos[0].todo.seen_revision,
        task.seen_revision
    );
    assert_eq!(
        refreshed.updates.as_ref().unwrap().lines[0].unread,
        Some(false)
    );
    assert_eq!(
        refreshed.updates.as_ref().unwrap().lines[0].seen_revision,
        update.seen_revision
    );
}

#[tokio::test]
async fn now_caps_each_section_at_three_and_says_how_many_more() {
    let fx = Fixture::new().await;
    let mut asks = Vec::new();
    for who in ["a", "b", "c", "d", "e"] {
        asks.push(owed(&fx, &format!("{who}@people.example")).await);
    }
    for (index, ask) in asks.iter().take(4).enumerate() {
        todo(&fx, &ask.id, &format!("Send form {index}")).await;
    }
    for source in ["one", "two", "three", "four"] {
        let thread = ThreadId::new();
        mail(
            &fx,
            &thread,
            &format!("notifications@{source}.example"),
            "Build passed",
            Duration::hours(20),
        )
        .await;
    }

    let at = Utc::now();
    let data = now_at(&fx, at).await;
    assert_eq!(data.people.rows.len(), 3);
    assert_eq!(data.people.total, 5);
    assert_eq!(
        data.people.more_line.as_deref(),
        Some("and 2 more in Messages")
    );
    assert!(data.people.rows[0].why.starts_with("your turn since "));
    assert_eq!(data.due_soon.todos.len(), 3);
    assert_eq!(data.due_soon.total, 4);
    assert_eq!(
        data.due_soon.more_line.as_deref(),
        Some("and 1 more in Todos")
    );
    assert_eq!(
        data.due_soon.todos[0].why, data.due_soon.todos[0].todo.when_label,
        "a to-do's reason is its window in words, with no mode prefix"
    );
    let card = data.updates.as_ref().expect("one Notices card");
    assert_eq!(card.message_count, 4);
    assert_eq!(card.source_count, 4);
    assert_eq!(card.top_sources.len(), 3, "the card names three sources");
    assert!(!card.early);
    assert!(data.item_count <= 10);
    assert_eq!(
        data.item_count as usize,
        data.people.rows.len()
            + data.due_soon.todos.len()
            + usize::from(data.updates.is_some())
            + usize::from(data.reading.is_some())
    );
    assert!(
        data.headline
            .contains("5 people waiting on you, 4 things to act on."),
        "{}",
        data.headline
    );
    assert!(data.empty_state.is_none());
}

#[tokio::test]
async fn the_updates_card_is_the_latest_cut_with_what_needs_a_look_first() {
    let fx = Fixture::new().await;
    let at = today_at(18);
    let mut in_cut = Vec::new();
    for (source, age, subject) in [
        ("one", Duration::hours(6), "Build passed"),
        ("two", Duration::days(30), "Build passed"),
        ("three", Duration::hours(1), "Build passed"),
        ("four", Duration::hours(7), "Payment failed: card declined"),
    ] {
        let thread = ThreadId::new();
        let mut note = mail(
            &fx,
            &thread,
            &format!("notifications@{source}.example"),
            subject,
            age,
        )
        .await;
        note.date = at - age;
        fx.store_envelope(&note, MessageDirection::Inbound).await;
        if source != "three" {
            in_cut.push(note.id);
        }
    }

    let card = now_at(&fx, at).await.updates.expect("a card");
    assert_eq!(card.since, at - Duration::minutes(90), "the 16:30 cut");
    assert_eq!(card.cut_label, "16:30");
    assert_eq!(card.message_count, 3);
    assert_eq!(card.source_count, 3);
    assert!(!card.early);
    assert!(!card.selection_token.is_empty());
    assert!(card.lines.len() <= 3);
    assert!(
        card.lines[0].fact.contains("Payment failed"),
        "{:?}",
        card.lines
    );
    assert!(card.headline.contains("needs a look"), "{}", card.headline);
    let shown: Vec<_> = card
        .lines
        .iter()
        .flat_map(|line| &line.message_ids)
        .collect();
    assert!(shown.iter().all(|id| in_cut.contains(*id)));
}

#[tokio::test]
async fn breakthrough_email_bypasses_updates_cut_surfaces_in_now_and_clears_when_done() {
    let fx = Fixture::new().await;
    let at = today_at(18);
    let thread = ThreadId::new();
    let mut alert = mail(
        &fx,
        &thread,
        "notifications@airline.example",
        "Flight LH402 cancelled: action required",
        Duration::minutes(20),
    )
    .await;
    alert.date = at - Duration::minutes(20);
    fx.store_envelope(&alert, MessageDirection::Inbound).await;

    let account_id = alert.account_id.clone();
    let outcome = crate::handler::importance_watch::enrich_account(&fx.state, &account_id, at)
        .await
        .unwrap();
    assert!(outcome.evaluated >= 1);
    assert!(outcome.breakthroughs >= 1);

    let data = now_at(&fx, at).await;
    assert_eq!(data.breakthroughs.len(), 1);
    assert_eq!(data.breakthroughs[0].message_id, alert.id);
    assert_eq!(data.breakthroughs[0].thread_id, alert.thread_id);
    assert!(!data.breakthroughs[0].why.is_empty());

    let digest =
        crate::handler::updates::digest_at(&fx.state, None, None, false, false, at, &utc())
            .await
            .unwrap();
    assert!(
        digest
            .needs_a_look
            .iter()
            .any(|line| line.message_ids.contains(&alert.id)),
        "high-importance mail arriving after the 16:30 cut breaks into needs_a_look"
    );

    request(
        &fx,
        Request::SetModeDone {
            mode: mxr_protocol::ModeKindData::Updates,
            thread_ids: vec![alert.thread_id.clone()],
            dry_run: false,
            todo_ids: vec![],
            sender: None,
        },
    )
    .await;

    let after = now_at(&fx, at).await;
    assert!(
        after.breakthroughs.is_empty(),
        "marking the thread done dismisses its breakthrough"
    );
}

#[tokio::test]
async fn unaccounted_inbox_reports_unread_mail_outside_visible_modes() {
    let fx = Fixture::new().await;
    let at = today_at(18);
    let thread = ThreadId::new();
    let mut quiet_update = mail(
        &fx,
        &thread,
        "notifications@ci.example",
        "Nightly build summary",
        Duration::minutes(25),
    )
    .await;
    quiet_update.date = at - Duration::minutes(25);
    fx.store_envelope(&quiet_update, MessageDirection::Inbound)
        .await;

    let data = now_at(&fx, at).await;
    assert!(data.breakthroughs.is_empty());
    let unaccounted = data.unaccounted.as_ref().expect("unaccounted summary");
    assert!(unaccounted.unread_count >= 1);
    assert!(unaccounted.inbox_unread_total >= 1);
    assert!(unaccounted
        .sample_senders
        .iter()
        .any(|s| s.contains("ci.example")));

    quiet_update.flags |= mxr_core::MessageFlags::READ;
    fx.store_envelope(&quiet_update, MessageDirection::Inbound)
        .await;

    let after_read = now_at(&fx, at).await;
    assert_eq!(
        after_read
            .unaccounted
            .as_ref()
            .map_or(0, |u| u.unread_count),
        0
    );
}

#[tokio::test]
async fn breakthrough_dismiss_reply_and_instant_fast_path_work_end_to_end() {
    let fx = Fixture::new().await;
    let at = today_at(18);
    let thread_a = ThreadId::new();
    let mut alert_a = mail(
        &fx,
        &thread_a,
        "alerts@bank.example",
        "Fraud alert: suspicious charge on your card",
        Duration::minutes(15),
    )
    .await;
    alert_a.date = at - Duration::minutes(15);
    fx.store_envelope(&alert_a, MessageDirection::Inbound).await;

    let ResponseData::ModeMembership { threads } = request(
        &fx,
        Request::GetModeMembership {
            message_id: None,
            thread_id: Some(thread_a.clone()),
            thread_ids: vec![],
            limit: None,
        },
    )
    .await
    else {
        panic!("mode membership");
    };
    assert!(
        threads[0]
            .importance
            .as_ref()
            .is_some_and(|imp| imp.breakthrough && imp.level == "urgent"),
        "deterministic fast path surfaces urgent breakthrough before reconciler runs"
    );

    let outcome =
        crate::handler::importance_watch::enrich_account(&fx.state, &alert_a.account_id, at)
            .await
            .unwrap();
    assert!(outcome.breakthroughs >= 1);

    let now = now_at(&fx, at).await;
    assert_eq!(now.breakthrough_total, 1);
    assert!(
        now.headline.contains("1 important email"),
        "headline names breakthroughs: {}",
        now.headline
    );

    request(
        &fx,
        Request::DismissImportance {
            message_ids: vec![alert_a.id.clone()],
            thread_ids: vec![thread_a.clone()],
        },
    )
    .await;
    let after_dismiss = now_at(&fx, at).await;
    assert!(after_dismiss.breakthroughs.is_empty());
    assert_eq!(after_dismiss.breakthrough_total, 0);

    let thread_b = ThreadId::new();
    let mut alert_b = mail(
        &fx,
        &thread_b,
        "alerts@airline.example",
        "Flight BA117 cancelled: rebooking options",
        Duration::minutes(20),
    )
    .await;
    alert_b.date = at - Duration::minutes(20);
    fx.store_envelope(&alert_b, MessageDirection::Inbound).await;
    crate::handler::importance_watch::enrich_account(&fx.state, &alert_b.account_id, at)
        .await
        .unwrap();
    assert_eq!(now_at(&fx, at).await.breakthroughs.len(), 1);

    let mut reply = mail(
        &fx,
        &thread_b,
        ME,
        "Re: Flight BA117 cancelled: rebooking options",
        Duration::minutes(5),
    )
    .await;
    reply.date = at - Duration::minutes(5);
    reply.flags |= mxr_core::types::MessageFlags::SENT;
    fx.store_envelope(&reply, MessageDirection::Outbound).await;
    assert!(
        now_at(&fx, at).await.breakthroughs.is_empty(),
        "replying to a breakthrough thread clears it automatically"
    );
}

#[tokio::test]
async fn now_does_not_drop_conversations_when_a_sync_page_bumps_senders_and_adds_a_backlog() {
    let fx = Fixture::new().await;
    let at = Utc::now();
    let people = [
        "alice@example.com",
        "bob@example.com",
        "carol@example.com",
        "dave@example.com",
        "erin@example.com",
    ];
    let mut initial_threads = Vec::new();
    for sender in people {
        let msg = owed(&fx, sender).await;
        initial_threads.push(msg.thread_id);
    }
    crate::handler::assessments::reconcile_account_at(&fx.state, &fx.account, at)
        .await
        .unwrap();

    let before = now_at(&fx, at).await;
    assert_eq!(before.people.total, 5);
    assert_eq!(before.people.rows.len(), mxr_protocol::NOW_SECTION_CAP);
    let initial_visible: Vec<_> = before
        .people
        .rows
        .iter()
        .map(|person| person.row.thread_id.clone())
        .collect();

    for sender in &people[..4] {
        let older_thread = ThreadId::new();
        let older = crate::test_fixtures::TestEnvelopeBuilder::new()
            .account_id(fx.account.clone())
            .thread_id(older_thread)
            .provider_id(format!("page2-history-{sender}"))
            .sender_address("Sender", sender)
            .recipient_address(None, ME)
            .subject("Older note from earlier page")
            .date(at - Duration::days(45))
            .build();
        fx.state
            .store
            .upsert_envelope_with_direction(&older, MessageDirection::Inbound)
            .await
            .unwrap();
    }
    for idx in 0..110 {
        let backlog_thread = ThreadId::new();
        let backlog = crate::test_fixtures::TestEnvelopeBuilder::new()
            .account_id(fx.account.clone())
            .thread_id(backlog_thread)
            .provider_id(format!("page2-backlog-{idx}"))
            .sender_address("Backlog", &format!("backlog{idx}@example.net"))
            .recipient_address(None, ME)
            .subject("Backlog thread")
            .date(at - Duration::days(10))
            .build();
        fx.state
            .store
            .upsert_envelope_with_direction(&backlog, MessageDirection::Inbound)
            .await
            .unwrap();
    }

    let during_sync = now_at(&fx, at).await;
    assert_eq!(
        during_sync.people.total, 5,
        "already-present people on Now must not drop while page 2 awaits reconciliation"
    );
    assert_eq!(during_sync.people.rows.len(), mxr_protocol::NOW_SECTION_CAP);
    for thread_id in &initial_visible {
        assert!(
            during_sync
                .people
                .rows
                .iter()
                .any(|person| &person.row.thread_id == thread_id),
            "expected thread {thread_id} to remain on Now during first sync"
        );
    }

    crate::handler::assessments::reconcile_account_at(&fx.state, &fx.account, at)
        .await
        .unwrap();
    let after = now_at(&fx, at).await;
    assert!(after.people.total >= 5);
    assert_eq!(after.people.rows.len(), mxr_protocol::NOW_SECTION_CAP);
    let _ = initial_threads;
}
