use async_trait::async_trait;
use criterion::{criterion_group, criterion_main, Criterion, Throughput};
use mxr_core::id::AccountId;
use mxr_core::types::{Account, AccountAddressLookup, BackendRef, ProviderKind, SyncCursor};
use mxr_provider_fake::FakeProvider;
use mxr_provider_imap::config::ImapConfig;
use mxr_provider_imap::session::{ImapSession, ImapSessionFactory};
use mxr_provider_imap::types::{
    FetchedMessage, FolderInfo, ImapCapabilities, MailboxInfo, NamespaceInfo, QresyncInfo,
};
use mxr_provider_imap::ImapProvider;
use mxr_search::{SearchIndex, SearchServiceHandle};
use mxr_store::Store;
use mxr_sync::SyncEngine;
use std::collections::HashMap;
use std::hint::black_box;
use std::sync::Arc;

fn bench_sync_overlap(c: &mut Criterion) {
    let runtime = tokio::runtime::Runtime::new().expect("tokio runtime");

    c.bench_function("sync_fake_multi_account_overlap", |b| {
        let (engine, provider_a, provider_b) = runtime.block_on(async {
            let store = Arc::new(Store::in_memory().await.expect("store"));
            let (search, _search_worker) =
                SearchServiceHandle::start(SearchIndex::in_memory().expect("search"));
            let engine = SyncEngine::new(store.clone(), search);

            let account_a = AccountId::new();
            let account_b = AccountId::new();
            for account in [
                Account {
                    id: account_a.clone(),
                    name: "Bench A".into(),
                    email: "bench-a@example.com".into(),
                    sync_backend: Some(BackendRef {
                        provider_kind: ProviderKind::Fake,
                        config_key: "bench-a".into(),
                    }),
                    send_backend: None,
                    enabled: true,
                },
                Account {
                    id: account_b.clone(),
                    name: "Bench B".into(),
                    email: "bench-b@example.com".into(),
                    sync_backend: Some(BackendRef {
                        provider_kind: ProviderKind::Fake,
                        config_key: "bench-b".into(),
                    }),
                    send_backend: None,
                    enabled: true,
                },
            ] {
                store
                    .insert_account(&account)
                    .await
                    .expect("insert account");
            }

            (
                engine,
                FakeProvider::new(account_a),
                FakeProvider::new(account_b),
            )
        });

        b.iter(|| {
            runtime.block_on(async {
                let (left, right) = tokio::join!(
                    engine.sync_account(black_box(&provider_a)),
                    engine.sync_account(black_box(&provider_b))
                );
                black_box(left.expect("sync account a"));
                black_box(right.expect("sync account b"));
            });
        });
    });

    c.bench_function("imap_initial_sync_multi_folder_fixture", |b| {
        let provider = bench_imap_provider();
        b.iter(|| {
            runtime.block_on(async {
                let batch = mxr_core::MailSyncProvider::sync_messages(
                    black_box(&provider),
                    &SyncCursor::empty(),
                )
                .await
                .expect("imap initial sync");
                black_box(batch.upserted.len());
            });
        });
    });
}

/// Initial-sync throughput for the demo dataset: the real `SyncEngine`
/// against a file-backed store, driven page by page the way the daemon's
/// sync loop drives it. Reports messages/second.
///
/// This is the engine half of `mxr demo` seeding only. The daemon also
/// runs a post-sync fan-out (rules, deliveries, analytics repair) per page
/// that competes with the next page for the single SQLite writer, and that
/// is not represented here — a real seed is slower than this number.
///
/// `MXR_BENCH_SEED_MESSAGES` sizes the dataset (default 2,000). The page
/// size is pinned below rather than taken from the provider default, so
/// the default run still crosses several pages.
/// Pages per sync call in the bench. Small enough that the default
/// 2,000-message run still exercises the paging path end to end.
const BENCH_PAGE_SIZE: usize = 500;

