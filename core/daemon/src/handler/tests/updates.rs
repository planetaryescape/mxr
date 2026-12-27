use super::desk::{request, Fixture, ME};
use super::*;
use crate::handler::updates::{self, LetGo};
use chrono::{DateTime, Duration, Utc};
use mxr_core::id::{MessageId, ThreadId};
use mxr_core::types::{Envelope, MessageDirection};
use mxr_protocol::{
    UpdateSectionData, UpdateSourceSettingData, UpdatesDigestData, UpdatesLetGoData,
};
use mxr_updates::Cuts;

fn utc() -> chrono::Local {
    chrono::Local
}

fn clock() -> (DateTime<Utc>, DateTime<Utc>) {
    let wall = Utc::now();
    let cut = Cuts::default().window(wall - Duration::hours(3), &utc()).at;
    (cut, cut + Duration::hours(2))
}

async fn update(
    fx: &Fixture,
    thread: &ThreadId,
    from: &str,
    subject: &str,
    at: DateTime<Utc>,
) -> Envelope {
    let mut envelope = fx.message(thread, from, ME, Utc::now() - at, None).await;
    fx.state
        .store
        .insert_body(&mxr_core::MessageBody {
            message_id: envelope.id.clone(),
            text_plain: Some("Here is your account update.".into()),
            text_html: None,
            attachments: vec![],
            fetched_at: at,
            metadata: Default::default(),
        })
        .await
        .unwrap();
    envelope.subject = subject.to_string();
    envelope.date = at;
    fx.store_envelope(&envelope, MessageDirection::Inbound)
        .await;
    envelope
}

async fn known_source(fx: &Fixture, from: &str) {
    update(
        fx,
        &ThreadId::new(),
        from,
        "Your account summary",
        Utc::now() - Duration::days(20),
    )
    .await;
}

async fn digest(fx: &Fixture, now: DateTime<Utc>) -> UpdatesDigestData {
    updates::digest_at(&fx.state, None, None, false, false, now, &utc())
        .await
        .unwrap()
}

async fn let_go(
    fx: &Fixture,
    now: DateTime<Utc>,
    token: Option<&str>,
    dry_run: bool,
) -> Result<UpdatesLetGoData, String> {
    updates::let_go_at(
        &fx.state,
        &LetGo {
            account_id: None,
            cut: None,
            source_key: None,
            line_id: None,
            selection_token: token,
            dry_run,
        },
        now,
        &utc(),
    )
    .await
    .map_err(|error| error.to_string())
}

fn all_lines(digest: &UpdatesDigestData) -> Vec<&mxr_protocol::UpdateLineData> {
    digest
        .needs_a_look
        .iter()
        .chain(&digest.changed)
        .chain(&digest.routine)
        .collect()
}

