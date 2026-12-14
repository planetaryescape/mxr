use super::desk::{request, Fixture, ME};
use super::*;
use chrono::Duration;
use mxr_core::assessment::{SecondHome, CLASSIFIER_POLICY_VERSION};
use mxr_core::id::ThreadId;
use mxr_core::types::MessageDirection;
use mxr_protocol::{
    MailPlaceData, ModeDoneOutcomeData, ModeKindData, SenderKindData, ThreadModesData,
};

const SHOP: &str = "orders@cornershop.example";

async fn receipt(fx: &Fixture, also: ModeKindData) -> mxr_core::types::Envelope {
    let mut mail = fx
        .message(&ThreadId::new(), SHOP, ME, Duration::hours(2), None)
        .await;
    mail.subject = "Your receipt, and 20% off".into();
    fx.store_envelope(&mail, MessageDirection::Inbound).await;
    let body = mxr_core::MessageBody {
        message_id: mail.id.clone(),
        text_plain: Some("You paid 12.00. Everything is 20% off until Sunday.".into()),
        text_html: None,
        attachments: vec![],
        fetched_at: mail.date,
        metadata: Default::default(),
    };
    fx.state.store.insert_body(&body).await.unwrap();
    membership(fx, &mail.thread_id).await;
    let store = &fx.state.store;
    let mut assessment = store
        .assessments(&fx.account, CLASSIFIER_POLICY_VERSION)
        .await
        .unwrap()
        .remove(&mail.id)
        .unwrap();
    assessment.home = "updates".into();
    assessment.also = Some(SecondHome {
        home: also.id().into(),
        rule: "content".into(),
        reason: "an offer or promotion".into(),
    });
    sqlx::query(
        "UPDATE mail_assessments SET assessment_json = ? WHERE message_id = ? AND policy_version = ?",
    )
    .bind(serde_json::to_string(&assessment).unwrap())
    .bind(mail.id.as_str())
    .bind(CLASSIFIER_POLICY_VERSION)
    .execute(store.writer())
    .await
    .unwrap();
    mail
}

async fn membership(fx: &Fixture, thread: &ThreadId) -> ThreadModesData {
    let asked = Request::GetModeMembership {
        message_id: None,
        thread_id: Some(thread.clone()),
        thread_ids: Vec::new(),
        limit: None,
    };
    match request(fx, asked).await {
        ResponseData::ModeMembership { mut threads } => threads.remove(0),
        other => panic!("expected membership, got {other:?}"),
    }
}

async fn done(fx: &Fixture, thread: &ThreadId, mode: ModeKindData) -> ModeDoneOutcomeData {
    let asked = Request::SetModeDone {
        thread_ids: vec![thread.clone()],
        mode,
        dry_run: false,
        todo_ids: Vec::new(),
        sender: None,
    };
    match request(fx, asked).await {
        ResponseData::ModeDone { mut items, .. } => items.remove(0),
        other => panic!("expected ModeDone, got {other:?}"),
    }
}

async fn shown(fx: &Fixture, place: MailPlaceData) -> Vec<SenderKindData> {
    let asked = Request::ListPlace {
        place,
        account_id: None,
        sender_email: None,
        limit: 100,
        offset: 0,
        messages_per_bundle: 10,
        message_offset: 0,
    };
    match request(fx, asked).await {
        ResponseData::Place { bundles, .. } => {
            bundles.into_iter().map(|bundle| bundle.kind.kind).collect()
        }
        other => panic!("expected a place, got {other:?}"),
    }
}

async fn in_inbox(fx: &Fixture, mail: &mxr_core::types::Envelope) -> bool {
    let stored = fx.state.store.get_envelope(&mail.id).await.unwrap();
    let labels = stored.unwrap().label_provider_ids;
    labels.iter().any(|label| label == "INBOX")
}