fn bench_demo_seed(c: &mut Criterion) {
    let runtime = tokio::runtime::Runtime::new().expect("tokio runtime");
    let messages: usize = std::env::var("MXR_BENCH_SEED_MESSAGES")
        .ok()
        .and_then(|value| value.trim().parse::<usize>().ok())
        .unwrap_or(2_000)
        .clamp(1, mxr_provider_fake::fixtures::MAX_DEMO_MESSAGE_COUNT);

    let mut group = c.benchmark_group("demo_seed");
    group.sample_size(10);
    group.throughput(Throughput::Elements(messages as u64));
    group.bench_function(format!("initial_sync_{messages}_messages"), |b| {
        b.iter_custom(|iterations| {
            let mut elapsed = std::time::Duration::ZERO;
            for _ in 0..iterations {
                let db_dir = tempfile::tempdir().expect("temp dir");
                let (engine, provider, _search_worker) = runtime.block_on(async {
                    let store = Arc::new(
                        Store::new(&db_dir.path().join("bench.db"))
                            .await
                            .expect("store"),
                    );
                    let (search, search_worker) =
                        SearchServiceHandle::start(SearchIndex::in_memory().expect("search"));
                    let account_id = AccountId::new();
                    store
                        .insert_account(&Account {
                            id: account_id.clone(),
                            name: "Bench Demo".into(),
                            email: "alex@demo.mxr.local".into(),
                            sync_backend: Some(BackendRef {
                                provider_kind: ProviderKind::Fake,
                                config_key: "bench-demo".into(),
                            }),
                            send_backend: None,
                            enabled: true,
                        })
                        .await
                        .expect("insert account");
                    let engine = SyncEngine::with_address_lookup(
                        store,
                        search,
                        Arc::new(BenchAddressLookup {
                            account_id: account_id.clone(),
                            email: "alex@demo.mxr.local".to_string(),
                        }),
                    );
                    let provider = FakeProvider::with_demo_dataset(account_id, messages)
                        .with_page_size(BENCH_PAGE_SIZE);
                    (engine, provider, search_worker)
                });

                let started_at = std::time::Instant::now();
                runtime.block_on(async {
                    loop {
                        let outcome = engine
                            .sync_account_with_outcome(&provider)
                            .await
                            .expect("sync page");
                        if !outcome.has_more {
                            break;
                        }
                    }
                });
                elapsed += started_at.elapsed();
            }
            elapsed
        });
    });
    group.finish();
}

struct BenchAddressLookup {
    account_id: AccountId,
    email: String,
}

impl AccountAddressLookup for BenchAddressLookup {
    fn is_account_address(&self, account_id: &AccountId, email: &str) -> bool {
        *account_id == self.account_id && email.eq_ignore_ascii_case(&self.email)
    }

    fn is_loaded(&self) -> bool {
        true
    }
}

fn bench_imap_provider() -> ImapProvider {
    let factory = BenchImapSessionFactory {
        mailboxes: vec![
            ("INBOX".to_string(), bench_folder_messages("inbox", 32)),
            (
                "Projects".to_string(),
                bench_folder_messages("projects", 32),
            ),
            ("Archive".to_string(), bench_folder_messages("archive", 32)),
            (
                "Receipts".to_string(),
                bench_folder_messages("receipts", 32),
            ),
        ],
    };

    ImapProvider::with_session_factory(
        AccountId::new(),
        ImapConfig::new(
            "bench.local".into(),
            993,
            "bench".into(),
            "bench".into(),
            false,
            true,
        ),
        Box::new(factory),
    )
}

fn bench_folder_messages(mailbox: &str, count: u32) -> Vec<FetchedMessage> {
    (1..=count)
        .map(|uid| {
            let subject = format!("{mailbox} subject {uid}");
            let raw = format!(
                "From: bench@example.com\r\nTo: me@example.com\r\nSubject: {subject}\r\nDate: Mon, 1 Jan 2024 12:00:00 +0000\r\nMessage-ID: <{mailbox}-{uid}@bench>\r\nContent-Type: text/plain\r\n\r\nBody {uid} for {mailbox}"
            );
            FetchedMessage {
                uid,
                flags: vec!["\\Seen".to_string()],
                envelope: None,
                body: Some(raw.into_bytes()),
                header: None,
                size: Some(1024),
                internal_date: None,
                gmail_labels: vec![],
                gmail_msg_id: None,
                gmail_thread_id: None,
            }
        })
        .collect()
}

#[derive(Clone)]
struct BenchImapSessionFactory {
    mailboxes: Vec<(String, Vec<FetchedMessage>)>,
}

#[async_trait]
impl ImapSessionFactory for BenchImapSessionFactory {
    async fn create_session(&self) -> mxr_provider_imap::session::Result<Box<dyn ImapSession>> {
        Ok(Box::new(BenchImapSession {
            selected_mailbox: None,
            mailboxes: self
                .mailboxes
                .iter()
                .cloned()
                .collect::<HashMap<String, Vec<FetchedMessage>>>(),
        }))
    }
}

