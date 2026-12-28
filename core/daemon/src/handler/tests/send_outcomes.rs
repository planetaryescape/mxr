use super::*;
use mxr_core::{Draft, DraftSendOutcome, SendIdentity, SendOutcomeState};

pub(super) async fn fixture() -> (Arc<AppState>, Arc<mxr_provider_fake::FakeProvider>, Draft) {
    fixture_with_sender(None).await
}
pub(super) async fn fixture_with_sender(
    sender: Option<Arc<dyn mxr_core::MailSendProvider>>,
) -> (Arc<AppState>, Arc<mxr_provider_fake::FakeProvider>, Draft) {
    fixture_with_account_and_sender(mxr_core::AccountId::new(), sender).await
}

pub(super) async fn fixture_with_account_and_sender(
    account_id: mxr_core::AccountId,
    sender: Option<Arc<dyn mxr_core::MailSendProvider>>,
) -> (Arc<AppState>, Arc<mxr_provider_fake::FakeProvider>, Draft) {
    let account = crate::test_fixtures::test_account_with_id(account_id.clone());
    let fake = Arc::new(mxr_provider_fake::FakeProvider::new(account_id.clone()));
    let state = Arc::new(
        AppState::in_memory_with_sync_provider(
            account,
            fake.clone(),
            Some(sender.unwrap_or_else(|| fake.clone())),
        )
        .await
        .unwrap(),
    );
    let now = chrono::Utc::now();
    let draft = Draft {
        revision: Some(1),
        id: mxr_core::DraftId::new(),
        account_id,
        from: None,
        reply_headers: None,
        intent: mxr_core::DraftIntent::New,
        to: vec![mxr_core::Address {
            name: None,
            email: "recipient@example.com".into(),
        }],
        cc: vec![],
        bcc: vec![],
        subject: "Reviewed send".into(),
        content: mxr_core::DraftContent::markdown("Reviewed text"),
        managed_attachments: None,
        attachments: vec![],
        inline_assets: vec![],
        inline_calendar_reply: None,
        created_at: now,
        updated_at: now,
    };
    state.store.insert_draft(&draft).await.unwrap();
    (state, fake, draft)
}
pub(super) async fn call(state: &Arc<AppState>, request: Request) -> Response {
    match handle_request(
        state,
        &IpcMessage {
            expected_workspace: None,
            id: 1,
            source: ClientKind::Cli,
            payload: IpcPayload::Request(request),
        },
    )
    .await
    .payload
    {
        IpcPayload::Response(response) => response,
        other => panic!("unexpected {other:?}"),
    }
}
pub(super) fn send(draft: &Draft, identity: SendIdentity) -> Request {
    Request::SendStoredDraft {
        managed_attachments_reviewed: true,
        send_identity: Some(identity),
        draft_id: draft.id.clone(),
        override_safety_token: None,
    }
}
pub(super) async fn outcome(
    state: &Arc<AppState>,
    draft: &Draft,
    identity: &SendIdentity,
) -> DraftSendOutcome {
    match call(
        state,
        Request::GetSendOutcome {
            account_id: draft.account_id.clone(),
            operation_id: identity.operation_id.clone(),
        },
    )
    .await
    {
        Response::Ok {
            data: ResponseData::SendOutcome {
                outcome: Some(outcome),
            },
        } => outcome,
        other => panic!("expected durable outcome, got {other:?}"),
    }
}
fn error_contains(response: Response, expected: &str) {
    match response {
        Response::Error { message, .. } => assert!(message.contains(expected), "{message}"),
        other => panic!("expected error, got {other:?}"),
    }
}

