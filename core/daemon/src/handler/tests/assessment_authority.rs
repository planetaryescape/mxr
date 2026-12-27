use super::*;
use crate::handler::assessments;
use crate::test_fixtures::{test_account, write_migrated_database, TestEnvelopeBuilder};
use mxr_core::{types::IndexingPowerSaving, Envelope, MessageBody, MessageDirection};
use mxr_semantic::{IndexingPace, PowerState};
use std::sync::{Arc, Mutex};
use tokio::sync::{watch, Semaphore};

struct Reconciler {
    stop: watch::Sender<bool>,
    completed: Arc<Semaphore>,
    task: tokio::task::JoinHandle<()>,
}

impl Reconciler {
    fn start(state: Arc<AppState>, token: Option<Arc<Mutex<String>>>) -> Self {
        Self::start_paced(
            state,
            token,
            IndexingPace::new(Arc::new(PowerState::default)),
        )
    }

    fn start_paced(
        state: Arc<AppState>,
        token: Option<Arc<Mutex<String>>>,
        pace: IndexingPace,
    ) -> Self {
        let (stop, shutdown) = watch::channel(false);
        let completed = Arc::new(Semaphore::new(0));
        let observed = completed.clone();
        let hook: Arc<dyn Fn() + Send + Sync> = Arc::new(move || observed.add_permits(1));
        let task = tokio::spawn(async move {
            assessments::AFTER_RECONCILE_TICK
                .scope(hook, async move {
                    if let Some(token) = token {
                        let resolve: Arc<dyn Fn() -> Option<String> + Send + Sync> =
                            Arc::new(move || Some(token.lock().unwrap().clone()));
                        assessments::RECONCILER_CONTEXT_TOKEN
                            .scope(resolve, assessments::reconciler_loop(state, pace, shutdown))
                            .await;
                    } else {
                        assessments::reconciler_loop(state, pace, shutdown).await;
                    }
                })
                .await;
        });
        Self {
            stop,
            completed,
            task,
        }
    }

    async fn tick(&self) {
        tokio::time::timeout(std::time::Duration::from_secs(10), self.completed.acquire())
            .await
            .expect("reconciler completed a real tick")
            .unwrap()
            .forget();
    }

    async fn stop(self) {
        self.stop.send(true).unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(5), self.task)
            .await
            .unwrap()
            .unwrap();
    }
}

async fn changes(state: &AppState) -> i64 {
    sqlx::query_scalar("SELECT total_changes()")
        .fetch_one(state.store.writer())
        .await
        .unwrap()
}

async fn stored_snapshot(state: &AppState) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    for sql in [
        "SELECT json_array(message_id,account_id,policy_version,input_fingerprint,input_revision,assessment_json) FROM mail_assessments ORDER BY account_id,message_id,policy_version",
        "SELECT json_array(account_id,thread_id,revision,dirty) FROM assessment_thread_inputs ORDER BY account_id,thread_id",
        "SELECT json_array(message_id,account_id,input_revision,input_fingerprint,context_token) FROM asks_projection_outbox ORDER BY message_id",
        "SELECT json_array(key,value) FROM assessment_authority ORDER BY key",
    ] {
        out.push(sqlx::query_scalar(sqlx::AssertSqlSafe(sql)).fetch_all(state.store.reader()).await.unwrap());
    }
    out
}

async fn seed(state: &AppState) -> Envelope {
    seed_account(state, test_account()).await
}

async fn seed_account(state: &AppState, account: mxr_core::Account) -> Envelope {
    state.store.insert_account(&account).await.unwrap();
    let mail = TestEnvelopeBuilder::new()
        .account_id(account.id.clone())
        .recipient_address(None, &account.email)
        .subject("Agreement")
        .build();
    state
        .store
        .upsert_envelope_with_direction(&mail, MessageDirection::Inbound)
        .await
        .unwrap();
    state
        .store
        .insert_body(&MessageBody {
            message_id: mail.id.clone(),
            text_plain: Some("Please sign the agreement.".into()),
            text_html: None,
            attachments: vec![],
            fetched_at: mail.date,
            metadata: Default::default(),
        })
        .await
        .unwrap();
    assessments::reconcile_messages(state, &account.id, std::slice::from_ref(&mail.id))
        .await
        .unwrap();
    crate::handler::arrivals::place_pending(state, &account.id)
        .await
        .unwrap();
    mail
}

