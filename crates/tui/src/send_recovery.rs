use crate::ipc::{ipc_call, ipc_try};
use mxr_client::types::IpcErrorKind;
use mxr_client::{ops, Error, Mxr};
use mxr_core::{AccountId, DraftId, MxrError, SendIdentity, SendOutcomeState};

pub(crate) async fn reviewed_send_identity(
    bg: &Mxr,
    account_id: &AccountId,
    draft_id: &DraftId,
    identity: &SendIdentity,
) -> Result<SendIdentity, MxrError> {
    let outcome = ipc_call(
        bg,
        ops::GetSendOutcome {
            account_id: account_id.clone(),
            operation_id: identity.operation_id.clone(),
        },
    )
    .await?;
    let Some(prior) = outcome else {
        return Ok(identity.clone());
    };
    if prior.account_id != *account_id || prior.draft_id != *draft_id || prior.identity != *identity
    {
        return Err(MxrError::Ipc(
            "Send identity conflicts with its reviewed command".into(),
        ));
    }
    match prior.state {
        SendOutcomeState::Waiting => Err(MxrError::Ipc("Approved send is waiting for the provider and will retry automatically; do not start another send".into())),
        SendOutcomeState::Unknown => Err(MxrError::Ipc(
            "Acceptance uncertain; check the send outcome and do not resend".into(),
        )),
        SendOutcomeState::Accepted => Err(MxrError::Ipc(
            "Provider already accepted this send; inspect the retained outcome".into(),
        )),
        SendOutcomeState::NotAccepted => Ok(SendIdentity {
            operation_id: format!(
                "{}:{}:retry:{}",
                draft_id,
                identity.expected_revision,
                DraftId::new()
            ),
            expected_revision: identity.expected_revision,
        }),
    }
}

pub(crate) async fn prepare_reviewed_send(
    bg: &Mxr,
    draft: mxr_core::Draft,
    identity: SendIdentity,
) -> Result<(mxr_core::Draft, SendIdentity), MxrError> {
    let reviewed = reviewed_send_identity(bg, &draft.account_id, &draft.id, &identity).await?;
    let saved = ipc_try(
        bg,
        ops::GetDraft {
            draft_id: draft.id.clone(),
        },
    )
    .await;
    let (draft, mut selected) = match saved {
        Ok(stored) => {
            if stored.account_id != draft.account_id {
                return Err(MxrError::Ipc(
                    "Reviewed draft belongs to another account".into(),
                ));
            }
            let draft = if stored.revision == draft.revision {
                ipc_call(bg, ops::UpdateDraft { draft }).await?
            } else if stored.revision > draft.revision && same_reviewed_content(&stored, &draft)? {
                stored
            } else {
                return Err(MxrError::Ipc(
                    "Reviewed draft revision is stale. Your file is preserved; compare it with the saved canonical draft before continuing. Reopening alone cannot reconcile different text.".into(),
                ));
            };
            let revision = draft
                .revision
                .ok_or_else(|| MxrError::Ipc("Saved draft has no reviewed revision".into()))?;
            let selected = SendIdentity::for_revision(&draft.id, revision);
            (draft, selected)
        }
        Err(Error::Daemon {
            kind: IpcErrorKind::NotFound,
            ..
        }) => {
            let draft = ipc_call(bg, ops::SaveDraft { draft }).await?;
            let selected = SendIdentity::for_draft(&draft);
            (draft, selected)
        }
        Err(error) => return Err(error.into()),
    };
    if reviewed != identity {
        selected
            .operation_id
            .push_str(&format!(":retry:{}", DraftId::new()));
    }
    Ok((draft, selected))
}

