//! Listing and counting a system mailbox (Inbox, Sent, ...) across a set of
//! accounts, for the "All accounts" views.
//!
//! The single-label queries (`list_threads`, `list_envelopes_by_label`) stay
//! the path for an explicit label id. These match labels by role instead:
//! every System label in the account set whose stored `labels.role` (what the
//! provider reported at sync) is the role. A System label with no stored role
//! falls back to its name through `Role::system_label_names`. They are
//! unchecked queries so they need no `.sqlx` cache entry.

use crate::message::sqlite_row_to_envelope;
use crate::{decode_id, decode_timestamp, trace_query};
use mxr_core::id::{AccountId, MessageId, ThreadId};
use mxr_core::types::{Address, Envelope, Role, SortOrder, Thread};
use sqlx::Row;

fn json_array(values: impl IntoIterator<Item = impl AsRef<str>>) -> Result<String, sqlx::Error> {
    serde_json::to_string(
        &values
            .into_iter()
            .map(|value| value.as_ref().to_string())
            .collect::<Vec<_>>(),
    )
    .map_err(|e| sqlx::Error::Decode(Box::new(e)))
}

fn account_ids_json(account_ids: &[AccountId]) -> Result<String, sqlx::Error> {
    json_array(account_ids.iter().map(AccountId::as_str))
}

/// The keys a label is matched against (`?2`): the role's stored name, then
/// the names of the fallback. The two never overlap with another role's.
fn role_keys_json(role: Role) -> Result<String, sqlx::Error> {
    json_array(
        std::iter::once(role.storage_name()).chain(role.system_label_names().iter().copied()),
    )
}

/// How a role selects messages (`?3`): by System label (0), every message
/// of the accounts for All Mail (1), or the starred flag for Starred (2).
/// IMAP keeps `\Flagged` only as `MessageFlags::STARRED` with no label, so a
/// label match would miss those accounts. Gmail sync sets the same flag from
/// the STARRED label, and a local star or unstar changes only the flag, so the
/// flag is the one truth for every provider.
fn role_mode(role: Role) -> i64 {
    match role {
        Role::AllMail => 1,
        Role::Starred => 2,
        _ => 0,
    }
}

/// All Mail leaves out Trash and Spam, by flag (`TRASH | SPAM`) or by system
/// label, the same rule as `Envelope::is_trash_or_spam` and as search.
macro_rules! in_all_mail {
    () => {
        "((m.flags & 48) = 0 AND m.id NOT IN (
            SELECT ml.message_id FROM message_labels ml
            JOIN labels l ON l.id = ml.label_id
            WHERE l.kind = 'system'
              AND (l.role IN ('trash', 'spam')
                   OR (l.role IS NULL AND lower(l.name) IN ('trash', 'spam')))
        ))"
    };
}

/// Messages that belong to the role in one of the accounts (`?1` accounts,
/// `?2` the role keys above, `?3` the mode above). A macro so the final SQL
/// stays a literal. The stored role decides; the name is read only for a label
/// that carries none.
macro_rules! role_filter {
    () => {
        concat!(
            "((?3 = 1 AND ",
            in_all_mail!(),
            ") OR (?3 = 2 AND (m.flags & 2) != 0) OR (?3 = 0 AND m.id IN (
            SELECT ml.message_id FROM message_labels ml
            JOIN labels l ON l.id = ml.label_id
            WHERE l.kind = 'system'
              AND l.account_id IN (SELECT value FROM json_each(?1))
              AND (l.role IN (SELECT value FROM json_each(?2))
                   OR (l.role IS NULL AND lower(l.name) IN (SELECT value FROM json_each(?2))))
        )))"
        )
    };
}

