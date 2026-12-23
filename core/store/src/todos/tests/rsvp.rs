use super::*;
use mxr_core::{CalendarAttendee, CalendarMetadata, CalendarPerson, MessageFlags};

const OWNER: &str = "test@example.com";
const ORGANIZER: &str = "organizer@example.net";
const GUEST: &str = "guest@example.net";

fn attendee(email: &str, status: &str) -> CalendarAttendee {
    CalendarAttendee {
        email: email.into(),
        partstat: Some(status.into()),
        name: None,
        uri: None,
        role: None,
        rsvp: Some(true),
    }
}

fn invite(method: &str, attendees: Vec<CalendarAttendee>) -> CalendarMetadata {
    CalendarMetadata {
        method: Some(method.into()),
        uid: Some("meeting@example.net".into()),
        sequence: Some(2),
        recurrence_id: Some("20261004T120000Z".into()),
        organizer: Some(CalendarPerson {
            email: ORGANIZER.into(),
            name: None,
            uri: None,
        }),
        attendees,
        rsvp_requested: method == "REQUEST",
        ..Default::default()
    }
}

async fn save_reply(
    fx: &Fx,
    name: &str,
    sender: &str,
    calendar: &CalendarMetadata,
    flags: MessageFlags,
) {
    let mut mail = TestEnvelopeBuilder::new()
        .account_id(fx.account.clone())
        .flags(flags)
        .build();
    mail.provider_id = name.into();
    mail.date = at(1);
    mail.from.email = sender.into();
    mail.to[0].email = ORGANIZER.into();
    fx.store
        .upsert_envelope_with_direction(&mail, MessageDirection::Outbound)
        .await
        .unwrap();
    fx.store
        .replace_calendar_invite_for_body(&mail.id, Some(calendar))
        .await
        .unwrap();
}

