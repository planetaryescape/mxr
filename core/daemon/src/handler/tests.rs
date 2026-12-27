use super::*;
use async_trait::async_trait;
use chrono::TimeZone;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex as StdMutex;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum FolderCopyReanchorMode {
    Normal,
    MissingAfterArchive,
    DeferredArchiveNextPage,
    StaleSourceAfterArchive,
}

struct FolderCopyProvider {
    account_id: mxr_core::AccountId,
    reanchor_mode: FolderCopyReanchorMode,
    folders: StdMutex<Vec<String>>,
    last_synced_provider_ids: StdMutex<Vec<String>>,
    deferred_pages_remaining: StdMutex<usize>,
}

impl FolderCopyProvider {
    fn with_reanchor_mode(
        account_id: mxr_core::AccountId,
        reanchor_mode: FolderCopyReanchorMode,
    ) -> Self {
        Self {
            account_id,
            reanchor_mode,
            folders: StdMutex::new(vec!["INBOX".to_string()]),
            last_synced_provider_ids: StdMutex::new(Vec::new()),
            deferred_pages_remaining: StdMutex::new(0),
        }
    }

    fn current_provider_ids(&self) -> Vec<String> {
        self.folders
            .lock()
            .unwrap()
            .iter()
            .map(|folder| format!("{folder}:1"))
            .collect()
    }

    fn synced_messages(&self) -> Vec<mxr_core::SyncedMessage> {
        self.folders
            .lock()
            .unwrap()
            .iter()
            .map(|folder| {
                let provider_id = format!("{folder}:1");
                let message_id = mxr_core::MessageId::from_provider_id("folder-copy", &provider_id);
                let envelope = mxr_core::Envelope {
                    id: message_id.clone(),
                    account_id: self.account_id.clone(),
                    provider_id,
                    thread_id: mxr_core::ThreadId::from_provider_id("folder-copy", "thread-1"),
                    message_id_header: Some("<folder-copy@example.com>".to_string()),
                    in_reply_to: None,
                    references: vec![],
                    from: mxr_core::Address {
                        name: Some("Folder Provider".to_string()),
                        email: "folder-provider@example.com".to_string(),
                    },
                    to: vec![mxr_core::Address {
                        name: Some("Receiver".to_string()),
                        email: "receiver@example.com".to_string(),
                    }],
                    cc: vec![],
                    bcc: vec![],
                    subject: "Folder-backed message".to_string(),
                    date: chrono::Utc.timestamp_opt(1_700_000_000, 0).unwrap(),
                    flags: mxr_core::MessageFlags::READ,
                    snippet: format!("copy in {folder}"),
                    has_attachments: false,
                    size_bytes: 128,
                    unsubscribe: mxr_core::UnsubscribeMethod::None,
                    link_count: 0,
                    body_word_count: 0,
                    label_provider_ids: vec![folder.clone()],
                    keywords: std::collections::BTreeSet::new(),
                };
                let body = mxr_core::MessageBody {
                    message_id,
                    text_plain: Some(format!("body in {folder}")),
                    text_html: None,
                    attachments: vec![],
                    fetched_at: chrono::Utc::now(),
                    metadata: mxr_core::MessageMetadata::default(),
                };
                mxr_core::SyncedMessage {
                    envelope,
                    body,
                    arrival: Default::default(),
                }
            })
            .collect()
    }

    fn sync_labels_for_account(&self) -> Vec<mxr_core::Label> {
        let folders = self.folders.lock().unwrap().clone();
        ["INBOX", "Archive"]
            .into_iter()
            .map(|name| {
                let kind = if name == "INBOX" {
                    mxr_core::LabelKind::System
                } else {
                    mxr_core::LabelKind::Folder
                };
                let count = folders
                    .iter()
                    .filter(|folder| folder.eq_ignore_ascii_case(name))
                    .count() as u32;
                mxr_core::Label {
                    id: mxr_core::LabelId::from_provider_id("folder-copy", name),
                    account_id: self.account_id.clone(),
                    name: name.to_string(),
                    kind,
                    color: None,
                    provider_id: name.to_string(),
                    unread_count: 0,
                    total_count: count,
                    role: None,
                }
            })
            .collect()
    }
}

