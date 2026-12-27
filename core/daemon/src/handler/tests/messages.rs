use super::desk::{request, Fixture, ME};
use super::*;
use chrono::{Duration, Utc};
use mxr_core::id::{MessageId, ThreadId};
use mxr_core::types::{Address, Envelope, MessageBody, MessageDirection, MessageMetadata};
use mxr_protocol::{
    MessagesBandData, MessagesData, MessagesFilterData, MessagesRowKindData, MessagesTurnData,
    PersonPageData, TopicStateData,
};

const SAMIR: &str = "samir@launchpad.example";
const RUTH: &str = "ruth@keystone.example";
const MAYA: &str = "maya@orbit.example";
const JON: &str = "jon@northstar.example";

fn history_filter() -> MessagesFilterData {
    MessagesFilterData {
        turn: Some(MessagesTurnData::All),
        ..Default::default()
    }
}

async fn list(fx: &Fixture) -> MessagesData {
    match request(
        fx,
        Request::ListMessages {
            account_id: None,
            turn: None,
            filter: history_filter(),
            limit: 50,
        },
    )
    .await
    {
        ResponseData::Messages { messages } => messages,
        other => panic!("expected messages, got {other:?}"),
    }
}

async fn person(fx: &Fixture, who: &str, topic: Option<&ThreadId>) -> PersonPageData {
    match request(
        fx,
        Request::GetPerson {
            account_id: None,
            person: who.into(),
            topic: topic.cloned(),
            conversation: true,
        },
    )
    .await
    {
        ResponseData::PersonPage { page } => page,
        other => panic!("expected a person page, got {other:?}"),
    }
}

async fn mail(
    fx: &Fixture,
    thread: &ThreadId,
    from: (&str, &str),
    to: &[&str],
    cc: &[&str],
    subject: &str,
    age: Duration,
) -> Envelope {
    let mut envelope = fx.message(thread, from.1, ME, age, None).await;
    envelope.from = Address {
        name: Some(from.0.to_string()),
        email: from.1.to_string(),
    };
    let address = |email: &&str| Address {
        name: None,
        email: (*email).to_string(),
    };
    envelope.to = to.iter().map(address).collect();
    envelope.cc = cc.iter().map(address).collect();
    envelope.subject = subject.to_string();
    let direction = if from.1 == ME {
        MessageDirection::Outbound
    } else {
        MessageDirection::Inbound
    };
    fx.store_envelope(&envelope, direction).await;
    if direction == MessageDirection::Inbound {
        body(
            fx,
            &envelope.id,
            Some("Could you reply with your availability?"),
            None,
        )
        .await;
    }
    envelope
}

async fn body(fx: &Fixture, message: &MessageId, text: Option<&str>, html: Option<&str>) {
    fx.state
        .store
        .insert_body(&MessageBody {
            message_id: message.clone(),
            text_plain: text.map(str::to_string),
            text_html: html.map(str::to_string),
            attachments: vec![],
            fetched_at: Utc::now(),
            metadata: MessageMetadata::default(),
        })
        .await
        .unwrap();
}

fn rows(messages: &MessagesData) -> Vec<&mxr_protocol::MessagesRowData> {
    messages
        .your_turn
        .iter()
        .chain(&messages.recent)
        .chain(&messages.quiet)
        .collect()
}

