use super::*;
use mxr_store::{ConversationSummaryWrite, DeskDismissal};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::{Duration as StdDuration, Instant};

const HISTORY_IDLE_TTL: StdDuration = StdDuration::from_secs(90);

#[derive(Default)]
pub(crate) struct HistoryCache(parking_lot::Mutex<HashMap<AccountId, CachedHistory>>);

impl HistoryCache {
    pub(crate) fn evict_idle(&self) {
        let mut cache = self.0.lock();
        cache.retain(|_, entry| entry.last_accessed.elapsed() < HISTORY_IDLE_TTL);
    }

    pub(crate) fn remove_account(&self, account: &AccountId) {
        self.0.lock().remove(account);
    }
}

struct CachedHistory {
    token: mxr_store::ConversationHistoryToken,
    context: String,
    valid_from: i64,
    valid_until: i64,
    last_accessed: Instant,
    summaries: Arc<[Summary]>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Latest {
    pub id: MessageId,
    pub date: DateTime<Utc>,
    pub subject: String,
    pub outbound: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Summary {
    pub thread_id: ThreadId,
    pub shape: Shape,
    pub names: Vec<(String, String, DateTime<Utc>)>,
    pub latest: Option<Latest>,
    pub reply_to: Option<Latest>,
    pub message_ids: Vec<MessageId>,
    pub unread: bool,
    watermark: (i64, uuid::Uuid),
    valid_until: i64,
}

fn compact_names(
    names: impl IntoIterator<Item = (String, String, DateTime<Utc>)>,
) -> Vec<(String, String, DateTime<Utc>)> {
    let mut latest: HashMap<String, (usize, String, String, DateTime<Utc>)> = HashMap::new();
    for (order, (email, name, date)) in names.into_iter().enumerate() {
        let key = email.to_ascii_lowercase();
        latest
            .entry(key)
            .and_modify(|existing| {
                if date > existing.3 {
                    *existing = (order, email.clone(), name.clone(), date);
                }
            })
            .or_insert_with(|| (order, email, name, date));
    }
    let mut ordered: Vec<_> = latest.into_values().collect();
    ordered.sort_by_key(|entry| entry.0);
    ordered
        .into_iter()
        .map(|(_, email, name, date)| (email, name, date))
        .collect()
}

impl Summary {
    pub(super) fn from_thread(
        thread: &[DeskMessage],
        shape: Shape,
        own: &dyn Fn(&str) -> bool,
        now: DateTime<Utc>,
    ) -> Self {
        let current = current_messages(thread, now);
        let latest = |m: &DeskMessage| Latest {
            id: m.id.clone(),
            date: m.date,
            subject: m.subject.clone(),
            outbound: is_outbound(m, own),
        };
        let names = compact_names(thread.iter().flat_map(|m| {
            let addresses: Vec<_> = if is_outbound(m, own) {
                m.to.iter().chain(&m.cc).collect()
            } else {
                vec![&m.from]
            };
            addresses.into_iter().filter_map(|a| {
                a.name
                    .as_deref()
                    .map(str::trim)
                    .filter(|n| !n.is_empty() && !n.contains('@'))
                    .map(|name| (a.email.clone(), name.to_string(), m.date))
            })
        }));
        Self {
            thread_id: thread[0].thread_id.clone(),
            shape,
            names,
            latest: last_stored(current, |m| !m.trashed).map(latest),
            reply_to: last_stored(current, |m| !m.trashed && !is_outbound(m, own)).map(latest),
            message_ids: thread.iter().map(|m| m.id.clone()).collect(),
            unread: thread.iter().any(|m| {
                !is_outbound(m, own)
                    && m.in_inbox
                    && !m.flags.contains(mxr_core::MessageFlags::READ)
            }),
            watermark: thread
                .iter()
                .map(|m| (m.date.timestamp(), *m.id.as_uuid()))
                .max()
                .unwrap_or_default(),
            valid_until: thread
                .iter()
                .filter(|m| m.date > now + Duration::days(1))
                .map(|m| m.date.timestamp() - 86_400)
                .min()
                .unwrap_or(i64::MAX),
        }
    }

    pub(super) fn covered_by(&self, mark: &DeskDismissal) -> bool {
        match &mark.covered {
            Some(ids) => self
                .message_ids
                .iter()
                .all(|id| ids.binary_search(id.as_uuid()).is_ok()),
            None => {
                self.message_ids.len() <= mark.through_count
                    && self.watermark <= (mark.through_date, mark.through_id)
            }
        }
    }

    pub(super) fn topic(
        &self,
        account: &AccountId,
        people: &People,
        turn: Option<DeskRowData>,
        key: Option<RowKey>,
        done: bool,
    ) -> Option<Topic> {
        super::summary_topic(self, account, people, turn, key, done)
    }
}

async fn context(state: &AppState, account: &AccountId) -> Result<String, HandlerError> {
    let mut own: Vec<_> = state
        .owned_addresses(account)
        .await?
        .iter()
        .map(str::to_string)
        .collect();
    own.sort();
    Ok(serde_json::to_string(&(
        "conversation-summary-v1",
        mxr_core::assessment::CLASSIFIER_POLICY_VERSION,
        mxr_core::asks::ASKS_POLICY_VERSION,
        mxr_store::asks_context_token().map_err(sqlx::Error::Io)?,
        super::super::conversation_shape::shape_config(state).large_thread_recipients,
        own,
    ))?)
}

pub(super) async fn load(
    state: &AppState,
    account: &AccountId,
    now: DateTime<Utc>,
) -> Result<Arc<[Summary]>, HandlerError> {
    let context = context(state, account).await?;
    let token = state.store.conversation_history_token(account, now).await?;
    {
        let mut cache = state.history_cache.0.lock();
        if let Some(cached) = cache.get_mut(account) {
            if Some(&cached.token) == token.as_ref()
                && cached.context == context
                && cached.valid_from <= now.timestamp()
                && cached.valid_until > now.timestamp()
            {
                cached.last_accessed = Instant::now();
                return Ok(Arc::clone(&cached.summaries));
            }
        }
        cache.remove(account);
    }
    let summaries: Arc<[Summary]> = Arc::from(load_stored(state, account, &context, now).await?);
    if let Some(token) = token {
        if state
            .store
            .conversation_history_token(account, now)
            .await?
            .as_ref()
            == Some(&token)
        {
            let valid_until = summaries
                .iter()
                .map(|s| s.valid_until)
                .chain(token.next_eligible_at)
                .min()
                .unwrap_or(i64::MAX);
            state.history_cache.0.lock().insert(
                account.clone(),
                CachedHistory {
                    token,
                    context,
                    valid_from: now.timestamp(),
                    valid_until,
                    last_accessed: Instant::now(),
                    summaries: Arc::clone(&summaries),
                },
            );
        }
    }
    Ok(summaries)
}

async fn load_stored(
    state: &AppState,
    account: &AccountId,
    context: &str,
    now: DateTime<Utc>,
) -> Result<Vec<Summary>, HandlerError> {
    let candidates = state
        .store
        .conversation_summaries::<Summary>(account, context, now)
        .await?;
    let mut summaries = Vec::with_capacity(candidates.len());
    let mut missing = HashMap::new();
    for candidate in candidates {
        match candidate.json {
            Some(mut summary) => {
                summary.names = compact_names(summary.names);
                summaries.push(summary);
            }
            None => {
                missing.insert(candidate.revision.thread_id.clone(), candidate.revision);
            }
        }
    }
    if missing.is_empty() {
        return Ok(summaries);
    }
    let mut ids: Vec<_> = missing.keys().cloned().collect();
    ids.sort_by_key(ThreadId::as_str);
    let mut messages = Vec::new();
    for chunk in ids.chunks(500) {
        messages.extend(state.store.desk_history_in_threads(account, chunk).await?);
    }
    messages.sort_by(|a, b| {
        a.thread_id
            .as_uuid()
            .cmp(b.thread_id.as_uuid())
            .then(a.date.cmp(&b.date))
            .then(a.seq.cmp(&b.seq))
    });
    let senders = Senders::load(state, account, &messages).await?;
    let own = self_matcher(state, account).await?;
    let pending = senders.pending_threads(&messages, &own);
    let timers = DeskTimers::default();
    let dismissed = HashMap::new();
    let writes = {
        let inputs = AccountInputs {
            pending_threads: &pending,
            assessments: &senders.assessments,
            asks: &senders.asks,
            account_id: account,
            messages: &messages,
            contacts: &senders.contacts,
            written_to: &senders.written_to,
            screener: &senders.screener,
            dismissed: &dismissed,
            timers: &timers,
            is_self: &own,
            moves: &senders.moves,
            treatments: &senders.treatments,
            shape: super::super::conversation_shape::shape_config(state),
            now,
        };
        let mut writes = Vec::new();
        for thread in messages.chunk_by(|a, b| a.thread_id == b.thread_id) {
            if pending.contains(&thread[0].thread_id) {
                continue;
            }
            let summary = Summary::from_thread(thread, inputs.shape(thread), &own, now);
            if let Some(revision) = missing.remove(&summary.thread_id) {
                writes.push(ConversationSummaryWrite {
                    revision,
                    valid_from: now.timestamp(),
                    valid_until: summary.valid_until,
                    json: serde_json::to_string(&summary)?,
                });
            }
            summaries.push(summary);
        }
        writes
    };
    state
        .store
        .save_conversation_summaries(account, context, &writes)
        .await?;
    Ok(summaries)
}

#[allow(dead_code)]
pub(crate) async fn warm(state: &AppState) -> Result<(), HandlerError> {
    for account in scoped_cached_accounts(state, None).await? {
        load(state, &account, Utc::now()).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use mxr_core::{Address, MessageFlags, UnsubscribeMethod};

    fn inbound(
        thread_id: &ThreadId,
        seq: i64,
        email: &str,
        name: &str,
        date: DateTime<Utc>,
    ) -> DeskMessage {
        DeskMessage {
            evidence: Default::default(),
            id: MessageId::new(),
            seq,
            thread_id: thread_id.clone(),
            direction: "inbound".into(),
            date,
            flags: MessageFlags::empty(),
            from: Address {
                name: Some(name.into()),
                email: email.into(),
            },
            to: vec![Address {
                name: None,
                email: "me@example.test".into(),
            }],
            cc: vec![],
            bcc: vec![],
            subject: "Sync".into(),
            list_id: None,
            unsubscribe: UnsubscribeMethod::None,
            in_inbox: true,
            trashed: false,
            snoozed: false,
            is_invite: false,
            is_delivery: false,
        }
    }

    #[test]
    fn summary_names_preserve_winning_occurrence_order_for_linked_addresses() {
        let thread_id = ThreadId::new();
        let t0 = DateTime::parse_from_rfc3339("2026-01-01T09:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let t1 = DateTime::parse_from_rfc3339("2026-01-01T10:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let thread = vec![
            inbound(&thread_id, 1, "a@example.test", "A Old", t0),
            inbound(&thread_id, 2, "b@example.test", "B Latest", t1),
            inbound(&thread_id, 3, "a@example.test", "A Latest", t1),
            inbound(&thread_id, 4, "a@example.test", "A Tie Loser", t1),
        ];
        let shape = Shape::OneToOne("a@example.test".into());
        let summary = Summary::from_thread(&thread, shape, &|e| e == "me@example.test", t1);
        assert_eq!(
            summary.names,
            vec![
                ("b@example.test".into(), "B Latest".into(), t1),
                ("a@example.test".into(), "A Latest".into(), t1),
            ]
        );
    }
}