#[tokio::test]
async fn the_cut_splits_the_digest_from_since_and_sources_fold_by_signal() {
    let fx = Fixture::new().await;
    let (cut, now) = clock();
    for hours in [5, 3, 1] {
        update(
            &fx,
            &ThreadId::new(),
            "notifications@vercel.com",
            "Deployment succeeded for acme-web",
            cut - Duration::hours(hours),
        )
        .await;
    }
    update(
        &fx,
        &ThreadId::new(),
        "notifications@vercel.com",
        "Deployment succeeded for acme-web",
        cut - Duration::days(6),
    )
    .await;
    update(
        &fx,
        &ThreadId::new(),
        "no-reply@strava.com",
        "Your week in running: 19.0 km over 2 runs",
        cut - Duration::hours(24 * 7 + 3),
    )
    .await;
    update(
        &fx,
        &ThreadId::new(),
        "no-reply@strava.com",
        "Your week in running: 21.3 km over 3 runs",
        cut - Duration::hours(3),
    )
    .await;
    let after = update(
        &fx,
        &ThreadId::new(),
        "notifications@linear.app",
        "3 issues moved to Done",
        cut + Duration::hours(1),
    )
    .await;

    let digest = digest(&fx, now).await;
    assert_eq!(digest.cut.at, cut);
    assert_eq!(digest.cut.cuts, vec!["08:00", "16:30"]);
    let vercel = digest
        .routine
        .iter()
        .find(|line| line.source_key == "vercel.com")
        .expect("Vercel folds to one routine line");
    assert_eq!(vercel.count, 4, "every Vercel message up to the cut");
    let strava = all_lines(&digest)
        .into_iter()
        .find(|line| line.source_key == "strava.com")
        .expect("a Strava line");
    assert_eq!(strava.section, UpdateSectionData::Changed);
    assert_eq!(
        strava.delta.as_ref().map(|d| d.text.as_str()),
        Some("up 12% on last week")
    );
    assert!(strava
        .provenance
        .iter()
        .any(|p| p.field == "delta" && p.source == "code"));
    assert!(all_lines(&digest)
        .iter()
        .all(|line| !line.message_ids.contains(&after.id)));
    assert_eq!(digest.since.message_count, 1);
    assert!(digest.since.lines[0].message_ids.contains(&after.id));
    assert!(digest.since.label.starts_with("arriving for "));
    let total = format!(
        "{} notices from {} sources in all.",
        digest.message_count, digest.source_count
    );
    assert!(digest.headline.contains("changed"), "{}", digest.headline);
    assert!(digest.headline.ends_with(&total), "{}", digest.headline);
    let cut_time = mxr_protocol::ClockTimeData {
        text: digest.cut.label.clone(),
        at: cut,
    };
    assert!(digest.clock_times.contains(&cut_time));
    assert!(vercel.why.contains(&cut_time.text), "{}", vercel.why);
    assert!(vercel.clock_times.contains(&cut_time));
}

#[tokio::test]
async fn the_page_and_its_let_go_preview_give_one_count_and_explain_what_is_hidden() {
    let fx = Fixture::new().await;
    let (cut, now) = clock();
    for (from, subject, hours) in [
        ("notifications@vercel.com", "Deployment succeeded", 1),
        ("notifications@vercel.com", "Deployment succeeded", 2),
        (
            "no-reply@strava.com",
            "Your week in running: 21.3 km over 3 runs",
            3,
        ),
        ("notifications@github.com", "Run succeeded: CI", 4),
    ] {
        update(
            &fx,
            &ThreadId::new(),
            from,
            subject,
            cut - Duration::hours(hours),
        )
        .await;
    }
    let before = digest(&fx, now).await;
    assert_eq!((before.message_count, before.source_count), (4, 3));
    assert!(before.hidden_line.is_none());

    request(
        &fx,
        Request::SetUpdateSource {
            account_id: None,
            source: "strava.com".into(),
            setting: UpdateSourceSettingData::Muted,
            dry_run: false,
        },
    )
    .await;
    let page = digest(&fx, now).await;
    let preview = let_go(&fx, now, None, true).await.unwrap();
    assert_eq!((page.message_count, page.source_count), (3, 2));
    assert_eq!(
        (
            preview.message_count,
            preview.source_count,
            preview.hidden_count
        ),
        (4, 2, 1)
    );
    assert_eq!(preview.message_ids.len(), 4);
    assert_eq!(preview.line, "Let go of 3 notices from 2 sources.");
    assert_eq!(page.let_go_line.as_deref(), Some(preview.line.as_str()));
    assert_eq!(
        preview.detail.as_deref(),
        Some("It also clears 1 that this page does not show.")
    );
    assert_eq!(page.let_go_detail, preview.detail);
    assert_eq!(
        page.hidden_line.as_deref(),
        Some("1 more notice is hidden: from sources you muted. Letting go of the digest clears it too.")
    );
}

