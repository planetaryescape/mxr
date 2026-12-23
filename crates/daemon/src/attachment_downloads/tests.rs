use super::*;
use mxr_core::types::MessageBody;
use mxr_provider_fake::FakeProvider;
use mxr_store::SyncRuntimeStatusUpdate;

const TEST_LIMITS: Limits = Limits {
    batch: 500,
    gap: Duration::ZERO,
    disk_reserve_bytes: 0,
};

struct Fixture {
    state: AppState,
    fake: Arc<FakeProvider>,
    downloader: Downloader,
    account_id: AccountId,
}

impl Fixture {
    async fn synced(enabled: bool) -> Self {
        let mut config = mxr_config::MxrConfig::default();
        if enabled {
            config.general.auto_download_attachments = true;
        }
        let (state, fake) = AppState::in_memory_with_fake_config(config).await.unwrap();
        state
            .sync_engine
            .sync_account(state.default_provider().as_ref())
            .await
            .unwrap();
        let account_id = state.default_account_id();
        Self {
            state,
            fake,
            downloader: Downloader::new(TEST_LIMITS),
            account_id,
        }
    }

    async fn wanted(&self) -> Vec<mxr_store::AttachmentToDownload> {
        self.state
            .store
            .attachments_to_download(&self.account_id, &[], 10_000)
            .await
            .unwrap()
    }

    async fn finish(&mut self) {
        while self.downloader.run_pass(&self.state).await.unwrap() == Next::More {}
    }

    async fn body(&self, message_id: &MessageId) -> MessageBody {
        self.state
            .store
            .get_body(message_id)
            .await
            .unwrap()
            .unwrap()
    }
}

#[tokio::test]
async fn by_default_nothing_downloads_until_an_attachment_is_opened() {
    let mut fx = Fixture::synced(false).await;
    let before = fx.wanted().await;
    assert!(!before.is_empty());

    assert_eq!(fx.downloader.run_pass(&fx.state).await.unwrap(), Next::Idle);

    assert_eq!(fx.fake.attachment_fetch_count(), 0);
    assert_eq!(fx.wanted().await, before);
}

#[tokio::test]
async fn already_synced_mail_is_downloaded_once_and_opens_without_the_provider() {
    let mut fx = Fixture::synced(true).await;
    let wanted = fx.wanted().await;
    assert!(wanted.len() > 1);

    fx.finish().await;

    assert_eq!(fx.fake.attachment_fetch_count(), wanted.len());
    assert!(fx.wanted().await.is_empty());
    fx.fake.rate_limit_next_attachment_fetches(u32::MAX, 60);
    for item in &wanted {
        let opened =
            materialize_attachment_capped(&fx.state, &item.message_id, &item.attachment_id, None)
                .await
                .unwrap();
        let Materialized::Written { file, .. } = opened else {
            unreachable!("no cap was set");
        };
        assert_eq!(
            std::fs::read(file.path).unwrap(),
            b"fake attachment content"
        );
    }

    fx.downloader = Downloader::new(TEST_LIMITS);
    fx.finish().await;
    assert_eq!(fx.fake.attachment_fetch_count(), wanted.len());
}

#[tokio::test]
async fn a_restart_downloads_only_what_is_left() {
    let mut fx = Fixture::synced(true).await;
    let total = fx.wanted().await.len();
    fx.downloader.limits.batch = 1;
    assert_eq!(fx.downloader.run_pass(&fx.state).await.unwrap(), Next::More);
    assert_eq!(fx.wanted().await.len(), total - 1);

    fx.downloader = Downloader::new(TEST_LIMITS);
    fx.finish().await;

    assert!(fx.wanted().await.is_empty());
    assert_eq!(fx.fake.attachment_fetch_count(), total);
}

#[tokio::test]
async fn one_failing_attachment_does_not_stop_the_others_and_waits_before_a_retry() {
    let mut fx = Fixture::synced(true).await;
    let wanted = fx.wanted().await;
    let broken = &wanted[0];
    let provider_id = fx
        .body(&broken.message_id)
        .await
        .attachments
        .into_iter()
        .find(|attachment| attachment.id == broken.attachment_id)
        .unwrap()
        .provider_id;
    fx.fake.fail_attachment_fetches_of(Some(&provider_id));

    fx.finish().await;
    let left = fx.wanted().await;
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].attachment_id, broken.attachment_id);
    let fetches = fx.fake.attachment_fetch_count();
    fx.finish().await;
    assert_eq!(fx.fake.attachment_fetch_count(), fetches);

    fx.fake.fail_attachment_fetches_of(None);
    fx.downloader
        .retries
        .get_mut(&broken.attachment_id)
        .unwrap()
        .at = Instant::now();
    fx.finish().await;
    assert!(fx.wanted().await.is_empty());
    assert!(fx.downloader.retries.is_empty());
}