#[tokio::test]
async fn gmail_cooldown_defers_approved_send_without_dispatch_or_false_uncertainty() {
    use wiremock::{
        matchers::{method, path},
        Mock, MockServer, ResponseTemplate,
    };

    let server = MockServer::start().await;
    Mock::given(method("GET")).and(path("/labels"))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "900")
            .set_body_json(serde_json::json!({"error":{"code":429,"message":"User-rate limit exceeded.","errors":[{"reason":"rateLimitExceeded"}]}})))
        .expect(1).mount(&server).await;
    Mock::given(method("POST"))
        .and(path("/messages/send"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!({"id":"synthetic-send"})),
        )
        .expect(1)
        .mount(&server)
        .await;
    let account_id = mxr_core::AccountId::new();
    let client = mxr_provider_gmail::client::GmailClient::new(
        mxr_provider_gmail::auth::GmailAuth::for_test_token("synthetic-token"),
    )
    .with_base_url(server.uri());
    assert!(client.list_labels().await.is_err());
    let gmail = Arc::new(mxr_provider_gmail::GmailProvider::new(
        account_id.clone(),
        client,
    ));
    let (state, _, mut draft) = fixture_with_account_and_sender(account_id, Some(gmail)).await;
    let temp = tempfile::tempdir().unwrap();
    let attachment = temp.path().join("approved.pdf");
    std::fs::write(&attachment, b"approved attachment bytes").unwrap();
    draft.attachments = vec![attachment.clone()];
    draft.reply_headers = Some(mxr_core::ReplyHeaders {
        in_reply_to: "<parent@example.com>".into(),
        references: vec!["<parent@example.com>".into()],
        thread_id: Some("gmail-original-thread".into()),
    });
    state.store.update_draft(&draft).await.unwrap();
    let draft = state.store.get_draft(&draft.id).await.unwrap().unwrap();
    let identity = SendIdentity::for_draft(&draft);
    let response = call(&state, send(&draft, identity.clone())).await;
    let requests = server.received_requests().await.unwrap();
    assert_eq!(
        requests
            .iter()
            .filter(|request| request.url.path() == "/messages/send")
            .count(),
        0
    );
    let retained = outcome(&state, &draft, &identity).await;
    assert_eq!(
        serde_json::to_value(&retained).unwrap()["state"],
        "waiting",
        "local refusal must not become uncertainty: {response:?}"
    );
    assert!(retained.rfc2822_message_id.is_some());
    let replay = call(&state, send(&draft, identity.clone())).await;
    assert!(matches!(
        replay,
        Response::Ok {
            data: ResponseData::SendOutcome { .. }
        }
    ));
    assert_eq!(
        outcome(&state, &draft, &identity)
            .await
            .recovery
            .unwrap()
            .attempts,
        1
    );
    std::fs::write(&attachment, b"changed after approval").unwrap();
    let future = chrono::Utc::now() + chrono::Duration::seconds(960);
    assert_eq!(
        super::super::send_recovery::process_due(&state, chrono::Utc::now())
            .await
            .unwrap(),
        0
    );
    tokio::time::pause();
    tokio::time::advance(std::time::Duration::from_secs(960)).await;
    tokio::time::resume();
    assert_eq!(
        super::super::send_recovery::process_due(&state, future)
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        super::super::send_recovery::process_due(&state, future)
            .await
            .unwrap(),
        0
    );
    let accepted = outcome(&state, &draft, &identity).await;
    assert_eq!(accepted.state, SendOutcomeState::Accepted);
    assert_eq!(accepted.rfc2822_message_id, retained.rfc2822_message_id);
    let requests = server.received_requests().await.unwrap();
    let sends: Vec<_> = requests
        .iter()
        .filter(|request| request.url.path() == "/messages/send")
        .collect();
    assert_eq!(sends.len(), 1);
    let submitted: serde_json::Value = serde_json::from_slice(&sends[0].body).unwrap();
    assert_eq!(submitted["threadId"], "gmail-original-thread");
    use base64::Engine as _;
    let mime = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(submitted["raw"].as_str().unwrap())
        .unwrap();
    let parsed = mail_parser::MessageParser::default().parse(&mime).unwrap();
    assert!(parsed.body_text(0).unwrap().contains("Reviewed text"));
    assert_eq!(parsed.subject(), Some("Reviewed send"));
    assert_eq!(
        parsed.message_id(),
        retained
            .rfc2822_message_id
            .as_deref()
            .map(|id| id.trim_matches(['<', '>']))
    );
    assert_eq!(
        parsed.in_reply_to().and_then(|ids| ids.first()),
        Some("parent@example.com")
    );
    assert_eq!(
        parsed.to().unwrap().first().unwrap().address(),
        Some("recipient@example.com")
    );
    assert_eq!(
        parsed.attachments().next().unwrap().decoded().as_ref(),
        b"approved attachment bytes"
    );
}

async fn assert_missing_draft(state: &Arc<AppState>, id: &mxr_core::DraftId, expected: &str) {
    let get = Request::GetDraft {
        draft_id: id.clone(),
    };
    let delete = Request::DeleteDraft {
        draft_id: id.clone(),
        expected_revision: Some(1),
    };
    for request in [get, delete] {
        match call(state, request).await {
            Response::Error { code, kind, .. } => {
                assert_eq!(code, expected);
                assert_eq!(kind, mxr_protocol::IpcErrorKind::NotFound);
            }
            other => panic!("expected a missing draft: {other:?}"),
        }
    }
}

