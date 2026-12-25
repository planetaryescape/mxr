use super::provider_push::send_waiting_in;
use super::*;
use crate::handler::provider_push;
use mxr_core::id::{AccountId, MessageId, ThreadId};
use mxr_core::{Envelope, MessageFlags, Mutation, MxrError};
use mxr_protocol::ModeKindData;
use std::time::Duration;

#[derive(Clone)]
struct Mail {
    name: &'static str,
    thread: &'static str,
    folder: String,
    uid: u32,
    read: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Trouble {
    None,
    Offline,
    RefusesMoves,
    BreaksOnMoves,
    LosesTheAnswerToMoves,
    AppliesReadThenLosesEveryAnswer,
}

struct Mailbox {
    account: AccountId,
    mail: StdMutex<Vec<Mail>>,
    known: StdMutex<Vec<String>>,
    next_uid: StdMutex<u32>,
    trouble: StdMutex<Trouble>,
    strays: StdMutex<Vec<String>>,
    moves: AtomicUsize,
    received: chrono::DateTime<chrono::Utc>,
}

fn header(name: &str) -> String {
    format!("<{name}@folder.example>")
}

fn message_id(account: &AccountId, name: &str) -> MessageId {
    MessageId::from_scoped_provider_id(account, "imap:msgid", &format!("{name}@folder.example"))
}

impl Mailbox {
    fn new(account: AccountId, names: &[&'static str]) -> Self {
        Self {
            account,
            mail: StdMutex::new(
                names
                    .iter()
                    .zip(1..)
                    .map(|(name, uid)| Mail {
                        name,
                        thread: name,
                        folder: "INBOX".into(),
                        uid,
                        read: false,
                    })
                    .collect(),
            ),
            known: StdMutex::new(Vec::new()),
            next_uid: StdMutex::new(100),
            trouble: StdMutex::new(Trouble::None),
            strays: StdMutex::new(Vec::new()),
            moves: AtomicUsize::new(0),
            received: chrono::Utc::now(),
        }
    }

    fn set(&self, trouble: Trouble) {
        *self.trouble.lock().unwrap() = trouble;
    }

    fn renumber(&self, uids: &[(&str, u32)]) {
        for mail in self.mail.lock().unwrap().iter_mut() {
            if let Some((_, uid)) = uids.iter().find(|(name, _)| *name == mail.name) {
                mail.uid = *uid;
            }
        }
    }

    fn move_elsewhere(&self, name: &str, folder: &str) {
        let uid = self.fresh_uid();
        for mail in self.mail.lock().unwrap().iter_mut() {
            if mail.name == name {
                mail.folder = folder.into();
                mail.uid = uid;
            }
        }
    }

    fn reply(&self, name: &'static str, thread: &'static str) {
        let uid = self.fresh_uid();
        self.mail.lock().unwrap().push(Mail {
            name,
            thread,
            folder: "INBOX".into(),
            uid,
            read: false,
        });
    }

    fn fresh_uid(&self) -> u32 {
        let mut next = self.next_uid.lock().unwrap();
        *next += 1;
        *next
    }

    fn on_server(&self, name: &str) -> (String, bool) {
        let mail = self.mail.lock().unwrap();
        let found = mail.iter().find(|mail| mail.name == name).unwrap();
        (found.folder.clone(), found.read)
    }

    fn synced(&self) -> Vec<mxr_core::SyncedMessage> {
        self.mail
            .lock()
            .unwrap()
            .iter()
            .map(|mail| {
                let nameless = mail.name.starts_with("nameless");
                let legacy =
                    mail.name.starts_with("legacy") && self.known.lock().unwrap().is_empty();
                let id = if nameless || legacy {
                    MessageId::from_scoped_provider_id(
                        &self.account,
                        "imap",
                        &format!("{}:{}", mail.folder, mail.uid),
                    )
                } else {
                    message_id(&self.account, mail.name)
                };
                let mut envelope = crate::test_fixtures::TestEnvelopeBuilder::new()
                    .account_id(self.account.clone())
                    .provider_id(format!("{}:{}", mail.folder, mail.uid))
                    .subject(mail.name)
                    .date(self.received)
                    .sender_address("Maya", "maya@example.com")
                    .recipient_address(Some("User"), "folder-queue@example.com")
                    .build();
                envelope.id = id.clone();
                envelope.thread_id = ThreadId::from_provider_id("folder-queue", mail.thread);
                envelope.message_id_header = (!nameless).then(|| header(mail.name));
                envelope.flags = if mail.read {
                    MessageFlags::READ
                } else {
                    MessageFlags::empty()
                };
                envelope.label_provider_ids = vec![mail.folder.clone()];
                mxr_core::SyncedMessage {
                    envelope,
                    body: mxr_core::MessageBody {
                        message_id: id,
                        text_plain: Some("Can you look at this?".into()),
                        text_html: None,
                        attachments: Vec::new(),
                        fetched_at: chrono::Utc::now(),
                        metadata: Default::default(),
                    },
                    arrival: Default::default(),
                }
            })
            .collect()
    }

    fn apply(&self, expected: Option<&Envelope>, mutation: &Mutation) -> Result<(), MxrError> {
        let trouble = *self.trouble.lock().unwrap();
        if trouble == Trouble::Offline {
            return Err(MxrError::Provider("connection refused".into()));
        }
        let provider_id = mutation.provider_message_id().to_string();
        let new_uid = self.fresh_uid();
        let mut mail = self.mail.lock().unwrap();
        let named = mail
            .iter_mut()
            .find(|mail| format!("{}:{}", mail.folder, mail.uid) == provider_id);
        let found = match (named, expected) {
            (Some(found), None) => found,
            (Some(found), Some(wanted)) if found.name == wanted.subject => found,
            (_, Some(_)) => {
                return Err(MxrError::Conflict(format!(
                    "{provider_id} names another message now"
                )))
            }
            (None, None) => {
                self.strays.lock().unwrap().push(provider_id);
                return Ok(());
            }
        };
        match mutation {
            Mutation::SetRead { read, .. } => {
                found.read = *read;
                if trouble == Trouble::AppliesReadThenLosesEveryAnswer {
                    return Err(MxrError::Provider("connection reset by peer".into()));
                }
            }
            Mutation::SetStarred { .. } => {}
            Mutation::ModifyLabels { add, remove, .. } => {
                match trouble {
                    Trouble::RefusesMoves => {
                        return Err(MxrError::Unsupported("no Archive folder here".into()))
                    }
                    Trouble::BreaksOnMoves => {
                        return Err(MxrError::Provider("NO [SERVERBUG] try later".into()))
                    }
                    _ => {}
                }
                let to = if remove.contains(&found.folder) {
                    Some(add.first().map_or("Archive", String::as_str))
                } else {
                    add.first().map(String::as_str)
                };
                if let Some(to) = to.filter(|to| *to != found.folder) {
                    self.moves.fetch_add(1, Ordering::SeqCst);
                    found.folder = to.to_string();
                    found.uid = new_uid;
                }
                if trouble == Trouble::LosesTheAnswerToMoves {
                    return Err(MxrError::Provider("connection reset by peer".into()));
                }
            }
            other => panic!("not used here: {other:?}"),
        }
        Ok(())
    }
}

#[async_trait]
impl mxr_core::MailSyncProvider for Mailbox {
    fn name(&self) -> &str {
        "folder-queue"
    }