#[tokio::test]
async fn an_email_that_fits_two_modes_is_in_both_until_it_is_done_in_both() {
    for (first, second) in [
        (ModeKindData::Updates, ModeKindData::Reading),
        (ModeKindData::Reading, ModeKindData::Updates),
    ] {
        let fx = Fixture::new().await;
        let mail = receipt(&fx, ModeKindData::Reading).await;

        let placed = membership(&fx, &mail.thread_id).await;
        let modes: Vec<_> = placed.modes.iter().map(|entry| entry.mode).collect();
        assert_eq!(modes, [ModeKindData::Updates, ModeKindData::Reading]);
        assert_eq!(
            placed.modes[1].reason,
            "Here too because: an offer or promotion (rule)."
        );
        assert_eq!(
            shown(&fx, MailPlaceData::PaperTrail).await,
            [SenderKindData::PaperTrail]
        );
        assert_eq!(
            shown(&fx, MailPlaceData::Reading).await,
            [SenderKindData::Reading]
        );

        let outcome = done(&fx, &mail.thread_id, first).await;
        assert_eq!(outcome.still_in, [second]);
        assert_eq!(outcome.archived, 0);
        assert!(in_inbox(&fx, &mail).await);
        let left = membership(&fx, &mail.thread_id).await;
        let modes: Vec<_> = left.modes.iter().map(|entry| entry.mode).collect();
        assert_eq!((modes, left.done_in), (vec![second], vec![first]));

        let outcome = done(&fx, &mail.thread_id, second).await;
        assert!(outcome.still_in.is_empty());
        assert_eq!(outcome.archived, 1);
        assert!(!in_inbox(&fx, &mail).await);
        assert!(shown(&fx, MailPlaceData::PaperTrail).await.is_empty());
        assert!(shown(&fx, MailPlaceData::Reading).await.is_empty());
    }
}

#[tokio::test]
async fn a_notice_that_is_also_a_message_is_in_messages_and_updates() {
    let fx = Fixture::new().await;
    let mail = receipt(&fx, ModeKindData::Messages).await;
    let modes = |data: ThreadModesData| -> Vec<_> {
        data.modes.into_iter().map(|entry| entry.mode).collect()
    };
    assert_eq!(
        modes(membership(&fx, &mail.thread_id).await),
        [ModeKindData::Messages, ModeKindData::Updates]
    );

    let outcome = done(&fx, &mail.thread_id, ModeKindData::Messages).await;
    assert_eq!(outcome.still_in, [ModeKindData::Updates]);
    assert!(in_inbox(&fx, &mail).await);
    assert_eq!(
        modes(membership(&fx, &mail.thread_id).await),
        [ModeKindData::Updates]
    );
}

#[tokio::test]
async fn moving_an_email_puts_it_in_one_mode() {
    let fx = Fixture::new().await;
    let mail = receipt(&fx, ModeKindData::Reading).await;
    request(
        &fx,
        Request::MoveMessage {
            message_id: mail.id.clone(),
            mode: ModeKindData::Reading,
            sender: false,
            dry_run: false,
            source: None,
        },
    )
    .await;
    let placed = membership(&fx, &mail.thread_id).await;
    let modes: Vec<_> = placed.modes.iter().map(|entry| entry.mode).collect();
    assert_eq!(modes, [ModeKindData::Reading]);
}

async fn move_to(
    fx: &Fixture,
    mail: &mxr_core::types::Envelope,
    mode: ModeKindData,
    source: Option<&str>,
) -> mxr_protocol::MoveOutcomeData {
    let asked = Request::MoveMessage {
        message_id: mail.id.clone(),
        mode,
        sender: false,
        dry_run: false,
        source: source.map(str::to_string),
    };
    match request(fx, asked).await {
        ResponseData::MessageMoved { outcome } => outcome,
        other => panic!("expected a move, got {other:?}"),
    }
}

