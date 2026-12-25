use super::provider_push::send_waiting_in;
use super::*;
use mxr_core::{EventSource, MailSyncProvider, MessageId, ThreadId};
use mxr_protocol::ModeKindData;
use mxr_provider_jmap::{JmapConfig, JmapProvider};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request as WireRequest, Respond, ResponseTemplate};

const ARCHIVE: &str = "mb-90c1";

#[derive(Default)]
struct Held {
    inbox: String,
    mailboxes: BTreeSet<String>,
    loses_answers: bool,
}

#[derive(Clone, Default)]
struct Server(Arc<StdMutex<Held>>);

impl Server {
    fn apply(&self, patch: &Value) {
        let mut held = self.0.lock().unwrap();
        for (field, value) in patch.as_object().unwrap() {
            let Some(mailbox) = field.strip_prefix("mailboxIds/") else {
                continue;
            };
            if value.is_null() {
                held.mailboxes.remove(mailbox);
            } else {
                held.mailboxes.insert(mailbox.to_string());
            }
        }
        assert!(
            !held.mailboxes.is_empty(),
            "an email is always in a mailbox"
        );
    }

    fn mailboxes(&self) -> Vec<String> {
        self.0.lock().unwrap().mailboxes.iter().cloned().collect()
    }
}

impl Respond for Server {
    fn respond(&self, request: &WireRequest) -> ResponseTemplate {
        let body: Value = request.body_json().unwrap();
        let mut answers = Vec::new();
        for call in body["methodCalls"].as_array().unwrap() {
            let answer = match call[0].as_str().unwrap() {
                "Mailbox/get" => json!({ "accountId": "acc", "state": "m1", "list": [
                    { "id": self.0.lock().unwrap().inbox, "name": "Inbox", "role": "inbox" },
                    { "id": ARCHIVE, "name": "Archive", "role": "archive" },
                ]}),
                "Email/get" => json!({ "accountId": "acc", "state": "e1", "list": [
                    { "id": "m1", "keywords": {} },
                ]}),
                "Email/set" => {
                    self.apply(&call[1]["update"]["m1"]);
                    if self.0.lock().unwrap().loses_answers {
                        return ResponseTemplate::new(502);
                    }
                    json!({ "accountId": "acc", "updated": { "m1": null } })
                }
                other => panic!("not used here: {other}"),
            };
            answers.push(json!([call[0], answer, call[2]]));
        }
        ResponseTemplate::new(200)
            .set_body_json(json!({ "methodResponses": answers, "sessionState": "s1" }))
    }
}

struct Jmap {
    state: Arc<AppState>,
    server: Server,
    message_id: MessageId,
    thread_id: ThreadId,
    _http: MockServer,
}

