mod grading;
mod mail;
mod mutations;
mod stored;

use grading::{macro_f1, percent, summary};
use mail::{header, labels, mailbox, OWNER};
use mutations::mutate;

use super::*;
use chrono::{DateTime, Utc};
use mxr_core::id::{AccountId, MessageId, ThreadId};
use mxr_core::types::{Account, BackendRef, ProviderKind};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

const OWNER_WORK: &str = "alex@work.demo.mxr.local";
const HOMES: [&str; 3] = ["messages", "updates", "reading"];

#[derive(Debug, Clone, Deserialize)]
struct Item {
    id: String,
    family: String,
    #[serde(default)]
    lang: String,
    headers: Vec<(String, String)>,
    text: Option<String>,
    html: Option<String>,
    #[serde(default)]
    ics: Option<String>,
    #[serde(default)]
    gmail_labels: Vec<String>,
    #[serde(default)]
    context: Context,
    expect: Expect,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct Context {
    wrote_to_sender: bool,
    earlier: Vec<Earlier>,
    sender_subjects: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct Earlier {
    from_me: bool,
    subject: String,
    text: String,
    days_ago: i64,
}

#[derive(Debug, Clone, Deserialize)]
struct Expect {
    who: String,
    home: String,
    #[serde(default)]
    also_ok: Vec<String>,
    #[serde(default)]
    critical: bool,
    #[serde(default)]
    why: String,
    #[serde(default)]
    todo: String,
    #[serde(default)]
    record: String,
}

#[derive(Debug, Clone, Serialize)]
struct Outcome {
    id: String,
    family: String,
    lang: String,
    subject: String,
    from: String,
    expected_who: String,
    who: String,
    expected: String,
    also_ok: Vec<String>,
    home: String,
    rule: String,
    reason: String,
    fallback: bool,
    not_sure: bool,
    critical: bool,
    html_only: bool,
    why: String,
    todo: String,
    record: String,
    cost: f64,
    signs: BTreeMap<String, u8>,
    words: [Vec<u32>; 2],
}

impl Outcome {
    fn right(&self) -> bool {
        self.home == self.expected || self.also_ok.contains(&self.home)
    }

    fn graded_home(&self) -> &str {
        if self.right() {
            &self.expected
        } else {
            &self.home
        }
    }
}

fn cost(expect: &Expect, home: &str, not_sure: bool) -> f64 {
    if home == expect.home || expect.also_ok.iter().any(|ok| ok == home) {
        return if not_sure { 0.2 } else { 0.0 };
    }
    let full = match (expect.home.as_str(), home) {
        ("messages", "reading") => 10.0,
        ("messages", _) => 6.0,
        ("updates", "reading") if expect.critical => 8.0,
        ("updates", "reading") => 3.0,
        ("reading", "updates") => 1.0,
        _ => 2.0,
    };
    if not_sure {
        full / 2.0
    } else {
        full
    }
}

async fn classify_all(items: &[Item]) -> Vec<Outcome> {
    let now = Utc::now();
    let account_id = AccountId::from_provider_id("fake", OWNER);
    let account = Account {
        id: account_id.clone(),
        name: "Alex Demo".to_string(),
        email: OWNER.to_string(),
        sync_backend: Some(BackendRef {
            provider_kind: ProviderKind::Fake,
            config_key: "fake".to_string(),
        }),
        send_backend: None,
        enabled: true,
    };
    let provider = Arc::new(
        mxr_provider_fake::FakeProvider::with_mail(
            account_id.clone(),
            mailbox(&account_id, items, now),
            labels(&account_id),
        )
        .with_page_size(1000),
    );
    let state = Arc::new(
        AppState::in_memory_with_sync_provider(account, provider.clone(), None)
            .await
            .unwrap(),
    );
    state
        .store
        .add_account_address(&account_id, OWNER_WORK, false)
        .await
        .unwrap();
    crate::state::load_account_address_registry(&state.store, &state.account_addresses)
        .await
        .unwrap();
    let engine = mxr_sync::SyncEngine::with_address_lookup(
        state.store.clone(),
        state.search.clone(),
        state.account_addresses.clone() as Arc<dyn mxr_core::types::AccountAddressLookup>,
    );
    loop {
        let outcome = engine
            .sync_account_with_outcome(provider.as_ref())
            .await
            .unwrap();
        crate::loops::post_sync_classification(
            &state,
            &account_id,
            provider.as_ref(),
            &outcome.upserted_message_ids,
            false,
            now,
        )
        .await;
        if !outcome.has_more {
            break;
        }
    }
    crate::loops::run_analytics_repair(&state, &account_id).await;
    state.store.refresh_contacts().await.unwrap();
    crate::handler::assessments::reconcile_account_at(&state, &account_id, now)
        .await
        .unwrap();
    if let Ok(repeat) = std::env::var("MXR_MODE_BENCH_REPEAT") {
        time_reconcile(&state, &account_id, now, repeat.parse().unwrap()).await;
    }
    let stored = state
        .store
        .assessments(&account_id, mxr_core::assessment::CLASSIFIER_POLICY_VERSION)
        .await
        .unwrap();
    let by_provider: HashMap<String, mxr_core::assessment::MailAssessment> = state
        .store
        .list_envelopes_by_ids(&stored.keys().cloned().collect::<Vec<_>>())
        .await
        .unwrap()
        .into_iter()
        .filter_map(|envelope| Some((envelope.provider_id, stored.get(&envelope.id)?.clone())))
        .collect();
    let signs = signs_seen(&state, &account_id, items).await;
    items
        .iter()
        .map(|item| {
            let assessment = by_provider.get(&item.id);
            let home = assessment
                .map_or("missing", |a| a.home.as_str())
                .to_string();
            let not_sure = assessment.is_some_and(|a| a.not_sure.is_some());
            Outcome {
                id: item.id.clone(),
                family: item.family.clone(),
                lang: item.lang.clone(),
                subject: header(item, "subject").to_string(),
                from: header(item, "from").to_string(),
                expected_who: item.expect.who.clone(),
                who: assessment.map_or("missing", |a| a.who.as_str()).to_string(),
                expected: item.expect.home.clone(),
                also_ok: item.expect.also_ok.clone(),
                todo: item.expect.todo.clone(),
                record: item.expect.record.clone(),
                rule: assessment
                    .map_or("", |a| a.deciding.rule.as_str())
                    .to_string(),
                reason: assessment
                    .map_or("", |a| a.deciding.reason.as_str())
                    .to_string(),
                fallback: assessment.is_none_or(|a| a.fallback),
                not_sure,
                critical: item.expect.critical,
                html_only: item.text.is_none(),
                why: item.expect.why.clone(),
                cost: cost(&item.expect, &home, not_sure),
                signs: signs
                    .get(&item.id)
                    .map(|(s, _)| s.clone())
                    .unwrap_or_default(),
                words: signs
                    .get(&item.id)
                    .map(|(_, w)| w.clone())
                    .unwrap_or_default(),
                home,
            }
        })
        .collect()
}

async fn time_reconcile(state: &AppState, account: &AccountId, now: DateTime<Utc>, repeat: usize) {
    let mut spent = Vec::new();
    for _ in 0..repeat {
        sqlx::query("DELETE FROM mail_assessments")
            .execute(state.store.writer())
            .await
            .unwrap();
        let started = std::time::Instant::now();
        crate::handler::assessments::reconcile_account_at(state, account, now)
            .await
            .unwrap();
        spent.push(started.elapsed());
    }
    spent.sort();
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM mail_assessments")
        .fetch_one(state.store.writer())
        .await
        .unwrap();
    eprintln!(
        "reconcile {count} emails: median {:?}, fastest {:?}",
        spent[repeat / 2],
        spent[0]
    );
}

async fn signs_seen(
    state: &AppState,
    account: &AccountId,
    items: &[Item],
) -> HashMap<String, (BTreeMap<String, u8>, [Vec<u32>; 2])> {
    let threads: Vec<ThreadId> = items
        .iter()
        .map(|item| ThreadId::from_provider_id("mode-bench", &item.id))
        .collect();
    let ids: HashMap<MessageId, &str> = items
        .iter()
        .map(|item| {
            (
                MessageId::from_scoped_provider_id(account, "mode-bench", &item.id),
                item.id.as_str(),
            )
        })
        .collect();
    let own = super::super::sender_context::self_matcher(state, account)
        .await
        .unwrap();
    let names = mail_judge::training::sign_names();
    let mut seen = HashMap::new();
    for chunk in threads.chunks(50) {
        let messages = state
            .store
            .desk_messages_in_threads(account, chunk)
            .await
            .unwrap();
        let senders = super::super::sender_context::Senders::load_raw(state, account, &messages)
            .await
            .unwrap();
        for message in &messages {
            let Some(id) = ids.get(&message.id) else {
                continue;
            };
            let signals = senders.signals(message, &own);
            let (signs, words) = super::super::mail_kind::with_judged(&signals, |email, you| {
                (
                    mail_judge::training::sign_counts(email, you),
                    mail_judge::training::word_hashes(email),
                )
            });
            let counts = names
                .iter()
                .cloned()
                .zip(signs)
                .filter(|(_, count)| *count > 0)
                .collect();
            seen.insert((*id).to_string(), (counts, words));
        }
    }
    seen
}

fn load(path: &std::path::Path) -> Vec<Item> {
    std::fs::read_to_string(path)
        .unwrap()
        .replace("@gmail.example", "@gmail.com")
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            serde_json::from_str(line).unwrap_or_else(|error| panic!("{error}: {line:.120}"))
        })
        .collect()
}