#[tokio::test]
async fn letting_go_of_a_line_leaves_the_other_lines_of_its_source() {
    let fx = Fixture::new().await;
    let (cut, now) = clock();
    let failed = "[acme/api] Run failed: CI - main (9f8e7d6)";
    let mention = "[acme/api] You were mentioned in #412";
    for (subject, hours) in [(failed, 1), (failed, 2), (mention, 3)] {
        update(
            &fx,
            &ThreadId::new(),
            "notifications@github.com",
            subject,
            cut - Duration::hours(hours),
        )
        .await;
    }
    let before = digest(&fx, now).await;
    let lines = all_lines(&before);
    let [chosen, other] = lines.as_slice() else {
        panic!("one source on two lines: {lines:?}");
    };
    assert_eq!(chosen.source_key, other.source_key);
    let of_line = |token: Option<String>| {
        let fx = &fx;
        async move {
            let request = LetGo {
                account_id: Some(&chosen.account_id),
                cut: Some(before.cut.at),
                source_key: Some(&chosen.source_key),
                line_id: Some(&chosen.id),
                selection_token: token.as_deref(),
                dry_run: token.is_none(),
            };
            updates::let_go_at(&fx.state, &request, now, &utc())
                .await
                .unwrap()
        }
    };

    let preview = of_line(None).await;
    let sorted = |ids: &[MessageId]| {
        let mut ids: Vec<String> = ids.iter().map(MessageId::as_str).collect();
        ids.sort_unstable();
        ids
    };
    assert_eq!(sorted(&preview.message_ids), sorted(&chosen.message_ids));
    of_line(Some(preview.selection_token)).await;

    let after = digest(&fx, now).await;
    let left: Vec<&str> = all_lines(&after)
        .iter()
        .map(|line| line.id.as_str())
        .collect();
    assert_eq!(left, [other.id.as_str()]);
}

#[tokio::test]
async fn let_go_acts_on_exactly_the_previewed_cut() {
    let fx = Fixture::new().await;
    let (cut, now) = clock();
    let shared = ThreadId::new();
    let in_cut = update(
        &fx,
        &shared,
        "notifications@github.com",
        "[acme/api] Run succeeded: CI - main (5e6f7a8)",
        cut - Duration::hours(2),
    )
    .await;
    let other = update(
        &fx,
        &ThreadId::new(),
        "notifications@vercel.com",
        "Deployment succeeded",
        cut - Duration::hours(1),
    )
    .await;
    let later = update(
        &fx,
        &shared,
        "notifications@github.com",
        "[acme/api] Run failed: CI - main (9f8e7d6)",
        cut + Duration::hours(1),
    )
    .await;

    let preview = let_go(&fx, now, None, true).await.unwrap();
    assert!(preview.dry_run);
    let mut previewed = preview.message_ids.clone();
    previewed.sort_by_key(MessageId::as_str);
    let mut expected = vec![in_cut.id.clone(), other.id.clone()];
    expected.sort_by_key(MessageId::as_str);
    assert_eq!(previewed, expected);
    assert_eq!(preview.line, "Let go of 2 notices from 2 sources.");
    assert_eq!(preview.detail, None);
    assert_eq!(
        digest(&fx, now).await.selection_token,
        preview.selection_token
    );

    let sneaked = update(
        &fx,
        &ThreadId::new(),
        "notifications@vercel.com",
        "Deployment succeeded",
        cut - Duration::minutes(30),
    )
    .await;
    let refused = let_go(&fx, now, Some(&preview.selection_token), false).await;
    assert!(refused.unwrap_err().contains("changed since the preview"));
    let preview = let_go(&fx, now, None, true).await.unwrap();
    assert!(preview.message_ids.contains(&sneaked.id));

    let run = let_go(&fx, now, Some(&preview.selection_token), false)
        .await
        .unwrap();
    assert!(!run.dry_run);
    assert_eq!(run.message_ids, preview.message_ids);
    assert_eq!(run.thread_ids, preview.thread_ids);
    assert!(run.mutation_id.is_some());
    let shared_outcome = run
        .items
        .iter()
        .find(|item| item.thread_id == shared)
        .expect("the shared thread");
    assert!(shared_outcome.marked);
    assert_eq!(
        shared_outcome.archived, 0,
        "Notices still holds the later run"
    );

    let after = digest(&fx, now).await;
    assert!(all_lines(&after).is_empty(), "{after:?}");
    assert!(after.empty_state.is_some());
    assert!(after
        .since
        .lines
        .iter()
        .any(|line| line.message_ids.contains(&later.id)));
    let other_outcome = run
        .items
        .iter()
        .find(|item| item.thread_id == other.thread_id)
        .unwrap();
    assert_eq!(other_outcome.archived, 1, "{}", other_outcome.copy);
}