impl Jmap {
    async fn holding_a_message_in(inbox: &str, mailboxes: &[&str]) -> Self {
        let http = MockServer::start().await;
        let server = Server::default();
        *server.0.lock().unwrap() = Held {
            inbox: inbox.to_string(),
            mailboxes: mailboxes.iter().map(ToString::to_string).collect(),
            loses_answers: false,
        };
        Mock::given(method("GET"))
            .and(path("/.well-known/jmap"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "capabilities": {
                    "urn:ietf:params:jmap:core": {},
                    "urn:ietf:params:jmap:mail": {},
                },
                "accounts": { "acc": {
                    "name": "user@example.test",
                    "isPersonal": true,
                    "isReadOnly": false,
                    "accountCapabilities": { "urn:ietf:params:jmap:mail": {} },
                }},
                "primaryAccounts": { "urn:ietf:params:jmap:mail": "acc" },
                "username": "user@example.test",
                "apiUrl": format!("{}/api", http.uri()),
                "downloadUrl": format!("{}/download", http.uri()),
                "uploadUrl": format!("{}/upload", http.uri()),
                "state": "s1",
            })))
            .mount(&http)
            .await;
        Mock::given(method("POST"))
            .and(path("/api"))
            .respond_with(server.clone())
            .mount(&http)
            .await;

        let account = crate::test_fixtures::test_account();
        let provider = Arc::new(
            JmapProvider::new(
                account.id.clone(),
                JmapConfig {
                    session_url: format!("{}/.well-known/jmap", http.uri()),
                    username: "user@example.test".into(),
                    password: "test".into(),
                    bearer_token: None,
                    auth_required: true,
                },
            )
            .unwrap(),
        );
        let state = Arc::new(
            AppState::in_memory_with_sync_provider(account.clone(), provider.clone(), None)
                .await
                .unwrap(),
        );
        let labels = provider.sync_labels().await.unwrap();
        state.store.upsert_labels(&labels).await.unwrap();
        let envelope = crate::test_fixtures::TestEnvelopeBuilder::new()
            .account_id(account.id)
            .provider_id("m1")
            .sender_address("Maya", "maya@example.com")
            .recipient_address(Some("User"), &account.email)
            .build();
        state.store.upsert_envelope(&envelope).await.unwrap();
        let body = mxr_core::MessageBody {
            message_id: envelope.id.clone(),
            text_plain: Some("Can you look at this?".into()),
            text_html: None,
            attachments: Vec::new(),
            fetched_at: chrono::Utc::now(),
            metadata: Default::default(),
        };
        state.store.insert_body(&body).await.unwrap();
        let held: Vec<_> = labels
            .iter()
            .filter(|label| mailboxes.contains(&label.provider_id.as_str()))
            .map(|label| label.id.clone())
            .collect();
        state
            .store
            .set_message_labels(&envelope.id, &held, EventSource::Sync)
            .await
            .unwrap();
        Self {
            state,
            server,
            message_id: envelope.id,
            thread_id: envelope.thread_id,
            _http: http,
        }
    }

    async fn ask(&self, request: Request) -> Response {
        let message = IpcMessage {
            id: 1,
            source: ::mxr_protocol::ClientKind::default(),
            expected_workspace: None,
            payload: IpcPayload::Request(request),
        };
        match handle_request(&self.state, &message).await.payload {
            IpcPayload::Response(response) => response,
            other => panic!("expected a response, got {other:?}"),
        }
    }

    async fn archive(&self) -> String {
        let mutation = MutationCommand::Archive {
            message_ids: vec![self.message_id.clone()],
        };
        match self
            .ask(Request::Mutation {
                mutation,
                client_correlation_id: None,
            })
            .await
        {
            Response::Ok {
                data: ResponseData::MutationResult { result },
            } => result.mutation_id.expect("an undo id"),
            other => panic!("expected a result, got {other:?}"),
        }
    }

    async fn done(&self) -> String {
        let request = Request::SetModeDone {
            thread_ids: vec![self.thread_id.clone()],
            mode: ModeKindData::Messages,
            dry_run: false,
            todo_ids: Vec::new(),
            sender: None,
        };
        let answer = self.ask(request).await;
        let Response::Ok {
            data: ResponseData::ModeDone {
                mutation_id, items, ..
            },
        } = answer
        else {
            panic!("expected a done, got {answer:?}");
        };
        assert_eq!(items[0].error, None);
        send_waiting_in(&self.state).await;
        mutation_id.expect("an undo id")
    }

    async fn undo(&self, mutation_id: String) {
        let undone = self.ask(Request::UndoMutation { mutation_id }).await;
        assert!(matches!(undone, Response::Ok { .. }), "{undone:?}");
        send_waiting_in(&self.state).await;
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum By {
    Archive,
    ArchiveWithALostAnswer,
    Done,
}

#[tokio::test]
async fn undo_puts_a_message_back_in_exactly_the_mailboxes_it_was_in() {
    for (by, inbox) in [
        (By::Archive, "mb-7f3a"),
        (By::ArchiveWithALostAnswer, "mb-7f3a"),
        (By::Done, "INBOX"),
    ] {
        for before in [vec![inbox], vec![inbox, ARCHIVE]] {
            let case = format!("{by:?} from {before:?}");
            let jmap = Jmap::holding_a_message_in(inbox, &before).await;
            let lost = by == By::ArchiveWithALostAnswer;
            jmap.server.0.lock().unwrap().loses_answers = lost;
            let mutation_id = match by {
                By::Done => jmap.done().await,
                _ => jmap.archive().await,
            };
            assert_eq!(jmap.server.mailboxes(), [ARCHIVE], "{case}");

            jmap.server.0.lock().unwrap().loses_answers = false;
            jmap.undo(mutation_id).await;

            assert_eq!(jmap.server.mailboxes(), before, "{case}");
            let mut here = jmap
                .state
                .store
                .get_envelope(&jmap.message_id)
                .await
                .unwrap()
                .unwrap()
                .label_provider_ids;
            here.sort();
            assert_eq!(here, before, "{case}");
        }
    }
}