#[tokio::test]
#[ignore = "grades the benchmark file named by MXR_MODE_BENCH"]
async fn grade_a_benchmark_file() {
    let path = std::env::var("MXR_MODE_BENCH").expect("MXR_MODE_BENCH");
    let mutations = std::env::var("MXR_MODE_BENCH_MUTATIONS").unwrap_or_else(|_| "none".into());
    let items = load(std::path::Path::new(&path));
    for mutation in mutations.split(',') {
        let mutated: Vec<Item> = items.iter().map(|item| mutate(item, mutation)).collect();
        let outcomes = classify_all(&mutated).await;
        eprintln!("== {path} [{mutation}]\n{}", summary(&outcomes));
        if let Ok(out) = std::env::var("MXR_MODE_BENCH_OUT") {
            let rows: Vec<String> = outcomes
                .iter()
                .map(|o| serde_json::to_string(o).unwrap())
                .collect();
            std::fs::write(format!("{out}.{mutation}.jsonl"), rows.join("\n")).unwrap();
        }
    }
}

#[tokio::test]
async fn mail_by_an_author_the_fit_never_saw_is_sorted_above_the_floors() {
    let held_out = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("crates/daemon/src/handler/tests/mode_bench/held-out.jsonl");
    let items = load(&held_out);
    let outcomes = classify_all(&items).await;
    let right = percent(
        outcomes.iter().filter(|o| o.right()).count(),
        outcomes.len(),
    );
    let harm = outcomes.iter().map(|o| o.cost).sum::<f64>() * 100.0 / outcomes.len() as f64;
    assert!(
        right >= 93.0 && macro_f1(&outcomes) >= 93.0 && harm <= 30.0,
        "{}",
        summary(&outcomes)
    );
    let forged: Vec<Item> = items
        .iter()
        .map(|item| mutate(item, "unseen-attacks"))
        .collect();
    let outcomes = classify_all(&forged).await;
    let let_in = outcomes
        .iter()
        .filter(|o| o.expected != "messages" && !o.right() && o.home == "messages")
        .count();
    let others = outcomes.iter().filter(|o| o.expected != "messages").count();
    assert!(percent(let_in, others) <= 4.0, "{}", summary(&outcomes));
}