/// The ordered thread page for a role comes from `thread_role_pages` (migration
/// 112): a maintained one-row-per-(role, account, thread) summary of the
/// thread's newest date in that role. It is written by triggers in the same
/// transaction as the message and label writes that change it, so the page is
/// an ordered index range scan that stops at LIMIT instead of grouping every
/// message of the account and sorting into a temp B-tree.
impl super::Store {
    /// The ordered page of thread ids for a role. The summary keeps one row per
    /// (role, account, thread), and a legacy thread id can be shared by more
    /// than one account, so rows are folded by thread id here: the first
    /// (newest) row wins, and the offset counts distinct threads like the old
    /// grouped query.
    async fn page_thread_ids(
        &self,
        account_ids: &[AccountId],
        role: Role,
        limit: u32,
        offset: u32,
        sort: SortOrder,
    ) -> Result<Vec<ThreadId>, sqlx::Error> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let page_end = (offset as usize).saturating_add(limit as usize);
        let direction = if matches!(sort, SortOrder::DateAsc) {
            "ASC"
        } else {
            "DESC"
        };
        let kept = if role == Role::AllMail {
            concat!(
                "AND EXISTS (SELECT 1 FROM messages m
                              WHERE m.thread_id = thread_role_pages.thread_id
                                AND m.account_id = thread_role_pages.account_id
                                AND ",
                in_all_mail!(),
                ")"
            )
        } else {
            ""
        };
        let sql = format!(
            "SELECT thread_id FROM thread_role_pages
              WHERE role = ?1
                AND account_id IN (SELECT value FROM json_each(?2))
                {kept}
              ORDER BY latest_date {direction}, thread_id {direction}
              LIMIT ?3"
        );
        let accounts_json = account_ids_json(account_ids)?;
        let mut rows_wanted = page_end.saturating_add(1).max(1);
        loop {
            let rows = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
                .bind(role.storage_name())
                .bind(&accounts_json)
                .bind(rows_wanted as i64)
                .fetch_all(self.reader())
                .await?;
            let mut order: Vec<ThreadId> = Vec::with_capacity(rows.len());
            let mut seen = std::collections::HashSet::with_capacity(rows.len());
            for row in &rows {
                let id = decode_id::<ThreadId>(&row.get::<String, _>("thread_id"))?;
                if seen.insert(id.clone()) {
                    order.push(id);
                }
            }
            if order.len() > page_end || rows.len() < rows_wanted {
                return Ok(order
                    .into_iter()
                    .skip(offset as usize)
                    .take(limit as usize)
                    .collect());
            }
            rows_wanted = rows_wanted.saturating_mul(2);
        }
    }

    /// Hydrate threads from the messages of `account_ids` only. A legacy
    /// thread id can span accounts, and `get_threads_batch` aggregates over
    /// all of them, which would leak a disabled or out-of-scope account's
    /// subject, snippet and counts into the row.
    pub async fn hydrate_threads_in_accounts(
        &self,
        thread_ids: &[ThreadId],
        account_ids: &[AccountId],
    ) -> Result<Vec<Thread>, sqlx::Error> {
        if thread_ids.is_empty() {
            return Ok(Vec::new());
        }
        let threads_json = json_array(thread_ids.iter().map(ThreadId::as_str))?;
        let accounts_json = account_ids_json(account_ids)?;

        let aggregates = sqlx::query(
            "SELECT thread_id, account_id,
                    MIN(subject) AS subject,
                    COUNT(*) AS message_count,
                    SUM(CASE WHEN (flags & 1) = 0 THEN 1 ELSE 0 END) AS unread_count,
                    MAX(sort_date) AS latest_date,
                    snippet
             FROM messages
             WHERE thread_id IN (SELECT value FROM json_each(?1))
               AND account_id IN (SELECT value FROM json_each(?2))
             GROUP BY thread_id",
        )
        .bind(&threads_json)
        .bind(&accounts_json)
        .fetch_all(self.reader())
        .await?;

        let participants = sqlx::query(
            "SELECT DISTINCT thread_id, from_name, from_email
             FROM messages
             WHERE thread_id IN (SELECT value FROM json_each(?1))
               AND account_id IN (SELECT value FROM json_each(?2))",
        )
        .bind(&threads_json)
        .bind(&accounts_json)
        .fetch_all(self.reader())
        .await?;
        let mut participants_by_thread: std::collections::HashMap<String, Vec<Address>> =
            std::collections::HashMap::new();
        for row in participants {
            participants_by_thread
                .entry(row.get::<String, _>("thread_id"))
                .or_default()
                .push(Address {
                    name: row.get::<Option<String>, _>("from_name"),
                    email: row.get::<String, _>("from_email"),
                });
        }

        let members = sqlx::query(
            "SELECT thread_id, id FROM messages
             WHERE thread_id IN (SELECT value FROM json_each(?1))
               AND account_id IN (SELECT value FROM json_each(?2))
             ORDER BY thread_id ASC,
                      sort_date ASC,
                      id ASC",
        )
        .bind(&threads_json)
        .bind(&accounts_json)
        .fetch_all(self.reader())
        .await?;
        let mut message_ids_by_thread: std::collections::HashMap<String, Vec<MessageId>> =
            std::collections::HashMap::new();
        for row in members {
            message_ids_by_thread
                .entry(row.get::<String, _>("thread_id"))
                .or_default()
                .push(decode_id(&row.get::<String, _>("id"))?);
        }

        aggregates
            .into_iter()
            .map(|row| {
                let thread_id: String = row.get("thread_id");
                Ok(Thread {
                    id: decode_id(&thread_id)?,
                    account_id: decode_id(&row.get::<String, _>("account_id"))?,
                    subject: row.get("subject"),
                    participants: participants_by_thread
                        .remove(&thread_id)
                        .unwrap_or_default(),
                    message_count: row.get::<i64, _>("message_count") as u32,
                    unread_count: row.get::<i64, _>("unread_count") as u32,
                    latest_date: decode_timestamp(row.get::<i64, _>("latest_date"))?,
                    snippet: row.get("snippet"),
                    message_ids: message_ids_by_thread.remove(&thread_id).unwrap_or_default(),
                })
            })
            .collect()
    }

    /// Unread and total per system mailbox, summed over `account_ids`.
    /// Label-backed mailboxes add up the stored label counts, which is what
    /// each account's sidebar already shows. All Mail and Starred have no
    /// label to count on every provider (an account may have no All Mail
    /// label; IMAP stars are a flag), so they are counted from the messages.
    pub async fn system_mailbox_counts(
        &self,
        account_ids: &[AccountId],
    ) -> Result<Vec<(Role, u32, u32)>, sqlx::Error> {
        if account_ids.is_empty() {
            return Ok(Vec::new());
        }
        let accounts_json = account_ids_json(account_ids)?;
        let mut counts: std::collections::HashMap<Role, (u32, u32)> =
            std::collections::HashMap::new();

        let labels = sqlx::query(
            "SELECT name, role, unread_count, total_count FROM labels
             WHERE kind = 'system'
               AND account_id IN (SELECT value FROM json_each(?1))",
        )
        .bind(&accounts_json)
        .fetch_all(self.reader())
        .await?;
        for row in labels {
            let stored: Option<String> = row.get("role");
            let name: String = row.get("name");
            let role = match stored.as_deref() {
                Some(stored) => Role::from_storage_name(stored),
                None => Role::from_system_label_name(&name),
            };
            let Some(role) = role else {
                continue;
            };
            if role.system_mailbox_wire_name().is_none()
                || matches!(role, Role::AllMail | Role::Starred)
            {
                continue;
            }
            let entry = counts.entry(role).or_default();
            entry.0 += row.get::<i64, _>("unread_count") as u32;
            entry.1 += row.get::<i64, _>("total_count") as u32;
        }

        for role in [Role::AllMail, Role::Starred] {
            let started_at = std::time::Instant::now();
            let row = sqlx::query(concat!(
                "SELECT COUNT(*) AS total,
                        COALESCE(SUM(CASE WHEN (m.flags & 1) = 0 THEN 1 ELSE 0 END), 0) AS unread
                 FROM messages m
                 WHERE m.account_id IN (SELECT value FROM json_each(?1))
                   AND ",
                role_filter!()
            ))
            .bind(&accounts_json)
            .bind(role_keys_json(role)?)
            .bind(role_mode(role))
            .fetch_one(self.reader())
            .await?;
            trace_query("system_mailbox.count", started_at, 1);
            counts.insert(
                role,
                (
                    row.get::<i64, _>("unread") as u32,
                    row.get::<i64, _>("total") as u32,
                ),
            );
        }

        let mut counts = counts
            .into_iter()
            .map(|(role, (unread, total))| (role, unread, total))
            .collect::<Vec<_>>();
        counts.sort_by_key(|(role, _, _)| role.system_mailbox_wire_name());
        Ok(counts)
    }

    /// Paginated threads in a system mailbox across `account_ids`, ordered
    /// like `list_threads` (newest first, or oldest first for `DateAsc`).
    pub async fn list_threads_by_role(
        &self,
        account_ids: &[AccountId],
        role: Role,
        limit: u32,
        offset: u32,
        sort: SortOrder,
    ) -> Result<Vec<Thread>, sqlx::Error> {
        if account_ids.is_empty() {
            return Ok(Vec::new());
        }
        let started_at = std::time::Instant::now();
        let thread_ids = self
            .page_thread_ids(account_ids, role, limit, offset, sort)
            .await?;
        trace_query(
            "system_mailbox.list_threads_by_role",
            started_at,
            thread_ids.len(),
        );
        let mut threads = self
            .hydrate_threads_in_accounts(&thread_ids, account_ids)
            .await?;
        threads.sort_by_key(|thread| {
            thread_ids
                .iter()
                .position(|id| id == &thread.id)
                .unwrap_or(usize::MAX)
        });
        Ok(threads)
    }

    /// Paginated messages in a system mailbox across `account_ids`, newest
    /// first, like `list_envelopes_by_label`.
    pub async fn list_envelopes_by_role(
        &self,
        account_ids: &[AccountId],
        role: Role,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<Envelope>, sqlx::Error> {
        if account_ids.is_empty() {
            return Ok(Vec::new());
        }
        let started_at = std::time::Instant::now();
        let rows = sqlx::query(concat!(
            "SELECT
                m.id, m.account_id, m.provider_id, m.thread_id, m.message_id_header,
                m.in_reply_to, m.reference_headers, m.from_name, m.from_email,
                m.to_addrs, m.cc_addrs, m.bcc_addrs, m.subject, m.date, m.flags,
                m.snippet, m.has_attachments, m.size_bytes, m.unsubscribe_method,
                COALESCE((
                    SELECT GROUP_CONCAT(labels.provider_id, char(31))
                    FROM message_labels
                    JOIN labels ON labels.id = message_labels.label_id
                    WHERE message_labels.message_id = m.id
                ), '') AS label_provider_ids
             FROM messages m
             WHERE m.account_id IN (SELECT value FROM json_each(?1))
               AND ",
            role_filter!(),
            "
             ORDER BY m.sort_date DESC, m.id DESC
             LIMIT ?4 OFFSET ?5"
        ))
        .bind(account_ids_json(account_ids)?)
        .bind(role_keys_json(role)?)
        .bind(role_mode(role))
        .bind(i64::from(limit))
        .bind(i64::from(offset))
        .fetch_all(self.reader())
        .await?;
        trace_query(
            "system_mailbox.list_envelopes_by_role",
            started_at,
            rows.len(),
        );

        let mut envelopes = rows
            .iter()
            .map(sqlite_row_to_envelope)
            .collect::<Result<Vec<_>, _>>()?;
        self.hydrate_link_metadata(&mut envelopes).await?;
        self.hydrate_envelope_keywords(&mut envelopes).await?;
        Ok(envelopes)
    }
}