async fn assert_current(state: &AppState, mails: &[Envelope]) {
    for mail in mails {
        let asks = state
            .store
            .asks_for_messages(&mail.account_id, std::slice::from_ref(&mail.id))
            .await
            .unwrap();
        assert!(asks[&mail.id]
            .units
            .iter()
            .any(|u| u.answer == mxr_core::asks::AskAnswer::AsksYou));
        assert!(state
            .store
            .dirty_assessment_threads(&mail.account_id, None)
            .await
            .unwrap()
            .is_empty());
    }
}

#[tokio::test]
async fn settled_sender_views_reuse_facets_and_only_rebuild_changed_threads() {
    let state = AppState::in_memory_with_fake_config(mxr_config::MxrConfig::default())
        .await
        .unwrap()
        .0;
    let mail = seed(&state).await;
    let mut sent = mail.clone();
    sent.id = mxr_core::MessageId::new();
    sent.thread_id = mxr_core::ThreadId::new();
    sent.provider_id = "sender-view-prior-outbound".into();
    sent.message_id_header = Some("<sender-view-prior-outbound@example.test>".into());
    sent.in_reply_to = None;
    sent.from.email = state
        .store
        .get_account(&mail.account_id)
        .await
        .unwrap()
        .unwrap()
        .email;
    sent.to = vec![mail.from.clone()];
    state
        .store
        .upsert_envelope_with_direction(&sent, MessageDirection::Outbound)
        .await
        .unwrap();
    assessments::reconcile_messages(&state, &mail.account_id, std::slice::from_ref(&mail.id))
        .await
        .unwrap();
    let read = || {
        state
            .store
            .desk_messages_in_threads(&mail.account_id, std::slice::from_ref(&mail.thread_id))
    };
    let messages = read().await.unwrap();
    let never: assessments::BeforeCommit =
        Arc::new(|| Box::pin(async { panic!("a settled view must not reclassify stored mail") }));
    assessments::BEFORE_COMMIT
        .scope(never, async {
            let senders = crate::handler::desk::Senders::load(&state, &mail.account_id, &messages)
                .await
                .unwrap();
            assert!(senders.assessments.contains_key(&mail.id));
            assert!(senders.asks.contains_key(&mail.id));
            assert!(
                senders.asks[&mail.id]
                    .answers
                    .contains(&mxr_core::asks::AskAnswer::AsksYou),
                "the initial agreement request must require an action before invalidation"
            );
            assert!(
                senders
                    .written_to
                    .contains(&mail.from.email.to_ascii_lowercase()),
                "validated sender observations must preserve prior outbound correspondence"
            );
            let candidate = state.store.place_message(&mail.id).await.unwrap().unwrap();
            let kinds = crate::handler::places::AccountKinds::load(
                &state,
                &mail.account_id,
                std::slice::from_ref(&candidate),
            )
            .await
            .unwrap();
            assert!(
                kinds.has_assessment(&candidate),
                "Now, Newsletters and Notices must also reuse settled verdicts"
            );
        })
        .await;
    state
        .store
        .insert_body(&MessageBody {
            message_id: mail.id.clone(),
            text_plain: Some("No reply needed, all sorted.".into()),
            text_html: None,
            attachments: vec![],
            fetched_at: mail.date,
            metadata: Default::default(),
        })
        .await
        .unwrap();
    let messages = read().await.unwrap();
    let senders = crate::handler::desk::Senders::load(&state, &mail.account_id, &messages)
        .await
        .unwrap();
    assert!(senders.assessments.contains_key(&mail.id));
    assert!(!senders.asks[&mail.id]
        .answers
        .contains(&mxr_core::asks::AskAnswer::AsksYou));
}

