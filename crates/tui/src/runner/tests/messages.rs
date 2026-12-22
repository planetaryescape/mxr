use super::*;
use crate::app::ComposeAction;
use crate::runner::list_messages_request;
use crate::ui::messages_lens::tests::{page, populated, samir_page};
use mxr_client::types::{AckPlanData, ModeKindData};
use mxr_client::{ops, Command};

fn press(app: &mut App, code: KeyCode) {
    if let Some(action) = app.handle_key(KeyEvent::new(code, KeyModifiers::NONE)) {
        app.apply(action);
    }
}

fn queued(app: &App) -> Vec<Command> {
    app.pending_mutation_queue
        .iter()
        .map(|queued| queued.request.clone())
        .collect()
}

fn messages_app(hints_seen: bool) -> App {
    let mut app = App::new();
    let _ = app.handle_key(KeyEvent::new(KeyCode::Char('g'), KeyModifiers::NONE));
    press(&mut app, KeyCode::Char('m'));
    assert_eq!(app.mailbox.mailbox_view, MailboxView::People);
    assert!(
        app.mailbox.messages_page.pending_refresh && app.mailbox.pending_rail_refresh,
        "opening Messages fetches it, its guide and the rail"
    );
    let loaded = page(populated(), hints_seen);
    app.set_messages(loaded.messages.unwrap(), loaded.guide);
    let (row_id, topic) = app
        .mailbox
        .messages_page
        .pending_person
        .take()
        .expect("the selected row's page is asked for");
    let samir = samir_page();
    assert_eq!(row_id, samir.row.id);
    app.set_person_page(row_id, topic, samir);
    app
}

fn plan(app: &App) -> AckPlanData {
    let conversation = app
        .mailbox
        .messages_page
        .page
        .as_ref()
        .unwrap()
        .conversation
        .clone()
        .unwrap();
    AckPlanData {
        account_id: conversation.account_id,
        thread_id: conversation.thread_id,
        reply_to_message_id: conversation.composer.reply_to_message_id,
        to: vec![mxr_core::types::Address {
            name: Some("Samir Patel".into()),
            email: "samir@example.com".into(),
        }],
        subject: "Re: Contract renewal".into(),
        text: "Hi Samir,\n\nGot it, thanks.\n\nAlex".into(),
        html: "<p>Hi Samir,</p>\n<p>Got it, thanks.</p>\n<p>Alex</p>".into(),
        built_from: "Your usual greeting and sign-off with Samir.".into(),
        countdown_seconds: 5,
        dry_run: true,
        from: "alex@example.com".into(),
        preview_token: Some("1.test".into()),
        preview_expires_at: None,
        sent_message_id: None,
    }
}

#[test]
fn a_second_e_before_the_next_page_arrives_sends_nothing_again() {
    let mut app = messages_app(true);
    press(&mut app, KeyCode::Char('e'));
    press(&mut app, KeyCode::Char('e'));
    let dones = queued(&app)
        .into_iter()
        .filter(|request| matches!(request, Command::SetModeDone(ops::SetModeDone { .. })))
        .count();
    assert_eq!(dones, 1, "the page on screen is the one just done");
}

#[test]
fn got_it_previews_counts_down_and_sends_exactly_that_text() {
    let mut app = messages_app(true);
    press(&mut app, KeyCode::Char('.'));
    let thread = app
        .mailbox
        .messages_page
        .pending_ack_preview
        .take()
        .expect("Got it asks for the preview first");
    let preview = plan(&app);
    assert_eq!(thread, preview.thread_id);
    let start = std::time::Instant::now();
    app.show_messages_ack(preview.clone(), start);
    assert!(
        queued(&app).is_empty(),
        "nothing is sent during the countdown"
    );
    app.tick_messages_ack(start + std::time::Duration::from_secs(4));
    assert!(queued(&app).is_empty());
    app.tick_messages_ack(start + std::time::Duration::from_secs(5));
    let sent = queued(&app);
    assert!(
        matches!(
            sent.as_slice(),
            [Command::AckMessage(ops::AckMessage { dry_run: false, expect_text: Some(text), thread_id, .. })]
                if *text == preview.text && *thread_id == preview.thread_id
        ),
        "{sent:?}"
    );
    assert!(app.mailbox.messages_page.ack.is_none());
    assert!(
        app.mailbox
            .messages_page
            .messages
            .as_ref()
            .unwrap()
            .your_turn
            .iter()
            .all(|row| row.id != "person:samir@example.com"),
        "Samir leaves Your turn at once"
    );
}

#[test]
fn u_during_the_countdown_sends_nothing() {
    let mut app = messages_app(true);
    press(&mut app, KeyCode::Char('.'));
    app.mailbox.messages_page.pending_ack_preview = None;
    let start = std::time::Instant::now();
    app.show_messages_ack(plan(&app), start);
    press(&mut app, KeyCode::Char('u'));
    assert!(app.mailbox.messages_page.ack.is_none());
    app.tick_messages_ack(start + std::time::Duration::from_secs(10));
    assert!(queued(&app).is_empty());
}