#[tokio::test]
async fn default_is_attention_only_and_all_conversations_keeps_history() {
    let fx = Fixture::new().await;
    let actionable = ThreadId::new();
    let history = ThreadId::new();
    let sent_only = ThreadId::new();
    let fyi = ThreadId::new();
    let older = ThreadId::new();
    fx.message(&older, RUTH, ME, Duration::days(900), None)
        .await;
    let ask = fx
        .attention_message(&actionable, SAMIR, ME, Duration::hours(1), None)
        .await;
    let old = fx
        .message(&history, SAMIR, ME, Duration::days(2), None)
        .await;
    fx.message(
        &history,
        ME,
        SAMIR,
        Duration::days(1),
        old.message_id_header.as_deref(),
    )
    .await;
    fx.state
        .store
        .set_message_labels(&old.id, &[], mxr_core::EventSource::User)
        .await
        .unwrap();
    fx.message(&sent_only, ME, JON, Duration::days(1), None)
        .await;
    let notice = mail(
        &fx,
        &fyi,
        ("Ruth Adeyemi", RUTH),
        &[ME],
        &[],
        "Re: Launch plan",
        Duration::hours(2),
    )
    .await;
    body(
        &fx,
        &notice.id,
        Some("Thanks for the update. No action needed."),
        None,
    )
    .await;

    let attention = filtered(&fx, None, Default::default()).await;
    assert_eq!(attention.your_turn.len(), 1);
    assert_eq!(
        attention.your_turn[0].topics.len(),
        1,
        "history must not leak into an actionable person's row"
    );
    assert_eq!(attention.your_turn[0].topics[0].thread_id, actionable);
    assert!(
        attention.recent.is_empty() && attention.quiet.is_empty() && attention.pinned.is_empty()
    );
    assert!(attention.lapsed.is_empty());
    assert_eq!(attention.row_count, 1);
    assert_eq!(attention.thread_count, 1);
    assert_eq!(attention.matched, 1);

    let all = filtered(
        &fx,
        None,
        MessagesFilterData {
            turn: Some(MessagesTurnData::All),
            ..Default::default()
        },
    )
    .await;
    let ids: Vec<_> = rows(&all)
        .into_iter()
        .flat_map(|r| &r.topics)
        .map(|t| t.thread_id.clone())
        .collect();
    for thread in [&actionable, &history, &sent_only, &fyi, &older] {
        assert!(ids.contains(thread), "All conversations lost {thread}");
    }
    assert_eq!(
        all.row_count, attention.row_count,
        "history must not inflate attention counts"
    );
    assert_eq!(all.thread_count, attention.thread_count);
    assert_eq!(all.matched, 3);
    assert_eq!(person(&fx, SAMIR, Some(&history)).await.topics.len(), 2);

    let ResponseData::MutationResult { result } = request(
        &fx,
        Request::mutation(mxr_protocol::MutationCommand::Archive {
            message_ids: vec![ask.id],
        }),
    )
    .await
    else {
        panic!("expected archive result")
    };
    assert_eq!(result.succeeded, 1);
    let clear = filtered(&fx, None, Default::default()).await;
    assert!(shown_ids(&clear).is_empty());
    assert_eq!(clear.row_count, 0);
    assert_eq!(
        clear.empty_state.as_deref(),
        Some(mxr_protocol::messages_copy::CLEAR)
    );
    assert!(clear.lapsed.is_empty());

    let thanks = fx
        .message(&history, SAMIR, ME, Duration::zero(), None)
        .await;
    body(&fx, &thanks.id, Some("Thanks, that is everything."), None).await;
    assert!(
        shown_ids(&filtered(&fx, None, Default::default()).await).is_empty(),
        "an FYI does not resurrect resolved attention"
    );
    let fresh = fx
        .attention_message(&history, SAMIR, ME, Duration::zero(), None)
        .await;
    fx.state
        .store
        .set_read(&fresh.id, true, mxr_core::EventSource::User)
        .await
        .unwrap();
    let back = filtered(&fx, None, Default::default()).await;
    assert_eq!(
        back.your_turn[0].topics[0].thread_id, history,
        "a new request brings it back even after reading"
    );
}

#[tokio::test]
async fn a_person_is_one_row_a_group_is_its_own_and_copied_mail_is_in_updates() {
    let fx = Fixture::new().await;
    let contract = ThreadId::new();
    mail(
        &fx,
        &contract,
        ("Me", ME),
        &[SAMIR],
        &[],
        "Contract renewal",
        Duration::days(2),
    )
    .await;
    mail(
        &fx,
        &contract,
        ("Samir Patel", SAMIR),
        &[ME],
        &[],
        "Re: Contract renewal",
        Duration::hours(16),
    )
    .await;
    let checklist = ThreadId::new();
    mail(
        &fx,
        &checklist,
        ("Me", ME),
        &[SAMIR],
        &[],
        "Launch checklist",
        Duration::days(1),
    )
    .await;
    let group = ThreadId::new();
    mail(
        &fx,
        &group,
        ("Samir Patel", SAMIR),
        &[ME, RUTH],
        &[],
        "Pricing copy",
        Duration::days(3),
    )
    .await;
    mail(
        &fx,
        &group,
        ("Ruth Vega", RUTH),
        &[SAMIR, ME],
        &[],
        "Re: Pricing copy",
        Duration::days(2),
    )
    .await;
    let copied = ThreadId::new();
    mail(
        &fx,
        &copied,
        ("Iris Chen", "iris@meridian.example"),
        &[RUTH],
        &[ME],
        "Offsite",
        Duration::hours(3),
    )
    .await;

    let messages = list(&fx).await;
    let all = rows(&messages);
    let samir: Vec<_> = all
        .iter()
        .filter(|r| r.id == format!("person:{SAMIR}"))
        .collect();
    assert_eq!(samir.len(), 1, "Samir is one row");
    let samir = samir[0];
    assert_eq!(samir.band, MessagesBandData::YourTurn);
    assert_eq!(samir.title, "Samir Patel");
    assert_eq!(samir.topics.len(), 2, "both one-to-one threads are topics");
    assert_eq!(samir.topics[0].thread_id, contract);
    assert_eq!(samir.topics[0].state, TopicStateData::YourTurn);
    assert_eq!(samir.topics[1].state, TopicStateData::Waiting);

    let group_row = all
        .iter()
        .find(|r| r.id == format!("group:{group}"))
        .expect("the group thread is its own row");
    assert_eq!(group_row.kind, MessagesRowKindData::Group);
    assert_eq!(group_row.title, "Samir, Ruth");

    assert!(
        all.iter()
            .all(|r| !r.topics.iter().any(|t| t.thread_id == copied)),
        "a copied thread is not in Messages"
    );
    match request(
        &fx,
        Request::GetModeMembership {
            message_id: None,
            thread_id: Some(copied.clone()),
            thread_ids: vec![],
            limit: None,
        },
    )
    .await
    {
        ResponseData::ModeMembership { threads } => {
            let modes: Vec<_> = threads[0].modes.iter().map(|m| m.mode).collect();
            assert_eq!(modes, vec![mxr_protocol::ModeKindData::Updates]);
        }
        other => panic!("expected membership, got {other:?}"),
    }

    let page = person(&fx, SAMIR, None).await;
    assert_eq!(page.topics.len(), 3);
    let with: Vec<_> = page.topics.iter().filter(|t| !t.with.is_empty()).collect();
    assert_eq!(with.len(), 1);
    assert_eq!(with[0].with, vec!["Ruth".to_string()]);
    let conversation = page.conversation.expect("the your-turn topic opens");
    assert_eq!(conversation.thread_id, contract);
    assert!(conversation.composer.label.starts_with("Reply to Samir · "));
    assert!(!conversation.composer.reply_all);

    assert_eq!(page.relationship_line, "");
    assert!(!page.row.why.contains("written"), "{}", page.row.why);
    fx.state.store.refresh_contacts().await.unwrap();
    let counted = person(&fx, SAMIR, None).await;
    assert!(
        counted.relationship_line.starts_with("You've written"),
        "{}",
        counted.relationship_line
    );

    let page = counted;
    let profile = match request(
        &fx,
        Request::GetPerson {
            account_id: None,
            person: SAMIR.into(),
            topic: None,
            conversation: false,
        },
    )
    .await
    {
        ResponseData::PersonPage { page } => page,
        other => panic!("expected a person page, got {other:?}"),
    };
    assert!(profile.conversation.is_none());
    assert!(profile.row.preview.is_none());
    assert_eq!(profile.header_line, page.header_line);
    assert_eq!(profile.topics.len(), 3);
    let wire = serde_json::to_string(&profile).unwrap();
    for message in &conversation.messages {
        assert!(
            message.text.is_empty() || !wire.contains(message.text.as_str()),
            "{wire}"
        );
    }
}