struct FailingSendProvider {
    message: &'static str,
}

struct UnsupportedServerDraftProvider;

struct FailingSyncProvider {
    account_id: mxr_core::AccountId,
    message: &'static str,
    calls: Arc<AtomicUsize>,
}

#[async_trait]
impl mxr_core::MailSendProvider for FailingSendProvider {
    fn name(&self) -> &str {
        "failing-send"
    }

    async fn send(
        &self,
        _draft: &mxr_core::Draft,
        _from: &mxr_core::Address,
        _rfc2822_message_id: &str,
    ) -> Result<mxr_core::SendReceipt, mxr_core::MxrError> {
        Err(mxr_core::MxrError::Provider(self.message.to_string()))
    }
}

#[async_trait]
impl mxr_core::MailSendProvider for UnsupportedServerDraftProvider {
    fn name(&self) -> &str {
        "unsupported-server-draft"
    }

    async fn send(
        &self,
        _draft: &mxr_core::Draft,
        _from: &mxr_core::Address,
        _rfc2822_message_id: &str,
    ) -> Result<mxr_core::SendReceipt, mxr_core::MxrError> {
        unreachable!("save_draft_to_server fallback test must not send")
    }
}

#[async_trait]
impl mxr_core::MailSyncProvider for FailingSyncProvider {
    fn name(&self) -> &str {
        "failing-sync"
    }

    fn account_id(&self) -> &mxr_core::AccountId {
        &self.account_id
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

    async fn authenticate(&mut self) -> Result<(), mxr_core::MxrError> {
        Ok(())
    }

    async fn refresh_auth(&mut self) -> Result<(), mxr_core::MxrError> {
        Ok(())
    }

    async fn sync_labels(&self) -> Result<Vec<mxr_core::Label>, mxr_core::MxrError> {
        Ok(Vec::new())
    }

    async fn sync_messages(
        &self,
        _cursor: &mxr_core::SyncCursor,
    ) -> Result<mxr_core::SyncBatch, mxr_core::MxrError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Err(mxr_core::MxrError::Provider(self.message.to_string()))
    }

    async fn fetch_attachment(
        &self,
        _provider_message_id: &str,
        _provider_attachment_id: &str,
    ) -> Result<Vec<u8>, mxr_core::MxrError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Err(mxr_core::MxrError::Provider(self.message.to_string()))
    }

    async fn apply_mutation(
        &self,
        _mutation_id: &str,
        _mutation: &mxr_core::Mutation,
    ) -> Result<(), mxr_core::MxrError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Err(mxr_core::MxrError::Provider(self.message.to_string()))
    }
}

#[async_trait]
impl mxr_core::MailSyncProvider for FolderCopyProvider {
    fn name(&self) -> &str {
        "folder-copy"
    }

