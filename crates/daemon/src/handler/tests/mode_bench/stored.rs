use super::super::super::{arrival_placement, conversation_shape, mail_kind};
use super::super::super::{desk_lanes::is_outbound, sender_context};
use super::*;
use std::collections::HashSet;

const OPENING: usize = 1200;

#[derive(Serialize)]
struct Judged {
    id: String,
    from: String,
    subject: String,
    home: String,
    rule: String,
    reason: String,
    sure: bool,
    signs: BTreeMap<String, u8>,
    words: [Vec<u32>; 2],
    #[serde(skip_serializing_if = "Option::is_none")]
    opening: Option<String>,
}

async fn judge(state: &AppState, account: &AccountId, wanted: &HashSet<String>) -> Vec<Judged> {
    let own = sender_context::self_matcher(state, account).await.unwrap();
    let shape = conversation_shape::shape_config(state);
    let names = mail_judge::training::sign_names();
    let with_text = std::env::var_os("MXR_MODE_BENCH_TEXT").is_some();
    let ids: Vec<MessageId> = wanted
        .iter()
        .map(|id| MessageId::from_uuid(id.parse().unwrap()))
        .collect();
    let envelopes = state.store.list_envelopes_by_ids(&ids).await.unwrap();
    let threads: Vec<ThreadId> = envelopes
        .into_iter()
        .filter(|envelope| &envelope.account_id == account)
        .map(|envelope| envelope.thread_id)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let mut judged = Vec::new();
    for chunk in threads.chunks(50) {
        let messages = state
            .store
            .desk_messages_in_threads(account, chunk)
            .await
            .unwrap();
        let senders = sender_context::Senders::load_raw(state, account, &messages)
            .await
            .unwrap();
        for thread in messages.chunk_by(|a, b| a.thread_id == b.thread_id) {
            for message in thread {
                let id = message.id.as_str();
                if !wanted.contains(id.as_str()) || is_outbound(message, &own) {
                    continue;
                }
                let signals = senders.signals(message, &own);
                let placed =
                    arrival_placement::place_message(message, thread, &senders, &own, shape, false);
                let (signs, words, authored) = mail_kind::with_judged(&signals, |email, you| {
                    (
                        mail_judge::training::sign_counts(email, you),
                        mail_judge::training::word_hashes(email),
                        email.text.authored().to_string(),
                    )
                });
                judged.push(Judged {
                    from: format!(
                        "{} <{}>",
                        message.from.name.as_deref().unwrap_or_default(),
                        message.from.email
                    ),
                    subject: message.subject.clone(),
                    sure: mail_kind::classify(&signals).sure || placed.rule == "copied",
                    home: placed.mode,
                    rule: placed.rule,
                    reason: placed.reason,
                    signs: names
                        .iter()
                        .cloned()
                        .zip(signs)
                        .filter(|(_, count)| *count > 0)
                        .collect(),
                    words,
                    opening: with_text.then(|| authored.chars().take(OPENING).collect()),
                    id,
                });
            }
        }
    }
    judged
}

#[tokio::test]
#[ignore = "judges a copy of a mailbox: MXR_MODE_BENCH_STORE, MXR_MODE_BENCH_IDS, MXR_MODE_BENCH_OUT"]
async fn judge_a_copied_mailbox() {
    let path = std::env::var("MXR_MODE_BENCH_STORE").expect("MXR_MODE_BENCH_STORE");
    let out = std::env::var("MXR_MODE_BENCH_OUT").expect("MXR_MODE_BENCH_OUT");
    let wanted: HashSet<String> =
        std::fs::read_to_string(std::env::var("MXR_MODE_BENCH_IDS").expect("MXR_MODE_BENCH_IDS"))
            .unwrap()
            .lines()
            .map(str::to_string)
            .collect();
    let mut state = AppState::in_memory().await.unwrap();
    state.store = Arc::new(
        mxr_store::Store::new(std::path::Path::new(&path))
            .await
            .unwrap(),
    );
    crate::state::load_account_address_registry(&state.store, &state.account_addresses)
        .await
        .unwrap();
    let mut rows = Vec::new();
    for account in state.store.list_accounts().await.unwrap() {
        for judged in judge(&state, &account.id, &wanted).await {
            rows.push(serde_json::to_string(&judged).unwrap());
        }
    }
    std::fs::write(out, rows.join("\n")).unwrap();
}
