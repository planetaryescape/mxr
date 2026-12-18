use super::desk::{request, Fixture, ME};
use super::promise_projection::{replace, settle};
use super::*;
use chrono::Duration;
use mxr_core::ThreadId;
use mxr_store::TodoState;

#[tokio::test]
async fn a_greeted_sole_recipient_without_a_name_gets_the_public_task() {
    let fx = Fixture::new().await;
    let mail = fx
        .message(
            &ThreadId::new(),
            "sam@example.com",
            ME,
            Duration::minutes(5),
            None,
        )
        .await;
    replace(
        &fx,
        &mail,
        "Hi Alex,\nThe renewal is attached. Please sign and send it back by tomorrow.\nThanks, Sam",
    )
    .await;
    settle(&fx, &mail).await;
    let ResponseData::Todos { todos } = request(
        &fx,
        Request::ListTodos {
            account_id: Some(fx.account.clone()),
            state: mxr_protocol::TodoStateData::Open,
            limit: 100,
        },
    )
    .await
    else {
        panic!("public todos")
    };
    assert_eq!(todos.len(), 1);
    assert_eq!(todos[0].source_message_id.as_ref(), Some(&mail.id));
    assert_eq!(todos[0].why, "Please sign and send it back by tomorrow.");
    assert!(todos[0].due_at.is_some());
}

#[tokio::test]
async fn review3_failed_payment_and_polite_remediation_have_one_stored_task() {
    let fx = Fixture::new().await;
    fx.state
        .store
        .start_todo_run(&fx.account, mxr_todo::RULES_VERSION, chrono::Utc::now())
        .await
        .unwrap();
    fx.state
        .store
        .complete_todo_run(&fx.account, chrono::Utc::now())
        .await
        .unwrap();
    let mail = fx
        .message(
            &ThreadId::new(),
            "billing@example.com",
            ME,
            Duration::minutes(5),
            None,
        )
        .await;
    let text = "Your payment failed. Please update your payment details.";
    super::alert_todos::authenticated_known_source(&fx, &mail).await;
    replace(&fx, &mail, text).await;
    settle(&fx, &mail).await;
    let answers = fx
        .state
        .store
        .asks_for_messages(&fx.account, std::slice::from_ref(&mail.id))
        .await
        .unwrap();
    let tasks = fx
        .state
        .store
        .list_todos_in_state(Some(&fx.account), TodoState::Open, 100)
        .await
        .unwrap();
    let packets = fx
        .state
        .store
        .classify_eval_packet(std::slice::from_ref(&mail.id))
        .await
        .unwrap();
    eprintln!("REVIEW3_PAYMENT answers={answers:?} tasks={tasks:?} packets={packets:?}");
    assert_eq!(tasks.len(), 1);
    assert!(tasks[0].reason.contains("verified origin example.com"));
    assert_eq!(
        mxr_todo::provenance::FieldSources::from_json(&tasks[0].field_sources)
            .get("quote")
            .and_then(|f| f.evidence.as_deref()),
        Some(text)
    );
    let ResponseData::Todos { todos } = request(
        &fx,
        Request::ListTodos {
            account_id: Some(fx.account.clone()),
            state: mxr_protocol::TodoStateData::Open,
            limit: 100,
        },
    )
    .await
    else {
        panic!("public todos")
    };
    assert_eq!(todos.len(), 1);
    assert_eq!(todos[0].id, tasks[0].id);
    assert_eq!(
        answers[&mail.id]
            .units
            .iter()
            .filter(|u| u.answer == mxr_core::asks::AskAnswer::AsksYou)
            .count(),
        1
    );
    let (unit_index, unit) = answers[&mail.id]
        .units
        .iter()
        .enumerate()
        .find(|(_, u)| u.answer == mxr_core::asks::AskAnswer::AsksYou)
        .unwrap();
    assert_eq!(answers[&mail.id].quote(unit), Some(text));
    assert_eq!(
        unit.span,
        mxr_core::asks::AskSpan {
            start: 0,
            end: text.len()
        }
    );
    assert_eq!(packets[0].projected_todos.len(), 1);
    assert!(!packets[0].projection_pending);
    assert_eq!(
        packets[0].projected_todos[0].unit_provenance,
        mxr_todo::asks::items::unit_provenance(&answers[&mail.id], unit_index, unit)
    );
    settle(&fx, &mail).await;
    let again = fx
        .state
        .store
        .list_todos_in_state(Some(&fx.account), TodoState::Open, 100)
        .await
        .unwrap();
    assert_eq!(again.len(), 1);
    assert_eq!(again[0].id, tasks[0].id);
}

#[tokio::test]
async fn newsletter_and_machine_footer_boilerplate_create_no_todos_and_withdraw_stale_ones() {
    let fx = Fixture::new().await;
    let promo = fx
        .message(
            &ThreadId::new(),
            "hello@news.shop.example",
            ME,
            Duration::minutes(10),
            None,
        )
        .await;
    replace(
        &fx,
        &promo,
        "Big sale this week!\n\nBOOK YOUR HOLIDAY TODAY\n\nContact us\nUnsubscribe: https://shop.example/unsub",
    )
    .await;

    let receipt = fx
        .message(
            &ThreadId::new(),
            "no-reply@airline.example",
            ME,
            Duration::minutes(5),
            None,
        )
        .await;
    replace(
        &fx,
        &receipt,
        "Your flight booking is confirmed.\n\nPlease review your attached booking confirmation carefully.\n\nCONTACT US",
    )
    .await;

    let stale_id = "todo_stale_contact_us";
    let field_sources = serde_json::json!({
        "asks_fingerprint": {"source": "rule", "evidence": "old-r2c-18-fp"},
        "asks_provenance": {"source": "rule", "evidence": format!("asks-r2c-18:{}:unit:2:zone:1:0..10", receipt.id.as_str())}
    })
    .to_string();
    let ts = receipt.date.timestamp();
    sqlx::query(
        "INSERT INTO todos (id, account_id, thread_id, source_message_id, source_date, kind, verb, title, counterparty, state, origin, reason, field_sources, user_edited, rules_version, dedup_key, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, 'other', 'contact', 'Contact us', 'no-reply@airline.example', 'open', 'rule', 'CONTACT US', ?6, 0, ?7, 'asks|contact|contact us', ?5, ?5)",
    )
    .bind(stale_id)
    .bind(fx.account.as_str())
    .bind(receipt.thread_id.as_str())
    .bind(receipt.id.as_str())
    .bind(ts)
    .bind(&field_sources)
    .bind(mxr_todo::RULES_VERSION)
    .execute(fx.state.store.writer())
    .await
    .unwrap();

    settle(&fx, &promo).await;
    settle(&fx, &receipt).await;

    let open = fx
        .state
        .store
        .list_todos_in_state(Some(&fx.account), TodoState::Open, 100)
        .await
        .unwrap();
    assert!(
        open.is_empty(),
        "expected no open noise todos, got {open:?}"
    );

    let stored = fx
        .state
        .store
        .get_todo(stale_id)
        .await
        .unwrap()
        .expect("stale todo row");
    assert_eq!(stored.state, TodoState::Expired);
}