#[tokio::test]
async fn choosing_the_first_mode_takes_the_email_out_of_the_second() {
    for source in [None, Some("not_sure")] {
        let fx = Fixture::new().await;
        let mail = receipt(&fx, ModeKindData::Reading).await;
        let moved = move_to(&fx, &mail, ModeKindData::Updates, source).await;
        assert_eq!(moved.copy, "Now only in Updates.");
        let held = membership(&fx, &mail.thread_id).await;
        let modes: Vec<_> = held.modes.iter().map(|entry| entry.mode).collect();
        assert_eq!(modes, [ModeKindData::Updates]);
        let again = move_to(&fx, &mail, ModeKindData::Updates, None).await;
        assert_eq!(again.copy, "Already in Updates.");
    }
}

#[tokio::test]
async fn a_sweep_leaves_an_email_that_another_mode_still_holds() {
    for (place, also) in [
        (MailPlaceData::PaperTrail, ModeKindData::Reading),
        (MailPlaceData::Reading, ModeKindData::Reading),
        (MailPlaceData::PaperTrail, ModeKindData::Messages),
    ] {
        let fx = Fixture::new().await;
        let mail = receipt(&fx, also).await;
        let preview = || async {
            let asked = Request::SweepPlace {
                place,
                account_id: None,
                sender_email: None,
                dry_run: true,
                preview_token: None,
            };
            match request(&fx, asked).await {
                ResponseData::PlaceSwept { preview, .. } => preview,
                other => panic!("expected a sweep preview, got {other:?}"),
            }
        };
        let held = preview().await;
        assert_eq!((held.count, held.elsewhere_excluded), (0, 1));
        assert!(held.preview_token.is_none());

        let other = if place == MailPlaceData::Reading {
            ModeKindData::Updates
        } else {
            also
        };
        done(&fx, &mail.thread_id, other).await;
        let free = preview().await;
        assert_eq!((free.count, free.elsewhere_excluded), (1, 0));
    }
}

async fn points_email(fx: &Fixture, to: &[&str], cc: &[&str]) -> mxr_core::types::Envelope {
    let mut mail = fx
        .message(
            &ThreadId::new(),
            "hello@cornerbooks.example",
            ME,
            Duration::hours(2),
            None,
        )
        .await;
    let address = |email: &&str| mxr_core::types::Address {
        name: None,
        email: (*email).into(),
    };
    mail.from.name = Some("Corner Books".into());
    mail.subject = "You have 120 points to spend".into();
    mail.to = to.iter().map(address).collect();
    mail.cc = cc.iter().map(address).collect();
    fx.store_envelope(&mail, MessageDirection::Inbound).await;
    let body = mxr_core::MessageBody {
        message_id: mail.id.clone(),
        text_plain: Some(
            "You have 120 points in your account. They expire on Sunday. 20% off any order and \
             new books this week."
                .into(),
        ),
        text_html: None,
        attachments: vec![],
        fetched_at: mail.date,
        metadata: mxr_core::MessageMetadata {
            raw_headers: Some("List-Unsubscribe: <https://cornerbooks.example/u>\r\n".into()),
            ..Default::default()
        },
    };
    fx.state.store.insert_body(&body).await.unwrap();
    mail
}

#[tokio::test]
async fn the_judge_gives_the_second_mode_and_a_sender_choice_takes_it_away() {
    let fx = Fixture::new().await;
    let mail = points_email(&fx, &[ME], &[]).await;
    let held = membership(&fx, &mail.thread_id).await;
    let stored = &held.assessments[0];
    assert_eq!(stored.home, "updates");
    let also = stored.also.as_ref().expect("an offer about an account");
    assert_eq!(also.home, "reading");
    assert!(!also.reason.is_empty());
    let modes: Vec<_> = held.modes.iter().map(|entry| entry.mode).collect();
    assert_eq!(modes, [ModeKindData::Updates, ModeKindData::Reading]);

    let chosen = Request::SetSenderKind {
        account_id: fx.account.clone(),
        sender_email: mail.from.email.clone(),
        kind: Some(SenderKindData::PaperTrail),
    };
    request(&fx, chosen).await;
    let held = membership(&fx, &mail.thread_id).await;
    assert!(held.assessments[0].also.is_none());
    let modes: Vec<_> = held.modes.iter().map(|entry| entry.mode).collect();
    assert_eq!(modes, [ModeKindData::Updates]);
}