    fn account_id(&self) -> &AccountId {
        &self.account
    }

    fn capabilities(&self) -> mxr_core::SyncCapabilities {
        mxr_core::SyncCapabilities {
            sync: mxr_core::SyncCaps {
                native_threading: true,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    async fn authenticate(&mut self) -> Result<(), MxrError> {
        Ok(())
    }

    async fn refresh_auth(&mut self) -> Result<(), MxrError> {
        Ok(())
    }

    async fn sync_labels(&self) -> Result<Vec<mxr_core::Label>, MxrError> {
        Ok(["INBOX", "Archive", "Work"]
            .into_iter()
            .map(|name| mxr_core::Label {
                id: mxr_core::LabelId::from_scoped_provider_id(&self.account, "folder", name),
                account_id: self.account.clone(),
                name: name.into(),
                kind: if name == "INBOX" {
                    mxr_core::LabelKind::System
                } else {
                    mxr_core::LabelKind::Folder
                },
                color: None,
                provider_id: name.into(),
                unread_count: 0,
                total_count: 0,
                role: None,
            })
            .collect())
    }

    async fn sync_messages(
        &self,
        _cursor: &mxr_core::SyncCursor,
    ) -> Result<mxr_core::SyncBatch, MxrError> {
        if *self.trouble.lock().unwrap() == Trouble::Offline {
            return Err(MxrError::Provider("connection refused".into()));
        }
        let upserted = self.synced();
        let now: Vec<String> = upserted
            .iter()
            .map(|message| message.envelope.provider_id.clone())
            .collect();
        let mut known = self.known.lock().unwrap();
        let deleted_provider_ids = known
            .iter()
            .filter(|id| !now.contains(id))
            .cloned()
            .collect();
        *known = now;
        Ok(mxr_core::SyncBatch {
            upserted,
            deleted_provider_ids,
            label_changes: vec![],
            flag_updates: vec![],
            next_cursor: mxr_core::SyncCursor::empty(),
            has_more: false,
            threads_changed: vec![],
            remaining_estimate: None,
        })
    }

    async fn fetch_attachment(&self, _: &str, _: &str) -> Result<Vec<u8>, MxrError> {
        Ok(vec![])
    }

    async fn apply_mutation(&self, _: &str, mutation: &Mutation) -> Result<(), MxrError> {
        self.apply(None, mutation)
    }

    async fn apply_mutation_to(
        &self,
        _: &str,
        message: &Envelope,
        mutation: &Mutation,
    ) -> Result<(), MxrError> {
        self.apply(Some(message), mutation)
    }
}

pub(super) struct Folders {
    pub(super) state: Arc<AppState>,
    mailbox: Arc<Mailbox>,
    account: AccountId,
}

impl Folders {
    async fn with(names: &[&'static str]) -> Self {
        let account = AccountId::from_provider_id("imap", "folder-queue@example.com");
        let mailbox = Arc::new(Mailbox::new(account.clone(), names));
        let provider: Arc<dyn mxr_core::MailSyncProvider> = mailbox.clone();
        let state = Arc::new(
            AppState::in_memory_with_sync_provider(
                mxr_core::Account {
                    id: account.clone(),
                    name: "Folder queue".into(),
                    email: "folder-queue@example.com".into(),
                    sync_backend: Some(mxr_core::BackendRef {
                        provider_kind: mxr_core::ProviderKind::Imap,
                        config_key: "folder-queue".into(),
                    }),
                    send_backend: None,
                    enabled: true,
                },
                provider,
                None,
            )
            .await
            .unwrap(),
        );
        let fx = Self {
            state,
            mailbox,
            account,
        };
        fx.sync().await;
        fx
    }

    async fn sync(&self) {
        self.state
            .sync_engine
            .sync_account(self.mailbox.as_ref())
            .await
            .unwrap();
    }

    async fn synced_since_the_last_failure(&self) {
        self.state
            .store
            .upsert_sync_runtime_status(
                &self.account,
                &mxr_store::SyncRuntimeStatusUpdate {
                    last_success_at: Some(chrono::Utc::now() + chrono::Duration::seconds(5)),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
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

    async fn done(&self, name: &str) -> String {
        let response = self
            .ask(Request::SetModeDone {
                thread_ids: vec![ThreadId::from_provider_id("folder-queue", name)],
                mode: ModeKindData::Messages,
                dry_run: false,
                todo_ids: Vec::new(),
                sender: None,
            })
            .await;
        match response {
            Response::Ok {
                data: ResponseData::ModeDone { mutation_id, .. },
            } => mutation_id.expect("an undo id"),
            other => panic!("expected a done, got {other:?}"),
        }
    }

    async fn undo(&self, mutation_id: String) -> Response {
        self.ask(Request::UndoMutation { mutation_id }).await
    }

    async fn stored(&self, name: &str) -> Envelope {
        self.state
            .store
            .get_envelope(&message_id(&self.account, name))
            .await
            .unwrap()
            .unwrap()
    }

    async fn waiting(&self) -> usize {
        self.state
            .store
            .queued_pushes(&self.account, u32::MAX)
            .await
            .unwrap()
            .len()
    }

    async fn marked_done(&self) -> usize {
        self.state
            .store
            .mode_done_marks(&self.account, "messages")
            .await
            .unwrap()
            .len()
    }
}

#[tokio::test]
async fn a_renumbered_mailbox_never_changes_another_message() {
    let fx = Folders::with(&["invoice", "holiday"]).await;
    fx.done("invoice").await;
    fx.mailbox.renumber(&[("invoice", 3), ("holiday", 1)]);

    send_waiting_in(&fx.state).await;
    send_waiting_in(&fx.state).await;

    assert_eq!(
        fx.mailbox.on_server("holiday"),
        ("INBOX".into(), false),
        "nobody touched this one"
    );
    assert_eq!(fx.mailbox.on_server("invoice"), ("Archive".into(), true));
    assert_eq!(fx.waiting().await, 0);
}

#[tokio::test]
async fn a_message_moved_elsewhere_still_gets_its_waiting_change() {
    let fx = Folders::with(&["invoice"]).await;
    fx.done("invoice").await;
    fx.mailbox.move_elsewhere("invoice", "Work");

    send_waiting_in(&fx.state).await;

    assert!(
        fx.mailbox.strays.lock().unwrap().is_empty(),
        "nothing was sent to an id that names no message"
    );
    assert_eq!(fx.mailbox.on_server("invoice"), ("Work".into(), true));
    assert_eq!(fx.waiting().await, 0);
}

#[tokio::test]
async fn a_refused_archive_comes_back_and_says_so() {
    let fx = Folders::with(&["invoice"]).await;
    let mut events = fx.state.event_tx.subscribe();
    fx.mailbox.set(Trouble::RefusesMoves);
    fx.done("invoice").await;
    assert_eq!(fx.marked_done().await, 1);

    send_waiting_in(&fx.state).await;

    assert_eq!(fx.waiting().await, 0, "a refusal is not sent again");
    assert_eq!(
        fx.marked_done().await,
        0,
        "the thread is back in its mode, because it never left the Inbox"
    );
    assert_eq!(fx.stored("invoice").await.label_provider_ids, ["INBOX"]);
    let told = std::iter::from_fn(|| events.try_recv().ok()).any(|message| {
        matches!(message.payload, IpcPayload::Event(
            mxr_protocol::DaemonEvent::MutationReconciliationFailed { error_summary, .. }
        ) if error_summary.contains("no Archive folder here"))
    });
    assert!(told, "the person hears that the archive did not happen");
}

#[tokio::test]
async fn a_change_that_keeps_failing_on_a_working_server_ends() {
    let fx = Folders::with(&["invoice"]).await;
    fx.mailbox.set(Trouble::BreaksOnMoves);
    fx.done("invoice").await;

    for _ in 0..30 {
        send_waiting_in(&fx.state).await;
        fx.synced_since_the_last_failure().await;
    }

    assert_eq!(fx.waiting().await, 0, "it does not wait for ever");
    assert_eq!(fx.marked_done().await, 0);
}

#[tokio::test]
async fn an_unreachable_server_never_uses_up_a_change() {
    let fx = Folders::with(&["invoice"]).await;
    fx.mailbox.set(Trouble::Offline);
    fx.done("invoice").await;

    for _ in 0..30 {
        send_waiting_in(&fx.state).await;
    }
    assert_eq!(fx.waiting().await, 1);

    fx.mailbox.set(Trouble::None);
    send_waiting_in(&fx.state).await;
    assert_eq!(fx.mailbox.on_server("invoice"), ("Archive".into(), true));
}

#[tokio::test]
async fn undo_works_while_the_mail_server_is_away_and_nothing_is_archived_later() {
    let fx = Folders::with(&["invoice"]).await;
    fx.mailbox.set(Trouble::Offline);
    let done = fx.done("invoice").await;
    send_waiting_in(&fx.state).await;

    let undone = fx.undo(done).await;
    assert!(matches!(undone, Response::Ok { .. }), "{undone:?}");
    assert_eq!(fx.marked_done().await, 0);
    assert!(!fx
        .stored("invoice")
        .await
        .flags
        .contains(MessageFlags::READ));

    fx.mailbox.set(Trouble::None);
    send_waiting_in(&fx.state).await;
    assert_eq!(fx.waiting().await, 0);
    assert_eq!(fx.mailbox.on_server("invoice"), ("INBOX".into(), false));
    assert_eq!(fx.mailbox.moves.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn undo_moves_back_a_message_whose_archive_answer_was_lost() {
    let fx = Folders::with(&["invoice"]).await;
    fx.mailbox.set(Trouble::LosesTheAnswerToMoves);
    let done = fx.done("invoice").await;
    send_waiting_in(&fx.state).await;
    assert_eq!(fx.mailbox.on_server("invoice"), ("Archive".into(), true));
    fx.mailbox.set(Trouble::Offline);

    let undone = fx.undo(done).await;
    assert!(matches!(undone, Response::Ok { .. }), "{undone:?}");

    fx.mailbox.set(Trouble::None);
    send_waiting_in(&fx.state).await;
    assert_eq!(fx.mailbox.on_server("invoice"), ("INBOX".into(), false));
    assert_eq!(fx.stored("invoice").await.label_provider_ids, ["INBOX"]);
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum FirstDone {
    NotTried,
    NotReached,
    AnswerLost,
}

async fn done_twice(first: FirstDone) -> (Folders, String, String) {
    let fx = Folders::with(&["invoice"]).await;
    let first_done = fx.done("invoice").await;
    if first != FirstDone::NotTried {
        fx.mailbox.set(match first {
            FirstDone::AnswerLost => Trouble::LosesTheAnswerToMoves,
            _ => Trouble::Offline,
        });
        send_waiting_in(&fx.state).await;
        fx.mailbox.set(Trouble::None);
    }
    fx.mailbox.reply("reply", "invoice");
    fx.sync().await;
    provider_push::reassert_waiting(&fx.state, fx.mailbox.as_ref()).await;
    let second_done = fx.done("invoice").await;
    (fx, first_done, second_done)
}

const FIRST_DONES: [FirstDone; 3] = [
    FirstDone::NotTried,
    FirstDone::NotReached,
    FirstDone::AnswerLost,
];

#[tokio::test]
async fn undo_of_a_second_done_keeps_what_the_first_one_asked_for() {
    for first in FIRST_DONES {
        for second_was_sent in [false, true] {
            let case = format!("first {first:?}, second sent {second_was_sent}");
            let (fx, first_done, second_done) = done_twice(first).await;
            if second_was_sent {
                send_waiting_in(&fx.state).await;
                assert_eq!(fx.waiting().await, 0, "{case}");
            }

            let undone = fx.undo(second_done).await;
            assert!(matches!(undone, Response::Ok { .. }), "{case}: {undone:?}");
            assert_eq!(fx.marked_done().await, 1, "{case}");
            send_waiting_in(&fx.state).await;

            assert_eq!(
                fx.mailbox.on_server("invoice"),
                ("Archive".into(), true),
                "{case}: the first Done still counts"
            );
            assert_eq!(
                fx.mailbox.on_server("reply"),
                ("INBOX".into(), false),
                "{case}"
            );
            assert_eq!(fx.waiting().await, 0, "{case}");

            fx.undo(first_done).await;
            send_waiting_in(&fx.state).await;
            assert_eq!(fx.marked_done().await, 0, "{case}");
            assert_eq!(
                fx.mailbox.on_server("invoice"),
                ("INBOX".into(), false),
                "{case}: and can still be undone"
            );
        }
    }
}

#[tokio::test]
async fn undo_of_the_first_done_is_not_reversed_by_undo_of_the_second() {
    for first in FIRST_DONES {
        let (fx, first_done, second_done) = done_twice(first).await;
        fx.undo(first_done).await;
        fx.undo(second_done).await;
        send_waiting_in(&fx.state).await;

        for name in ["invoice", "reply"] {
            assert_eq!(
                fx.mailbox.on_server(name),
                ("INBOX".into(), false),
                "first {first:?}: {name}"
            );
        }
        assert_eq!(fx.waiting().await, 0);
    }
}

#[tokio::test]
async fn undo_of_a_done_after_an_undone_one_goes_back_to_the_inbox() {
    let fx = Folders::with(&["invoice"]).await;
    let first = fx.done("invoice").await;
    fx.mailbox.set(Trouble::LosesTheAnswerToMoves);
    send_waiting_in(&fx.state).await;
    fx.mailbox.set(Trouble::Offline);
    fx.undo(first).await;

    let second = fx.done("invoice").await;
    fx.undo(second).await;
    fx.mailbox.set(Trouble::None);
    send_waiting_in(&fx.state).await;

    assert_eq!(fx.mailbox.on_server("invoice"), ("INBOX".into(), false));
    assert_eq!(fx.waiting().await, 0);
}

#[tokio::test]
async fn a_change_the_server_never_confirmed_is_not_called_what_the_server_has() {
    let fx = Folders::with(&["invoice"]).await;
    let mut events = fx.state.event_tx.subscribe();
    fx.mailbox.set(Trouble::AppliesReadThenLosesEveryAnswer);
    fx.done("invoice").await;
    for _ in 0..30 {
        send_waiting_in(&fx.state).await;
        fx.synced_since_the_last_failure().await;
    }
    assert_eq!(fx.waiting().await, 0);

    let told: Vec<String> = std::iter::from_fn(|| events.try_recv().ok())
        .filter_map(|message| match message.payload {
            IpcPayload::Event(mxr_protocol::DaemonEvent::MutationReconciliationFailed {
                error_summary,
                ..
            }) => Some(error_summary),
            _ => None,
        })
        .collect();
    assert_eq!(
        told,
        [
            "the mail server did not confirm a change, so mxr stopped sending it and the server \
          may not match what you see here: Provider error: connection reset by peer"
        ]
    );
}

#[tokio::test]
async fn snooze_uses_the_id_the_message_has_after_its_waiting_change() {
    let fx = Folders::with(&["invoice"]).await;
    fx.done("invoice").await;

    fx.ask(Request::Snooze {
        message_id: message_id(&fx.account, "invoice"),
        wake_at: chrono::Utc::now() + chrono::Duration::days(1),
    })
    .await;

    assert!(
        fx.mailbox.strays.lock().unwrap().is_empty(),
        "{:?}",
        fx.mailbox.strays.lock().unwrap()
    );
}

#[tokio::test]
async fn archive_uses_the_id_the_message_has_after_its_waiting_change() {
    use crate::handler::archive_recovery;
    let fx = Folders::with(&["invoice"]).await;
    let ResponseData::ArchiveWorkspace { workspace } =
        archive_recovery::workspace(&fx.state).await.unwrap()
    else {
        panic!("expected a workspace");
    };
    let identity = mxr_protocol::ArchiveIdentityData {
        workspace,
        caller_id: uuid::Uuid::now_v7().to_string(),
        operation_id: uuid::Uuid::now_v7().to_string(),
    };
    let mutation = MutationCommand::Archive {
        message_ids: vec![message_id(&fx.account, "invoice")],
    };
    fx.done("invoice").await;
    let ResponseData::ArchiveOperation { operation } =
        archive_recovery::preview(&fx.state, &identity, &mutation)
            .await
            .unwrap()
    else {
        panic!("expected a review");
    };

    archive_recovery::submit(
        fx.state.clone(),
        mxr_protocol::ClientKind::Cli,
        &identity,
        &operation.review_id,
        &mutation,
    )
    .await
    .unwrap();
    let item = loop {
        let ResponseData::ArchiveOperation { mut operation } =
            archive_recovery::get(&fx.state, &identity).await.unwrap()
        else {
            panic!("expected the operation");
        };
        if !operation.running {
            break operation.items.remove(0);
        }
        tokio::task::yield_now().await;
    };

    assert_eq!(
        item.state,
        mxr_protocol::ArchiveItemStateData::Completed,
        "{item:?}"
    );
    assert_eq!(fx.mailbox.on_server("invoice"), ("Archive".into(), true));
    assert!(fx.mailbox.strays.lock().unwrap().is_empty());
    assert_eq!(fx.mailbox.moves.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn one_busy_account_holds_up_neither_another_account_nor_search() {
    let fx = Folders::with(&["invoice"]).await;
    let (other, _) = add_failing_sync_account(&fx.state, Arc::new(AtomicUsize::new(0))).await;
    fx.state
        .store
        .apply_mail_change(&mxr_store::MailChange {
            messages: vec![read_change(&other, &MessageId::new())],
            ..Default::default()
        })
        .await
        .unwrap();
    let busy = fx.state.acquire_provider_operation(&other).await;
    let queue = tokio::spawn(provider_push::run_loop(
        fx.state.clone(),
        fx.state.shutdown_receiver(),
    ));
    let search = tokio::spawn(crate::handler::search_loop(
        fx.state.clone(),
        fx.state.shutdown_receiver(),
    ));
    tokio::time::sleep(Duration::from_millis(100)).await;

    fx.done("invoice").await;
    let went_out = tokio::time::timeout(Duration::from_secs(10), async {
        while fx.waiting().await > 0
            || !fx
                .state
                .store
                .list_search_reindex_pending(1)
                .await
                .unwrap()
                .is_empty()
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    queue.abort();
    search.abort();
    drop(busy);
    assert!(went_out.is_ok(), "the other account's lock stopped it");
}

fn read_change(account: &AccountId, id: &MessageId) -> mxr_store::MessageChange {
    mxr_store::MessageChange {
        message_id: id.clone(),
        account_id: account.clone(),
        read: Some(true),
        starred: None,
        add: Vec::new(),
        remove: Vec::new(),
        log: None,
        push: Some(mxr_store::ProviderPush {
            message_id: id.clone(),
            account_id: account.clone(),
            read: Some(true),
            add: Vec::new(),
            remove: Vec::new(),
            back_to: None,
        }),
    }
}

fn changes_to(message: &MessageId) -> Vec<MutationCommand> {
    let message_ids = vec![message.clone()];
    vec![
        MutationCommand::Move {
            message_ids: message_ids.clone(),
            target_label: "Work".into(),
        },
        MutationCommand::ModifyLabels {
            message_ids: message_ids.clone(),
            add: vec!["Work".into()],
            remove: vec!["Archive".into()],
        },
        MutationCommand::SetRead {
            message_ids: message_ids.clone(),
            read: false,
        },
        MutationCommand::Star {
            message_ids: message_ids.clone(),
            starred: true,
        },
        MutationCommand::ReadAndArchive { message_ids },
    ]
}

async fn change(fx: &Folders, mutation: MutationCommand) -> mxr_protocol::MutationResultData {
    match fx
        .ask(Request::Mutation {
            mutation,
            client_correlation_id: None,
        })
        .await
    {
        Response::Ok {
            data: ResponseData::MutationResult { result },
        } => result,
        other => panic!("expected a result, got {other:?}"),
    }
}

async fn assert_done(fx: &Folders, why: &str) {
    assert_eq!(
        fx.mailbox.on_server("invoice"),
        ("Archive".into(), true),
        "{why}"
    );
    let stored = fx.stored("invoice").await;
    assert_eq!(stored.label_provider_ids, ["Archive"], "{why}");
    assert!(stored.flags.contains(MessageFlags::READ), "{why}");
    assert_eq!(fx.marked_done().await, 1, "{why}");
}

#[tokio::test]
async fn undo_of_a_change_made_after_a_done_keeps_the_done() {
    for sent_before in [false, true] {
        let account = AccountId::from_provider_id("imap", "folder-queue@example.com");
        for mutation in changes_to(&message_id(&account, "invoice")) {
            let why = format!("sent before: {sent_before}, {mutation:?}");
            let fx = Folders::with(&["invoice"]).await;
            fx.done("invoice").await;
            if sent_before {
                send_waiting_in(&fx.state).await;
            }
            let undo = change(&fx, mutation).await.mutation_id.expect(&why);
            let undone = fx.undo(undo).await;
            assert!(matches!(undone, Response::Ok { .. }), "{why}: {undone:?}");
            send_waiting_in(&fx.state).await;
            assert_done(&fx, &why).await;
        }
    }
}

#[tokio::test]
async fn a_change_that_waits_behind_an_unsent_done_offers_no_undo_when_it_fails() {
    let account = AccountId::from_provider_id("imap", "folder-queue@example.com");
    for mutation in changes_to(&message_id(&account, "invoice")) {
        let why = format!("{mutation:?}");
        let fx = Folders::with(&["invoice"]).await;
        fx.mailbox.set(Trouble::Offline);
        fx.done("invoice").await;
        let result = change(&fx, mutation).await;
        assert_eq!(result.succeeded, 0, "{why}");
        assert_eq!(result.mutation_id, None, "{why}");
        assert_eq!(fx.waiting().await, 1, "{why}");
        fx.mailbox.set(Trouble::None);
        send_waiting_in(&fx.state).await;
        assert_done(&fx, &why).await;
    }
}

#[tokio::test]
async fn an_archive_review_that_a_done_already_did_offers_no_undo() {
    let fx = Folders::with(&["invoice"]).await;
    fx.done("invoice").await;
    let outcome =
        super::provider_push::review_and_archive(&fx.state, &message_id(&fx.account, "invoice"))
            .await;
    assert_eq!(
        outcome.items[0].state,
        mxr_protocol::ArchiveItemStateData::Completed
    );
    let undo = fx.state.store.read_undo_entry(&outcome.mutation_id).await;
    assert!(undo.unwrap().is_none());
    assert_done(&fx, "after the review").await;
}

impl Folders {
    async fn all_stored(&self) -> Vec<(String, MessageId, Vec<String>)> {
        let mut stored: Vec<_> = self
            .state
            .store
            .list_envelopes_by_account(&self.account, 20, 0)
            .await
            .unwrap()
            .into_iter()
            .map(|envelope| (envelope.subject, envelope.id, envelope.label_provider_ids))
            .collect();
        stored.sort_by(|left, right| left.0.cmp(&right.0));
        stored
    }
}

#[tokio::test]
async fn a_done_never_moves_to_another_message_when_one_has_no_message_id() {
    for (changed, other) in [
        ("nameless invoice", "nameless holiday"),
        ("nameless invoice", "holiday"),
        ("invoice", "nameless holiday"),
    ] {
        for synced_first in [true, false] {
            let why = format!("{changed}, {other}, synced first: {synced_first}");
            let fx = Folders::with(&[changed, other]).await;
            fx.done(changed).await;
            fx.mailbox.renumber(&[(changed, 2), (other, 1)]);
            if synced_first {
                fx.sync().await;
                provider_push::reassert_waiting(&fx.state, fx.mailbox.as_ref()).await;
            }
            eprintln!(
                "DBG {why} {:?} {:?}",
                fx.all_stored().await,
                fx.state.store.queued_pushes(&fx.account, 9).await.unwrap()
            );
            send_waiting_in(&fx.state).await;
            eprintln!(
                "DBG {why} {:?} {:?}",
                fx.all_stored().await,
                fx.state.store.queued_pushes(&fx.account, 9).await.unwrap()
            );
            fx.sync().await;
            send_waiting_in(&fx.state).await;
            assert_eq!(
                fx.mailbox.on_server(other),
                ("INBOX".into(), false),
                "{why}"
            );
            assert_eq!(
                fx.mailbox.on_server(changed),
                ("Archive".into(), true),
                "{why}"
            );
            let stored = fx.all_stored().await;
            let subjects: Vec<&str> = stored.iter().map(|(name, ..)| name.as_str()).collect();
            let mut expected = [changed, other];
            expected.sort_unstable();
            assert_eq!(subjects, expected, "{why}");
        }
    }
}

#[tokio::test]
async fn a_message_without_a_message_id_stays_the_same_message_in_an_ordinary_sync() {
    let fx = Folders::with(&["nameless invoice", "nameless holiday"]).await;
    let before = fx.all_stored().await;
    fx.sync().await;
    for mail in fx.mailbox.mail.lock().unwrap().iter_mut() {
        mail.read = true;
    }
    fx.sync().await;
    assert_eq!(fx.all_stored().await, before);
    for (name, id, _) in &before {
        let stored = fx.state.store.get_envelope(id).await.unwrap().unwrap();
        assert!(stored.flags.contains(MessageFlags::READ), "{name}");
    }
}

#[tokio::test]
async fn a_sync_keeps_a_waiting_done_on_a_message_stored_under_an_older_id() {
    let fx = Folders::with(&["legacy invoice"]).await;
    let older = MessageId::from_scoped_provider_id(&fx.account, "imap", "INBOX:1");
    fx.done("legacy invoice").await;
    fx.sync().await;
    let stored = fx.state.store.get_envelope(&older).await.unwrap().unwrap();
    assert!(stored.flags.contains(MessageFlags::READ));
}