#[tokio::test]
async fn send_outcomes_concurrent_replay_survives_cleanup_and_conflicting_command_refuses() {
    let (state, fake, draft) = fixture().await;
    let identity = SendIdentity::for_draft(&draft);
    let (first, second) = tokio::join!(
        call(&state, send(&draft, identity.clone())),
        call(&state, send(&draft, identity.clone()))
    );
    assert!(matches!(
        first,
        Response::Ok {
            data: ResponseData::SendReceipt { .. }
        }
    ));
    assert_eq!(
        serde_json::to_value(first).unwrap(),
        serde_json::to_value(second).unwrap()
    );
    assert_eq!(fake.sent_drafts().len(), 1);
    assert!(state.store.get_draft(&draft.id).await.unwrap().is_none());
    assert_eq!(
        outcome(&state, &draft, &identity).await.state,
        SendOutcomeState::Accepted
    );
    assert_missing_draft(&state, &draft.id, "draft_sent").await;
    assert_missing_draft(&state, &mxr_core::DraftId::new(), "draft_not_found").await;
    let mut changed = draft.clone();
    changed.subject = "different payload".into();
    error_contains(
        call(
            &state,
            Request::SendDraft {
                send_identity: Some(identity.clone()),
                draft: changed,
                override_safety_token: None,
                only_if_held: false,
            },
        )
        .await,
        "conflicts",
    );
    error_contains(
        call(
            &state,
            Request::GetSendOutcome {
                account_id: mxr_core::AccountId::new(),
                operation_id: identity.operation_id,
            },
        )
        .await,
        "account",
    );
    assert_eq!(fake.sent_drafts().len(), 1);
}

#[tokio::test]
async fn send_outcomes_accepted_then_error_blocks_new_identity_reset_and_schedule() {
    let (state, fake, draft) = fixture().await;
    fake.fail_sends_after_accepting(true);
    let identity = SendIdentity::for_draft(&draft);
    error_contains(
        call(&state, send(&draft, identity.clone())).await,
        "uncertain",
    );
    assert_eq!(
        outcome(&state, &draft, &identity).await.state,
        SendOutcomeState::Unknown
    );
    error_contains(
        call(
            &state,
            Request::ResetOrphanedDraft {
                draft_id: draft.id.clone(),
            },
        )
        .await,
        "uncertain",
    );
    let new_identity = SendIdentity {
        operation_id: "new-operation".into(),
        expected_revision: 1,
    };
    error_contains(call(&state, send(&draft, new_identity)).await, "blocked");
    state
        .store
        .schedule_send(&draft.id, chrono::Utc::now() - chrono::Duration::seconds(1))
        .await
        .unwrap();
    crate::loops::process_due_scheduled_sends(&state, chrono::Utc::now())
        .await
        .unwrap();
    assert_eq!(fake.sent_drafts().len(), 1);
    assert_eq!(
        state.store.get_draft_status(&draft.id).await.unwrap(),
        Some(mxr_core::DraftStatus::Sending)
    );
}

struct RejectedSender;
#[async_trait]
impl mxr_core::MailSendProvider for RejectedSender {
    fn name(&self) -> &str {
        "rejected"
    }
    async fn send(
        &self,
        _draft: &Draft,
        _from: &mxr_core::Address,
        _message_id: &str,
    ) -> Result<mxr_core::SendReceipt, mxr_core::MxrError> {
        unreachable!()
    }
    async fn send_classified(
        &self,
        _draft: &Draft,
        _from: &mxr_core::Address,
        _message_id: &str,
    ) -> Result<mxr_core::SendReceipt, mxr_core::SendFailure> {
        Err(mxr_core::SendFailure::NotAccepted(
            mxr_core::MxrError::Provider("controlled pre-submission rejection".into()),
        ))
    }
}
#[tokio::test]
async fn send_outcomes_safe_retry_requires_explicit_non_acceptance_and_a_new_reviewed_operation() {
    let (state, _, draft) = fixture_with_sender(Some(Arc::new(RejectedSender))).await;
    let identity = SendIdentity::for_draft(&draft);
    error_contains(
        call(&state, send(&draft, identity.clone())).await,
        "did not accept",
    );
    assert_eq!(
        outcome(&state, &draft, &identity).await.state,
        SendOutcomeState::NotAccepted
    );
    assert_eq!(
        state.store.get_draft_status(&draft.id).await.unwrap(),
        Some(mxr_core::DraftStatus::Draft)
    );
    error_contains(
        call(&state, send(&draft, identity)).await,
        "new send operation",
    );
    let new_identity = SendIdentity {
        operation_id: "reviewed-retry".into(),
        expected_revision: 1,
    };
    error_contains(
        call(&state, send(&draft, new_identity.clone())).await,
        "did not accept",
    );
    assert_eq!(
        outcome(&state, &draft, &new_identity).await.state,
        SendOutcomeState::NotAccepted
    );
}

async fn hold_for_undo(state: &Arc<AppState>, draft: &Draft) {
    let response = call(
        state,
        Request::ScheduleSend {
            managed_attachments_reviewed: true,
            expected_revision: draft.revision,
            draft_id: draft.id.clone(),
            send_at: chrono::Utc::now(),
            undo_window: true,
        },
    )
    .await;
    assert!(
        matches!(
            response,
            Response::Ok {
                data: ResponseData::Ack
            }
        ),
        "{response:?}"
    );
}