#[tokio::test]
async fn the_sentence_counts_the_page_and_the_detail_names_what_it_leaves_out() {
    let fx = Fixture::new().await;
    let (cut, now) = clock();
    for (from, hours) in [
        ("notifications@vercel.com", 3),
        ("notifications@vercel.com", 2),
        ("no-reply@strava.com", 1),
    ] {
        update(
            &fx,
            &ThreadId::new(),
            from,
            "Your weekly summary",
            cut - Duration::hours(hours),
        )
        .await;
    }
    let first = digest(&fx, now).await;
    let muted = all_lines(&first)
        .into_iter()
        .find(|line| line.source_name.contains("Strava"))
        .expect("the source to mute")
        .source_key
        .clone();
    request(
        &fx,
        Request::SetUpdateSource {
            account_id: Some(fx.account.clone()),
            source: muted,
            setting: mxr_protocol::UpdateSourceSettingData::Muted,
            dry_run: false,
        },
    )
    .await;

    let page = digest(&fx, now).await;
    assert_eq!((page.message_count, page.source_count), (2, 1));
    let preview = let_go(&fx, now, None, true).await.unwrap();
    assert_eq!(preview.message_ids.len(), 3);
    assert_eq!(preview.line, "Let go of 2 notices from 1 source.");
    assert_eq!(
        preview.detail.as_deref(),
        Some("It also clears 1 that this page does not show.")
    );
    assert_eq!(page.let_go_line, Some(preview.line));
    assert_eq!(page.let_go_detail, preview.detail);
}

#[tokio::test]
async fn the_next_digest_says_its_day_when_it_is_not_today() {
    let fx = Fixture::new().await;
    let today = chrono::Local::now().date_naive();
    let at = |hour: u32| {
        today
            .and_hms_opt(hour, 0, 0)
            .unwrap()
            .and_local_timezone(chrono::Local)
            .earliest()
            .unwrap()
            .to_utc()
    };
    let mut days = std::collections::BTreeSet::new();
    for hour in 0..24 {
        let now = at(hour);
        let next = Cuts::default().window(now, &utc()).next;
        let label = digest(&fx, now).await.cut.next_label;
        let next_day = next.with_timezone(&utc()).date_naive() != today;
        assert_eq!(label.ends_with(" tomorrow"), next_day, "{label} at {hour}");
        days.insert(next_day);
    }
    assert_eq!(days.len(), 2, "a day has digests today and tomorrow");
}

#[tokio::test]
async fn a_sign_in_alert_leads_needs_a_look_as_a_suggestion_and_t_makes_the_to_do() {
    let fx = Fixture::new().await;
    let (cut, now) = clock();
    known_source(&fx, "no-reply@accounts.google.com").await;
    let routine = update(
        &fx,
        &ThreadId::new(),
        "notifications@github.com",
        "[acme/api] Run failed: CI - main (a1b2c3d)",
        cut - Duration::minutes(10),
    )
    .await;
    let alert = update(
        &fx,
        &ThreadId::new(),
        "no-reply@accounts.google.com",
        "Security alert: New sign-in from Chrome on Windows",
        cut - Duration::hours(1),
    )
    .await;
    updates::scan(&fx.state, &[alert.id.clone(), routine.id.clone()], now)
        .await
        .unwrap();
    let open = fx
        .state
        .store
        .open_todos_for_threads(&fx.account, std::slice::from_ref(&alert.thread_id))
        .await
        .unwrap();
    assert!(open.is_empty(), "never a to-do on its own");

    let digest = digest(&fx, now).await;
    let first = &digest.needs_a_look[0];
    assert!(first.message_ids.contains(&alert.id), "suggestions lead");
    assert_eq!(first.source_name, "Google (accounts.google.com)");
    assert_eq!(
        first.todo_title,
        "Check new sign-in to Google (accounts.google.com)"
    );
    let suggestion = first.todo_suggestion.as_deref().expect("a suggestion");
    assert!(suggestion.contains("new sign-in alert"), "{suggestion}");
    assert!(first.todo_id.is_none());
    assert!(first.link.is_none(), "a sign-in line never opens a link");

    let made = request(
        &fx,
        Request::CreateTodo {
            message_id: first.fact_message_id.clone().unwrap(),
            title: first.todo_title.clone(),
            kind: None,
            due: None,
            time_zone: None,
            dry_run: false,
        },
    )
    .await;
    assert!(matches!(made, ResponseData::TodoChange { .. }));
    let after = updates::digest_at(&fx.state, None, None, false, false, now, &utc())
        .await
        .unwrap();
    let line = after
        .needs_a_look
        .iter()
        .find(|line| line.message_ids.contains(&alert.id))
        .unwrap();
    assert_eq!(line.in_todo.as_deref(), Some("already in Todos"));
    assert!(line.todo_suggestion.is_none());
    let preview = let_go(&fx, now, None, true).await.unwrap();
    assert_eq!(
        preview.detail.as_deref(),
        Some("1 is in Todos too and stays there.")
    );
}