#[test]
fn e_is_done_in_messages_for_the_open_topic() {
    let mut app = messages_app(true);
    let thread = app
        .mailbox
        .messages_page
        .page
        .as_ref()
        .unwrap()
        .conversation
        .as_ref()
        .unwrap()
        .thread_id
        .clone();
    press(&mut app, KeyCode::Char('e'));
    let sent = queued(&app);
    assert!(
        matches!(
            sent.as_slice(),
            [Command::SetModeDone(ops::SetModeDone { thread_ids, mode: ModeKindData::Messages, dry_run: false, .. })]
                if *thread_ids == vec![thread.clone()]
        ),
        "{sent:?}"
    );
}

#[test]
fn r_on_a_conversation_with_an_unsent_reply_continues_that_draft() {
    let mut app = messages_app(true);
    let conversation = app
        .mailbox
        .messages_page
        .page
        .as_ref()
        .and_then(|page| page.conversation.clone())
        .unwrap();
    let mut data = populated();
    data.your_turn[0].draft = Some(mxr_client::types::MessagesRowDraftData {
        draft_id: mxr_core::id::DraftId::new(),
        thread_id: conversation.thread_id.clone(),
        text: "Thursday at ten works".into(),
        reply_all: false,
        updated_at: chrono::Utc::now(),
    });
    app.set_messages(data, None);

    press(&mut app, KeyCode::Char('r'));
    assert_eq!(
        app.pending_reply_draft_resume,
        Some(crate::app::ReplyDraftResume {
            message_id: conversation.composer.reply_to_message_id.clone(),
            reply_all: false,
        })
    );
    assert!(
        app.compose.pending_compose.is_none(),
        "no fresh, empty reply alongside the draft"
    );

    let mut app = messages_app(true);
    let mut data = populated();
    let other = data.your_turn[0].topics[1].thread_id.clone();
    assert_ne!(other, conversation.thread_id);
    data.your_turn[0].draft = Some(mxr_client::types::MessagesRowDraftData {
        draft_id: mxr_core::id::DraftId::new(),
        thread_id: other,
        text: "For the launch checklist".into(),
        reply_all: false,
        updated_at: chrono::Utc::now(),
    });
    app.set_messages(data, None);
    press(&mut app, KeyCode::Char('r'));
    assert!(app.pending_reply_draft_resume.is_none());
    assert!(matches!(
        &app.compose.pending_compose,
        Some(ComposeAction::Reply { message_id, .. })
            if *message_id == conversation.composer.reply_to_message_id
    ));
}

fn counting_down(app: &mut App, start: std::time::Instant) -> AckPlanData {
    press(app, KeyCode::Char('.'));
    assert!(app
        .mailbox
        .messages_page
        .pending_ack_preview
        .take()
        .is_some());
    let preview = plan(app);
    app.show_messages_ack(preview.clone(), start);
    assert!(
        app.mailbox.messages_page.ack.is_some(),
        "the countdown runs"
    );
    preview
}

fn after_send_at(start: std::time::Instant) -> std::time::Instant {
    start + std::time::Duration::from_secs(10)
}

#[test]
fn going_to_another_mode_mid_countdown_sends_nothing() {
    let mut app = messages_app(true);
    let start = std::time::Instant::now();
    counting_down(&mut app, start);
    let _ = app.handle_key(KeyEvent::new(KeyCode::Char('g'), KeyModifiers::NONE));
    press(&mut app, KeyCode::Char('h'));
    assert_eq!(app.mailbox.mailbox_view, MailboxView::Now);
    assert!(
        app.mailbox.messages_page.ack.is_none(),
        "leaving cancels it"
    );
    app.tick_messages_ack(after_send_at(start));
    assert!(queued(&app).is_empty());
}

#[test]
fn moving_to_another_person_mid_countdown_sends_nothing() {
    let mut app = messages_app(true);
    let start = std::time::Instant::now();
    counting_down(&mut app, start);
    press(&mut app, KeyCode::Char('j'));
    assert!(app.mailbox.messages_page.ack.is_none());
    app.tick_messages_ack(after_send_at(start));
    assert!(queued(&app).is_empty());
}

#[test]
fn quitting_mid_countdown_sends_nothing() {
    let mut app = messages_app(true);
    let start = std::time::Instant::now();
    counting_down(&mut app, start);
    app.should_quit = true;
    app.tick_messages_ack(after_send_at(start));
    assert!(queued(&app).is_empty());
}

#[test]
fn a_late_preview_after_leaving_registers_nothing() {
    let mut app = messages_app(true);
    press(&mut app, KeyCode::Char('.'));
    assert!(app
        .mailbox
        .messages_page
        .pending_ack_preview
        .take()
        .is_some());
    let preview = plan(&app);
    let _ = app.handle_key(KeyEvent::new(KeyCode::Char('g'), KeyModifiers::NONE));
    press(&mut app, KeyCode::Char('h'));
    let start = std::time::Instant::now();
    app.show_messages_ack(preview, start);
    assert!(
        app.mailbox.messages_page.ack.is_none(),
        "the late preview is dropped"
    );
    app.tick_messages_ack(after_send_at(start));
    assert!(queued(&app).is_empty());
}