#[tokio::test]
async fn a_rate_limit_pauses_the_account() {
    let mut fx = Fixture::synced(true).await;
    fx.fake.rate_limit_next_attachment_fetches(1, 7200);

    fx.finish().await;
    fx.finish().await;
    assert_eq!(fx.fake.attachment_fetch_count(), 1);
    assert!(fx.downloader.retries.is_empty());
    let wait = fx.downloader.paused[&fx.account_id] - Instant::now();
    assert!(wait >= Duration::from_secs(7195));

    fx.downloader
        .paused
        .insert(fx.account_id.clone(), Instant::now());
    fx.finish().await;
    assert!(fx.wanted().await.is_empty());
}

#[tokio::test]
async fn downloads_give_way_to_a_running_sync_and_wait_out_a_failing_one() {
    let mut fx = Fixture::synced(true).await;
    let sync = fx.state.acquire_provider_operation(&fx.account_id).await;
    assert_eq!(fx.downloader.run_pass(&fx.state).await.unwrap(), Next::Busy);
    drop(sync);

    let set_failures = |count| SyncRuntimeStatusUpdate {
        consecutive_failures: Some(count),
        ..Default::default()
    };
    fx.state
        .store
        .upsert_sync_runtime_status(&fx.account_id, &set_failures(1))
        .await
        .unwrap();
    assert_eq!(fx.downloader.run_pass(&fx.state).await.unwrap(), Next::Idle);
    assert_eq!(fx.fake.attachment_fetch_count(), 0);

    fx.state
        .store
        .upsert_sync_runtime_status(&fx.account_id, &set_failures(0))
        .await
        .unwrap();
    fx.finish().await;
    assert!(fx.wanted().await.is_empty());
}

#[tokio::test]
async fn a_sync_can_start_while_an_attachment_downloads() {
    let fx = Fixture::synced(true).await;
    let (started, release) = fx.fake.pause_attachment_fetches();
    let state = Arc::new(fx.state);
    let task_state = Arc::clone(&state);
    let mut downloader = fx.downloader;
    downloader.limits.batch = 1;
    let pass = tokio::spawn(async move { downloader.run_pass(&task_state).await });
    started.notified().await;

    let sync = tokio::time::timeout(
        Duration::from_secs(5),
        state.acquire_provider_operation(&fx.account_id),
    )
    .await;
    assert!(sync.is_ok());

    release.notify_one();
    pass.await.unwrap().unwrap();
}

#[tokio::test]
async fn low_disk_space_stops_downloads_and_is_reported_once() {
    let mut fx = Fixture::synced(true).await;
    fx.downloader.limits.disk_reserve_bytes = u64::MAX;

    fx.finish().await;
    fx.finish().await;

    assert_eq!(fx.fake.attachment_fetch_count(), 0);
    let reported: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM event_log WHERE category = 'attachments'")
            .fetch_one(fx.state.store.reader())
            .await
            .unwrap();
    assert_eq!(reported, 1);

    fx.downloader.limits.disk_reserve_bytes = 0;
    fx.finish().await;
    assert!(fx.wanted().await.is_empty());
}

#[tokio::test]
async fn files_missing_from_the_cache_are_downloaded_again_after_a_restart() {
    let mut fx = Fixture::synced(true).await;
    let item = fx.wanted().await.remove(0);
    fx.finish().await;
    let path = fx.body(&item.message_id).await.attachments[0]
        .local_path
        .clone()
        .unwrap();
    std::fs::remove_file(&path).unwrap();

    fx.downloader = Downloader::new(TEST_LIMITS);
    fx.finish().await;

    let restored = fx.body(&item.message_id).await.attachments[0]
        .local_path
        .clone()
        .unwrap();
    assert!(restored.exists());
}

#[tokio::test]
async fn deleting_a_message_removes_its_downloaded_files() {
    let mut fx = Fixture::synced(true).await;
    let item = fx.wanted().await.remove(0);
    fx.finish().await;
    let files = fx.state.attachment_dir().join(item.message_id.as_str());
    assert!(files.exists());
    let provider_id = fx
        .state
        .store
        .get_provider_id(&item.message_id)
        .await
        .unwrap()
        .unwrap();

    fx.state
        .store
        .delete_messages_and_derived(&fx.account_id, &[provider_id])
        .await
        .unwrap();
    crate::message_deletion::drain_pending_forgets(&fx.state).await;

    assert!(!files.exists());
}