#[tokio::test]
async fn a_borrowed_brand_shows_its_real_host_and_is_still_only_a_suggestion() {
    let fx = Fixture::new().await;
    let (cut, now) = clock();
    let mut forged = update(
        &fx,
        &ThreadId::new(),
        "security@g00gle-alerts.example",
        "Security alert: New sign-in from Chrome on Windows",
        cut - Duration::hours(1),
    )
    .await;
    forged.from.name = Some("Google".into());
    fx.store_envelope(&forged, MessageDirection::Inbound).await;
    updates::scan(&fx.state, std::slice::from_ref(&forged.id), now)
        .await
        .unwrap();
    assert!(fx
        .state
        .store
        .open_todos_for_threads(&fx.account, std::slice::from_ref(&forged.thread_id))
        .await
        .unwrap()
        .is_empty());
    let digest = digest(&fx, now).await;
    let line = &digest.needs_a_look[0];
    assert_eq!(line.source_name, "Google (g00gle-alerts.example)");
    assert!(line.todo_title.ends_with("(g00gle-alerts.example)"));
}

#[tokio::test]
async fn undo_puts_a_let_go_digest_back_line_for_line() {
    let fx = Fixture::new().await;
    let (cut, now) = clock();
    for (from, subject, hours) in [
        (
            "no-reply@strava.com",
            "Your week in running: 21.3 km over 3 runs",
            3,
        ),
        ("notifications@vercel.com", "Deployment succeeded", 2),
        (
            "no-reply@accounts.google.com",
            "Security alert: New sign-in from Chrome on Windows",
            1,
        ),
    ] {
        update(
            &fx,
            &ThreadId::new(),
            from,
            subject,
            cut - Duration::hours(hours),
        )
        .await;
    }
    let before = digest(&fx, now).await;
    let before_lines: Vec<String> = all_lines(&before)
        .iter()
        .map(|l| l.source_key.clone())
        .collect();
    let preview = let_go(&fx, now, None, true).await.unwrap();
    let run = let_go(&fx, now, Some(&preview.selection_token), false)
        .await
        .unwrap();
    assert!(all_lines(&digest(&fx, now).await).is_empty());
    let undone = request(
        &fx,
        Request::UndoMutation {
            mutation_id: run.mutation_id.clone().expect("an undo id"),
        },
    )
    .await;
    let _ = undone;
    let after = digest(&fx, now).await;
    let after_lines: Vec<String> = all_lines(&after)
        .iter()
        .map(|l| l.source_key.clone())
        .collect();
    assert_eq!(after_lines, before_lines);
}