#[test]
fn unchanged_persistent_startup_and_actual_first_and_later_reconciler_ticks_are_read_only() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    temp_env::with_vars(
        [
            ("MXR_CONFIG_DIR", Some(dir.path().join("config"))),
            ("MXR_DATA_DIR", Some(dir.path().join("data"))),
            ("MXR_SOCKET_PATH", Some(dir.path().join("socket"))),
        ],
        || {
            runtime.block_on(async {
                let mut config = mxr_config::MxrConfig::default();
                config.llm.enabled = false;
                config.search.semantic.enabled = false;
                config.search.semantic.auto_download_models = false;
                config.activity.enabled = false;
                mxr_config::save_config(&config).unwrap();
                write_migrated_database(&mxr_config::data_dir().join("mxr.db")).await;
                let state = Arc::new(AppState::new().await.unwrap());
                let mail = seed(&state).await;
                let mut configured = state.config_snapshot();
                configured
                    .todo
                    .trusted_authentication_services
                    .insert(mail.account_id.as_str(), vec!["mx.example.net".into()]);
                mxr_config::save_config(&configured).unwrap();
                state.set_config_for_test(configured).await;
                assessments::reconcile_messages(
                    &state,
                    &mail.account_id,
                    std::slice::from_ref(&mail.id),
                )
                .await
                .unwrap();
                assert_current(&state, std::slice::from_ref(&mail)).await;
                let before_restart = stored_snapshot(&state).await;
                assert!(
                    before_restart[2].is_empty(),
                    "projection is already acknowledged"
                );
                state
                    .shutdown_runtime_tasks(std::time::Duration::from_secs(2))
                    .await;
                state.store.reader().close().await;
                state.store.writer().close().await;
                drop(state);
                let state = Arc::new(AppState::new().await.unwrap());
                assert_eq!(
                    stored_snapshot(&state).await,
                    before_restart,
                    "startup retains current home/asks, generations and acknowledged outbox"
                );
                assert_current(&state, std::slice::from_ref(&mail)).await;
                let before = changes(&state).await;
                let reconciler = Reconciler::start(state.clone(), None);
                reconciler.tick().await;
                assert_eq!(
                    changes(&state).await,
                    before,
                    "actual first tick performs no writer work"
                );
                reconciler.tick().await;
                assert_eq!(
                    changes(&state).await,
                    before,
                    "later unchanged tick also performs no writer work"
                );
                assert_eq!(stored_snapshot(&state).await, before_restart);
                assert_current(&state, std::slice::from_ref(&mail)).await;
                reconciler.stop().await;
                state
                    .shutdown_runtime_tasks(std::time::Duration::from_secs(2))
                    .await;
                state.store.reader().close().await;
                state.store.writer().close().await;
            });
        },
    );
}

#[tokio::test]
async fn reconciler_rescans_dirty_threads_only_after_the_input_revision_moves() {
    let state = Arc::new(
        AppState::in_memory_with_fake_config(mxr_config::MxrConfig::default())
            .await
            .unwrap()
            .0,
    );
    let mail = seed(&state).await;
    let reconciler = Reconciler::start(state.clone(), None);
    reconciler.tick().await;
    reconciler.tick().await;
    assert_current(&state, std::slice::from_ref(&mail)).await;
    sqlx::query("UPDATE assessment_thread_inputs SET dirty = 1 WHERE thread_id = ?")
        .bind(mail.thread_id.as_str())
        .execute(state.store.writer())
        .await
        .unwrap();
    reconciler.tick().await;
    assert_eq!(
        state
            .store
            .dirty_assessment_threads(&mail.account_id, None)
            .await
            .unwrap(),
        vec![mail.thread_id.clone()],
        "an unchanged input revision skips the dirty-thread scan"
    );
    sqlx::query("UPDATE assessment_inputs SET revision = revision + 1 WHERE id = 1")
        .execute(state.store.writer())
        .await
        .unwrap();
    reconciler.tick().await;
    assert_current(&state, std::slice::from_ref(&mail)).await;
    reconciler.stop().await;
}

async fn unsorted(state: &AppState) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM assessment_thread_inputs WHERE dirty = 1")
        .fetch_one(state.store.reader())
        .await
        .unwrap()
}

async fn receive(state: &AppState, account: &mxr_core::Account, subject: &str) -> Envelope {
    let mail = TestEnvelopeBuilder::new()
        .account_id(account.id.clone())
        .provider_id(subject)
        .recipient_address(None, &account.email)
        .subject(subject)
        .build();
    state
        .store
        .upsert_envelope_with_direction(&mail, MessageDirection::Inbound)
        .await
        .unwrap();
    mail
}