fn same_reviewed_content(
    left: &mxr_core::Draft,
    right: &mxr_core::Draft,
) -> Result<bool, MxrError> {
    let normalize = |draft: &mxr_core::Draft| {
        let mut draft = draft.clone();
        draft.revision = None;
        draft.created_at = chrono::DateTime::UNIX_EPOCH;
        draft.updated_at = chrono::DateTime::UNIX_EPOCH;
        serde_json::to_value(draft).map_err(|error| MxrError::Ipc(error.to_string()))
    };
    Ok(normalize(left)? == normalize(right)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mxr_client::testing::{FakeCall, FakeDaemon};
    use mxr_client::types::ArchiveWorkspaceData;
    use mxr_client::{Command, Reply};
    use mxr_core::DraftSendOutcome;

    fn fixture_daemon() -> (Mxr, FakeDaemon) {
        let (mxr, daemon) = mxr_client::testing::daemon();
        daemon.set_workspace(fixture_workspace());
        (mxr, daemon)
    }

    fn fixture_workspace() -> ArchiveWorkspaceData {
        ArchiveWorkspaceData {
            workspace_id: "fixture-workspace".into(),
            recovery_generation: "fixture-generation".into(),
        }
    }

    async fn next_owned_call(daemon: &mut FakeDaemon) -> FakeCall {
        let call = daemon.next_call().await.unwrap();
        assert_eq!(call.workspace(), Some(&fixture_workspace()));
        call
    }

    #[tokio::test]
    async fn send_retry_preserves_review_and_requires_proven_non_acceptance() {
        let account = AccountId::new();
        let draft = DraftId::new();
        let identity = SendIdentity::for_revision(&draft, 1);
        for state in [
            SendOutcomeState::NotAccepted,
            SendOutcomeState::Waiting,
            SendOutcomeState::Unknown,
            SendOutcomeState::Accepted,
        ] {
            let (mxr, mut daemon) = fixture_daemon();
            let reply = DraftSendOutcome {
                identity: identity.clone(),
                draft_id: draft.clone(),
                account_id: account.clone(),
                state: state.clone(),
                local_message_id: None,
                provider_message_id: None,
                rfc2822_message_id: None,
                recovery: None,
            };
            let server = tokio::spawn(async move {
                let request = next_owned_call(&mut daemon).await;
                assert!(matches!(
                    request.command(),
                    Command::GetSendOutcome(ops::GetSendOutcome { .. })
                ));
                request.reply(Reply::SendOutcome {
                    outcome: Some(reply),
                });
                assert!(daemon.try_next_call().is_none());
            });
            let result = reviewed_send_identity(&mxr, &account, &draft, &identity).await;
            match state {
                SendOutcomeState::NotAccepted => {
                    let retry = result.unwrap();
                    assert_ne!(retry.operation_id, identity.operation_id);
                    assert_eq!(retry.expected_revision, identity.expected_revision);
                }
                SendOutcomeState::Unknown => assert!(result.is_err()),
                SendOutcomeState::Accepted => assert!(result.is_err()),
                SendOutcomeState::Waiting => assert!(result.is_err()),
            }
            server.await.unwrap();
        }
    }
    #[tokio::test]
    async fn send_corrected_content_updates_only_the_reviewed_revision() {
        let draft = reviewed_fixture();
        let identity = SendIdentity::for_draft(&draft);
        for (stored_revision, matching_content) in [(1, false), (2, false), (2, true)] {
            let (mxr, mut daemon) = fixture_daemon();
            let mut stored = draft.clone();
            if !matching_content {
                stored.subject = "Rejected subject".into();
            }
            stored.revision = Some(stored_revision);
            let proof = DraftSendOutcome {
                identity: identity.clone(),
                draft_id: draft.id.clone(),
                account_id: draft.account_id.clone(),
                state: SendOutcomeState::NotAccepted,
                local_message_id: None,
                provider_message_id: None,
                rfc2822_message_id: None,
                recovery: None,
            };
            let server = tokio::spawn(async move {
                let query = next_owned_call(&mut daemon).await;
                assert!(matches!(
                    query.command(),
                    Command::GetSendOutcome(ops::GetSendOutcome { .. })
                ));
                query.reply(Reply::SendOutcome {
                    outcome: Some(proof),
                });
                let get = next_owned_call(&mut daemon).await;
                assert!(matches!(
                    get.command(),
                    Command::GetDraft(ops::GetDraft { .. })
                ));
                get.reply(Reply::Draft { draft: stored });
                if stored_revision == 1 {
                    let update = next_owned_call(&mut daemon).await;
                    let Command::UpdateDraft(ops::UpdateDraft { mut draft }) =
                        update.command().clone()
                    else {
                        panic!("expected conditional update")
                    };
                    assert_eq!(draft.subject, "Corrected subject");
                    assert_eq!(draft.revision, Some(1));
                    draft.revision = Some(2);
                    update.reply(Reply::Draft { draft });
                }
                assert!(daemon.try_next_call().is_none());
            });
            let result = prepare_reviewed_send(&mxr, draft.clone(), identity.clone()).await;
            if stored_revision == 1 || matching_content {
                let (saved, operation) = result.unwrap();
                assert_eq!(saved.id, draft.id);
                assert_eq!(saved.subject, draft.subject);
                assert_eq!(saved.revision, Some(2));
                assert_eq!(operation.expected_revision, 2);
                assert_ne!(operation.operation_id, identity.operation_id);
            } else {
                assert!(result.is_err());
            }
            server.await.unwrap();
        }
    }
    fn reviewed_fixture() -> mxr_core::Draft {
        let now = chrono::Utc::now();
        mxr_core::Draft {
            revision: Some(1),
            id: DraftId::new(),
            account_id: AccountId::new(),
            from: None,
            reply_headers: None,
            intent: mxr_core::DraftIntent::New,
            to: vec![],
            cc: vec![],
            bcc: vec![],
            subject: "Corrected subject".into(),
            content: mxr_core::DraftContent::markdown("reviewed correction"),
            managed_attachments: None,
            attachments: vec![],
            inline_assets: vec![],
            inline_calendar_reply: None,
            created_at: now,
            updated_at: now,
        }
    }

    #[tokio::test]
    async fn send_recreates_missing_draft_without_reusing_rejected_operation() {
        for rejected in [false, true] {
            let draft = reviewed_fixture();
            let identity = SendIdentity::for_draft(&draft);
            let proof = rejected.then(|| DraftSendOutcome {
                identity: identity.clone(),
                draft_id: draft.id.clone(),
                account_id: draft.account_id.clone(),
                state: SendOutcomeState::NotAccepted,
                local_message_id: None,
                provider_message_id: None,
                rfc2822_message_id: None,
                recovery: None,
            });
            let (mxr, mut daemon) = fixture_daemon();
            let server = tokio::spawn(async move {
                let query = next_owned_call(&mut daemon).await;
                assert!(matches!(
                    query.command(),
                    Command::GetSendOutcome(ops::GetSendOutcome { .. })
                ));
                query.reply(Reply::SendOutcome { outcome: proof });
                let get = next_owned_call(&mut daemon).await;
                assert!(matches!(
                    get.command(),
                    Command::GetDraft(ops::GetDraft { .. })
                ));
                get.refuse("Draft missing", IpcErrorKind::NotFound);
                let save = next_owned_call(&mut daemon).await;
                let Command::SaveDraft(ops::SaveDraft { draft }) = save.command().clone() else {
                    panic!("expected draft recreation");
                };
                save.reply(Reply::Draft { draft });
                assert!(daemon.try_next_call().is_none());
            });
            let (saved, operation) = prepare_reviewed_send(&mxr, draft, identity.clone())
                .await
                .unwrap();
            assert_eq!(operation.expected_revision, saved.revision.unwrap());
            if rejected {
                assert_ne!(operation.operation_id, identity.operation_id);
                assert!(operation
                    .operation_id
                    .starts_with(&format!("{}:retry:", identity.operation_id)));
            } else {
                assert_eq!(operation, identity);
            }
            server.await.unwrap();
        }
    }

    #[tokio::test]
    async fn send_recovers_its_committed_edit_after_update_reply_loss() {
        let draft = reviewed_fixture();
        let identity = SendIdentity::for_draft(&draft);
        let (mxr, mut daemon) = fixture_daemon();
        let stored = draft.clone();
        let server = tokio::spawn(async move {
            let mut stored = stored;
            for attempt in 0..2 {
                let outcome = next_owned_call(&mut daemon).await;
                assert!(matches!(
                    outcome.command(),
                    Command::GetSendOutcome(ops::GetSendOutcome { .. })
                ));
                outcome.reply(Reply::SendOutcome { outcome: None });
                let get = next_owned_call(&mut daemon).await;
                assert!(matches!(
                    get.command(),
                    Command::GetDraft(ops::GetDraft { .. })
                ));
                get.reply(Reply::Draft {
                    draft: stored.clone(),
                });
                if attempt == 0 {
                    let update = next_owned_call(&mut daemon).await;
                    let Command::UpdateDraft(ops::UpdateDraft { mut draft }) =
                        update.command().clone()
                    else {
                        panic!("expected reviewed edit")
                    };
                    draft.revision = Some(2);
                    stored = draft;
                    update.fail(Error::Disconnected {
                        message: "connection closed after update".into(),
                    });
                }
            }
            assert!(
                daemon.try_next_call().is_none(),
                "recovery must not edit or submit again"
            );
        });
        assert!(prepare_reviewed_send(&mxr, draft.clone(), identity.clone())
            .await
            .is_err());
        let (recovered, selected) = prepare_reviewed_send(&mxr, draft.clone(), identity)
            .await
            .unwrap();
        assert_eq!(recovered.id, draft.id);
        assert_eq!(recovered.subject, draft.subject);
        assert_eq!(recovered.revision, Some(2));
        assert_eq!(selected.expected_revision, 2);
        server.await.unwrap();
    }
}