#[tokio::test]
async fn merging_is_manual_with_a_suggestion_and_makes_one_row() {
    let fx = Fixture::new().await;
    let work = ThreadId::new();
    mail(
        &fx,
        &work,
        ("Me", ME),
        &[SAMIR],
        &[],
        "Contract",
        Duration::days(3),
    )
    .await;
    mail(
        &fx,
        &work,
        ("Samir Patel", SAMIR),
        &[ME],
        &[],
        "Re: Contract",
        Duration::days(2),
    )
    .await;
    let home = ThreadId::new();
    mail(
        &fx,
        &home,
        ("Me", ME),
        &["samir.p@home.example"],
        &[],
        "Dinner",
        Duration::days(4),
    )
    .await;
    mail(
        &fx,
        &home,
        ("Samir Patel", "samir.p@home.example"),
        &[ME],
        &[],
        "Re: Dinner",
        Duration::days(1),
    )
    .await;
    fx.state.store.refresh_contacts().await.unwrap();

    let before = list(&fx).await;
    assert_eq!(before.merge_suggestion_count, 1);
    let samir_rows = rows(&before)
        .into_iter()
        .filter(|r| r.title == "Samir Patel")
        .count();
    assert_eq!(samir_rows, 2, "never merged on its own");

    let account = fx.account.clone();
    let preview = match request(
        &fx,
        Request::MergePeople {
            account_id: account.clone(),
            into: SAMIR.into(),
            addresses: vec!["samir.p@home.example".into()],
            dry_run: true,
        },
    )
    .await
    {
        ResponseData::PersonMerge { merge } => merge,
        other => panic!("expected a merge, got {other:?}"),
    };
    assert!(preview.dry_run);
    assert_eq!(preview.person.addresses.len(), 2);
    assert_eq!(preview.thread_count, 2);
    assert_eq!(
        rows(&list(&fx).await)
            .into_iter()
            .filter(|r| r.title == "Samir Patel")
            .count(),
        2,
        "a dry run changes nothing"
    );

    request(
        &fx,
        Request::MergePeople {
            account_id: account.clone(),
            into: SAMIR.into(),
            addresses: vec!["samir.p@home.example".into()],
            dry_run: false,
        },
    )
    .await;
    let after = list(&fx).await;
    let samir: Vec<_> = rows(&after)
        .into_iter()
        .filter(|r| r.title == "Samir Patel")
        .collect();
    assert_eq!(samir.len(), 1);
    assert_eq!(samir[0].topics.len(), 2);
    assert_eq!(
        after.merge_suggestion_count, 0,
        "a done merge is not suggested"
    );

    request(
        &fx,
        Request::SplitPerson {
            account_id: account,
            address: "samir.p@home.example".into(),
            dry_run: false,
        },
    )
    .await;
    assert_eq!(
        rows(&list(&fx).await)
            .into_iter()
            .filter(|r| r.title == "Samir Patel")
            .count(),
        2
    );
}