#[tokio::test]
async fn a_sync_that_fails_during_a_download_stops_the_rest_of_the_batch() {
    let fx = Fixture::synced(true).await;
    let (started, release) = fx.fake.pause_attachment_fetches();
    let state = Arc::new(fx.state);
    let task_state = Arc::clone(&state);
    let mut downloader = fx.downloader;
    let pass = tokio::spawn(async move { downloader.run_pass(&task_state).await });
    started.notified().await;

    state
        .store
        .upsert_sync_runtime_status(
            &fx.account_id,
            &SyncRuntimeStatusUpdate {
                consecutive_failures: Some(1),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    release.notify_one();

    let next = tokio::time::timeout(Duration::from_secs(5), pass)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(next, Next::Idle);
    assert_eq!(fx.fake.attachment_fetch_count(), 1);
}

#[tokio::test]
async fn opening_waits_for_the_only_session_and_background_downloads_still_finish() {
    let mut fx = Fixture::synced(true).await;
    fx.fake.allow_one_session();
    let item = fx.wanted().await.remove(0);
    let session = fx.state.acquire_provider_operation(&fx.account_id).await;

    {
        let open =
            materialize_attachment_capped(&fx.state, &item.message_id, &item.attachment_id, None);
        tokio::pin!(open);
        let early = tokio::time::timeout(Duration::from_millis(200), &mut open).await;
        assert!(early.is_err());
        assert_eq!(fx.fake.attachment_fetch_count(), 0);
        drop(session);
        assert!(open.await.is_ok());
    }

    fx.finish().await;
    assert!(fx.wanted().await.is_empty());
}

#[tokio::test]
async fn a_download_cancelled_while_saving_leaves_one_recorded_file() {
    let fx = Fixture::synced(true).await;
    let item = fx.wanted().await.remove(0);
    let files = fx.state.attachment_dir().join(item.message_id.as_str());
    let (entered_rx, release_tx) =
        crate::handler::pause_attachment_save(item.attachment_id.clone());

    tokio::select! {
        biased;
        entered = entered_rx => entered.unwrap(),
        _ = materialize_attachment_capped(&fx.state, &item.message_id, &item.attachment_id, None) => {
            unreachable!("materialization finished before cancellation");
        }
    }

    let before_release = fx
        .body(&item.message_id)
        .await
        .attachments
        .into_iter()
        .find(|attachment| attachment.id == item.attachment_id)
        .and_then(|attachment| attachment.local_path);
    assert!(before_release.is_none());

    release_tx.send(()).unwrap();
    let _saved = fx
        .state
        .acquire_attachment_materialization(&item.message_id, &item.attachment_id)
        .await;

    let recorded = fx
        .body(&item.message_id)
        .await
        .attachments
        .into_iter()
        .find(|attachment| attachment.id == item.attachment_id)
        .and_then(|attachment| attachment.local_path)
        .unwrap();
    let on_disk = std::fs::read_dir(&files)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect::<Vec<_>>();
    assert_eq!(on_disk, [recorded]);
}

#[tokio::test]
async fn a_message_may_leave_the_server_only_after_its_attachments_are_saved() {
    use mxr_provider_pop3::DeleteHold;

    let mut fx = Fixture::synced(true).await;
    let wanted = fx.wanted().await;
    let mut with_files = BTreeSet::new();
    for item in &wanted {
        with_files.extend(
            fx.state
                .store
                .get_provider_id(&item.message_id)
                .await
                .unwrap(),
        );
    }
    let mut asked = with_files.clone();
    asked.insert("not-in-the-mailbox".to_string());
    let hold = KeepUntilDownloaded::new(Arc::clone(&fx.state.store), fx.account_id.clone());

    assert_eq!(hold.held(&asked).await.unwrap(), with_files);
    fx.finish().await;
    assert!(hold.held(&asked).await.unwrap().is_empty());

    let item = &wanted[0];
    let removed_provider_id = fx
        .state
        .store
        .get_provider_id(&item.message_id)
        .await
        .unwrap()
        .unwrap();
    let cached_path = fx
        .body(&item.message_id)
        .await
        .attachments
        .into_iter()
        .find(|attachment| attachment.id == item.attachment_id)
        .and_then(|attachment| attachment.local_path)
        .unwrap();
    std::fs::remove_file(&cached_path).unwrap();

    assert_eq!(
        hold.held(&asked).await.unwrap(),
        BTreeSet::from([removed_provider_id])
    );
}
