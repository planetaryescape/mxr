use super::desk::Fixture;
use super::*;
use crate::handler::feature_gate::enforce;
use mxr_config::MxrConfig;
use mxr_core::{AccountId, Draft, DraftContent, DraftId, DraftIntent, RemoteSecret};
use mxr_protocol::{
    ArchiveWorkspaceData, ClientKind, IpcMessage, IpcPayload, ModeKindData, Request, Response,
    ResponseData, TodoStateData,
};

fn ipc_msg(req: Request) -> IpcMessage {
    IpcMessage {
        expected_workspace: None,
        id: 1,
        source: ClientKind::Cli,
        payload: IpcPayload::Request(req),
    }
}

fn sample_draft() -> Draft {
    let now = chrono::Utc::now();
    Draft {
        revision: None,
        id: DraftId::new(),
        account_id: AccountId::new(),
        from: None,
        reply_headers: None,
        intent: DraftIntent::default(),
        to: Vec::new(),
        cc: Vec::new(),
        bcc: Vec::new(),
        subject: "Subject".into(),
        content: DraftContent::Markdown {
            source: "Hello".into(),
        },
        attachments: Vec::new(),
        managed_attachments: None,
        inline_assets: Vec::new(),
        created_at: now,
        updated_at: now,
        inline_calendar_reply: None,
    }
}

fn bare_daemon_config() -> MxrConfig {
    let mut config = MxrConfig::default();
    config.llm.enabled = false;
    config.search.semantic.enabled = false;
    config.search.semantic.auto_download_models = false;
    config.activity.enabled = false;
    config.modes.enabled = false;
    config.deliveries.enabled = false;
    config.snooze.enabled = false;
    config.reminders.enabled = false;
    config.screener.enabled = false;
    config.relationships.enabled = false;
    config.assistant.enabled = false;
    config.humanizer.enabled = false;
    config.safety.enabled = false;
    config
}

#[test]
fn defaults_allow_every_module_request() {
    let config = MxrConfig::default();
    let sample_requests = [
        Request::GetNow { account_id: None },
        Request::ListMessages {
            account_id: None,
            turn: None,
            filter: Default::default(),
            limit: 10,
        },
        Request::ListTodos {
            account_id: None,
            state: TodoStateData::Open,
            limit: 10,
        },
        Request::GetUpdatesDigest {
            account_id: None,
            cut: None,
            mark_seen: false,
            expired: false,
        },
        Request::GetReadingEdition {
            account_id: None,
            mark_visit: false,
        },
        Request::ListRecords {
            account_id: None,
            filter: Default::default(),
            limit: 10,
            offset: 0,
        },
        Request::ListDeliveries {
            account_id: None,
            filter: None,
        },
        Request::ListSnoozed,
        Request::ListReplyQueue,
        Request::ListScreenerQueue {
            account_id: AccountId::new(),
            limit: 10,
            all_senders: false,
        },
        Request::ListSenders {
            account_id: None,
            since_unix: None,
            limit: 10,
        },
        Request::GetAssistantAvailability,
        Request::HumanizerScore {
            text: "Hello".into(),
        },
        Request::CheckDraftSafety {
            draft: sample_draft(),
            context: Default::default(),
        },
    ];
    for req in sample_requests {
        assert!(enforce(&config, &req).is_ok(), "{req:?}");
    }
}

#[test]
fn disabling_individual_modes_blocks_only_that_mode_and_names_its_key() {
    let mut config = MxrConfig::default();
    config.todo.enabled = false;

    let err = enforce(
        &config,
        &Request::ListTodos {
            account_id: None,
            state: TodoStateData::Open,
            limit: 10,
        },
    )
    .unwrap_err();
    assert!(err.contains("todos.enabled"), "{err}");

    let mode_done_err = enforce(
        &config,
        &Request::SetModeDone {
            thread_ids: vec![],
            mode: ModeKindData::Todo,
            dry_run: true,
            todo_ids: vec![],
            sender: None,
        },
    )
    .unwrap_err();
    assert!(mode_done_err.contains("todos.enabled"), "{mode_done_err}");

    assert!(enforce(
        &config,
        &Request::ListMessages {
            account_id: None,
            turn: None,
            filter: Default::default(),
            limit: 10,
        }
    )
    .is_ok());

    config.modes.enabled = false;
    let master_err = enforce(
        &config,
        &Request::ListMessages {
            account_id: None,
            turn: None,
            filter: Default::default(),
            limit: 10,
        },
    )
    .unwrap_err();
    assert!(master_err.contains("modes.enabled"), "{master_err}");
}

#[test]
fn remote_read_wrapper_still_enforces_module_flags() {
    let mut config = MxrConfig::default();
    config.snooze.enabled = false;

    let wrapped = Request::RemoteRead {
        expected_workspace: Some(ArchiveWorkspaceData {
            workspace_id: "ws".into(),
            recovery_generation: "1".into(),
        }),
        client_id: "c1".into(),
        mail_secret: RemoteSecret::new("secret".into()),
        request: Box::new(Request::ListSnoozed),
    };
    let err = enforce(&config, &wrapped).unwrap_err();
    assert!(err.contains("snooze.enabled"), "{err}");
}

#[tokio::test]
async fn bare_daemon_blocks_disabled_modules_while_serving_core_mail_requests() {
    let fx = Fixture::with_config(bare_daemon_config()).await;

    let status = handle_request(&fx.state, &ipc_msg(Request::GetStatus)).await;
    assert!(
        matches!(status.payload, IpcPayload::Response(Response::Ok { .. })),
        "core GetStatus must succeed: {status:?}"
    );

    let envelopes = handle_request(
        &fx.state,
        &ipc_msg(Request::ListEnvelopes {
            label_id: None,
            account_id: None,
            limit: 10,
            offset: 0,
            label_role: None,
        }),
    )
    .await;
    assert!(
        matches!(
            envelopes.payload,
            IpcPayload::Response(Response::Ok {
                data: ResponseData::Envelopes { .. }
            })
        ),
        "core ListEnvelopes must succeed: {envelopes:?}"
    );

    let gated_cases = [
        (Request::GetNow { account_id: None }, "modes.enabled"),
        (
            Request::ListDeliveries {
                account_id: None,
                filter: None,
            },
            "deliveries.enabled",
        ),
        (Request::ListSnoozed, "snooze.enabled"),
        (Request::ListReplyQueue, "reminders.enabled"),
        (
            Request::ListScreenerQueue {
                account_id: AccountId::new(),
                limit: 10,
                all_senders: false,
            },
            "screener.enabled",
        ),
        (
            Request::ListSenders {
                account_id: None,
                since_unix: None,
                limit: 10,
            },
            "relationships.enabled",
        ),
        (Request::GetAssistantAvailability, "assistant.enabled"),
        (
            Request::HumanizerScore {
                text: "Hello".into(),
            },
            "humanizer.enabled",
        ),
        (
            Request::CheckDraftSafety {
                draft: sample_draft(),
                context: Default::default(),
            },
            "safety.enabled",
        ),
    ];

    for (req, expected_key) in gated_cases {
        let resp = handle_request(&fx.state, &ipc_msg(req)).await;
        match resp.payload {
            IpcPayload::Response(Response::Error { message, .. }) => {
                assert!(
                    message.contains(expected_key),
                    "expected `{expected_key}` in error message, got: {message}"
                );
            }
            other => panic!("expected disabled-module error for `{expected_key}`, got {other:?}"),
        }
    }
}