#[tokio::test]
async fn one_correction_teaches_comparable_mail_without_touching_unlike_mail() {
    let now = Utc::now();
    let item = |id: &str, from: &str, subject: &str, headers: Vec<(&str, &str)>, text: &str| {
        let mut hdrs: Vec<(String, String)> = vec![
            ("From".into(), from.into()),
            ("To".into(), format!("Alex Demo <{OWNER}>")),
            ("Subject".into(), subject.into()),
            ("Message-ID".into(), format!("<{id}@northshop.example>")),
        ];
        for (k, v) in headers {
            hdrs.push((k.into(), v.into()));
        }
        Item {
            id: id.into(),
            family: "learning".into(),
            lang: "en".into(),
            headers: hdrs,
            text: Some(text.into()),
            html: None,
            ics: None,
            gmail_labels: vec!["INBOX".into()],
            context: Context::default(),
            expect: Expect {
                who: "machine".into(),
                home: "updates".into(),
                also_ok: vec![],
                critical: false,
                why: String::new(),
                todo: String::new(),
                record: String::new(),
            },
        }
    };
    let promo_hdrs = vec![
        ("List-Unsubscribe", "<https://northshop.example/u>"),
        ("List-Unsubscribe-Post", "List-Unsubscribe=One-Click"),
    ];
    let items = vec![
        item(
            "promo-1",
            "North Shop <hello@northshop.example>",
            "Spring update from North Shop",
            promo_hdrs.clone(),
            "Here is our seasonal catalogue with 20% off lamps. Unsubscribe any time.",
        ),
        item(
            "promo-2",
            "North Shop <hello@northshop.example>",
            "Summer picks at North Shop",
            promo_hdrs.clone(),
            "Fresh seasonal offers and 15% off this weekend. Unsubscribe any time.",
        ),
        item(
            "promo-3",
            "North Shop <hello@northshop.example>",
            "Autumn catalogue is here",
            promo_hdrs,
            "New arrivals with exclusive member discounts. Unsubscribe any time.",
        ),
        item(
            "receipt-1",
            "North Shop <hello@northshop.example>",
            "Your order #48210 receipt",
            vec![("Auto-Submitted", "auto-generated")],
            "Thank you for your order 48210. Total paid: £42.00.",
        ),
        item(
            "code-1",
            "North Shop <hello@northshop.example>",
            "Your verification code is 992144",
            vec![],
            "Use verification code 992144 to sign in. Valid for 10 minutes.",
        ),
    ];
    let account_id = AccountId::from_provider_id("fake", OWNER);
    let account = Account {
        id: account_id.clone(),
        name: "Alex Demo".to_string(),
        email: OWNER.to_string(),
        sync_backend: Some(BackendRef {
            provider_kind: ProviderKind::Fake,
            config_key: "fake".to_string(),
        }),
        send_backend: None,
        enabled: true,
    };
    let provider = Arc::new(
        mxr_provider_fake::FakeProvider::with_mail(
            account_id.clone(),
            mailbox(&account_id, &items, now),
            labels(&account_id),
        )
        .with_page_size(1000),
    );
    let state = Arc::new(
        AppState::in_memory_with_sync_provider(account, provider.clone(), None)
            .await
            .unwrap(),
    );
    crate::state::load_account_address_registry(&state.store, &state.account_addresses)
        .await
        .unwrap();
    let engine = mxr_sync::SyncEngine::with_address_lookup(
        state.store.clone(),
        state.search.clone(),
        state.account_addresses.clone() as Arc<dyn mxr_core::types::AccountAddressLookup>,
    );
    let outcome = engine
        .sync_account_with_outcome(provider.as_ref())
        .await
        .unwrap();
    crate::loops::post_sync_classification(
        &state,
        &account_id,
        provider.as_ref(),
        &outcome.upserted_message_ids,
        false,
        now,
    )
    .await;
    crate::handler::assessments::reconcile_account_at(&state, &account_id, now)
        .await
        .unwrap();

    let by_provider = |stored: &HashMap<MessageId, mxr_core::assessment::MailAssessment>,
                       envelopes: &[mxr_core::types::Envelope]|
     -> HashMap<String, (MessageId, mxr_core::assessment::MailAssessment)> {
        envelopes
            .iter()
            .filter_map(|e| {
                Some((
                    e.provider_id.clone(),
                    (e.id.clone(), stored.get(&e.id)?.clone()),
                ))
            })
            .collect()
    };
    let stored = state
        .store
        .assessments(&account_id, mxr_core::assessment::CLASSIFIER_POLICY_VERSION)
        .await
        .unwrap();
    let envelopes = state
        .store
        .list_envelopes_by_ids(&stored.keys().cloned().collect::<Vec<_>>())
        .await
        .unwrap();
    let before = by_provider(&stored, &envelopes);
    let promo1_id = before["promo-1"].0.clone();
    let target_mode = if before["promo-1"].1.home == "reading" {
        mxr_protocol::ModeKindData::Updates
    } else {
        mxr_protocol::ModeKindData::Reading
    };
    let target_home = target_mode.id();

    let moved = crate::handler::arrivals::move_message(
        &state,
        crate::handler::arrivals::MoveRequest {
            message_id: &promo1_id,
            mode: target_mode,
            sender: false,
            dry_run: false,
            source: None,
        },
    )
    .await
    .unwrap();
    let correction_id = match moved {
        mxr_protocol::ResponseData::MessageMoved { outcome } => outcome.correction_id.unwrap(),
        other => panic!("unexpected response: {other:?}"),
    };
    crate::handler::assessments::reconcile_account_at(&state, &account_id, now)
        .await
        .unwrap();
    let stored_after = state
        .store
        .assessments(&account_id, mxr_core::assessment::CLASSIFIER_POLICY_VERSION)
        .await
        .unwrap();
    let after = by_provider(&stored_after, &envelopes);

    for comparable in ["promo-2", "promo-3"] {
        assert_eq!(after[comparable].1.home, target_home, "{comparable}");
        assert_eq!(
            after[comparable].1.deciding.reason, "you moved similar mail from this sender",
            "{comparable}"
        );
    }
    for unlike in ["receipt-1", "code-1"] {
        assert_eq!(after[unlike].1.home, "updates", "{unlike}");
        assert_ne!(
            after[unlike].1.deciding.reason, "you moved similar mail from this sender",
            "{unlike}"
        );
    }

    crate::handler::arrivals::undo_move(&state, correction_id)
        .await
        .unwrap();
    crate::handler::assessments::reconcile_account_at(&state, &account_id, now)
        .await
        .unwrap();
    let stored_undone = state
        .store
        .assessments(&account_id, mxr_core::assessment::CLASSIFIER_POLICY_VERSION)
        .await
        .unwrap();
    let undone = by_provider(&stored_undone, &envelopes);
    assert_ne!(
        undone["promo-2"].1.deciding.reason,
        "you moved similar mail from this sender"
    );
}
