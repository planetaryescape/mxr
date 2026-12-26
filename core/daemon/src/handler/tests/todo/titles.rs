use super::*;

const QUOTED: &str = "Sign and send it back by 26 December 2026";
const CLEAR: &str = "Sign and send back Lease renewal";

fn midday() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 20, 12, 0, 0).unwrap()
}

async fn asked(fx: &Fixture, hours: i64) -> mxr_store::TodoRecord {
    let sender = format!("agent-{hours}@lettings.example");
    let id = put(
        fx,
        Mail::new(
            ("Priya Shah", &sender),
            "Re: Lease renewal",
            "Please sign and send it back by 26 December 2026.",
            midday() - Duration::hours(hours),
        ),
    )
    .await;
    scan(fx, std::slice::from_ref(&id), midday()).await;
    let row = fx
        .state
        .store
        .list_todos_in_state(Some(&fx.account), mxr_store::TodoState::Open, 100)
        .await
        .unwrap()
        .into_iter()
        .find(|row| row.source_message_id.as_ref() == Some(&id))
        .expect("the ask became a to-do");
    assert_eq!(row.title, CLEAR);
    assert_eq!(row.source_subject.as_deref(), Some("Re: Lease renewal"));
    assert_eq!(
        row.reason, "Please sign and send it back by 26 December 2026.",
        "the quote stays word for word"
    );
    row
}

async fn older(fx: &Fixture, row: &mxr_store::TodoRecord) -> mxr_store::TodoRecord {
    sqlx::query("UPDATE todos SET title = ? WHERE id = ?")
        .bind(QUOTED)
        .bind(&row.id)
        .execute(fx.state.store.writer())
        .await
        .unwrap();
    stored(fx, &row.id).await
}

async fn stored(fx: &Fixture, id: &str) -> mxr_store::TodoRecord {
    fx.state.store.get_todo(id).await.unwrap().unwrap()
}

async fn shown(fx: &Fixture, id: &str) -> TodoData {
    let ResponseData::Todo { todo } = request(
        fx,
        Request::GetTodo {
            todo_id: id.to_string(),
        },
    )
    .await
    else {
        panic!("expected a to-do")
    };
    todo
}

async fn mark_seen(fx: &Fixture, id: &str) {
    let revision = shown(fx, id).await.seen_revision.unwrap();
    request(
        fx,
        Request::SetModeRowSeen {
            account_id: fx.account.clone(),
            mode: mxr_protocol::ModeKindData::Todo,
            row_id: id.to_string(),
            revision,
            dry_run: false,
        },
    )
    .await;
}

#[tokio::test]
async fn the_next_pass_retitles_an_untouched_row_and_changes_nothing_else() {
    let fx = Fixture::new().await;
    let seen = older(&fx, &asked(&fx, 1).await).await;
    mark_seen(&fx, &seen.id).await;
    let new = older(&fx, &asked(&fx, 2).await).await;
    assert_eq!(shown(&fx, &seen.id).await.unread, Some(false));
    assert_eq!(shown(&fx, &new.id).await.unread, Some(true));

    finish_first_run(&fx, midday()).await;

    for before in [&seen, &new] {
        let after = stored(&fx, &before.id).await;
        assert_eq!(
            after,
            mxr_store::TodoRecord {
                title: CLEAR.to_string(),
                surfaced_at: after.surfaced_at,
                ..before.clone()
            }
        );
    }
    assert_eq!(shown(&fx, &seen.id).await.unread, Some(false));
    assert_eq!(shown(&fx, &new.id).await.unread, Some(true));
    assert_eq!(
        shown(&fx, &new.id).await.source_subject.as_deref(),
        Some("Re: Lease renewal")
    );
}

#[tokio::test]
async fn an_older_row_that_says_what_arrived_comes_to_say_what_to_do() {
    let fx = Fixture::new().await;
    let quote = "Foxtons sent you a document to review and sign: Tenancy renewal for Flat 2";
    let id = put(
        &fx,
        Mail::new(
            ("Foxtons via DocuSign", "dse@docusign.net"),
            "Tenancy renewal",
            format!("{quote}."),
            midday() - Duration::hours(1),
        ),
    )
    .await;
    scan(&fx, std::slice::from_ref(&id), midday()).await;
    let row = &fx
        .state
        .store
        .list_todos_in_state(Some(&fx.account), mxr_store::TodoState::Open, 10)
        .await
        .unwrap()[0];
    sqlx::query("UPDATE todos SET title = ? WHERE id = ?")
        .bind(quote)
        .bind(&row.id)
        .execute(fx.state.store.writer())
        .await
        .unwrap();

    finish_first_run(&fx, midday()).await;

    assert_eq!(
        stored(&fx, &row.id).await.title,
        "Review and sign Tenancy renewal for Flat 2"
    );
}

#[tokio::test]
async fn a_row_you_edited_scheduled_or_closed_keeps_its_title() {
    let fx = Fixture::new().await;
    let edited = older(&fx, &asked(&fx, 1).await).await;
    fx.state
        .store
        .update_todo_by_user(&edited, midday())
        .await
        .unwrap();
    let scheduled = older(&fx, &asked(&fx, 2).await).await;
    fx.state
        .store
        .schedule_todo(&scheduled.id, Some(midday() + Duration::days(1)), midday())
        .await
        .unwrap();
    let done = older(&fx, &asked(&fx, 3).await).await;
    sqlx::query("UPDATE todos SET state = 'done', done_at = ? WHERE id = ?")
        .bind(midday().timestamp())
        .bind(&done.id)
        .execute(fx.state.store.writer())
        .await
        .unwrap();

    finish_first_run(&fx, midday()).await;

    for row in [&edited, &scheduled, &done] {
        assert_eq!(stored(&fx, &row.id).await.title, QUOTED);
    }
}

#[tokio::test]
async fn an_exact_past_date_can_be_put_back_but_a_past_phrase_cannot() {
    let fx = Fixture::new().await;
    let row = asked(&fx, 1).await;
    let past = Utc::now() - Duration::days(1);
    let schedule = |when: &str| Request::ScheduleTodo {
        todo_id: row.id.clone(),
        when: Some(when.to_string()),
        time_zone: None,
        dry_run: false,
    };
    request(&fx, schedule(&past.to_rfc3339())).await;
    assert_eq!(
        stored(&fx, &row.id)
            .await
            .scheduled_for
            .unwrap()
            .timestamp(),
        past.timestamp()
    );
    assert!(
        todos::schedule(&fx.state, &row.id, Some("2020-01-01 09:00"), None, false)
            .await
            .is_err()
    );
}
