use super::*;
use mxr_core::{Label, LabelId, LabelKind, Mutation, MxrError, Role};
use mxr_protocol::ArchiveItemStateData as ItemState;
use std::sync::atomic::AtomicBool;

const INBOX_ID: &str = "mb-7f3a";

struct Opaque {
    account: mxr_core::AccountId,
    sent: StdMutex<Vec<Mutation>>,
    loses_answers: AtomicBool,
}

#[async_trait]
impl mxr_core::MailSyncProvider for Opaque {
    fn name(&self) -> &str {
        "opaque"
    }

    fn account_id(&self) -> &mxr_core::AccountId {
        &self.account
    }

    fn capabilities(&self) -> mxr_core::SyncCapabilities {
        mxr_core::SyncCapabilities {
            sync: mxr_core::SyncCaps {
                native_threading: true,
                ..Default::default()
            },
            mutate: mxr_core::MutateCaps {
                labels: true,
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

    async fn sync_labels(&self) -> Result<Vec<Label>, MxrError> {
        Ok(vec![Label {
            id: LabelId::from_scoped_provider_id(&self.account, "jmap", INBOX_ID),
            account_id: self.account.clone(),
            name: "Inbox".into(),
            kind: LabelKind::System,
            color: None,
            provider_id: INBOX_ID.into(),
            unread_count: 0,
            total_count: 0,
            role: Some(Role::Inbox),
        }])
    }

    async fn sync_messages(
        &self,
        _: &mxr_core::SyncCursor,
    ) -> Result<mxr_core::SyncBatch, MxrError> {
        let mut envelope = crate::test_fixtures::TestEnvelopeBuilder::new()
            .account_id(self.account.clone())
            .provider_id("m1")
            .build();
        envelope.label_provider_ids = vec![INBOX_ID.into()];
        let message_id = envelope.id.clone();
        Ok(mxr_core::SyncBatch {
            upserted: vec![mxr_core::SyncedMessage {
                envelope,
                body: mxr_core::MessageBody {
                    message_id,
                    text_plain: Some("Hello".into()),
                    text_html: None,
                    attachments: Vec::new(),
                    fetched_at: chrono::Utc::now(),
                    metadata: Default::default(),
                },
                arrival: Default::default(),
            }],
            deleted_provider_ids: vec![],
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
        self.sent.lock().unwrap().push(mutation.clone());
        if self.loses_answers.load(Ordering::SeqCst) {
            return Err(MxrError::Provider("connection reset by peer".into()));
        }
        Ok(())
    }
}

async fn archive_one(loses_answers: bool) -> (Arc<AppState>, Arc<Opaque>, ArchiveOutcome) {
    use crate::handler::archive_recovery;
    let account = crate::test_fixtures::test_account();
    let provider = Arc::new(Opaque {
        account: account.id.clone(),
        sent: StdMutex::default(),
        loses_answers: AtomicBool::new(loses_answers),
    });
    let state = Arc::new(
        AppState::in_memory_with_sync_provider(account.clone(), provider.clone(), None)
            .await
            .unwrap(),
    );
    state
        .sync_engine
        .sync_account(provider.as_ref())
        .await
        .unwrap();
    let message_id = state
        .store
        .list_envelopes_by_account(&account.id, 1, 0)
        .await
        .unwrap()
        .remove(0)
        .id;
    let ResponseData::ArchiveWorkspace { workspace } =
        archive_recovery::workspace(&state).await.unwrap()
    else {
        panic!("expected a workspace");
    };
    let identity = mxr_protocol::ArchiveIdentityData {
        workspace,
        caller_id: uuid::Uuid::now_v7().to_string(),
        operation_id: uuid::Uuid::now_v7().to_string(),
    };
    let mutation = MutationCommand::Archive {
        message_ids: vec![message_id.clone()],
    };
    let ResponseData::ArchiveOperation { operation } =
        archive_recovery::preview(&state, &identity, &mutation)
            .await
            .unwrap()
    else {
        panic!("expected a review");
    };
    archive_recovery::submit(
        state.clone(),
        mxr_protocol::ClientKind::Cli,
        &identity,
        &operation.review_id,
        &mutation,
    )
    .await
    .unwrap();
    let item = loop {
        let ResponseData::ArchiveOperation { mut operation } =
            archive_recovery::get(&state, &identity).await.unwrap()
        else {
            panic!("expected the operation");
        };
        if !operation.running {
            break operation.items.remove(0);
        }
        tokio::task::yield_now().await;
    };
    let outcome = ArchiveOutcome {
        mutation_id: operation.mutation_id,
        message_id,
        state: item.state,
    };
    (state, provider, outcome)
}

struct ArchiveOutcome {
    mutation_id: String,
    message_id: mxr_core::MessageId,
    state: ItemState,
}

fn label_changes(provider: &Opaque) -> Vec<(Vec<String>, Vec<String>)> {
    let sent = provider.sent.lock().unwrap();
    sent.iter()
        .filter_map(|mutation| match mutation {
            Mutation::ModifyLabels { add, remove, .. } => Some((add.clone(), remove.clone())),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn archive_reaches_a_mail_server_whose_inbox_is_not_called_inbox() {
    let (state, provider, outcome) = archive_one(false).await;

    assert_eq!(outcome.state, ItemState::Completed);
    assert_eq!(
        label_changes(&provider),
        [(vec![], vec!["INBOX".to_string()])],
        "it is not taken for already archived"
    );
    let stored = state.store.get_envelope(&outcome.message_id).await.unwrap();
    assert!(stored.unwrap().label_provider_ids.is_empty());
}

#[tokio::test]
async fn undo_of_an_unclear_archive_puts_the_message_back_in_that_inbox() {
    let (state, provider, outcome) = archive_one(true).await;
    assert_eq!(outcome.state, ItemState::Unknown);
    provider.loses_answers.store(false, Ordering::SeqCst);

    let undone = handle_request(
        &state,
        &IpcMessage {
            id: 1,
            source: ::mxr_protocol::ClientKind::default(),
            expected_workspace: None,
            payload: IpcPayload::Request(Request::UndoMutation {
                mutation_id: outcome.mutation_id,
            }),
        },
    )
    .await;

    assert!(
        matches!(undone.payload, IpcPayload::Response(Response::Ok { .. })),
        "{undone:?}"
    );
    assert_eq!(
        label_changes(&provider).last(),
        Some(&(vec![INBOX_ID.to_string()], vec![]))
    );
}