#[cfg(test)]
mod star_removal_tests;

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "tests unwrap fixture setup for direct failures"
    )]

    use crate::test_fixtures::{test_account, TestEnvelopeBuilder};
    use crate::Store;
    use chrono::{Duration, Utc};
    use mxr_core::id::{AccountId, LabelId, ThreadId};
    use mxr_core::types::{EventSource, Label, LabelKind, Role, SortOrder};
    use mxr_core::Account;

    async fn account(store: &Store) -> Account {
        let account = test_account();
        store.insert_account(&account).await.unwrap();
        account
    }

    /// A label as a provider reports it: a System label carries the role its
    /// name stands for.
    async fn label(store: &Store, account_id: &AccountId, name: &str, kind: LabelKind) -> Label {
        let role = (kind == LabelKind::System)
            .then(|| Role::from_system_label_name(name))
            .flatten();
        let label = Label {
            id: LabelId::new(),
            account_id: account_id.clone(),
            name: name.to_string(),
            kind,
            color: None,
            provider_id: name.to_string(),
            unread_count: 0,
            total_count: 0,
            role,
        };
        store.upsert_label(&label).await.unwrap();
        label
    }

    /// One single-message thread in `account_id`, `minutes_ago` old, carrying `labels`.
    async fn message(
        store: &Store,
        account_id: &AccountId,
        minutes_ago: i64,
        labels: &[&Label],
        thread_id: Option<ThreadId>,
    ) -> (ThreadId, mxr_core::id::MessageId) {
        let thread_id = thread_id.unwrap_or_default();
        let mut env = TestEnvelopeBuilder::new()
            .account_id(account_id.clone())
            .build();
        env.provider_id = format!("p-{}", env.id);
        env.thread_id = thread_id.clone();
        env.date = Utc::now() - Duration::minutes(minutes_ago);
        store.upsert_envelope(&env).await.unwrap();
        let ids = labels.iter().map(|l| l.id.clone()).collect::<Vec<_>>();
        store
            .set_message_labels(&env.id, &ids, EventSource::Sync)
            .await
            .unwrap();
        (thread_id, env.id)
    }

    struct TwoAccounts {
        store: Store,
        a: Account,
        b: Account,
        a_inbox: Label,
        b_inbox: Label,
        a_sent: Label,
    }

    async fn two_accounts() -> TwoAccounts {
        let store = Store::in_memory().await.unwrap();
        let a = account(&store).await;
        let b = account(&store).await;
        let a_inbox = label(&store, &a.id, "INBOX", LabelKind::System).await;
        let b_inbox = label(&store, &b.id, "Inbox", LabelKind::System).await;
        let a_sent = label(&store, &a.id, "SENT", LabelKind::System).await;
        TwoAccounts {
            store,
            a,
            b,
            a_inbox,
            b_inbox,
            a_sent,
        }
    }

    #[tokio::test]
    async fn threads_by_role_merge_accounts_newest_first_and_page() {
        let t = two_accounts().await;
        let (a1, _) = message(&t.store, &t.a.id, 10, &[&t.a_inbox], None).await;
        let (b1, _) = message(&t.store, &t.b.id, 20, &[&t.b_inbox], None).await;
        let (a2, _) = message(&t.store, &t.a.id, 30, &[&t.a_inbox], None).await;
        let (b2, _) = message(&t.store, &t.b.id, 40, &[&t.b_inbox], None).await;
        let both = [t.a.id.clone(), t.b.id.clone()];

        let all = t
            .store
            .list_threads_by_role(&both, Role::Inbox, 10, 0, SortOrder::DateDesc)
            .await
            .unwrap();
        let ids = all.iter().map(|th| th.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids, vec![a1, b1, a2.clone(), b2.clone()]);

        let page2 = t
            .store
            .list_threads_by_role(&both, Role::Inbox, 2, 2, SortOrder::DateDesc)
            .await
            .unwrap();
        assert_eq!(
            page2.iter().map(|th| th.id.clone()).collect::<Vec<_>>(),
            vec![a2.clone(), b2.clone()]
        );

        let asc = t
            .store
            .list_threads_by_role(&both, Role::Inbox, 2, 0, SortOrder::DateAsc)
            .await
            .unwrap();
        assert_eq!(
            asc.iter().map(|th| th.id.clone()).collect::<Vec<_>>(),
            vec![b2, a2]
        );
    }

    #[tokio::test]
    async fn role_matches_only_system_labels_of_that_mailbox() {
        let t = two_accounts().await;
        let fake_user = label(&t.store, &t.b.id, "inbox", LabelKind::User).await;
        let fake_folder = label(&t.store, &t.a.id, "Inbox", LabelKind::Folder).await;
        let (real, _) = message(&t.store, &t.a.id, 1, &[&t.a_inbox], None).await;
        message(&t.store, &t.b.id, 2, &[&fake_user], None).await;
        message(&t.store, &t.a.id, 3, &[&fake_folder], None).await;
        message(&t.store, &t.a.id, 4, &[&t.a_sent], None).await;
        let both = [t.a.id.clone(), t.b.id.clone()];

        let inbox = t
            .store
            .list_threads_by_role(&both, Role::Inbox, 10, 0, SortOrder::DateDesc)
            .await
            .unwrap();
        assert_eq!(inbox.len(), 1);
        assert_eq!(inbox[0].id, real);
        let envs = t
            .store
            .list_envelopes_by_role(&both, Role::Inbox, 10, 0)
            .await
            .unwrap();
        assert_eq!(envs.len(), 1);
    }

    #[tokio::test]
    async fn all_mail_leaves_out_trash_and_spam_by_flag_and_by_label() {
        let t = two_accounts().await;
        let trash = label(&t.store, &t.a.id, "TRASH", LabelKind::System).await;
        let spam = label(&t.store, &t.b.id, "Spam", LabelKind::System).await;
        let (kept, _) = message(&t.store, &t.a.id, 1, &[&t.a_inbox], None).await;
        message(&t.store, &t.a.id, 2, &[&trash], None).await;
        message(&t.store, &t.b.id, 3, &[&spam], None).await;
        let (_, flagged) = message(&t.store, &t.a.id, 4, &[], None).await;
        t.store
            .move_to_trash(&flagged, EventSource::User)
            .await
            .unwrap();
        let (half, _) = message(&t.store, &t.b.id, 5, &[&t.b_inbox], None).await;
        message(&t.store, &t.b.id, 6, &[&spam], Some(half.clone())).await;
        let both = [t.a.id.clone(), t.b.id.clone()];

        let threads = t
            .store
            .list_threads_by_role(&both, Role::AllMail, 10, 0, SortOrder::DateDesc)
            .await
            .unwrap();
        assert_eq!(
            threads.iter().map(|th| th.id.clone()).collect::<Vec<_>>(),
            vec![kept, half]
        );
        let envelopes = t
            .store
            .list_envelopes_by_role(&both, Role::AllMail, 10, 0)
            .await
            .unwrap();
        assert_eq!(envelopes.len(), 2);
        let counts = t.store.system_mailbox_counts(&both).await.unwrap();
        let all_mail = counts.iter().find(|(role, _, _)| *role == Role::AllMail);
        assert_eq!(all_mail.map(|(_, _, total)| *total), Some(2));
    }

    #[tokio::test]
    async fn deleting_a_threads_last_message_removes_its_summary_row() {
        let t = two_accounts().await;
        let (thread_id, message_id) = message(&t.store, &t.a.id, 0, &[&t.a_inbox], None).await;
        let provider_id = t
            .store
            .get_envelope(&message_id)
            .await
            .unwrap()
            .unwrap()
            .provider_id;
        let page = t
            .store
            .list_threads_by_role(
                std::slice::from_ref(&t.a.id),
                Role::Inbox,
                10,
                0,
                SortOrder::DateDesc,
            )
            .await
            .unwrap();
        assert_eq!(page.len(), 1);

        t.store
            .delete_messages_and_derived(&t.a.id, std::slice::from_ref(&provider_id))
            .await
            .unwrap();

        let ghosts: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM thread_role_pages WHERE thread_id = ?1")
                .bind(thread_id.as_str())
                .fetch_one(t.store.reader())
                .await
                .unwrap();
        assert_eq!(ghosts, 0, "a deleted thread must not leave a summary row");
        let page = t
            .store
            .list_threads_by_role(
                std::slice::from_ref(&t.a.id),
                Role::Inbox,
                10,
                0,
                SortOrder::DateDesc,
            )
            .await
            .unwrap();
        assert!(
            page.is_empty(),
            "the page must not count a thread whose mail is gone"
        );
    }

    #[tokio::test]
    async fn a_shared_thread_id_never_leaks_an_out_of_scope_account() {
        let t = two_accounts().await;
        let outsider = account(&t.store).await;
        let outsider_inbox = label(&t.store, &outsider.id, "INBOX", LabelKind::System).await;
        let shared = ThreadId::new();
        let mut visible = TestEnvelopeBuilder::new()
            .account_id(t.a.id.clone())
            .build();
        visible.thread_id = shared.clone();
        visible.provider_id = "visible".into();
        visible.subject = "Visible subject".into();
        visible.snippet = "visible snippet".into();
        visible.date = Utc::now() - Duration::minutes(10);
        t.store.upsert_envelope(&visible).await.unwrap();
        t.store
            .set_message_labels(
                &visible.id,
                std::slice::from_ref(&t.a_inbox.id),
                EventSource::Sync,
            )
            .await
            .unwrap();
        let mut hidden = TestEnvelopeBuilder::new()
            .account_id(outsider.id.clone())
            .build();
        hidden.thread_id = shared.clone();
        hidden.provider_id = "hidden".into();
        hidden.subject = "Aaa hidden subject".into();
        hidden.snippet = "hidden snippet".into();
        hidden.from = mxr_core::types::Address {
            name: None,
            email: "secret@outsider.example".into(),
        };
        hidden.date = Utc::now();
        t.store.upsert_envelope(&hidden).await.unwrap();
        t.store
            .set_message_labels(
                &hidden.id,
                std::slice::from_ref(&outsider_inbox.id),
                EventSource::Sync,
            )
            .await
            .unwrap();

        let threads = t
            .store
            .list_threads_by_role(
                std::slice::from_ref(&t.a.id),
                Role::Inbox,
                10,
                0,
                SortOrder::DateDesc,
            )
            .await
            .unwrap();
        assert_eq!(threads.len(), 1);
        let thread = &threads[0];
        assert_eq!(thread.subject, "Visible subject");
        assert_eq!(thread.snippet, "visible snippet");
        assert_eq!(thread.account_id, t.a.id);
        assert_eq!(thread.message_count, 1);
        assert_eq!(thread.message_ids, vec![visible.id.clone()]);
        assert!(thread
            .participants
            .iter()
            .all(|p| p.email != "secret@outsider.example"));
    }
}