async fn send_long_after_the_hold(state: &Arc<AppState>) -> u32 {
    crate::loops::process_due_scheduled_sends(
        state,
        chrono::Utc::now() + chrono::Duration::hours(1),
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn a_send_takes_over_the_undo_hold_so_the_hold_never_sends_it_again() {
    let (state, fake, draft) = fixture().await;
    hold_for_undo(&state, &draft).await;
    let identity = SendIdentity {
        operation_id: "page-send".into(),
        expected_revision: 1,
    };
    call(&state, send(&draft, identity.clone())).await;
    assert_eq!(
        outcome(&state, &draft, &identity).await.state,
        SendOutcomeState::Accepted
    );
    assert_eq!(send_long_after_the_hold(&state).await, 0);
    assert_eq!(fake.sent_drafts().len(), 1);
}

#[tokio::test]
async fn a_refused_send_does_not_leave_a_hold_that_tries_again_unasked() {
    let (state, _, draft) = fixture_with_sender(Some(Arc::new(RejectedSender))).await;
    hold_for_undo(&state, &draft).await;
    let identity = SendIdentity {
        operation_id: "page-send".into(),
        expected_revision: 1,
    };
    call(&state, send(&draft, identity)).await;
    assert_eq!(
        state.store.get_draft_status(&draft.id).await.unwrap(),
        Some(mxr_core::DraftStatus::Draft)
    );
    assert_eq!(
        state.store.get_scheduled_send(&draft.id).await.unwrap(),
        None
    );
    assert_eq!(send_long_after_the_hold(&state).await, 0);
}

fn send_if_held(draft: &Draft, identity: SendIdentity) -> Request {
    Request::SendDraft {
        send_identity: Some(identity),
        draft: draft.clone(),
        override_safety_token: None,
        only_if_held: true,
    }
}

async fn cancel_hold(state: &Arc<AppState>, draft: &Draft) -> Response {
    call(
        state,
        Request::CancelScheduledSend {
            draft_id: draft.id.clone(),
            undo_window: false,
        },
    )
    .await
}

#[tokio::test]
async fn a_cancel_that_comes_first_stops_the_send_that_waited_for_it() {
    let (state, fake, draft) = fixture().await;
    hold_for_undo(&state, &draft).await;
    let identity = SendIdentity {
        operation_id: "page-send".into(),
        expected_revision: 1,
    };
    assert!(matches!(
        cancel_hold(&state, &draft).await,
        Response::Ok { .. }
    ));
    match call(&state, send_if_held(&draft, identity)).await {
        Response::Error {
            kind,
            code,
            message,
            ..
        } => {
            assert_eq!(kind, mxr_protocol::IpcErrorKind::NotFound, "{message}");
            assert_eq!(code, "send_not_scheduled");
        }
        other => panic!("a cancelled send went out: {other:?}"),
    }
    assert!(fake.sent_drafts().is_empty());
    assert_eq!(
        state.store.get_draft_status(&draft.id).await.unwrap(),
        Some(mxr_core::DraftStatus::Draft)
    );
}

#[tokio::test]
async fn a_cancel_that_comes_after_the_send_says_it_is_too_late() {
    let (state, fake, draft) = fixture().await;
    hold_for_undo(&state, &draft).await;
    let identity = SendIdentity {
        operation_id: "page-send".into(),
        expected_revision: 1,
    };
    call(&state, send_if_held(&draft, identity.clone())).await;
    assert_eq!(
        outcome(&state, &draft, &identity).await.state,
        SendOutcomeState::Accepted
    );
    error_contains(cancel_hold(&state, &draft).await, "Too late to stop it");
    assert_eq!(fake.sent_drafts().len(), 1);
}

#[tokio::test]
async fn due_scheduled_send_after_restart_emits_completion_and_mail_changed_events() {
    let (state, fake, draft) = fixture().await;
    hold_for_undo(&state, &draft).await;
    let mut events = state.event_tx.subscribe();

    assert_eq!(send_long_after_the_hold(&state).await, 1);
    assert_eq!(fake.sent_drafts().len(), 1);

    let mut saw_completed = false;
    let mut saw_mail_changed = false;
    while let Ok(msg) = events.try_recv() {
        match msg.payload {
            mxr_protocol::IpcPayload::Event(mxr_protocol::DaemonEvent::OperationCompleted {
                operation_id,
                operation,
                ..
            }) if operation == "scheduled_send" && operation_id == draft.id.to_string() => {
                saw_completed = true;
            }
            mxr_protocol::IpcPayload::Event(mxr_protocol::DaemonEvent::MailChanged) => {
                saw_mail_changed = true;
            }
            _ => {}
        }
    }
    assert!(saw_completed, "scheduled send must emit OperationCompleted");
    assert!(saw_mail_changed, "scheduled send must emit MailChanged");
}