#[test]
fn a_late_preview_after_undo_or_for_another_thread_registers_nothing() {
    let mut app = messages_app(true);
    press(&mut app, KeyCode::Char('.'));
    app.mailbox.messages_page.pending_ack_preview = None;
    press(&mut app, KeyCode::Esc);
    app.show_messages_ack(plan(&app), std::time::Instant::now());
    assert!(
        app.mailbox.messages_page.ack.is_none(),
        "Esc before the preview came back cancels it"
    );

    let mut app = messages_app(true);
    press(&mut app, KeyCode::Char('.'));
    app.mailbox.messages_page.pending_ack_preview = None;
    let mut other = plan(&app);
    other.thread_id = ThreadId::new();
    app.show_messages_ack(other, std::time::Instant::now());
    assert!(
        app.mailbox.messages_page.ack.is_none(),
        "not the thread that asked"
    );
}

#[test]
fn a_preview_nobody_asked_for_registers_nothing() {
    let mut app = messages_app(true);
    app.show_messages_ack(plan(&app), std::time::Instant::now());
    assert!(app.mailbox.messages_page.ack.is_none());
}

fn page_of(row: &mxr_client::types::MessagesRowData) -> mxr_client::types::PersonPageData {
    let mut page = samir_page();
    let topic = row.topics[0].clone();
    let conversation = page.conversation.as_mut().unwrap();
    conversation.thread_id = topic.thread_id.clone();
    conversation.subject = topic.subject.clone();
    page.topics = row.topics.clone();
    page.row = row.clone();
    page
}

fn answer(app: &mut App, page: mxr_client::types::PersonPageData) {
    let (row_id, topic) = app.mailbox.messages_page.pending_person.take().unwrap();
    app.set_person_page(row_id, topic, page);
}

fn selected_row_id(app: &App) -> Option<String> {
    app.selected_messages_row().map(|row| row.id.clone())
}

fn dones(app: &App) -> usize {
    queued(app)
        .into_iter()
        .filter(|request| matches!(request, Command::SetModeDone(ops::SetModeDone { .. })))
        .count()
}

#[test]
fn e_waits_for_the_next_persons_page_before_doing_anything() {
    let mut app = messages_app(true);
    let mut data = populated();
    data.pinned.clear();
    app.set_messages(data, None);
    press(&mut app, KeyCode::Char('j'));
    let jon = app.selected_messages_row().unwrap().clone();
    answer(&mut app, page_of(&jon));
    press(&mut app, KeyCode::Char('e'));
    assert_eq!(
        selected_row_id(&app).as_deref(),
        Some("person:iris@example.com")
    );
    press(&mut app, KeyCode::Char('e'));
    assert_eq!(dones(&app), 1);
    let iris = app.selected_messages_row().unwrap().clone();
    answer(&mut app, page_of(&iris));
    press(&mut app, KeyCode::Char('e'));
    assert_eq!(
        dones(&app),
        2,
        "once her page is on screen, e is done for it"
    );
}

fn press_ctrl(app: &mut App, c: char) {
    if let Some(action) = app.handle_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)) {
        app.apply(action);
    }
}

#[test]
fn ctrl_f_picks_unread_and_the_list_request_carries_it() {
    let mut app = messages_app(true);
    press_ctrl(&mut app, 'f');
    assert!(
        app.modals.messages_filter.is_some(),
        "Ctrl-f opens the picker"
    );

    for _ in 0..4 {
        press(&mut app, KeyCode::Char('j'));
    }
    press(&mut app, KeyCode::Enter);
    let filter = app.mailbox.messages_page.filter;
    assert!(filter.unread && filter.turn.is_none() && !filter.past_pace);
    assert!(
        app.mailbox.messages_page.pending_refresh,
        "the list refetches"
    );
    assert!(matches!(
        list_messages_request(filter),
        ops::ListMessages { turn: None, filter: sent, .. } if sent.unread && !sent.past_pace
    ));

    press(&mut app, KeyCode::Enter);
    assert!(!app.mailbox.messages_page.filter.unread);
    assert!(app.modals.messages_filter.is_some());

    press(&mut app, KeyCode::Esc);
    assert!(
        app.modals.messages_filter.is_none(),
        "Esc closes the picker"
    );
}

#[test]
fn opening_the_filter_picker_cancels_a_got_it_counting_down() {
    let mut app = messages_app(true);
    press(&mut app, KeyCode::Char('.'));
    app.mailbox.messages_page.pending_ack_preview = None;
    let start = std::time::Instant::now();
    app.show_messages_ack(plan(&app), start);
    assert!(app.mailbox.messages_page.ack.is_some());

    press_ctrl(&mut app, 'f');
    assert!(app.modals.messages_filter.is_some());
    assert!(
        app.mailbox.messages_page.ack.is_none(),
        "the picker cancels the countdown"
    );
    press(&mut app, KeyCode::Char('u'));
    app.tick_messages_ack(start + std::time::Duration::from_secs(10));
    assert!(
        queued(&app).is_empty(),
        "an open picker never lets a Got it send"
    );
}