#[tokio::test]
async fn a_low_battery_holds_the_sorting_backlog_but_not_new_inbox_mail() {
    let state = Arc::new(
        AppState::in_memory_with_fake_config(mxr_config::MxrConfig::default())
            .await
            .unwrap()
            .0,
    );
    let account = test_account();
    state.store.insert_account(&account).await.unwrap();
    let inbox = crate::test_fixtures::test_label(&account.id, "INBOX", "INBOX");
    state.store.upsert_label(&inbox).await.unwrap();
    let mut older = Vec::new();
    for number in 0..250 {
        older.push(
            receive(&state, &account, &format!("Older {number}"))
                .await
                .id,
        );
    }
    state.store.delete_arrivals(&older).await.unwrap();
    for id in &older[..120] {
        state
            .store
            .set_message_labels(
                id,
                std::slice::from_ref(&inbox.id),
                mxr_core::EventSource::Sync,
            )
            .await
            .unwrap();
    }
    assert_eq!(unsorted(&state).await, 250);

    let power = Arc::new(Mutex::new(PowerState::Battery { percent: Some(10) }));
    let reconciler = Reconciler::start_paced(
        state.clone(),
        None,
        IndexingPace::new({
            let power = power.clone();
            Arc::new(move || *power.lock().unwrap())
        })
        .checking_every(std::time::Duration::from_millis(1)),
    );
    let saving = || *state.sorting_power_saving.lock();
    reconciler.tick().await;
    assert_eq!(unsorted(&state).await, 150);
    assert_eq!(saving(), Some(IndexingPowerSaving::Paused));

    let new_mail = receive(&state, &account, "New in the inbox").await;
    state
        .store
        .set_message_labels(
            &new_mail.id,
            std::slice::from_ref(&inbox.id),
            mxr_core::EventSource::Sync,
        )
        .await
        .unwrap();
    assert_eq!(unsorted(&state).await, 151);
    reconciler.tick().await;
    assert_eq!(unsorted(&state).await, 150);

    *power.lock().unwrap() = PowerState::Mains;
    reconciler.tick().await;
    assert_eq!(unsorted(&state).await, 0);
    assert_eq!(saving(), None);
    reconciler.stop().await;
}

#[tokio::test]
async fn settled_account_reconciles_a_sender_change_after_another_account_changes() {
    let state = Arc::new(
        AppState::in_memory_with_fake_config(mxr_config::MxrConfig::default())
            .await
            .unwrap()
            .0,
    );
    let first = seed(&state).await;
    let mut other = test_account();
    other.name = "Second".into();
    other.email = "second@example.com".into();
    let second = seed_account(&state, other).await;
    let reconciler = Reconciler::start(state.clone(), None);
    reconciler.tick().await;
    reconciler.tick().await;
    let settled = state.store.assessment_input_revision().await.unwrap();
    sqlx::query(
        "UPDATE bodies SET text_plain = 'Please sign the revised agreement.' WHERE message_id = ?",
    )
    .bind(first.id.as_str())
    .execute(state.store.writer())
    .await
    .unwrap();
    assert!(state.store.assessment_input_revision().await.unwrap() > settled);
    assert!(!state
        .store
        .assessment_changes_since(&second.account_id, settled)
        .await
        .unwrap());
    reconciler.tick().await;
    assert_current(&state, std::slice::from_ref(&first)).await;
    let mut tx = state.store.writer().begin().await.unwrap();
    sqlx::query("UPDATE assessment_inputs SET revision = revision + 1 WHERE id = 1")
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("INSERT INTO assessment_sender_inputs (account_id, email, revision) SELECT ?1, lower(?2), revision FROM assessment_inputs WHERE id = 1 ON CONFLICT(account_id, email) DO UPDATE SET revision = excluded.revision")
        .bind(second.account_id.as_str()).bind(&second.from.email).execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
    reconciler.tick().await;
    assert_current(&state, &[first, second]).await;
    reconciler.stop().await;
}

async fn stored_rows(state: &AppState, mail: &Envelope) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT json_array(policy_version, input_fingerprint, input_revision)
         FROM mail_assessments WHERE message_id = ? ORDER BY policy_version",
    )
    .bind(mail.id.as_str())
    .fetch_all(state.store.reader())
    .await
    .unwrap()
}

