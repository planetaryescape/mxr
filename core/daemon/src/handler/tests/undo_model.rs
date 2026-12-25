use super::provider_push::send_waiting_in;
use super::*;
use crate::handler::provider_push;
use mxr_core::id::{AccountId, LabelId, MessageId, ThreadId};
use mxr_core::{Envelope, MessageFlags, Mutation, MxrError};
use mxr_protocol::ModeKindData;
use std::collections::BTreeSet;
use std::future::Future;
use tokio::sync::Notify;

type Labels = BTreeSet<String>;

const BESIDE: &str = "-beside";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Answer {
    Good,
    Refused,
    RefusedOnce,
    NotReached,
    Lost,
    DaemonStops { after_the_change: bool },
}

impl Answer {
    fn refuses(self) -> bool {
        matches!(self, Self::Refused | Self::RefusedOnce)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Change {
    Done,
    Archive,
    Move(&'static str),
    Label(bool),
    StarAsLabel(bool),
    Read(bool),
    Star(bool),
    Trash,
    Spam,
    ReadAndArchive,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Change(Change, Answer),
    Snooze(Answer),
    Send(Answer),
    Undo { newest: usize, answer: Answer },
    Reply,
    Sync,
}

#[derive(Clone, Debug)]
struct Mail {
    name: String,
    labels: Labels,
    uid: u32,
    received: chrono::DateTime<chrono::Utc>,
    read: bool,
    starred: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Folders,
    InPlace,
    InGroups,
}

struct Server {
    account: AccountId,
    in_place: bool,
    in_groups: bool,
    mail: StdMutex<Vec<Mail>>,
    thread: StdMutex<String>,
    known: StdMutex<Vec<String>>,
    next_uid: AtomicUsize,
    answer: StdMutex<Answer>,
    daemon_stops: Notify,
}

fn beside(name: &str) -> String {
    format!("{name}{BESIDE}")
}

fn labels(names: &[&str]) -> Labels {
    names.iter().map(ToString::to_string).collect()
}

impl Server {
    fn uid(&self) -> u32 {
        u32::try_from(self.next_uid.fetch_add(1, Ordering::SeqCst)).unwrap()
    }

    fn receive(&self, name: String) {
        let mail = Mail {
            name,
            labels: labels(&["INBOX"]),
            uid: self.uid(),
            received: chrono::Utc::now(),
            read: false,
            starred: false,
        };
        self.mail.lock().unwrap().push(mail);
    }

    fn address(&self, mail: &Mail) -> String {
        if self.in_place {
            return mail.name.clone();
        }
        let folder = mail.labels.iter().next().unwrap();
        format!("{folder}:{}", mail.uid)
    }

    fn message_id(&self, name: &str) -> MessageId {
        MessageId::from_scoped_provider_id(&self.account, "imap:msgid", &format!("{name}@example"))
    }

    fn look(&self, name: &str) -> (Labels, bool, bool) {
        let mail = self.mail.lock().unwrap();
        let found = mail.iter().find(|mail| mail.name == name).unwrap();
        (found.labels.clone(), found.read, found.starred)
    }

    fn synced(&self, mail: &Mail) -> mxr_core::SyncedMessage {
        let thread = if mail.name.ends_with(BESIDE) {
            mail.name.clone()
        } else {
            self.thread.lock().unwrap().clone()
        };
        let mut envelope = crate::test_fixtures::TestEnvelopeBuilder::new()
            .account_id(self.account.clone())
            .provider_id(self.address(mail))
            .subject(&mail.name)
            .date(mail.received)
            .sender_address("Maya", &format!("maya@{thread}.example"))
            .recipient_address(Some("User"), "model@example.com")
            .build();
        envelope.id = self.message_id(&mail.name);
        envelope.thread_id = ThreadId::from_provider_id("model", &thread);
        envelope.message_id_header = Some(format!("<{}@example>", mail.name));
        envelope.flags = MessageFlags::empty();
        envelope.flags.set(MessageFlags::READ, mail.read);
        envelope.flags.set(MessageFlags::STARRED, mail.starred);
        envelope.label_provider_ids = mail.labels.iter().cloned().collect();
        if self.in_place && !mail.read {
            envelope.label_provider_ids.push("UNREAD".into());
        }
        if self.in_place && mail.starred {
            envelope.label_provider_ids.push("STARRED".into());
        }
        mxr_core::SyncedMessage {
            body: mxr_core::MessageBody {
                message_id: envelope.id.clone(),
                text_plain: Some("Can you look at this?".into()),
                text_html: None,
                attachments: Vec::new(),
                fetched_at: chrono::Utc::now(),
                metadata: Default::default(),
            },
            envelope,
            arrival: Default::default(),
        }
    }

    fn relabel(&self, mail: &mut Mail, add: &[String], remove: &[String]) {
        if self.in_place {
            for label in remove {
                match label.as_str() {
                    "UNREAD" => mail.read = true,
                    "STARRED" => mail.starred = false,
                    _ => drop(mail.labels.remove(label)),
                }
            }
            for label in add {
                match label.as_str() {
                    "UNREAD" => mail.read = false,
                    "STARRED" => mail.starred = true,
                    _ => drop(mail.labels.insert(label.clone())),
                }
            }
            return;
        }
        let leaves = remove.iter().any(|label| mail.labels.contains(label));
        let to = add
            .first()
            .cloned()
            .or_else(|| leaves.then(|| "Archive".to_string()));
        if let Some(to) = to.filter(|to| !mail.labels.contains(to)) {
            mail.labels = BTreeSet::from([to]);
            mail.uid = self.uid();
        }
    }

    fn change(&self, message: Option<&Envelope>, mutation: &Mutation) -> Result<(), MxrError> {
        let address = mutation.provider_message_id();
        let mut mail = self.mail.lock().unwrap();
        let found = mail
            .iter_mut()
            .find(|mail| self.address(mail) == address)
            .filter(|mail| message.is_none_or(|m| m.id == self.message_id(&mail.name)));
        let Some(found) = found else {
            return Err(MxrError::Conflict(format!("{address} names no such mail")));
        };
        match mutation {
            Mutation::SetRead { read, .. } => found.read = *read,
            Mutation::SetStarred { starred, .. } => found.starred = *starred,
            Mutation::ModifyLabels { add, remove, .. } => self.relabel(found, add, remove),
            Mutation::Trash { .. } => {
                self.relabel(found, &["TRASH".to_string()], &["INBOX".to_string()]);
            }
            other => panic!("not used here: {other:?}"),
        }
        Ok(())
    }

    async fn answer(
        &self,
        message: Option<&Envelope>,
        mutation: &Mutation,
    ) -> Result<(), MxrError> {
        let answer = *self.answer.lock().unwrap();
        match answer {
            Answer::Good => self.change(message, mutation),
            Answer::Refused => Err(MxrError::Refused("not on this server".into())),
            Answer::RefusedOnce => {
                *self.answer.lock().unwrap() = Answer::Good;
                Err(MxrError::Refused("not on this server".into()))
            }
            Answer::NotReached => Err(MxrError::Provider("connection refused".into())),
            Answer::Lost => {
                self.change(message, mutation)?;
                Err(MxrError::Provider("connection reset by peer".into()))
            }
            Answer::DaemonStops { after_the_change } => {
                if after_the_change {
                    self.change(message, mutation)?;
                }
                self.daemon_stops.notify_one();
                std::future::pending().await
            }
        }
    }
}

#[async_trait]
impl mxr_core::MailSyncProvider for Server {
    fn name(&self) -> &str {
        "undo-model"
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
            mutate: mxr_core::MutateCaps {
                labels: self.in_place,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn mutates_labels_in_place(&self) -> bool {
        self.in_place
    }

    fn label_group_limit(&self) -> usize {
        if self.in_groups {
            50
        } else {
            1
        }
    }

    async fn apply_mutation_classified(
        &self,
        id: &str,
        mutation: &Mutation,
    ) -> Result<(), mxr_core::MutationFailure> {
        self.apply_mutation(id, mutation)
            .await
            .map_err(|error| match error {
                MxrError::Refused(_) | MxrError::Conflict(_) => {
                    mxr_core::MutationFailure::NotAccepted(error)
                }
                error => mxr_core::MutationFailure::Unknown(error),
            })
    }

    async fn authenticate(&mut self) -> Result<(), MxrError> {
        Ok(())
    }

    async fn refresh_auth(&mut self) -> Result<(), MxrError> {
        Ok(())
    }

    async fn sync_labels(&self) -> Result<Vec<mxr_core::Label>, MxrError> {
        let flags: &[&str] = if self.in_place {
            &["UNREAD", "STARRED"]
        } else {
            &[]
        };
        Ok(["INBOX", "Archive", "Work", "TRASH", "SPAM"]
            .iter()
            .chain(flags)
            .map(|name| mxr_core::Label {
                id: LabelId::from_scoped_provider_id(&self.account, "model", name),
                account_id: self.account.clone(),
                name: (*name).into(),
                kind: mxr_core::LabelKind::System,
                color: None,
                provider_id: (*name).into(),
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
        let upserted: Vec<_> = {
            let mail = self.mail.lock().unwrap();
            mail.iter().map(|mail| self.synced(mail)).collect()
        };
        let now: Vec<String> = upserted
            .iter()
            .map(|message| message.envelope.provider_id.clone())
            .collect();
        let known = std::mem::replace(&mut *self.known.lock().unwrap(), now.clone());
        Ok(mxr_core::SyncBatch {
            upserted,
            deleted_provider_ids: known.into_iter().filter(|id| !now.contains(id)).collect(),
            label_changes: vec![],
            flag_updates: vec![],
            next_cursor: mxr_core::SyncCursor::empty(),
            has_more: false,
            threads_changed: vec![],
            remaining_estimate: None,
        })
    }

    async fn fetch_message(&self, id: &str) -> Result<Option<mxr_core::SyncedMessage>, MxrError> {
        let mail = self.mail.lock().unwrap();
        let found = mail.iter().find(|mail| self.address(mail) == id);
        Ok(found.map(|mail| self.synced(mail)))
    }

    async fn fetch_attachment(&self, _: &str, _: &str) -> Result<Vec<u8>, MxrError> {
        Ok(vec![])
    }

    async fn apply_mutation(&self, _: &str, mutation: &Mutation) -> Result<(), MxrError> {
        self.answer(None, mutation).await
    }

    async fn apply_mutation_to(
        &self,
        _: &str,
        message: &Envelope,
        mutation: &Mutation,
    ) -> Result<(), MxrError> {
        self.answer(Some(message), mutation).await
    }
}
#[derive(Clone, Debug, PartialEq)]
struct Told {
    labels: Option<Labels>,
    read: Option<bool>,
    starred: Option<bool>,
    done: Option<usize>,
    done_known: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct Parts {
    labels: bool,
    read: bool,
    starred: bool,
    done: bool,
}

impl Change {
    fn parts(self) -> Parts {
        match self {
            Self::Done => Parts {
                labels: true,
                read: true,
                done: true,
                ..Default::default()
            },
            Self::ReadAndArchive => Parts {
                labels: true,
                read: true,
                ..Default::default()
            },
            Self::Archive | Self::Move(_) | Self::Label(_) | Self::Trash | Self::Spam => Parts {
                labels: true,
                ..Default::default()
            },
            Self::StarAsLabel(_) => Parts {
                labels: true,
                starred: true,
                ..Default::default()
            },
            Self::Read(_) => Parts {
                read: true,
                ..Default::default()
            },
            Self::Star(_) => Parts {
                starred: true,
                ..Default::default()
            },
        }
    }
}

impl Told {
    fn forget(&mut self, parts: Parts) {
        self.labels = self.labels.take().filter(|_| !parts.labels);
        self.read = self.read.filter(|_| !parts.read);
        self.starred = self.starred.filter(|_| !parts.starred);
        self.done_known &= !parts.done;
    }

    fn take(&mut self, parts: Parts, from: &Self) {
        if parts.labels {
            self.labels.clone_from(&from.labels);
        }
        if parts.read {
            self.read = from.read;
        }
        if parts.starred {
            self.starred = from.starred;
        }
        if parts.done {
            self.done = from.done;
            self.done_known = from.done_known;
        }
    }
}

struct Made {
    undo: String,
    change: Change,
    before: Told,
    was_going_to_inbox: bool,
}

struct Model {
    state: Arc<AppState>,
    server: Arc<Server>,
    name: String,
    replies: usize,
    told: Told,
    made: Vec<Made>,
    queued_from: Option<usize>,
    may_be_in_inbox: bool,
    answer_lost: bool,
    done_archives: bool,
}

fn has(labels: &Labels, name: &str) -> bool {
    labels.contains(name)
}

impl Model {
    async fn state(server: &Arc<Server>) -> AppState {
        let provider: Arc<dyn mxr_core::MailSyncProvider> = server.clone();
        AppState::in_memory_with_sync_provider(
            mxr_core::Account {
                id: server.account.clone(),
                name: "Model".into(),
                email: "model@example.com".into(),
                sync_backend: Some(mxr_core::BackendRef {
                    provider_kind: mxr_core::ProviderKind::Imap,
                    config_key: "model".into(),
                }),
                send_backend: None,
                enabled: true,
            },
            provider,
            None,
        )
        .await
        .unwrap()
    }

    async fn new(kind: Kind) -> Self {
        let server = Arc::new(Server {
            account: AccountId::from_provider_id("model", "model@example.com"),
            in_place: kind != Kind::Folders,
            in_groups: kind == Kind::InGroups,
            mail: StdMutex::default(),
            thread: StdMutex::default(),
            known: StdMutex::default(),
            next_uid: AtomicUsize::new(1),
            answer: StdMutex::new(Answer::Good),
            daemon_stops: Notify::new(),
        });
        Self {
            state: Arc::new(Self::state(&server).await),
            server,
            name: String::new(),
            replies: 0,
            told: Self::untouched(),
            made: Vec::new(),
            queued_from: None,
            may_be_in_inbox: false,
            answer_lost: false,
            done_archives: true,
        }
    }

    fn untouched() -> Told {
        Told {
            labels: Some(labels(&["INBOX"])),
            read: Some(false),
            starred: Some(false),
            done: None,
            done_known: true,
        }
    }

    async fn start(&mut self, name: String, done_archives: bool) {
        self.done_archives = done_archives;
        self.configure().await;
        let account = &self.server.account;
        self.state.store.drop_queued_pushes(account).await.unwrap();
        *self.server.answer.lock().unwrap() = Answer::Good;
        self.server.mail.lock().unwrap().clear();
        self.server.thread.lock().unwrap().clone_from(&name);
        self.server.receive(name.clone());
        if self.server.in_groups {
            self.server.receive(beside(&name));
        }
        self.name = name;
        self.replies = 0;
        self.told = Self::untouched();
        self.made.clear();
        self.queued_from = None;
        self.may_be_in_inbox = false;
        self.sync().await;
    }

    async fn configure(&self) {
        let mut config = self.state.config_snapshot();
        config.modes.archive_on_last_done = self.done_archives;
        self.state.set_config_for_test(config).await;
    }

    async fn restart(&mut self) {
        let mut state = Self::state(&self.server).await;
        state.store = self.state.store.clone();
        state.sync_engine = Arc::new(mxr_sync::SyncEngine::new(
            state.store.clone(),
            state.search.clone(),
        ));
        self.state = Arc::new(state);
        self.configure().await;
    }

    async fn answered<T>(&mut self, answer: Answer, work: impl Future<Output = T>) -> Option<T> {
        *self.server.answer.lock().unwrap() = answer;
        self.answer_lost |= matches!(answer, Answer::Lost | Answer::DaemonStops { .. });
        let server = self.server.clone();
        let out = tokio::select! {
            out = work => Some(out),
            () = server.daemon_stops.notified() => None,
        };
        *self.server.answer.lock().unwrap() = Answer::Good;
        if out.is_none() {
            self.restart().await;
        }
        out
    }

    async fn sync(&mut self) {
        let server = self.server.as_ref();
        self.state.sync_engine.sync_account(server).await.unwrap();
        provider_push::reassert_waiting(&self.state, server).await;
        self.answer_lost = false;
    }

    async fn waiting(&self) -> usize {
        let account = &self.server.account;
        let rows = self.state.store.queued_pushes(account, u32::MAX).await;
        rows.unwrap().len()
    }

    async fn marked_done(&self) -> Option<usize> {
        let account = &self.server.account;
        let marks = self.state.store.mode_done_marks(account, "messages").await;
        marks
            .unwrap()
            .get(&ThreadId::from_provider_id("model", &self.name))
            .map(|mark| mark.through_count)
    }

    async fn stored(&self, name: &str) -> (Labels, bool, bool) {
        let id = self.server.message_id(name);
        let envelope = self.state.store.get_envelope(&id).await.unwrap().unwrap();
        (
            envelope
                .label_provider_ids
                .into_iter()
                .filter(|label| label != "UNREAD" && label != "STARRED")
                .collect(),
            envelope.flags.contains(MessageFlags::READ),
            envelope.flags.contains(MessageFlags::STARRED),
        )
    }

    fn ask(&self, request: Request) -> impl Future<Output = Response> {
        let state = self.state.clone();
        let message = IpcMessage {
            id: 1,
            source: ::mxr_protocol::ClientKind::default(),
            expected_workspace: None,
            payload: IpcPayload::Request(request),
        };
        async move {
            match handle_request(&state, &message).await.payload {
                IpcPayload::Response(response) => response,
                other => panic!("expected a response, got {other:?}"),
            }
        }
    }

    fn request(&self, change: Change) -> Request {
        let mut message_ids = vec![self.server.message_id(&self.name)];
        if self.server.in_groups {
            message_ids.push(self.server.message_id(&beside(&self.name)));
        }
        let work = vec!["Work".to_string()];
        let mutation = match change {
            Change::Done => {
                return Request::SetModeDone {
                    thread_ids: vec![ThreadId::from_provider_id("model", &self.name)],
                    mode: ModeKindData::Messages,
                    dry_run: false,
                    todo_ids: Vec::new(),
                    sender: None,
                }
            }
            Change::Archive => MutationCommand::Archive { message_ids },
            Change::Move(to) => MutationCommand::Move {
                message_ids,
                target_label: to.into(),
            },
            Change::Label(true) => MutationCommand::ModifyLabels {
                message_ids,
                add: work,
                remove: Vec::new(),
            },
            Change::Label(false) => MutationCommand::ModifyLabels {
                message_ids,
                add: Vec::new(),
                remove: work,
            },
            Change::StarAsLabel(starred) => {
                let star = vec!["STARRED".to_string()];
                let (add, remove) = if starred {
                    (star, Vec::new())
                } else {
                    (Vec::new(), star)
                };
                MutationCommand::ModifyLabels {
                    message_ids,
                    add,
                    remove,
                }
            }
            Change::Trash => MutationCommand::Trash { message_ids },
            Change::Spam => MutationCommand::Spam { message_ids },
            Change::ReadAndArchive => MutationCommand::ReadAndArchive { message_ids },
            Change::Read(read) => MutationCommand::SetRead { message_ids, read },
            Change::Star(starred) => MutationCommand::Star {
                message_ids,
                starred,
            },
        };
        Request::Mutation {
            mutation,
            client_correlation_id: None,
        }
    }

    fn after(&self, change: Change) -> Told {
        let mut told = self.told.clone();
        let in_place = self.server.in_place;
        let was_in_inbox = told.labels.as_ref().map(|labels| has(labels, "INBOX"));
        if let Some(labels) = &mut told.labels {
            let archive = match change {
                Change::Done => self.done_archives,
                Change::Archive | Change::ReadAndArchive => true,
                _ => false,
            };
            if archive && !in_place && has(labels, "INBOX") {
                *labels = self::labels(&["Archive"]);
            } else if archive || matches!(change, Change::Move(_)) {
                labels.remove("INBOX");
            }
            match change {
                Change::Trash | Change::Spam => {
                    let to = if change == Change::Trash {
                        "TRASH"
                    } else {
                        "SPAM"
                    };
                    if in_place {
                        labels.remove("INBOX");
                        labels.insert(to.into());
                    } else {
                        *labels = self::labels(&[to]);
                    }
                }
                Change::Move(to) if in_place => drop(labels.insert(to.into())),
                Change::Move(to) => *labels = self::labels(&[to]),
                Change::Label(true) => drop(labels.insert("Work".into())),
                Change::Label(false) => drop(labels.remove("Work")),
                _ => {}
            }
        }
        match change {
            Change::Done => {
                told.read = match was_in_inbox {
                    _ if !self.done_archives => told.read,
                    Some(true) => Some(true),
                    Some(false) => told.read,
                    None => None,
                };
                told.done = Some(1 + self.replies);
                told.done_known = true;
            }
            Change::ReadAndArchive => told.read = Some(true),
            Change::Read(read) => told.read = Some(read),
            Change::Star(starred) | Change::StarAsLabel(starred) => told.starred = Some(starred),
            _ => {}
        }
        told
    }
    fn waiting_changes_were_refused(&mut self) {
        let Some(first) = self.queued_from.take() else {
            return;
        };
        self.told.forget(Change::Done.parts());
        for made in self.made.iter_mut().skip(first) {
            made.before.forget(Change::Done.parts());
        }
    }

    async fn offered(&self, undo: &str) -> Option<mxr_store::UndoEntrySnapshot> {
        let id = self.server.message_id(&self.name);
        let entry = self.state.store.read_undo_entry(undo).await.unwrap()?;
        entry
            .snapshots
            .into_iter()
            .find(|snapshot| snapshot.message_id == id)
    }

    async fn change(&mut self, change: Change, answer: Answer) -> Result<(), String> {
        let waited = self.waiting().await > 0;
        let id = self.server.message_id(&self.name);
        let this_waited = self.state.store.queued_push(&id).await.unwrap().is_some();
        let there = self.server.look(&self.name);
        self.may_be_in_inbox |= self.answer_lost && change == Change::Done;
        self.may_be_in_inbox |= change == Change::Move("INBOX");
        let request = self.ask(self.request(change));
        let response = self.answered(answer, request).await;
        if waited && answer.refuses() && change != Change::Done {
            self.waiting_changes_were_refused();
            if this_waited && answer == Answer::RefusedOnce {
                let (labels, read, starred) = there;
                self.told.labels = Some(labels);
                self.told.read = Some(read);
                self.told.starred = Some(starred);
            }
        }
        let (undo, worked) = match response {
            None => {
                self.told.forget(change.parts());
                return Ok(());
            }
            Some(Response::Ok {
                data:
                    ResponseData::ModeDone {
                        mutation_id, items, ..
                    },
            }) => {
                let worked = items.iter().all(|item| item.error.is_none());
                if !worked {
                    return Ok(());
                }
                (mutation_id, worked)
            }
            Some(Response::Ok {
                data: ResponseData::MutationResult { result },
            }) if self.server.in_groups => {
                let offered = match &result.mutation_id {
                    Some(undo) => self.offered(undo).await,
                    None => None,
                };
                let worked = offered.as_ref().is_some_and(|snapshot| !snapshot.uncertain);
                (result.mutation_id.filter(|_| offered.is_some()), worked)
            }
            Some(Response::Ok {
                data: ResponseData::MutationResult { result },
            }) => (result.mutation_id, result.succeeded == 1),
            Some(other) => return Err(format!("{change:?} answered {other:?}")),
        };
        if !worked && answer == Answer::Good && !self.answer_lost {
            return Err(format!("{change:?} failed on a server that works"));
        }
        if this_waited && answer == Answer::NotReached && change != Change::Done && undo.is_some() {
            return Err(format!(
                "{change:?} was never tried, and mxr offers its undo"
            ));
        }
        let before = self.told.clone();
        if worked {
            self.told = self.after(change);
        } else {
            self.told.forget(change.parts());
        }
        if let Some(undo) = undo {
            self.made.push(Made {
                undo,
                change,
                before,
                was_going_to_inbox: false,
            });
        }
        if change == Change::Done && self.queued_from.is_none() && self.waiting().await > 0 {
            self.queued_from = Some(self.made.len());
        }
        Ok(())
    }

    async fn undo(&mut self, newest: usize, answer: Answer) -> Result<(), String> {
        let Some(at) = self.made.len().checked_sub(newest + 1) else {
            return Ok(());
        };
        let waited = self.waiting().await > 0;
        let id = self.server.message_id(&self.name);
        let this_waited = self.state.store.queued_push(&id).await.unwrap().is_some();
        let was_in_inbox = has(&self.stored(&self.name).await.0, "INBOX") && !this_waited;
        let request = self.ask(Request::UndoMutation {
            mutation_id: self.made[at].undo.clone(),
        });
        let unsure = self.answer_lost;
        let response = self.answered(answer, request).await;
        if waited && answer.refuses() {
            self.waiting_changes_were_refused();
        }
        let parts = self.made[at].change.parts();
        if unsure {
            self.made[at].before.forget(parts);
        }
        let goes_to_inbox = self.made[at]
            .before
            .labels
            .as_ref()
            .is_none_or(|labels| has(labels, "INBOX"));
        let moves_mail = parts.labels && !parts.done && goes_to_inbox;
        if moves_mail && !matches!(response, Some(Response::Ok { .. })) {
            self.made[at].was_going_to_inbox |= !was_in_inbox;
            self.may_be_in_inbox |= self.answer_lost;
        }
        match response {
            Some(Response::Ok { .. }) => {}
            Some(response) if answer == Answer::Good && !self.answer_lost => {
                return Err(format!("undo answered {response:?}"))
            }
            Some(_) => {
                self.told.forget(parts);
                if self.offered(&self.made[at].undo).await.is_none() {
                    self.made.remove(at);
                }
                return Ok(());
            }
            None => {
                self.told.forget(parts);
                self.made.remove(at);
                return Ok(());
            }
        }
        let made = self.made.remove(at);
        self.told.take(parts, &made.before);
        if moves_mail && (!was_in_inbox || made.was_going_to_inbox) {
            self.told.done_known &= made.before.done_known && made.before.labels.is_some();
            if made.before.done.is_some() {
                self.told.done_known = false;
            }
            self.told.done = None;
            for later in &mut self.made[at..] {
                later.before.done = None;
            }
        }
        self.queued_from = match self.queued_from {
            Some(from) if at < from => Some(from - 1),
            None => Some(self.made.len()),
            from => from,
        };
        for later in &mut self.made[at..] {
            let both = later.change.parts();
            self.told.forget(Parts {
                labels: parts.labels && both.labels,
                read: parts.read && both.read,
                starred: parts.starred && both.starred,
                done: parts.done && both.done,
            });
            later.before.forget(parts);
        }
        if self.waiting().await == 0 {
            self.queued_from = None;
        }
        Ok(())
    }

    async fn snooze(&mut self, answer: Answer) -> Result<(), String> {
        let waited = self.waiting().await > 0;
        let request = self.ask(Request::Snooze {
            message_id: self.server.message_id(&self.name),
            wake_at: chrono::Utc::now() + chrono::Duration::days(1),
        });
        let response = self.answered(answer, request).await;
        if waited && answer.refuses() {
            self.waiting_changes_were_refused();
        }
        let worked = matches!(response, Some(Response::Ok { .. }));
        if !worked && answer == Answer::Good && !self.answer_lost {
            return Err(format!("snooze answered {response:?}"));
        }
        self.told.forget(Change::ReadAndArchive.parts());
        Ok(())
    }

    async fn send(&mut self, answer: Answer) -> Result<(), String> {
        if self.waiting().await == 0 {
            return Ok(());
        }
        let mut events = self.state.event_tx.subscribe();
        let state = self.state.clone();
        let sent = self.answered(answer, async move { send_waiting_in(&state).await });
        let finished = sent.await.is_some();
        let told_equal = std::iter::from_fn(|| events.try_recv().ok()).any(|message| {
            matches!(message.payload, IpcPayload::Event(
                mxr_protocol::DaemonEvent::MutationReconciliationFailed { error_summary, .. }
            ) if error_summary.contains("your mail shows what the server has"))
        });
        if finished && answer.refuses() {
            self.waiting_changes_were_refused();
        }
        if told_equal && !self.answer_lost {
            self.agrees("after a refusal").await?;
        }
        if self.waiting().await == 0 {
            self.queued_from = None;
        }
        Ok(())
    }

    async fn agrees(&self, when: &str) -> Result<(), String> {
        let names: Vec<String> = {
            let mail = self.server.mail.lock().unwrap();
            mail.iter().map(|mail| mail.name.clone()).collect()
        };
        for name in names {
            let (there, here) = (self.server.look(&name), self.stored(&name).await);
            if there != here {
                return Err(format!(
                    "{when}, {name}: the server has {there:?}, mxr shows {here:?}"
                ));
            }
        }
        Ok(())
    }

    async fn step(&mut self, step: Step) -> Result<(), String> {
        match step {
            Step::Change(change, answer) => self.change(change, answer).await?,
            Step::Snooze(answer) => self.snooze(answer).await?,
            Step::Send(answer) => self.send(answer).await?,
            Step::Undo { newest, answer } => self.undo(newest, answer).await?,
            Step::Sync => self.sync().await,
            Step::Reply => {
                self.replies += 1;
                self.server
                    .receive(format!("{}-reply-{}", self.name, self.replies));
                self.sync().await;
            }
        }
        Ok(())
    }

    async fn settled(&mut self) -> Result<(), String> {
        for _ in 0..4 {
            self.send(Answer::Good).await?;
            if self.server.in_place && !self.answer_lost && self.waiting().await == 0 {
                self.agrees("before the last sync").await?;
            }
            self.sync().await;
            if self.waiting().await == 0 {
                break;
            }
        }
        self.sync().await;
        if self.waiting().await > 0 {
            return Err("a change still waits".into());
        }
        self.agrees("at the end").await?;
        let (labels, read, starred) = self.stored(&self.name).await;
        let done = self.marked_done().await;
        let told = &self.told;
        let kept = told.labels.as_ref().is_none_or(|told| *told == labels)
            && told.read.is_none_or(|told| told == read)
            && told.starred.is_none_or(|told| told == starred)
            && (!told.done_known || told.done == done);
        if !kept {
            return Err(format!(
                "the person was told {told:?}, and it ended as {labels:?} read={read} \
                 starred={starred} done={done:?}"
            ));
        }
        let left_there = self.may_be_in_inbox || !self.done_archives;
        if done.is_some() && has(&labels, "INBOX") && !left_there {
            return Err("it is in the Inbox, and mxr shows it as done".into());
        }
        Ok(())
    }

    async fn run(
        &mut self,
        name: String,
        done_archives: bool,
        steps: &[Step],
    ) -> Result<(), String> {
        self.start(name, done_archives).await;
        for step in steps {
            self.step(*step).await?;
        }
        self.settled().await
    }
}

struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % sides as u64).unwrap()
    }

    fn answer(&mut self) -> Answer {
        match self.roll(14) {
            0 => Answer::Refused,
            4 | 5 => Answer::RefusedOnce,
            1 => Answer::NotReached,
            2 => Answer::Lost,
            3 => Answer::DaemonStops {
                after_the_change: self.roll(2) == 0,
            },
            _ => Answer::Good,
        }
    }

    fn step(&mut self, in_place: bool) -> Step {
        match self.roll(20) {
            16 => Step::Change(Change::Trash, self.answer()),
            17 => Step::Change(Change::Spam, self.answer()),
            18 => Step::Change(Change::ReadAndArchive, self.answer()),
            19 => Step::Snooze(self.answer()),
            0..=2 => Step::Change(Change::Done, Answer::Good),
            3 => Step::Change(Change::Archive, self.answer()),
            4 => Step::Change(Change::Move("Work"), self.answer()),
            5 => Step::Change(Change::Move("INBOX"), self.answer()),
            6 if in_place => {
                let on = self.roll(2) == 0;
                let change = if self.roll(3) == 0 {
                    Change::StarAsLabel(on)
                } else {
                    Change::Label(on)
                };
                Step::Change(change, self.answer())
            }
            6 | 7 => Step::Change(Change::Read(self.roll(2) == 0), self.answer()),
            8 => Step::Change(Change::Star(self.roll(2) == 0), self.answer()),
            9 | 10 => Step::Send(match self.roll(6) {
                0 => Answer::Refused,
                4 => Answer::RefusedOnce,
                1 => Answer::NotReached,
                2 => Answer::Lost,
                3 => Answer::DaemonStops {
                    after_the_change: self.roll(2) == 0,
                },
                _ => Answer::Good,
            }),
            11 => Step::Sync,
            12 => Step::Reply,
            _ => Step::Undo {
                newest: self.roll(4).saturating_sub(1),
                answer: self.answer(),
            },
        }
    }
}

const SEEDS: [u64; 4] = [0x6d78_725f, 0x756e_646f, 0x646f_6e65, 0x7379_6e63];
const SEQUENCES_PER_SEED: usize = 12;

fn once_wrong() -> Vec<Vec<Step>> {
    use Answer::{Good, Lost, NotReached, Refused, RefusedOnce};
    let done = Step::Change(Change::Done, Good);
    let to_work = |answer| Step::Change(Change::Move("Work"), answer);
    let undo = |newest, answer| Step::Undo { newest, answer };
    vec![
        vec![done, to_work(Good), undo(0, Good)],
        vec![done, Step::Change(Change::Read(false), Good), undo(0, Good)],
        vec![done, to_work(NotReached), undo(0, Good)],
        vec![done, to_work(RefusedOnce), undo(0, Good)],
        vec![
            done,
            Step::Change(Change::Label(true), Good),
            Step::Sync,
            undo(0, Good),
        ],
        vec![Step::Change(Change::Read(false), Good), done, undo(1, Good)],
        vec![to_work(Good), done, undo(1, Good)],
        vec![to_work(Good), done, undo(1, Lost)],
        vec![
            to_work(Good),
            done,
            undo(
                1,
                Answer::DaemonStops {
                    after_the_change: true,
                },
            ),
        ],
        vec![to_work(Good), done, undo(1, NotReached), undo(1, Good)],
        vec![
            to_work(Good),
            done,
            undo(1, Lost),
            Step::Sync,
            undo(1, Good),
        ],
        vec![done, Step::Reply, done, Step::Send(Refused)],
        vec![
            done,
            Step::Change(Change::Read(true), Good),
            undo(
                1,
                Answer::DaemonStops {
                    after_the_change: true,
                },
            ),
        ],
        vec![
            Step::Change(Change::Read(true), Lost),
            done,
            Step::Sync,
            undo(0, Good),
            undo(0, Refused),
        ],
    ]
}

async fn known_sequences_agree(kind: Kind) -> Option<String> {
    let mut model = Model::new(kind).await;
    let mut known = once_wrong();
    if kind != Kind::Folders {
        let star = Step::Change(Change::StarAsLabel(true), Answer::Good);
        let undo = Step::Undo {
            newest: 0,
            answer: Answer::Good,
        };
        known.push(vec![star, undo]);
        for answer in [Answer::Good, Answer::NotReached] {
            known.push(vec![
                Step::Change(Change::Label(true), Answer::Good),
                Step::Change(Change::Done, Answer::Good),
                Step::Undo { newest: 1, answer },
            ]);
        }
    }
    let mut wrong = Vec::new();
    for (index, steps) in known.into_iter().enumerate() {
        for archives in [true, false] {
            let name = format!("known-{index}-{archives}");
            if let Err(why) = model.run(name, archives, &steps).await {
                wrong.push(format!("Done archives: {archives}, {steps:?}\n    {why}"));
            }
        }
    }
    (!wrong.is_empty()).then(|| wrong.join("\n"))
}

async fn first_disagreement(kind: Kind, seed: u64) -> Option<String> {
    let mut model = Model::new(kind).await;
    let mut dice = Dice(seed);
    for sequence in 0..SEQUENCES_PER_SEED {
        let length = 3 + dice.roll(6);
        let mut steps: Vec<Step> = (0..length)
            .map(|_| dice.step(kind != Kind::Folders))
            .collect();
        let archives = dice.roll(3) > 0;
        let name = format!("mail-{sequence}");
        let Err(mut why) = model.run(name.clone(), archives, &steps).await else {
            continue;
        };
        let mut at = 0;
        while at < steps.len() {
            let mut shorter = steps.clone();
            shorter.remove(at);
            let name = format!("{name}-{at}-{}", steps.len());
            match model.run(name, archives, &shorter).await {
                Err(still) => (steps, why, at) = (shorter, still, 0),
                Ok(()) => at += 1,
            }
        }
        return Some(format!(
            "seed {seed:#x}, {name}, Done archives: {archives}, {steps:?}\n    {why}"
        ));
    }
    None
}

async fn server_store_and_person_agree(kind: Kind) {
    let running = SEEDS.map(|seed| tokio::spawn(first_disagreement(kind, seed)));
    let mut wrong: Vec<String> = known_sequences_agree(kind).await.into_iter().collect();
    for finished in running {
        wrong.extend(finished.await.unwrap());
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_folder_account_agrees_after_any_order_of_changes_and_undos() {
    server_store_and_person_agree(Kind::Folders).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_in_place_account_agrees_after_any_order_of_changes_and_undos() {
    server_store_and_person_agree(Kind::InPlace).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_account_with_grouped_calls_agrees_after_any_order_of_changes_and_undos() {
    server_store_and_person_agree(Kind::InGroups).await;
}