#[tokio::test]
async fn digest_persists_facts_across_body_batches_and_refreshes_arrived_bodies() {
    let fx = Fixture::new().await;
    let (cut, now) = clock();
    let total = 75usize;
    let mut ids = Vec::with_capacity(total);
    for idx in 0..total {
        let msg = update(
            &fx,
            &ThreadId::new(),
            "notifications@github.com",
            &format!("[acme/api] Run succeeded: CI - main ({idx:07x})"),
            cut - Duration::minutes(i64::try_from(idx + 1).unwrap()),
        )
        .await;
        if idx == 0 {
            sqlx::query("DELETE FROM bodies WHERE message_id = ?")
                .bind(msg.id.as_str())
                .execute(fx.state.store.writer())
                .await
                .unwrap();
        } else {
            fx.state
                .store
                .insert_body(&mxr_core::types::MessageBody {
                    message_id: msg.id.clone(),
                    text_plain: Some(format!("Build #{idx} completed cleanly.")),
                    text_html: Some("<p>ignored html payload</p>".into()),
                    attachments: Vec::new(),
                    fetched_at: cut,
                    metadata: mxr_core::types::MessageMetadata::default(),
                })
                .await
                .unwrap();
        }
        ids.push(msg.id);
    }

    digest(&fx, now).await;
    let cached = fx.state.store.update_facts_for(&ids).await.unwrap();
    assert_eq!(cached.len(), total);
    let first_fact: mxr_updates::Fact = serde_json::from_str(&cached[&ids[0]].fact_json).unwrap();
    assert!(!first_fact.body_read);
    let last_fact: mxr_updates::Fact =
        serde_json::from_str(&cached[&ids[total - 1]].fact_json).unwrap();
    assert!(last_fact.body_read);

    fx.state
        .store
        .insert_body(&mxr_core::types::MessageBody {
            message_id: ids[0].clone(),
            text_plain: Some("Arrived body line".into()),
            text_html: None,
            attachments: Vec::new(),
            fetched_at: cut,
            metadata: mxr_core::types::MessageMetadata::default(),
        })
        .await
        .unwrap();

    digest(&fx, now).await;
    let refreshed = fx
        .state
        .store
        .update_facts_for(std::slice::from_ref(&ids[0]))
        .await
        .unwrap();
    let refreshed_fact: mxr_updates::Fact =
        serde_json::from_str(&refreshed[&ids[0]].fact_json).unwrap();
    assert!(refreshed_fact.body_read);
}

#[tokio::test]
async fn a_late_body_caches_expiry_from_the_verified_arrival() {
    let fx = Fixture::new().await;
    let (cut, _) = clock();
    let mail = update(
        &fx,
        &ThreadId::new(),
        "security@bank.example",
        "MFA Login Authentication",
        cut - Duration::hours(1),
    )
    .await;
    let store = &fx.state.store;
    sqlx::query("DELETE FROM bodies WHERE message_id = ?")
        .bind(mail.id.as_str())
        .execute(store.writer())
        .await
        .unwrap();
    let message = store.place_message(&mail.id).await.unwrap().unwrap();
    let first = updates::facts_for(&fx.state, &[&message], &utc())
        .await
        .unwrap();
    assert!(!first[&mail.id].body_read);
    let received = DateTime::from_timestamp(cut.timestamp(), 0).unwrap();
    store
        .apply_sync_upserts(&mut [mxr_store::SyncUpsert {
            envelope: mail.clone(),
            direction: MessageDirection::Inbound,
            label_ids: vec![],
            body: mxr_core::MessageBody {
                message_id: mail.id.clone(),
                text_plain: Some(
                    "Your one-time passcode is 882308. It is valid for 5 minutes.".into(),
                ),
                text_html: None,
                attachments: Vec::new(),
                fetched_at: received,
                metadata: Default::default(),
            },
            arrival: mxr_core::ArrivalEvidence {
                received_at: Some(received),
                sender: mxr_core::SenderCheck::Verified {
                    host: "bank.example".into(),
                },
                message_fingerprint: None,
                is_live: false,
            },
        }])
        .await
        .unwrap();
    let refreshed = updates::facts_for(&fx.state, &[&message], &utc())
        .await
        .unwrap();
    let expected = Some(received + Duration::minutes(5));
    assert_eq!(refreshed[&mail.id].code_expires, expected);
    let cached = store
        .update_facts_for(std::slice::from_ref(&mail.id))
        .await
        .unwrap();
    let fact: mxr_updates::Fact = serde_json::from_str(&cached[&mail.id].fact_json).unwrap();
    assert!(fact.body_read);
    assert_eq!(fact.code_expires, expected);
}