async fn more_from_the_sender(state: &AppState, first: &Envelope, subject: &str) -> Envelope {
    let mut mail = first.clone();
    mail.id = mxr_core::MessageId::new();
    mail.thread_id = mxr_core::ThreadId::new();
    mail.provider_id = mail.id.as_str();
    mail.message_id_header = Some(format!("<{}@example.test>", mail.id.as_str()));
    mail.subject = subject.into();
    state
        .store
        .upsert_envelope_with_direction(&mail, MessageDirection::Inbound)
        .await
        .unwrap();
    state
        .store
        .insert_body(&MessageBody {
            message_id: mail.id.clone(),
            text_plain: Some("Please sign the agreement.".into()),
            text_html: None,
            attachments: vec![],
            fetched_at: mail.date,
            metadata: Default::default(),
        })
        .await
        .unwrap();
    mail
}

async fn sender_facts(state: &AppState, mail: &Envelope) -> String {
    crate::handler::sender_context::sender_fact_digests(
        state,
        &mail.account_id,
        &[mxr_store::UnsettledSender {
            email: mail.from.email.to_ascii_lowercase(),
            revision: 7,
        }],
    )
    .await
    .unwrap()
    .remove(0)
    .2
}

#[tokio::test]
async fn new_mail_from_a_known_sender_leaves_its_other_threads_alone() {
    let state = AppState::in_memory_with_fake_config(mxr_config::MxrConfig::default())
        .await
        .unwrap()
        .0;
    let first = seed(&state).await;
    let before = stored_rows(&state, &first).await;
    assert!(!before.is_empty());

    let second = more_from_the_sender(&state, &first, "Second agreement").await;
    assert!(
        state
            .store
            .asks_for_messages(&first.account_id, std::slice::from_ref(&first.id))
            .await
            .unwrap()
            .is_empty(),
        "an unchecked sender change keeps the stored answers out of views"
    );
    assessments::reconcile_messages(&state, &first.account_id, std::slice::from_ref(&second.id))
        .await
        .unwrap();

    assert_eq!(stored_rows(&state, &first).await, before);
    assert_current(&state, &[first, second]).await;
}

#[tokio::test]
async fn the_reconciler_assesses_a_senders_threads_again_only_when_its_facts_change() {
    let state = Arc::new(
        AppState::in_memory_with_fake_config(mxr_config::MxrConfig::default())
            .await
            .unwrap()
            .0,
    );
    let first = seed(&state).await;
    let reconciler = Reconciler::start(state.clone(), None);
    reconciler.tick().await;
    reconciler.tick().await;
    let before = stored_rows(&state, &first).await;

    let mut tx = state.store.writer().begin().await.unwrap();
    sqlx::query("UPDATE assessment_inputs SET revision = revision + 1 WHERE id = 1")
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("UPDATE assessment_sender_inputs SET revision = (SELECT revision FROM assessment_inputs WHERE id = 1) WHERE account_id = ?1 AND email = lower(?2)")
        .bind(first.account_id.as_str()).bind(&first.from.email).execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
    reconciler.tick().await;
    reconciler.tick().await;
    assert_eq!(stored_rows(&state, &first).await, before);
    assert_current(&state, std::slice::from_ref(&first)).await;

    let mut sent = first.clone();
    sent.id = mxr_core::MessageId::new();
    sent.thread_id = mxr_core::ThreadId::new();
    sent.provider_id = sent.id.as_str();
    sent.message_id_header = Some("<written-to-the-sender@example.test>".into());
    sent.from.email = state
        .store
        .get_account(&first.account_id)
        .await
        .unwrap()
        .unwrap()
        .email;
    sent.to = vec![first.from.clone()];
    state
        .store
        .upsert_envelope_with_direction(&sent, MessageDirection::Outbound)
        .await
        .unwrap();
    reconciler.tick().await;
    reconciler.tick().await;
    reconciler.stop().await;

    assert_ne!(stored_rows(&state, &first).await, before);
    let home = state
        .store
        .assessments_for_messages(
            &first.account_id,
            mxr_core::assessment::CLASSIFIER_POLICY_VERSION,
            std::slice::from_ref(&first.id),
        )
        .await
        .unwrap();
    assert!(home[&first.id].facts.written_to);
    assert_current(&state, std::slice::from_ref(&first)).await;
}