    fn account_id(&self) -> &mxr_core::AccountId {
        &self.account_id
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

    async fn authenticate(&mut self) -> Result<(), mxr_core::MxrError> {
        Ok(())
    }

    async fn refresh_auth(&mut self) -> Result<(), mxr_core::MxrError> {
        Ok(())
    }

    async fn sync_labels(&self) -> Result<Vec<mxr_core::Label>, mxr_core::MxrError> {
        Ok(self.sync_labels_for_account())
    }

    async fn sync_messages(
        &self,
        _cursor: &mxr_core::SyncCursor,
    ) -> Result<mxr_core::SyncBatch, mxr_core::MxrError> {
        {
            let mut deferred = self.deferred_pages_remaining.lock().unwrap();
            if *deferred > 0 {
                *deferred -= 1;
                return Ok(mxr_core::SyncBatch {
                    upserted: vec![],
                    deleted_provider_ids: vec![],
                    label_changes: vec![],
                    flag_updates: vec![],
                    next_cursor: mxr_core::SyncCursor::from_bytes(b"page-1".to_vec()),
                    has_more: self.reanchor_mode == FolderCopyReanchorMode::DeferredArchiveNextPage,
                    threads_changed: vec![],
                    remaining_estimate: None,
                });
            }
        }
        let current_provider_ids = self.current_provider_ids();
        let mut last_synced = self.last_synced_provider_ids.lock().unwrap();
        let deleted_provider_ids = last_synced
            .iter()
            .filter(|provider_id| !current_provider_ids.contains(provider_id))
            .cloned()
            .collect();
        *last_synced = current_provider_ids;

        Ok(mxr_core::SyncBatch {
            upserted: self.synced_messages(),
            deleted_provider_ids,
            label_changes: vec![],
            flag_updates: vec![],
            next_cursor: mxr_core::SyncCursor::empty(),
            has_more: false,
            threads_changed: vec![],
            remaining_estimate: None,
        })
    }

    async fn fetch_attachment(
        &self,
        _provider_message_id: &str,
        _provider_attachment_id: &str,
    ) -> Result<Vec<u8>, mxr_core::MxrError> {
        Ok(vec![])
    }

    async fn apply_mutation(
        &self,
        _mutation_id: &str,
        mutation: &mxr_core::Mutation,
    ) -> Result<(), mxr_core::MxrError> {
        let (provider_message_id, add, remove): (&str, &[String], &[String]) = match mutation {
            mxr_core::Mutation::ModifyLabels {
                provider_message_id,
                add,
                remove,
            } => (
                provider_message_id.as_str(),
                add.as_slice(),
                remove.as_slice(),
            ),
            _ => return Ok(()),
        };

        let source_folder = provider_message_id
            .rsplit_once(':')
            .map_or_else(|| "INBOX".to_string(), |(folder, _)| folder.to_string());
        let mut folders = self.folders.lock().unwrap();

        let added_folders: Vec<String> = add
            .iter()
            .filter(|label| {
                !matches!(
                    label.to_ascii_uppercase().as_str(),
                    "READ" | "SEEN" | "STARRED" | "FLAGGED" | "DRAFT" | "DRAFTS" | "ANSWERED"
                )
            })
            .cloned()
            .collect();
        let removed_folders: Vec<String> = remove
            .iter()
            .filter(|label| {
                !matches!(
                    label.to_ascii_uppercase().as_str(),
                    "READ" | "SEEN" | "STARRED" | "FLAGGED" | "DRAFT" | "DRAFTS" | "ANSWERED"
                )
            })
            .cloned()
            .collect();

        if removed_folders
            .iter()
            .any(|folder| folder.eq_ignore_ascii_case("INBOX"))
            && added_folders.is_empty()
        {
            if self.reanchor_mode == FolderCopyReanchorMode::MissingAfterArchive {
                folders.clear();
                return Ok(());
            }

            if matches!(
                self.reanchor_mode,
                FolderCopyReanchorMode::DeferredArchiveNextPage
                    | FolderCopyReanchorMode::StaleSourceAfterArchive
            ) {
                *self.deferred_pages_remaining.lock().unwrap() = 1;
            }

            folders.retain(|folder| !folder.eq_ignore_ascii_case("INBOX"));
            if !folders
                .iter()
                .any(|folder| folder.eq_ignore_ascii_case("Archive"))
            {
                folders.push("Archive".to_string());
            }
            return Ok(());
        }

        if added_folders
            .iter()
            .any(|folder| folder.eq_ignore_ascii_case("INBOX"))
            && folders
                .iter()
                .all(|folder| !folder.eq_ignore_ascii_case("INBOX"))
            && folders
                .iter()
                .any(|folder| folder.eq_ignore_ascii_case("Archive"))
            && removed_folders.is_empty()
        {
            folders.clear();
            folders.push("INBOX".to_string());
            return Ok(());
        }

        folders.retain(|folder| {
            !removed_folders
                .iter()
                .any(|removed| removed.eq_ignore_ascii_case(folder))
        });

        for folder in added_folders {
            if !folders
                .iter()
                .any(|existing| existing.eq_ignore_ascii_case(&folder))
            {
                folders.push(folder);
            }
        }

        if folders.is_empty() {
            folders.push(source_folder);
        }

        Ok(())
    }
}

async fn folder_copy_state() -> Arc<AppState> {
    folder_copy_state_with_mode(FolderCopyReanchorMode::Normal).await
}

async fn folder_copy_state_with_mode(reanchor_mode: FolderCopyReanchorMode) -> Arc<AppState> {
    let account_id = mxr_core::AccountId::from_provider_id("imap", "folder-copy@example.com");
    let account = mxr_core::Account {
        id: account_id.clone(),
        name: "Folder Copy".to_string(),
        email: "folder-copy@example.com".to_string(),
        sync_backend: Some(mxr_core::BackendRef {
            provider_kind: mxr_core::ProviderKind::Imap,
            config_key: "folder-copy".to_string(),
        }),
        send_backend: None,
        enabled: true,
    };
    let provider = Arc::new(FolderCopyProvider::with_reanchor_mode(
        account_id,
        reanchor_mode,
    ));
    let provider: Arc<dyn mxr_core::MailSyncProvider> = provider;
    Arc::new(
        AppState::in_memory_with_sync_provider(account, provider, None)
            .await
            .unwrap(),
    )
}

async fn insert_request_invite_body(state: &AppState) -> mxr_core::MessageId {
    let account_id = state.default_account_id_opt().unwrap();
    let envelope = crate::test_fixtures::TestEnvelopeBuilder::new()
        .account_id(account_id)
        .provider_id("calendar-request-1")
        .subject("Planning session")
        .sender_address("Organizer", "organizer@example.com")
        .recipient_address(Some("User"), "user@example.com")
        .has_attachments(true)
        .build();
    let message_id = envelope.id.clone();
    state.store.upsert_envelope(&envelope).await.unwrap();
    state
        .store
        .insert_body(&mxr_core::types::MessageBody {
            message_id: message_id.clone(),
            text_plain: Some("Planning session invite".into()),
            text_html: None,
            attachments: Vec::new(),
            fetched_at: chrono::Utc::now(),
            metadata: mxr_core::types::MessageMetadata {
                calendar: Some(mxr_core::types::CalendarMetadata {
                    method: Some("REQUEST".into()),
                    summary: Some("Planning session".into()),
                    uid: Some("planning-uid@example.com".into()),
                    sequence: Some(3),
                    organizer: Some(mxr_core::types::CalendarPerson {
                        email: "organizer@example.com".into(),
                        name: Some("Organizer".into()),
                        uri: Some("mailto:organizer@example.com".into()),
                    }),
                    attendees: vec![mxr_core::types::CalendarAttendee {
                        email: "user@example.com".into(),
                        name: Some("User".into()),
                        uri: Some("mailto:user@example.com".into()),
                        partstat: Some("NEEDS-ACTION".into()),
                        role: Some("REQ-PARTICIPANT".into()),
                        rsvp: Some(true),
                    }],
                    ..Default::default()
                }),
                ..Default::default()
            },
        })
        .await
        .unwrap();
    message_id
}

async fn sync_and_get_first_id(state: &Arc<AppState>) -> mxr_core::MessageId {
    state
        .sync_engine
        .sync_account(state.default_provider().as_ref())
        .await
        .unwrap();

    let msg = IpcMessage {
        expected_workspace: None,
        id: 100,
        source: ::mxr_protocol::ClientKind::default(),
        payload: IpcPayload::Request(Request::ListEnvelopes {
            label_id: None,
            account_id: None,
            limit: 1,
            offset: 0,
            label_role: None,
        }),
    };
    let resp = handle_request(state, &msg).await;
    match resp.payload {
        IpcPayload::Response(Response::Ok {
            data: ResponseData::Envelopes { envelopes },
        }) => {
            assert_eq!(envelopes.len(), 1);
            envelopes[0].id.clone()
        }
        other => panic!("Expected Envelopes, got {other:?}"),
    }
}

fn assert_mutation_succeeded(payload: IpcPayload) -> MutationResultData {
    match payload {
        IpcPayload::Response(Response::Ok {
            data: ResponseData::MutationResult { result },
        }) => {
            assert!(
                result.succeeded > 0,
                "expected mutation success: {result:?}"
            );
            result
        }
        other => panic!("Expected MutationResult success, got {other:?}"),
    }
}

async fn add_failing_sync_account(
    state: &AppState,
    calls: Arc<AtomicUsize>,
) -> (mxr_core::AccountId, mxr_core::MessageId) {
    let account_id = mxr_core::AccountId::from_provider_id("imap", "hello@bhekani.com");
    let account = mxr_core::Account {
        id: account_id.clone(),
        name: "consulting".to_string(),
        email: "hello@bhekani.com".to_string(),
        sync_backend: Some(mxr_core::BackendRef {
            provider_kind: mxr_core::ProviderKind::Imap,
            config_key: "consulting".to_string(),
        }),
        send_backend: None,
        enabled: true,
    };
    state.store.insert_account(&account).await.unwrap();
    state.add_sync_provider_for_test(Arc::new(FailingSyncProvider {
        account_id: account_id.clone(),
        message: "Keyring error: Failed to read password from keychain",
        calls,
    }));

    let envelope = crate::test_fixtures::TestEnvelopeBuilder::new()
        .account_id(account_id.clone())
        .provider_id("bad-provider-id")
        .subject("bad account message")
        .build();
    let message_id = envelope.id.clone();
    state.store.upsert_envelope(&envelope).await.unwrap();
    (account_id, message_id)
}

fn tiny_png_bytes() -> Vec<u8> {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD
            .decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO9xw1QAAAAASUVORK5CYII=")
            .expect("valid 1x1 png")
}

#[test]
fn classify_request_pins_previously_broken_reads() {
    let reads: &[Request] = &[
        Request::ListInvites {
            account_id: None,
            limit: 50,
        },
        Request::ListEventCategories,
        Request::CountActivity {
            filter: ActivityFilter::default(),
        },
        Request::ActivityStats {
            since: 0,
            until: 0,
            group_by: ActivityStatGroupBy::Action,
        },
        Request::ListSavedActivityFilters,
        Request::GetNotificationChimes,
        Request::ResolveTime {
            input: "fri 3".into(),
            now: None,
            time_zone: None,
        },
    ];
    for req in reads {
        assert_eq!(
            classify_request(req),
            RequestClass::Read,
            "{} should be Read",
            request_kind(req)
        );
        assert!(request_is_read_only(req), "{} read-only", request_kind(req));
    }
}

#[test]
fn classify_request_keeps_send_and_destructive_gates() {
    let send = Request::SendStoredDraft {
        managed_attachments_reviewed: true,
        send_identity: Some(mxr_core::SendIdentity::for_revision(
            &mxr_core::DraftId::new(),
            1,
        )),
        draft_id: mxr_core::DraftId::new(),
        override_safety_token: None,
    };
    assert_eq!(classify_request(&send), RequestClass::Send);
    assert!(request_requires_send_capability(&send));
    assert!(!request_is_read_only(&send));

    let destructive: &[Request] = &[
        Request::mutation(MutationCommand::Trash {
            message_ids: vec![mxr_core::MessageId::new()],
        }),
        Request::Unsubscribe {
            message_id: mxr_core::MessageId::new(),
        },
    ];
    for req in destructive {
        assert!(
            request_requires_destructive_capability(req),
            "{} destructive",
            request_kind(req)
        );
        assert!(!request_is_read_only(req), "{} not read", request_kind(req));
    }

    assert!(request_is_read_only(&Request::GetReadingEdition {
        account_id: None,
        mark_visit: false,
    }));
    let visit = Request::GetReadingEdition {
        account_id: None,
        mark_visit: true,
    };
    assert_eq!(classify_request(&visit), RequestClass::Mutate);
    assert!(!request_is_read_only(&visit));

    assert!(!request_is_read_only(&Request::GetHtmlImageAssets {
        message_id: mxr_core::MessageId::new(),
        allow_remote: true,
    }));

    let del = Request::DeleteDraft {
        expected_revision: Some(1),
        draft_id: mxr_core::DraftId::new(),
    };
    assert!(request_is_draft_only(&del));
    assert!(!request_is_read_only(&del));
    assert!(!request_requires_send_capability(&del));
}

#[test]
fn rules_form_exact_word_matches_whole_word_only() {
    let condition = parse_rule_condition_string("+invoice").unwrap();
    let Conditions::Field(FieldCondition::BodyContains { pattern }) = condition else {
        panic!("expected a BodyContains condition for +invoice");
    };
    assert!(pattern.matches("Your invoice is ready"));
    assert!(!pattern.matches("Your invoices are ready"));

    let shown = conditions_to_query(&Conditions::Field(FieldCondition::BodyContains {
        pattern: StringMatch::whole_word("invoice"),
    }))
    .unwrap();
    assert_eq!(shown, "+invoice", "a saved +word rule should show as +word");

    let cpp = parse_rule_condition_string("+c++").unwrap();
    let Conditions::Field(FieldCondition::BodyContains { pattern }) = cpp else {
        panic!("expected a BodyContains condition for +c++");
    };
    assert!(pattern.matches("I write c++ daily"));
    assert!(!pattern.matches("I write cxx daily"));
}

#[test]
fn rules_form_maps_link_filters_to_link_density() {
    use mxr_rules::LinkDensityMatch;

    for (query, expected) in [
        ("has:link", LinkDensityMatch::Any),
        ("has:link-heavy", LinkDensityMatch::Heavy),
        ("has:link-none", LinkDensityMatch::None),
    ] {
        match parse_rule_condition_string(query) {
            Ok(Conditions::Field(FieldCondition::LinkDensity { match_kind })) => {
                assert_eq!(match_kind, expected, "wrong density for {query}");
            }
            other => panic!("expected a LinkDensity condition for {query}, got {other:?}"),
        }
    }

    assert!(
        parse_rule_condition_string("has:calendar").is_err(),
        "has:calendar has no rule-engine equivalent and must be rejected"
    );
}

#[test]
fn rules_form_cc_condition_roundtrip_and_boolean_combinations() {
    let parsed = parse_rule_condition_string("cc:mention@noreply.github.com").unwrap();
    let Conditions::Field(FieldCondition::Cc { ref pattern }) = parsed else {
        panic!("expected a Cc condition, got {parsed:?}");
    };
    assert!(pattern.matches("mention@noreply.github.com"));
    assert!(!pattern.matches("assign@noreply.github.com"));
    assert_eq!(
        conditions_to_query(&parsed).unwrap(),
        "cc:mention@noreply.github.com"
    );

    let compound = parse_rule_condition_string(
        "from:notifications@github.com NOT (cc:mention@noreply.github.com OR cc:assign@noreply.github.com)",
    )
    .unwrap();
    let rendered = conditions_to_query(&compound).unwrap();
    assert_eq!(
        rendered,
        "(from:notifications@github.com) AND (NOT ((cc:mention@noreply.github.com) OR (cc:assign@noreply.github.com)))"
    );
    let reparsed = parse_rule_condition_string(&rendered).unwrap();
    assert_eq!(
        serde_json::to_value(&reparsed).unwrap(),
        serde_json::to_value(&compound).unwrap()
    );

    assert!(
        parse_rule_condition_string("bcc:hidden@example.com").is_err(),
        "bcc: must remain rejected in rules form"
    );
}

mod account_scope;
mod alert_todos;
mod approved_send_recovery;
mod archive_recovery;
mod arrivals;
mod ask_assessments;
mod ask_deadlines;
mod asks_delivery;
mod asks_llm;
mod assessment_authority;
mod assistant;
mod assistant_models;
mod backfill_on_demand;
mod body_and_invites;
mod bulk_groups;
mod categories;
mod category_rules;
mod classify_eval;
mod classify_eval_diagnostics;
mod classify_eval_floor;
mod classify_eval_full;
mod codes;
mod commitment_dates;
mod commitments_authority;
mod compose_assist;
mod compose_eval;
mod deferral;
mod deliveries;
mod desk;
mod desk_done;
mod draft_attachment_resources;
mod draft_auto_sync;
mod draft_revisions;
mod folder_queue;
mod forwarding;
mod freshness;
mod html_drafts;
mod jmap_archive;
mod legacy_transport;
mod llm_routes;
mod messages;
mod mode_bench;
mod mode_cache;
mod modes;
mod mutations_and_delivery;
mod now;
mod one_waiting;
mod opaque_labels;
mod owed;
mod owned_addresses;
mod places;
mod platform_and_export;
mod projection_diagnostics;
mod provider_push;
mod reading;
mod record_subscriptions;
mod records;
mod reply_semantics;
mod routing_and_search;
mod safety_config;
mod search_fallback;
mod selection_jobs;
mod send_outcomes;
mod sent_assessments;
mod stars;
mod store_compaction;
mod system_mailboxes;
mod thread_gists;
mod thread_previews;
mod thread_window;
mod todo;
mod two_homes;
mod undo_claims;
mod undo_model;
mod undo_preview;
mod unsubscribe_plan;
mod updates;

#[tokio::test]
async fn dispatch_future_stays_well_inside_a_worker_stack() {
    let state = Arc::new(AppState::in_memory().await.unwrap());
    let msg = IpcMessage {
        expected_workspace: None,
        id: 1,
        source: ::mxr_protocol::ClientKind::default(),
        payload: IpcPayload::Request(Request::GetStatus),
    };
    let future = handle_request(&state, &msg);
    let size = std::mem::size_of_val(&future);
    eprintln!("handle_request future: {size} bytes");
    assert!(size < 256 * 1024, "handle_request future is {size} bytes");
    drop(future);
}

#[tokio::test]
async fn reconciled_message_matches_case_and_angle_bracket_variants() {
    let state = Arc::new(AppState::in_memory().await.unwrap());
    let account = mxr_core::Account {
        id: mxr_core::AccountId::new(),
        name: "Test".into(),
        email: "me@example.com".into(),
        sync_backend: Some(mxr_core::BackendRef {
            provider_kind: mxr_core::ProviderKind::Imap,
            config_key: "test".to_string(),
        }),
        send_backend: None,
        enabled: true,
    };
    state.store.insert_account(&account).await.unwrap();

    let date = chrono::Utc.timestamp_opt(1_700_000_000, 0).unwrap();
    let original = mxr_core::Envelope {
        id: mxr_core::MessageId::new(),
        account_id: account.id.clone(),
        provider_id: "INBOX:1".into(),
        thread_id: mxr_core::ThreadId::new(),
        message_id_header: Some(" <Reconcile.Msg@Example.COM> ".into()),
        in_reply_to: None,
        references: vec![],
        from: mxr_core::Address {
            name: Some("Alice".into()),
            email: "alice@example.com".into(),
        },
        to: vec![mxr_core::Address {
            name: None,
            email: account.email.clone(),
        }],
        cc: vec![],
        bcc: vec![],
        subject: "Reconcile me".into(),
        date,
        flags: mxr_core::MessageFlags::READ,
        snippet: "body".into(),
        has_attachments: false,
        size_bytes: 256,
        unsubscribe: mxr_core::UnsubscribeMethod::None,
        link_count: 0,
        body_word_count: 0,
        label_provider_ids: vec!["INBOX".into()],
        keywords: std::collections::BTreeSet::new(),
    };
    state.store.upsert_envelope(&original).await.unwrap();

    let mut moved = original.clone();
    moved.id = mxr_core::MessageId::new();
    moved.provider_id = "Archive:9".into();
    moved.message_id_header = Some("reconcile.msg@example.com".into());
    moved.label_provider_ids = vec!["Archive".into()];
    state.store.upsert_envelope(&moved).await.unwrap();

    let reconciled = find_reconciled_message_id(&state, &original, &original.id)
        .await
        .unwrap();
    assert_eq!(reconciled, moved.id);
}

mod feature_gate;
mod rule_actions;
mod rule_treatment;
mod rule_trust;

mod asks_task_identity;
mod bill_identity;
mod promise_currencies;
mod promise_lifecycle;
mod promise_ordering;
mod promise_projection;
mod promise_recipients;
mod promise_timing;