struct BenchImapSession {
    selected_mailbox: Option<String>,
    mailboxes: HashMap<String, Vec<FetchedMessage>>,
}

#[async_trait]
impl ImapSession for BenchImapSession {
    async fn capabilities(&mut self) -> mxr_provider_imap::session::Result<ImapCapabilities> {
        Ok(ImapCapabilities::default())
    }

    async fn enable(&mut self, _capabilities: &[&str]) -> mxr_provider_imap::session::Result<()> {
        Ok(())
    }

    async fn namespace(&mut self) -> mxr_provider_imap::session::Result<Option<NamespaceInfo>> {
        Ok(None)
    }

    async fn select(&mut self, mailbox: &str) -> mxr_provider_imap::session::Result<MailboxInfo> {
        self.selected_mailbox = Some(mailbox.to_string());
        let exists = self.mailboxes.get(mailbox).map_or(0, std::vec::Vec::len) as u32;
        Ok(MailboxInfo {
            uid_validity: 1,
            uid_next: exists + 1,
            exists,
            highest_modseq: None,
        })
    }

    async fn select_qresync(
        &mut self,
        mailbox: &str,
        _uid_validity: u32,
        _highest_modseq: u64,
        _known_uids: &str,
    ) -> mxr_provider_imap::session::Result<QresyncInfo> {
        let mailbox_info = self.select(mailbox).await?;
        Ok(QresyncInfo {
            mailbox: mailbox_info,
            vanished: Vec::new(),
            changed: Vec::new(),
        })
    }

    async fn uid_fetch(
        &mut self,
        _uid_set: &str,
        _query: &str,
    ) -> mxr_provider_imap::session::Result<Vec<FetchedMessage>> {
        let mailbox = self
            .selected_mailbox
            .as_deref()
            .unwrap_or("INBOX")
            .to_string();
        Ok(self.mailboxes.get(&mailbox).cloned().unwrap_or_default())
    }

    async fn uid_search(&mut self, _query: &str) -> mxr_provider_imap::session::Result<Vec<u32>> {
        Ok(Vec::new())
    }

    async fn uid_store(
        &mut self,
        _uid_set: &str,
        _flags: &str,
    ) -> mxr_provider_imap::session::Result<()> {
        Ok(())
    }

    async fn uid_store_gmail_labels(
        &mut self,
        _uid_set: &str,
        _op: mxr_provider_imap::session::GmailLabelStoreOp,
        _labels: &[mxr_provider_imap::session::GmailLabelToken],
    ) -> mxr_provider_imap::session::Result<()> {
        Ok(())
    }

    async fn uid_copy(
        &mut self,
        _uid_set: &str,
        _mailbox: &str,
    ) -> mxr_provider_imap::session::Result<()> {
        Ok(())
    }

    async fn uid_move(
        &mut self,
        _uid_set: &str,
        _mailbox: &str,
    ) -> mxr_provider_imap::session::Result<()> {
        Ok(())
    }

    async fn uid_append(
        &mut self,
        _mailbox: &str,
        _flags: &[&str],
        _body: &[u8],
    ) -> mxr_provider_imap::session::Result<Option<u32>> {
        Ok(None)
    }

    async fn uid_expunge(&mut self, _uid_set: &str) -> mxr_provider_imap::session::Result<()> {
        Ok(())
    }

    async fn expunge(&mut self) -> mxr_provider_imap::session::Result<()> {
        Ok(())
    }

    async fn list_folders(&mut self) -> mxr_provider_imap::session::Result<Vec<FolderInfo>> {
        Ok(self
            .mailboxes
            .keys()
            .map(|name| FolderInfo {
                name: name.clone(),
                special_use: (name == "INBOX").then(|| "\\Inbox".to_string()),
                ..FolderInfo::default()
            })
            .collect())
    }

    async fn create_mailbox(&mut self, _mailbox: &str) -> mxr_provider_imap::session::Result<()> {
        Ok(())
    }

    async fn rename_mailbox(
        &mut self,
        _old_mailbox: &str,
        _new_mailbox: &str,
    ) -> mxr_provider_imap::session::Result<()> {
        Ok(())
    }

    async fn delete_mailbox(&mut self, _mailbox: &str) -> mxr_provider_imap::session::Result<()> {
        Ok(())
    }

    async fn logout(&mut self) -> mxr_provider_imap::session::Result<()> {
        Ok(())
    }
}

criterion_group!(benches, bench_sync_overlap, bench_demo_seed);
criterion_main!(benches);