#[tokio::test]
async fn a_conversation_shows_new_text_with_the_trimmed_marker() {
    let fx = Fixture::new().await;
    let thread = ThreadId::new();
    let asked = mail(
        &fx,
        &thread,
        ("Me", ME),
        &[SAMIR],
        &[],
        "Rollout",
        Duration::days(1),
    )
    .await;
    body(
        &fx,
        &asked.id,
        Some("Hi Samir,\n\nShould we keep the canary at 5% until the dashboard is quiet?\n\nAlex"),
        None,
    )
    .await;
    let reply = mail(
        &fx,
        &thread,
        ("Samir Patel", SAMIR),
        &[ME],
        &[],
        "Re: Rollout",
        Duration::hours(3),
    )
    .await;
    body(
        &fx,
        &reply.id,
        None,
        Some(r#"<div dir="ltr">Yes, keep it at 5%.</div><div class="gmail_quote"><div class="gmail_attr">On Mon, Alex wrote:</div><blockquote class="gmail_quote">Should we keep the canary at 5% until the dashboard is quiet?</blockquote></div>"#),
    )
    .await;

    let page = person(&fx, SAMIR, None).await;
    let conversation = page.conversation.unwrap();
    let last = conversation.messages.last().unwrap();
    assert_eq!(last.text, "Yes, keep it at 5%.");
    assert_eq!(
        last.source,
        Some(mxr_protocol::MessageTextSourceData::StoredBody)
    );
    assert!(last.trimmed.quote);
    assert_eq!(last.trimmed_label.as_deref(), Some("trimmed: quote"));
    assert_eq!(last.layout, mxr_protocol::MessageLayoutData::Compact);
    let first = &conversation.messages[0];
    assert!(first.from_me);
    assert!(!first.trimmed.any());
    let messages = list(&fx).await;
    assert!(
        messages.your_turn.is_empty(),
        "an answer without a new ask is not reply debt"
    );
    assert_eq!(
        messages.recent.len(),
        1,
        "a fresh answer stays accessible in Recent"
    );
    let preview = messages.recent[0].preview.as_ref().unwrap();
    assert_eq!(preview.text, "Yes, keep it at 5%.");
}

async fn deck_thread(fx: &Fixture) -> (ThreadId, Envelope) {
    let thread = ThreadId::new();
    let mine = mail(
        fx,
        &thread,
        ("Me", ME),
        &[SAMIR],
        &[],
        "Deck",
        Duration::days(2),
    )
    .await;
    body(
        fx,
        &mine.id,
        Some("Hi Samir,\n\nDeck attached.\n\nCheers,\nAlex"),
        None,
    )
    .await;
    let theirs = mail(
        fx,
        &thread,
        ("Samir Patel", SAMIR),
        &[ME],
        &[],
        "Re: Deck",
        Duration::hours(2),
    )
    .await;
    body(fx, &theirs.id, Some("Thanks, reading it tonight."), None).await;
    (thread, theirs)
}

async fn ack_at(
    fx: &Fixture,
    thread: &ThreadId,
    dry_run: bool,
    proof: Option<(&str, &str)>,
    at: chrono::DateTime<Utc>,
) -> Result<mxr_protocol::AckPlanData, String> {
    crate::handler::messages_ack::ack_at(
        &fx.state,
        thread,
        dry_run,
        proof.map(|p| p.0),
        proof.map(|p| p.1),
        at,
    )
    .await
    .map(|data| match data {
        ResponseData::MessagesAck { ack } => ack,
        other => panic!("expected an ack, got {other:?}"),
    })
    .map_err(|e| e.to_string())
}

async fn outbound_count(fx: &Fixture, thread: &ThreadId) -> usize {
    fx.state
        .store
        .desk_messages_in_threads(&fx.account, std::slice::from_ref(thread))
        .await
        .unwrap()
        .iter()
        .filter(|m| m.direction == "outbound")
        .count()
}

#[tokio::test]
async fn got_it_sends_exactly_the_previewed_plan_once() {
    let fx = Fixture::new().await;
    let (thread, theirs) = deck_thread(&fx).await;
    let now = Utc::now();
    let preview = ack_at(&fx, &thread, true, None, now).await.unwrap();
    assert!(preview.dry_run);
    assert_eq!(preview.reply_to_message_id, theirs.id);
    assert_eq!(preview.subject, "Re: Deck");
    assert_eq!(preview.to.len(), 1, "never reply all");
    assert_eq!(preview.to[0].email, SAMIR);
    assert!(preview.text.to_lowercase().contains("got it"));
    let token = preview
        .preview_token
        .clone()
        .expect("a preview carries its token");
    assert_eq!(
        preview.countdown_seconds,
        mxr_protocol::messages_copy::ACK_COUNTDOWN_SECONDS
    );
    let got_it_hint_seen = || async {
        fx.state
            .store
            .hints_seen()
            .await
            .unwrap()
            .contains_key("messages.got_it")
    };
    assert!(!got_it_hint_seen().await, "a preview is not a use");

    let sent = ack_at(&fx, &thread, false, Some((&token, &preview.text)), now)
        .await
        .unwrap();
    assert!(
        got_it_hint_seen().await,
        "sending Got it dismisses its hint in every client"
    );
    let sent_id = sent.sent_message_id.expect("sent");
    let stored = fx.state.store.get_body(&sent_id).await.unwrap().unwrap();
    assert_eq!(
        stored.text_plain.as_deref().map(str::trim),
        Some(preview.text.as_str())
    );
    assert_eq!(outbound_count(&fx, &thread).await, 2);

    let again = ack_at(&fx, &thread, false, Some((&token, &preview.text)), now).await;
    assert!(again.unwrap_err().contains("lready"), "a repeat is refused");
    assert!(ack_at(&fx, &thread, true, None, now).await.is_err());
    assert_eq!(outbound_count(&fx, &thread).await, 2);
    let messages = list(&fx).await;
    assert!(messages
        .your_turn
        .iter()
        .all(|r| r.id != format!("person:{SAMIR}")));
}

#[tokio::test]
async fn got_it_refuses_to_send_without_a_preview() {
    let fx = Fixture::new().await;
    let (thread, _) = deck_thread(&fx).await;
    let now = Utc::now();
    let preview = ack_at(&fx, &thread, true, None, now).await.unwrap();
    let token = preview.preview_token.clone().unwrap();
    for proof in [
        None,
        Some(("", preview.text.as_str())),
        Some((token.as_str(), "Thanks, got it.")),
    ] {
        let refused = ack_at(&fx, &thread, false, proof, now).await;
        assert!(refused.is_err(), "{proof:?} must not send");
    }
    let forged = format!("{}.{}", now.timestamp(), "0".repeat(64));
    assert!(
        ack_at(&fx, &thread, false, Some((&forged, &preview.text)), now)
            .await
            .is_err()
    );
    assert_eq!(outbound_count(&fx, &thread).await, 1, "nothing was sent");
}

async fn reply_to_body(fx: &Fixture, message: &MessageId, reply_to: &str) {
    let metadata = MessageMetadata {
        reply_to: vec![Address {
            name: None,
            email: reply_to.to_string(),
        }],
        ..MessageMetadata::default()
    };
    fx.state
        .store
        .insert_body(&MessageBody {
            message_id: message.clone(),
            text_plain: Some("Thanks, reading it tonight.".into()),
            text_html: None,
            attachments: vec![],
            fetched_at: Utc::now(),
            metadata,
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn got_it_checks_where_the_reply_actually_goes() {
    let now = Utc::now();
    let fx = Fixture::new().await;
    let thread = ThreadId::new();
    mail(
        &fx,
        &thread,
        ("Me", ME),
        &[SAMIR],
        &[],
        "Deck",
        Duration::days(2),
    )
    .await;
    let theirs = mail(
        &fx,
        &thread,
        ("Samir Patel", SAMIR),
        &[ME],
        &[],
        "Re: Deck",
        Duration::hours(2),
    )
    .await;
    reply_to_body(&fx, &theirs.id, "collect@harvester.example").await;
    let refused = ack_at(&fx, &thread, true, None, now).await;
    assert!(refused.unwrap_err().contains("collect@harvester.example"));

    let fx = Fixture::new().await;
    let thread = ThreadId::new();
    mail(
        &fx,
        &thread,
        ("Me", ME),
        &[SAMIR],
        &[],
        "Deck",
        Duration::days(2),
    )
    .await;
    let theirs = mail(
        &fx,
        &thread,
        ("Samir Patel", SAMIR),
        &[ME],
        &[],
        "Re: Deck",
        Duration::hours(2),
    )
    .await;
    reply_to_body(&fx, &theirs.id, "no-reply@launchpad.example").await;
    assert!(ack_at(&fx, &thread, true, None, now).await.is_err());

    let fx = Fixture::new().await;
    let thread = ThreadId::new();
    mail(
        &fx,
        &thread,
        ("Me", ME),
        &[SAMIR],
        &[],
        "Deck",
        Duration::days(2),
    )
    .await;
    let theirs = mail(
        &fx,
        &thread,
        ("Samir Patel", SAMIR),
        &[ME],
        &[],
        "Re: Deck",
        Duration::hours(2),
    )
    .await;
    reply_to_body(&fx, &theirs.id, "ops@launchpad.example").await;
    let ok = ack_at(&fx, &thread, true, None, now).await.unwrap();
    assert_eq!(ok.to[0].email, "ops@launchpad.example");
}

#[tokio::test]
async fn a_send_the_provider_took_but_we_lost_is_never_sent_again() {
    let fx = Fixture::new().await;
    let (thread, _) = deck_thread(&fx).await;
    let now = Utc::now();
    let preview = ack_at(&fx, &thread, true, None, now).await.unwrap();
    let token = preview.preview_token.clone().unwrap();
    fx.fake.fail_sends_after_accepting(true);
    let first = ack_at(&fx, &thread, false, Some((&token, &preview.text)), now).await;
    assert!(first.is_err());
    assert_eq!(fx.fake.sent_drafts().len(), 1);
    fx.fake.fail_sends_after_accepting(false);
    let retry_preview = ack_at(&fx, &thread, true, None, now).await;
    let retry = match retry_preview {
        Ok(plan) => {
            let token = plan.preview_token.clone().unwrap();
            ack_at(&fx, &thread, false, Some((&token, &plan.text)), now).await
        }
        Err(e) => Err(e),
    };
    let error = retry.unwrap_err();
    assert!(
        error.contains("needs an outcome check"),
        "says why: {error}"
    );
    assert!(
        error.contains("won't be sent again"),
        "blocks retry: {error}"
    );
    assert!(
        error.contains("mxr send-outcome 'draft:"),
        "gives recovery: {error}"
    );
    assert!(error.contains("--account "), "scopes recovery: {error}");
    assert_eq!(fx.fake.sent_drafts().len(), 1, "never a duplicate");
}

#[tokio::test]
async fn a_name_that_looks_like_markup_stays_text_in_both_parts() {
    let fx = Fixture::new().await;
    let thread = ThreadId::new();
    let tricky = "[Alex](https://phish.example) <b>Bold</b> & *Co*";
    mail(
        &fx,
        &thread,
        ("Me", ME),
        &[SAMIR],
        &[],
        "Deck",
        Duration::days(2),
    )
    .await;
    let theirs = mail(
        &fx,
        &thread,
        (tricky, SAMIR),
        &[ME],
        &[],
        "Re: Deck",
        Duration::hours(2),
    )
    .await;
    body(&fx, &theirs.id, Some("Thanks, reading it tonight."), None).await;
    let now = Utc::now();
    let preview = ack_at(&fx, &thread, true, None, now).await.unwrap();
    assert!(
        preview.text.contains("[Alex](https://phish.example)"),
        "{}",
        preview.text
    );
    assert!(!preview.html.contains("<a"), "{}", preview.html);
    assert!(preview.html.contains("[Alex](https://phish.example)"));
    let token = preview.preview_token.clone().unwrap();
    ack_at(&fx, &thread, false, Some((&token, &preview.text)), now)
        .await
        .unwrap();
    let sent = fx.fake.sent_drafts().pop().unwrap();
    match sent.content {
        mxr_core::types::DraftContent::Html { html, text } => {
            assert_eq!(html, preview.html, "the send is the previewed HTML");
            assert_eq!(text.as_deref(), Some(preview.text.as_str()));
        }
        other => panic!("expected the previewed HTML and text, got {other:?}"),
    }
}

async fn seed_filter_rows(fx: &Fixture) {
    for days in [40, 45] {
        let old = ThreadId::new();
        let asked = fx.message(&old, MAYA, ME, Duration::days(days), None).await;
        fx.message(
            &old,
            ME,
            MAYA,
            Duration::days(days) - Duration::hours(1),
            asked.message_id_header.as_deref(),
        )
        .await;
    }
    let owed = ThreadId::new();
    mail(
        fx,
        &owed,
        ("Maya Ortiz", MAYA),
        &[ME],
        &[],
        "Offsite",
        Duration::days(2),
    )
    .await;
    let fresh = ThreadId::new();
    mail(
        fx,
        &fresh,
        ("Samir Patel", SAMIR),
        &[ME],
        &[],
        "Contract",
        Duration::hours(3),
    )
    .await;
    let waiting = ThreadId::new();
    mail(
        fx,
        &waiting,
        ("Me", ME),
        &[JON],
        &[],
        "Lunch",
        Duration::days(2),
    )
    .await;
}

async fn filtered(
    fx: &Fixture,
    turn: Option<MessagesTurnData>,
    filter: MessagesFilterData,
) -> MessagesData {
    match request(
        fx,
        Request::ListMessages {
            account_id: None,
            turn,
            filter,
            limit: 50,
        },
    )
    .await
    {
        ResponseData::Messages { messages } => messages,
        other => panic!("expected messages, got {other:?}"),
    }
}

fn shown_ids(messages: &MessagesData) -> Vec<String> {
    let mut ids: Vec<String> = messages
        .your_turn
        .iter()
        .chain(&messages.pinned)
        .chain(&messages.recent)
        .chain(&messages.quiet)
        .map(|row| row.id.clone())
        .collect();
    ids.sort();
    ids.dedup();
    ids
}

fn person_ids(people: &[&str]) -> Vec<String> {
    let mut ids: Vec<String> = people.iter().map(|who| format!("person:{who}")).collect();
    ids.sort();
    ids
}

#[tokio::test]
async fn each_filter_alone_and_combined_keeps_its_rows_and_not_the_counts() {
    let fx = Fixture::new().await;
    seed_filter_rows(&fx).await;
    let everyone = person_ids(&[MAYA, SAMIR, JON]);
    let unread = MessagesFilterData {
        unread: true,
        ..Default::default()
    };
    let past_pace = MessagesFilterData {
        past_pace: true,
        ..Default::default()
    };
    let both = MessagesFilterData {
        unread: true,
        past_pace: true,
        turn: None,
    };

    let all = filtered(&fx, None, history_filter()).await;
    assert_eq!(shown_ids(&all), everyone);
    assert_eq!(all.row_count, 2, "only attention is counted in the header");
    assert_eq!(
        all.matched, 3,
        "history includes the person waiting on them"
    );
    assert_eq!(all.filter, history_filter());

    let only_unread = filtered(&fx, None, unread).await;
    assert_eq!(shown_ids(&only_unread), person_ids(&[MAYA, SAMIR]));
    assert_eq!(only_unread.matched, 2);
    assert_eq!(only_unread.filter, unread);

    let only_past = filtered(&fx, None, past_pace).await;
    assert_eq!(shown_ids(&only_past), person_ids(&[MAYA]));
    assert_eq!(only_past.matched, 1);

    let combined = filtered(&fx, None, both).await;
    assert_eq!(shown_ids(&combined), person_ids(&[MAYA]));
    assert_eq!(combined.matched, 1);

    let mine_unread = filtered(
        &fx,
        None,
        MessagesFilterData {
            turn: Some(MessagesTurnData::Mine),
            unread: true,
            past_pace: false,
        },
    )
    .await;
    assert_eq!(shown_ids(&mine_unread), person_ids(&[MAYA, SAMIR]));

    let theirs = filtered(
        &fx,
        None,
        MessagesFilterData {
            turn: Some(MessagesTurnData::Theirs),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(shown_ids(&theirs), person_ids(&[JON]));
    assert!(theirs.empty_state.is_none());

    let theirs_unread = filtered(
        &fx,
        None,
        MessagesFilterData {
            turn: Some(MessagesTurnData::Theirs),
            unread: true,
            past_pace: false,
        },
    )
    .await;
    assert!(shown_ids(&theirs_unread).is_empty());
    assert_eq!(theirs_unread.matched, 0);
    assert_eq!(
        theirs_unread.empty_state.as_deref(),
        Some("In Waiting on them, no unread messages from people.\nYour turn still has 2 people.")
    );

    for filtered in [
        &only_unread,
        &only_past,
        &combined,
        &mine_unread,
        &theirs_unread,
    ] {
        assert_eq!(filtered.row_count, all.row_count);
        assert_eq!(filtered.thread_count, all.thread_count);
        assert_eq!(filtered.your_turn_split, all.your_turn_split);
    }
    assert!(combined.empty_state.is_none());
}

#[tokio::test]
async fn one_correspondent_in_two_accounts_is_two_rows_and_matched_counts_both() {
    let fx = Fixture::new().await;
    let other = mxr_core::Account {
        id: mxr_core::AccountId::new(),
        name: "Other".into(),
        email: "other@example.com".into(),
        sync_backend: None,
        send_backend: None,
        enabled: true,
    };
    fx.state
        .store
        .insert_account(&other)
        .await
        .expect("account");
    let maya = "maya@orbit.example";
    fx.message(&ThreadId::new(), ME, maya, Duration::hours(2), None)
        .await;
    let mut there = fx
        .message(&ThreadId::new(), ME, maya, Duration::hours(3), None)
        .await;
    there.id = MessageId::new();
    there.account_id = other.id.clone();
    there.provider_id = format!("other-{}", there.id);
    there.message_id_header = Some(format!("<{}@other>", there.id));
    fx.store_envelope(&there, MessageDirection::Outbound).await;

    let all = filtered(&fx, None, history_filter()).await;
    let maya_rows = all
        .recent
        .iter()
        .filter(|row| row.id == format!("person:{maya}"))
        .count();
    assert_eq!(maya_rows, 2, "one row per account");
    assert_eq!(all.row_count, 0, "sent-only history is not attention");
    assert_eq!(
        all.matched, 2,
        "no filter matches every row, once per account"
    );
}

#[tokio::test]
async fn an_unsent_reply_shows_on_its_row_and_page_until_it_leaves() {
    let fx = Fixture::new().await;
    let (thread, theirs) = deck_thread(&fx).await;
    let samir = |messages: &MessagesData| {
        rows(messages)
            .into_iter()
            .find(|row| row.id == format!("person:{SAMIR}"))
            .cloned()
            .expect("Samir's row")
    };
    let draft = match request(
        &fx,
        Request::EnsureReplyDraft {
            message_id: theirs.id.clone(),
            reply_all: false,
            dry_run: false,
        },
    )
    .await
    {
        ResponseData::Draft { draft } => draft,
        other => panic!("expected a reply draft, got {other:?}"),
    };
    assert_eq!(samir(&list(&fx).await).draft, None);

    let mut typed = draft.clone();
    typed.content =
        mxr_core::types::DraftContent::markdown("Glad it landed.\n\nI'll send the numbers Friday.");
    request(&fx, Request::UpdateDraft { draft: typed }).await;

    let row = samir(&list(&fx).await);
    let shown = row.draft.expect("the unsent reply is on the row");
    assert_eq!(shown.draft_id, draft.id);
    assert_eq!(shown.thread_id, thread);
    assert_eq!(shown.text, "Glad it landed. I'll send the numbers Friday.");
    assert!(!shown.reply_all);
    assert!(
        row.preview.is_some(),
        "the preview stays for clients that want both"
    );
    let page = person(&fx, SAMIR, Some(&thread)).await;
    assert_eq!(
        page.row.draft.map(|draft| draft.thread_id),
        Some(thread.clone())
    );

    fx.state
        .store
        .update_draft_status(&draft.id, mxr_core::types::DraftStatus::Sending)
        .await
        .unwrap();
    assert_eq!(samir(&list(&fx).await).draft, None);
}

#[tokio::test]
async fn a_sent_reply_clears_your_turn_joins_the_thread_and_announces_modes_changed() {
    let fx = Fixture::new().await;
    let thread = ThreadId::new();
    let theirs = fx
        .attention_message(&thread, SAMIR, ME, Duration::hours(1), None)
        .await;
    assert_eq!(
        list(&fx).await.your_turn.len(),
        1,
        "Samir waits for a reply before send"
    );

    let draft = match request(
        &fx,
        Request::EnsureReplyDraft {
            message_id: theirs.id.clone(),
            reply_all: false,
            dry_run: false,
        },
    )
    .await
    {
        ResponseData::Draft { draft } => draft,
        other => panic!("expected a reply draft, got {other:?}"),
    };
    fx.state.store.refresh_contacts().await.unwrap();
    let mut counted = fx.state.contacts_refresh.subscribe_refreshed();
    let before = person(&fx, SAMIR, Some(&thread)).await;
    assert!(
        before.relationship_line.starts_with("You haven't written"),
        "{}",
        before.relationship_line
    );
    let mut edited = draft.clone();
    edited.content = mxr_core::types::DraftContent::markdown("Looks good, shipping today.");
    let saved = match request(&fx, Request::UpdateDraft { draft: edited }).await {
        ResponseData::Draft { draft } => draft,
        other => panic!("expected updated draft, got {other:?}"),
    };
    let mut events = fx.state.event_tx.subscribe();
    let identity = mxr_core::SendIdentity::for_draft(&saved);
    let sent_id = match request(
        &fx,
        Request::SendDraft {
            send_identity: Some(identity),
            draft: saved,
            override_safety_token: None,
            only_if_held: false,
        },
    )
    .await
    {
        ResponseData::SendReceipt {
            local_message_id, ..
        } => local_message_id,
        other => panic!("expected send receipt, got {other:?}"),
    };

    let mut saw_modes_changed = false;
    while let Ok(message) = events.try_recv() {
        saw_modes_changed |= matches!(
            message.payload,
            IpcPayload::Event(DaemonEvent::ModesChanged { account_id: Some(ref id) })
                if id == &fx.account
        );
    }
    assert!(
        saw_modes_changed,
        "sending a reply must emit ModesChanged after local ingest and reconciliation"
    );

    let after = list(&fx).await;
    assert!(
        after.your_turn.is_empty(),
        "Samir leaves your_turn immediately after a reply is sent"
    );

    let page = person(&fx, SAMIR, Some(&thread)).await;
    assert!(
        !page.relationship_line.contains("haven't"),
        "the page never denies the reply it shows: {}",
        page.relationship_line
    );
    assert!(!page.row.why.contains("haven't"), "{}", page.row.why);
    let conversation = page.conversation.expect("person conversation");
    assert!(
        conversation
            .messages
            .iter()
            .any(|msg| msg.message_id == sent_id && msg.from_me && msg.text.contains("Looks good")),
        "sent reply appears in person conversation immediately: {:?}",
        conversation.messages
    );

    let thread_messages = match request(
        &fx,
        Request::GetThread {
            thread_id: thread.clone(),
            window: None,
        },
    )
    .await
    {
        ResponseData::Thread { messages, .. } => messages,
        other => panic!("expected thread response, got {other:?}"),
    };
    assert!(
        thread_messages.iter().any(|msg| msg.id == sent_id),
        "sent reply appears in GetThread immediately"
    );

    tokio::time::timeout(std::time::Duration::from_secs(30), counted.recv())
        .await
        .expect("a send counts the history again by itself")
        .unwrap();
    let page = person(&fx, SAMIR, Some(&thread)).await;
    assert!(
        page.relationship_line.starts_with("You've written once"),
        "{}",
        page.relationship_line
    );
}