#[tokio::test]
async fn an_rsvp_needs_the_owners_answer_to_the_same_invite_version() {
    let fx = Fx::new().await;
    let source = fx.message("request", at(0)).await;
    let request = invite(
        "REQUEST",
        vec![attendee(GUEST, "ACCEPTED"), attendee(OWNER, "NEEDS-ACTION")],
    );
    fx.store
        .replace_calendar_invite_for_body(&source.0, Some(&request))
        .await
        .unwrap();
    assert!(fx
        .store
        .invite_awaiting_reply(&source.0)
        .await
        .unwrap()
        .is_some());
    let mut task = fx.record("rsvp", &source, at(0));
    task.kind = "rsvp".into();
    task.origin = "ics".into();
    fx.store.insert_todo(&task).await.unwrap();

    let reply = invite("REPLY", vec![attendee("TEST@example.com", "DECLINED")]);
    save_reply(
        &fx,
        "inferred-outbound",
        OWNER,
        &reply,
        MessageFlags::empty(),
    )
    .await;
    save_reply(
        &fx,
        "earlier-version",
        OWNER,
        &CalendarMetadata {
            sequence: Some(1),
            ..reply.clone()
        },
        MessageFlags::SENT,
    )
    .await;
    let guest_reply = invite("REPLY", vec![attendee(GUEST, "ACCEPTED")]);
    for sender in [GUEST, OWNER] {
        save_reply(&fx, sender, sender, &guest_reply, MessageFlags::SENT).await;
    }
    save_reply(
        &fx,
        "other-instance",
        OWNER,
        &CalendarMetadata {
            recurrence_id: None,
            ..reply.clone()
        },
        MessageFlags::SENT,
    )
    .await;
    assert_eq!(
        fx.store.complete_answered_rsvp_todos(at(2)).await.unwrap(),
        0
    );

    save_reply(&fx, "matching", OWNER, &reply, MessageFlags::SENT).await;
    assert_eq!(
        fx.store.complete_answered_rsvp_todos(at(2)).await.unwrap(),
        1
    );
    assert_eq!(
        fx.store.get_todo("rsvp").await.unwrap().unwrap().state,
        TodoState::Done
    );
    assert_eq!(
        fx.store.complete_answered_rsvp_todos(at(3)).await.unwrap(),
        0
    );
    assert!(fx
        .store
        .invite_awaiting_reply(&source.0)
        .await
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn an_invite_needs_one_matching_owned_attendee_to_ask_for_an_rsvp() {
    let fx = Fx::new().await;
    let (message, _) = fx.message("request", at(0)).await;
    for attendees in [
        vec![attendee(GUEST, "NEEDS-ACTION")],
        vec![
            attendee(OWNER, "NEEDS-ACTION"),
            attendee("TEST@example.com", "NEEDS-ACTION"),
        ],
    ] {
        fx.store
            .replace_calendar_invite_for_body(&message, Some(&invite("REQUEST", attendees)))
            .await
            .unwrap();
        assert!(fx
            .store
            .invite_awaiting_reply(&message)
            .await
            .unwrap()
            .is_none());
    }
}

#[tokio::test]
async fn owners_answer_on_the_invite_closes_the_rsvp_without_a_sent_copy() {
    let fx = Fx::new().await;
    let source = fx.message("request", at(0)).await;
    let request = invite(
        "REQUEST",
        vec![attendee(GUEST, "NEEDS-ACTION"), attendee(OWNER, "ACCEPTED")],
    );
    fx.store
        .replace_calendar_invite_for_body(&source.0, Some(&request))
        .await
        .unwrap();
    let mut task = fx.record("rsvp", &source, at(0));
    task.kind = "rsvp".into();
    task.origin = "ics".into();
    fx.store.insert_todo(&task).await.unwrap();

    assert_eq!(
        fx.store.complete_answered_rsvp_todos(at(2)).await.unwrap(),
        1
    );
    assert_eq!(
        fx.store.get_todo("rsvp").await.unwrap().unwrap().state,
        TodoState::Done
    );
}

#[tokio::test]
async fn a_revised_invite_needs_a_fresh_reply_regardless_of_sweep_order() {
    for sweep_before_revision in [true, false] {
        let fx = Fx::new().await;
        let first = fx.message("first-request", at(0)).await;
        let request = invite("REQUEST", vec![attendee(OWNER, "NEEDS-ACTION")]);
        fx.store
            .replace_calendar_invite_for_body(&first.0, Some(&request))
            .await
            .unwrap();
        let mut first_task = fx.record("rsvp", &first, at(0));
        first_task.kind = "rsvp".into();
        first_task.origin = "ics".into();
        fx.store.insert_todo(&first_task).await.unwrap();
        save_reply(
            &fx,
            "first-reply",
            OWNER,
            &invite("REPLY", vec![attendee(OWNER, "ACCEPTED")]),
            MessageFlags::SENT,
        )
        .await;
        if sweep_before_revision {
            assert_eq!(
                fx.store.complete_answered_rsvp_todos(at(2)).await.unwrap(),
                1
            );
        }

        let revised = fx.message("revised-request", at(2)).await;
        fx.store
            .replace_calendar_invite_for_body(
                &revised.0,
                Some(&CalendarMetadata {
                    sequence: Some(3),
                    ..request.clone()
                }),
            )
            .await
            .unwrap();
        let mut revised_task = fx.record("revised", &revised, at(2));
        revised_task.kind = first_task.kind.clone();
        revised_task.origin = first_task.origin.clone();
        assert_eq!(
            fx.store.upsert_detected_todo(&revised_task).await.unwrap(),
            TodoUpsert::Updated {
                id: first_task.id.clone(),
                reopened: sweep_before_revision
            }
        );
        assert_eq!(
            fx.store.complete_answered_rsvp_todos(at(3)).await.unwrap(),
            0
        );
        let current = fx.store.get_todo("rsvp").await.unwrap().unwrap();
        assert_eq!(current.state, TodoState::Open);
        assert_eq!(current.done_at, None);
        assert_eq!(current.source_message_id, Some(revised.0));

        let late_copy = fx.message("late-copy-of-first-request", at(3)).await;
        fx.store
            .replace_calendar_invite_for_body(&late_copy.0, Some(&request))
            .await
            .unwrap();
        first_task.source_message_id = Some(late_copy.0);
        first_task.source_date = Some(at(3));
        assert_eq!(
            fx.store.upsert_detected_todo(&first_task).await.unwrap(),
            TodoUpsert::Unchanged
        );
    }
}