#[tokio::test]
async fn a_sender_spelt_two_ways_has_its_threads_assessed_again() {
    let state = AppState::in_memory_with_fake_config(mxr_config::MxrConfig::default())
        .await
        .unwrap()
        .0;
    let first = seed(&state).await;
    state.store.refresh_contacts().await.unwrap();
    assessments::reconcile_account(&state, &first.account_id)
        .await
        .unwrap();
    let before = stored_rows(&state, &first).await;
    assert_eq!(sender_facts(&state, &first).await, "1:0:0:0");

    let mut shouted = first.clone();
    shouted.from.email = first.from.email.to_ascii_uppercase();
    let second = more_from_the_sender(&state, &shouted, "Second agreement").await;
    assert_eq!(sender_facts(&state, &first).await, "1:spellings:7");
    assessments::reconcile_messages(&state, &first.account_id, std::slice::from_ref(&second.id))
        .await
        .unwrap();
    assessments::reconcile_account(&state, &first.account_id)
        .await
        .unwrap();

    assert_ne!(stored_rows(&state, &first).await, before);
    assert_current(&state, std::slice::from_ref(&first)).await;
}

#[tokio::test]
async fn sender_facts_follow_what_the_classifier_reads() {
    let state = AppState::in_memory_with_fake_config(mxr_config::MxrConfig::default())
        .await
        .unwrap()
        .0;
    let first = seed(&state).await;
    assert_eq!(sender_facts(&state, &first).await, "1:0:0:0");

    for number in 1001..1006 {
        more_from_the_sender(&state, &first, &format!("Invoice {number}")).await;
    }
    assert_eq!(
        sender_facts(&state, &first).await,
        "1:0:0:0",
        "history is read only for a sender with a contact row"
    );
    state.store.refresh_contacts().await.unwrap();
    assert_eq!(sender_facts(&state, &first).await, "1:0:1:0");

    let mut sent = first.clone();
    sent.id = mxr_core::MessageId::new();
    sent.thread_id = mxr_core::ThreadId::new();
    sent.provider_id = sent.id.as_str();
    sent.message_id_header = Some("<facts-written-to@example.test>".into());
    sent.from.email = state
        .store
        .get_account(&first.account_id)
        .await
        .unwrap()
        .unwrap()
        .email;
    sent.to = vec![first.from.clone()];
    state
        .store
        .upsert_envelope_with_direction(&sent, MessageDirection::Outbound)
        .await
        .unwrap();
    assert_eq!(sender_facts(&state, &first).await, "1:0:1:1");
    state.store.refresh_contacts().await.unwrap();
    assert_eq!(sender_facts(&state, &first).await, "1:1:0:1");
}

#[tokio::test]
async fn a_read_sorts_a_few_new_conversations_and_leaves_a_backlog_to_the_reconciler() {
    let state = AppState::in_memory_with_fake_config(mxr_config::MxrConfig::default())
        .await
        .unwrap()
        .0;
    let account = test_account();
    state.store.insert_account(&account).await.unwrap();
    let mut mails = Vec::new();
    for number in 0..101 {
        let mail = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .provider_id(format!("unsorted-{number}"))
            .recipient_address(None, &account.email)
            .build();
        state
            .store
            .upsert_envelope_with_direction(&mail, MessageDirection::Inbound)
            .await
            .unwrap();
        mails.push(mail);
    }
    let ids: Vec<_> = mails.iter().map(|mail| mail.id.clone()).collect();
    let sorted = || async {
        let (sorted, _) = state
            .store
            .assessment_facets_for_messages(&account.id, &ids)
            .await
            .unwrap();
        sorted.len()
    };
    let backlog = mails.iter().map(|mail| mail.thread_id.clone()).collect();

    assert!(!assessments::sort_for_read(&state, &account.id, &backlog)
        .await
        .unwrap());
    assert_eq!(sorted().await, 0);

    let few = backlog.into_iter().take(100).collect();
    assert!(assessments::sort_for_read(&state, &account.id, &few)
        .await
        .unwrap());
    assert_eq!(sorted().await, 100);
}
