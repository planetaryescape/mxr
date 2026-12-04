use crate::{decode_id, decode_timestamp, trace_query};
use chrono::{DateTime, Datelike, NaiveDate, Timelike};
use futures::TryStreamExt;
use mxr_core::id::*;
use mxr_core::types::*;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::time::Instant;

const EARLIEST_PLAUSIBLE_TS: i64 = 946_684_800;
const SLOWEST_REPLY_CAP_SECONDS: i64 = 30 * 86_400;
const TOP_N: usize = 5;

type MimeStorageSqlRow = (String, i64, i64);
type ReplyPairSqlRow = (String, i64, Option<i64>, i64);

#[derive(Deserialize)]
struct WrappedRecipient {
    email: Option<String>,
    name: Option<String>,
}

#[derive(sqlx::FromRow)]
struct WrappedMessageRow {
    id: String,
    thread_id: String,
    direction: String,
    from_email: String,
    from_name: Option<String>,
    to_addrs: String,
    cc_addrs: String,
    bcc_addrs: String,
    subject: String,
    date: i64,
    size_bytes: i64,
    flags: i64,
    list_id: Option<String>,
}

struct ContactCounts {
    name: Option<String>,
    inbound: u32,
    outbound: u32,
}

impl super::Store {
    pub async fn wrapped_mail_dated_between(
        &self,
        account_id: Option<&AccountId>,
        after_unix: i64,
        until_unix: i64,
    ) -> Result<bool, sqlx::Error> {
        match account_id {
            Some(aid) => {
                sqlx::query_scalar(
                    "SELECT EXISTS (SELECT 1 FROM messages m
                     WHERE m.account_id = ?1 AND m.date > ?2 AND m.date <= ?3)",
                )
                .bind(aid.as_str())
                .bind(after_unix)
                .bind(until_unix)
                .fetch_one(self.reader())
                .await
            }
            None => {
                sqlx::query_scalar(
                    "SELECT EXISTS (SELECT 1 FROM messages m
                     WHERE m.date > ?1 AND m.date <= ?2)",
                )
                .bind(after_unix)
                .bind(until_unix)
                .fetch_one(self.reader())
                .await
            }
        }
    }

    pub async fn wrapped_summary(
        &self,
        account_id: Option<&AccountId>,
        since_unix: i64,
        until_unix: i64,
        label: &str,
    ) -> Result<WrappedSummary, sqlx::Error> {
        let started_at = Instant::now();
        let floor = since_unix.max(EARLIEST_PLAUSIBLE_TS);

        let self_addresses = self.wrapped_self_addresses().await?;
        let mut acc = WrappedAccumulator::default();
        self.stream_wrapped_messages(account_id, floor, until_unix, &self_addresses, &mut acc)
            .await?;
        let top_mimetype = self
            .wrapped_top_mimetype(account_id, floor, until_unix)
            .await?;
        let reply_discipline = self
            .wrapped_reply_discipline(account_id, floor, until_unix, &self_addresses)
            .await?;

        let aggregated = acc.finish(decode_timestamp(until_unix)?, top_mimetype)?;

        trace_query("wrapped.summary", started_at, 1);
        Ok(WrappedSummary {
            window_start: decode_timestamp(floor)?,
            window_end: decode_timestamp(until_unix)?,
            label: label.to_string(),
            volume: aggregated.volume,
            time_patterns: aggregated.time_patterns,
            top_contacts: aggregated.top_contacts,
            reply_discipline,
            storage: aggregated.storage,
            newsletters: aggregated.newsletters,
            superlatives: aggregated.superlatives,
        })
    }

    async fn wrapped_self_addresses(&self) -> Result<HashSet<String>, sqlx::Error> {
        let emails: Vec<String> = sqlx::query_scalar("SELECT LOWER(email) FROM account_addresses")
            .fetch_all(self.reader())
            .await?;
        Ok(emails.into_iter().collect())
    }

    async fn stream_wrapped_messages(
        &self,
        account_id: Option<&AccountId>,
        since: i64,
        until: i64,
        self_addresses: &HashSet<String>,
        acc: &mut WrappedAccumulator,
    ) -> Result<(), sqlx::Error> {
        match account_id {
            Some(aid) => {
                let aid_str = aid.as_str();
                let mut stream = sqlx::query_as::<_, WrappedMessageRow>(
                    r#"SELECT id, thread_id, direction, from_email, from_name,
                              to_addrs, cc_addrs, bcc_addrs, subject, date,
                              size_bytes, flags, list_id
                       FROM messages
                       WHERE account_id = ?1
                         AND date >= ?2 AND date <= ?3"#,
                )
                .bind(aid_str)
                .bind(since)
                .bind(until)
                .fetch(self.reader());
                while let Some(row) = stream.try_next().await? {
                    acc.push(row, self_addresses);
                }
            }
            None => {
                let mut stream = sqlx::query_as::<_, WrappedMessageRow>(
                    r#"SELECT id, thread_id, direction, from_email, from_name,
                              to_addrs, cc_addrs, bcc_addrs, subject, date,
                              size_bytes, flags, list_id
                       FROM messages
                       WHERE date >= ?1 AND date <= ?2"#,
                )
                .bind(since)
                .bind(until)
                .fetch(self.reader());
                while let Some(row) = stream.try_next().await? {
                    acc.push(row, self_addresses);
                }
            }
        }
        Ok(())
    }

    async fn wrapped_top_mimetype(
        &self,
        account_id: Option<&AccountId>,
        since: i64,
        until: i64,
    ) -> Result<Option<WrappedStorageBucket>, sqlx::Error> {
        let row: Option<MimeStorageSqlRow> = match account_id {
            Some(aid) => {
                sqlx::query_as(
                    r#"SELECT a.mime_type,
                              COALESCE(SUM(a.size_bytes), 0),
                              COUNT(*)
                       FROM messages m
                       CROSS JOIN attachments a ON a.message_id = m.id
                       WHERE m.account_id = ?1
                         AND m.date >= ?2 AND m.date <= ?3
                       GROUP BY a.mime_type
                       ORDER BY SUM(a.size_bytes) DESC
                       LIMIT 1"#,
                )
                .bind(aid.as_str())
                .bind(since)
                .bind(until)
                .fetch_optional(self.reader())
                .await?
            }
            None => {
                sqlx::query_as(
                    r#"SELECT a.mime_type,
                              COALESCE(SUM(a.size_bytes), 0),
                              COUNT(*)
                       FROM messages m
                       CROSS JOIN attachments a ON a.message_id = m.id
                       WHERE m.date >= ?1 AND m.date <= ?2
                       GROUP BY a.mime_type
                       ORDER BY SUM(a.size_bytes) DESC
                       LIMIT 1"#,
                )
                .bind(since)
                .bind(until)
                .fetch_optional(self.reader())
                .await?
            }
        };
        Ok(row.map(|(key, bytes, count)| WrappedStorageBucket {
            key,
            bytes: bytes.max(0) as u64,
            count: count.max(0) as u32,
        }))
    }

    async fn wrapped_reply_discipline(
        &self,
        account_id: Option<&AccountId>,
        since: i64,
        until: i64,
        self_addresses: &HashSet<String>,
    ) -> Result<Option<WrappedReplyDiscipline>, sqlx::Error> {
        let rows: Vec<ReplyPairSqlRow> = match account_id {
            Some(aid) => {
                sqlx::query_as(
                    r#"SELECT counterparty_email, latency_seconds,
                              business_hours_latency_seconds, replied_at
                       FROM reply_pairs
                       WHERE account_id = ?1
                         AND direction = 'i_replied'
                         AND replied_at >= ?2 AND replied_at <= ?3"#,
                )
                .bind(aid.as_str())
                .bind(since)
                .bind(until)
                .fetch_all(self.reader())
                .await?
            }
            None => {
                sqlx::query_as(
                    r#"SELECT counterparty_email, latency_seconds,
                              business_hours_latency_seconds, replied_at
                       FROM reply_pairs
                       WHERE direction = 'i_replied'
                         AND replied_at >= ?1 AND replied_at <= ?2"#,
                )
                .bind(since)
                .bind(until)
                .fetch_all(self.reader())
                .await?
            }
        };

        let mut clock = Vec::new();
        let mut business = Vec::new();
        let mut fastest: Option<(String, i64, i64)> = None;
        let mut slowest: Option<(String, i64, i64)> = None;

        for (email, latency, business_latency, replied_at) in rows {
            if self_addresses.contains(&email.to_ascii_lowercase()) {
                continue;
            }
            clock.push(latency);
            if let Some(b) = business_latency {
                business.push(b);
            }
            if latency > 0 {
                if fastest.as_ref().is_none_or(|cur| latency < cur.1) {
                    fastest = Some((email.clone(), latency, replied_at));
                }
                if latency <= SLOWEST_REPLY_CAP_SECONDS
                    && slowest.as_ref().is_none_or(|cur| latency > cur.1)
                {
                    slowest = Some((email, latency, replied_at));
                }
            }
        }

        if clock.is_empty() {
            return Ok(None);
        }

        clock.sort_unstable();
        business.sort_unstable();

        Ok(Some(WrappedReplyDiscipline {
            sample_count: clock.len() as u32,
            clock_p50_seconds: percentile(&clock, 0.5),
            clock_p90_seconds: percentile(&clock, 0.9),
            business_hours_p50_seconds: if business.is_empty() {
                None
            } else {
                Some(percentile(&business, 0.5))
            },
            business_hours_p90_seconds: if business.is_empty() {
                None
            } else {
                Some(percentile(&business, 0.9))
            },
            fastest: match fastest {
                Some((email, secs, when)) => Some(WrappedReplyExtreme {
                    counterparty_email: email,
                    latency_seconds: secs.max(0) as u32,
                    replied_at: decode_timestamp(when)?,
                }),
                None => None,
            },
            slowest: match slowest {
                Some((email, secs, when)) => Some(WrappedReplyExtreme {
                    counterparty_email: email,
                    latency_seconds: secs.max(0) as u32,
                    replied_at: decode_timestamp(when)?,
                }),
                None => None,
            },
        }))
    }
}

struct AggregatedWrapped {
    volume: WrappedVolume,
    time_patterns: WrappedTimePatterns,
    top_contacts: WrappedTopContacts,
    storage: WrappedStorage,
    newsletters: WrappedNewsletters,
    superlatives: WrappedSuperlatives,
}

#[derive(Default)]
struct WrappedAccumulator {
    total_bytes: i64,
    heaviest: Option<(String, String, String, i64, i64)>,
    inbound_count: u32,
    outbound_count: u32,
    threads: HashMap<String, (u32, String)>,
    day_of_week_distribution: [u32; 7],
    hour_distribution: [u32; 24],
    by_day: HashMap<NaiveDate, (u32, i64)>,
    inbound_contacts: HashMap<String, (Option<String>, u32)>,
    outbound_contacts: HashMap<String, u32>,
    window_contacts: HashMap<String, ContactCounts>,
    lists: HashMap<String, (u32, u32)>,
    inbound_with_list: u32,
}

impl WrappedAccumulator {
    fn push(&mut self, row: WrappedMessageRow, self_addresses: &HashSet<String>) {
        let read_flag = MessageFlags::READ.bits() as i64;

        self.total_bytes = self.total_bytes.saturating_add(row.size_bytes);
        if row.size_bytes > 0
            && self
                .heaviest
                .as_ref()
                .is_none_or(|cur| row.size_bytes > cur.3)
        {
            self.heaviest = Some((
                row.id,
                row.from_email.clone(),
                row.subject.clone(),
                row.size_bytes,
                row.date,
            ));
        }

        if row.direction == "outbound" {
            for recipient in parse_recipients(&row.to_addrs) {
                let Some(email) = recipient.email.filter(|e| !e.is_empty()) else {
                    continue;
                };
                let lower = email.to_ascii_lowercase();
                if self_addresses.contains(&lower) {
                    continue;
                }
                *self.outbound_contacts.entry(lower.clone()).or_insert(0) += 1;
                let entry = self
                    .window_contacts
                    .entry(lower)
                    .or_insert_with(|| ContactCounts {
                        name: None,
                        inbound: 0,
                        outbound: 0,
                    });
                entry.outbound += 1;
                max_opt_str(&mut entry.name, recipient.name.as_deref());
            }
        }

        let from_lower = row.from_email.to_ascii_lowercase();
        if is_self_addressed(
            &from_lower,
            &row.to_addrs,
            &row.cc_addrs,
            &row.bcc_addrs,
            self_addresses,
        ) {
            return;
        }

        if row.direction == "inbound" {
            self.inbound_count += 1;
            if row.list_id.is_some() {
                self.inbound_with_list += 1;
            }
            if !from_lower.is_empty() && !self_addresses.contains(&from_lower) {
                let in_entry = self
                    .inbound_contacts
                    .entry(from_lower.clone())
                    .or_insert_with(|| (None, 0));
                in_entry.1 += 1;
                max_opt_str(&mut in_entry.0, row.from_name.as_deref());

                let win_entry =
                    self.window_contacts
                        .entry(from_lower)
                        .or_insert_with(|| ContactCounts {
                            name: None,
                            inbound: 0,
                            outbound: 0,
                        });
                win_entry.inbound += 1;
                max_opt_str(&mut win_entry.name, row.from_name.as_deref());
            }
        } else if row.direction == "outbound" {
            self.outbound_count += 1;
        }

        if let Some(dt) = DateTime::from_timestamp(row.date, 0) {
            let sqlite_dow = dt.weekday().num_days_from_sunday() as usize;
            let mon_idx = (sqlite_dow + 6) % 7;
            self.day_of_week_distribution[mon_idx] += 1;
            self.hour_distribution[(dt.hour() as usize).min(23)] += 1;
            let day_entry = self.by_day.entry(dt.date_naive()).or_insert((0, row.date));
            day_entry.0 += 1;
            if row.date < day_entry.1 {
                day_entry.1 = row.date;
            }
        }

        if let Some(list_id) = row.list_id {
            let list_entry = self.lists.entry(list_id).or_insert((0, 0));
            list_entry.0 += 1;
            if (row.flags & read_flag) == read_flag {
                list_entry.1 += 1;
            }
        }

        match self.threads.get_mut(&row.thread_id) {
            Some((count, max_subject)) => {
                *count += 1;
                if row.subject > *max_subject {
                    *max_subject = row.subject;
                }
            }
            None => {
                self.threads.insert(row.thread_id, (1, row.subject));
            }
        }
    }

    fn finish(
        self,
        placeholder_last_seen: chrono::DateTime<chrono::Utc>,
        top_mimetype: Option<WrappedStorageBucket>,
    ) -> Result<AggregatedWrapped, sqlx::Error> {
        let Self {
            total_bytes,
            heaviest,
            inbound_count,
            outbound_count,
            threads,
            day_of_week_distribution,
            hour_distribution,
            by_day,
            inbound_contacts,
            outbound_contacts,
            window_contacts,
            lists,
            inbound_with_list,
        } = self;

        let mut busiest_dow_sqlite: Option<i64> = None;
        let mut busiest_dow_count: u32 = 0;
        for sqlite_dow in 0..7usize {
            let count = day_of_week_distribution[(sqlite_dow + 6) % 7];
            if count == 0 {
                continue;
            }
            if count > busiest_dow_count
                || (count == busiest_dow_count && busiest_dow_sqlite.is_none())
            {
                busiest_dow_count = count;
                busiest_dow_sqlite = Some(sqlite_dow as i64);
            }
        }

        let mut busiest_hour: Option<u8> = None;
        let mut busiest_hour_count: u32 = 0;
        for (hr, &count) in hour_distribution.iter().enumerate() {
            if count == 0 {
                continue;
            }
            if count > busiest_hour_count || (count == busiest_hour_count && busiest_hour.is_none())
            {
                busiest_hour_count = count;
                busiest_hour = Some(hr as u8);
            }
        }

        let busiest_day = by_day
            .into_values()
            .max_by(|(a_count, a_ts), (b_count, b_ts)| a_count.cmp(b_count).then(b_ts.cmp(a_ts)));

        let mut most_emailed_to_me: Vec<WrappedContactRank> = inbound_contacts
            .into_iter()
            .map(|(email, (display_name, count))| WrappedContactRank {
                email,
                display_name,
                count,
            })
            .collect();
        most_emailed_to_me.sort_by(|a, b| b.count.cmp(&a.count).then(a.email.cmp(&b.email)));
        most_emailed_to_me.truncate(TOP_N);

        let mut most_emailed_by_me: Vec<WrappedContactRank> = outbound_contacts
            .into_iter()
            .map(|(email, count)| WrappedContactRank {
                email,
                display_name: None,
                count,
            })
            .collect();
        most_emailed_by_me.sort_by(|a, b| b.count.cmp(&a.count).then(a.email.cmp(&b.email)));
        most_emailed_by_me.truncate(TOP_N);

        let mut asym_candidates: Vec<(String, Option<String>, u32, u32, f64)> = Vec::new();
        let mut most_ghosted: Option<WrappedMostGhosted> = None;

        for (email, counts) in window_contacts {
            if counts.outbound == 0
                && counts.inbound >= 10
                && most_ghosted
                    .as_ref()
                    .is_none_or(|cur| counts.inbound > cur.inbound_count)
            {
                most_ghosted = Some(WrappedMostGhosted {
                    email: email.clone(),
                    inbound_count: counts.inbound,
                    outbound_count: 0,
                });
            }
            if counts.inbound >= 5 {
                let denom = counts.inbound.max(counts.outbound).max(1) as f64;
                let asymmetry = (counts.inbound as f64 - counts.outbound as f64).abs() / denom;
                asym_candidates.push((
                    email,
                    counts.name,
                    counts.inbound,
                    counts.outbound,
                    asymmetry,
                ));
            }
        }
        asym_candidates.sort_by(|a, b| {
            b.4.total_cmp(&a.4)
                .then((b.2 + b.3).cmp(&(a.2 + a.3)))
                .then(a.0.cmp(&b.0))
        });
        asym_candidates.truncate(3);

        let most_asymmetric = asym_candidates
            .into_iter()
            .map(
                |(email, display_name, total_inbound, total_outbound, asymmetry)| {
                    ContactAsymmetryRow {
                        email,
                        display_name,
                        total_inbound,
                        total_outbound,
                        asymmetry,
                        last_seen_at: placeholder_last_seen,
                    }
                },
            )
            .collect();

        let unique_lists = lists.len() as u32;
        let top_list = lists
            .into_iter()
            .max_by(|(a_id, (a_total, _)), (b_id, (b_total, _))| {
                a_total.cmp(b_total).then(b_id.cmp(a_id))
            })
            .map(|(list_id, (message_count, opened_count))| WrappedTopList {
                list_id,
                message_count,
                opened_count,
            });
        let list_share_of_inbound_pct = if inbound_count == 0 {
            0.0
        } else {
            100.0 * f64::from(inbound_with_list) / f64::from(inbound_count)
        };

        let thread_count = threads.len() as u32;
        let longest_thread = match threads
            .into_iter()
            .filter(|(_, (count, _))| *count > 1)
            .max_by(|(a_id, (a_count, _)), (b_id, (b_count, _))| {
                a_count.cmp(b_count).then(b_id.cmp(a_id))
            }) {
            Some((id, (message_count, subject))) => Some(WrappedLongestThread {
                thread_id: decode_id(&id)?,
                subject,
                message_count,
            }),
            None => None,
        };

        let heaviest_message = match heaviest {
            Some((id, from_email, subject, size_bytes, date)) => Some(LargestMessageRow {
                message_id: decode_id(&id)?,
                from_email,
                subject,
                size_bytes: size_bytes.max(0) as u64,
                date: decode_timestamp(date)?,
            }),
            None => None,
        };

        Ok(AggregatedWrapped {
            volume: WrappedVolume {
                inbound_count,
                outbound_count,
                thread_count,
            },
            time_patterns: WrappedTimePatterns {
                busiest_day_of_week: busiest_dow_sqlite.map(|d| dow_name(d).to_string()),
                busiest_day_of_week_count: busiest_dow_count,
                busiest_hour_utc: busiest_hour,
                busiest_hour_count,
                busiest_date: match busiest_day {
                    Some((_, first_ts)) => Some(decode_timestamp(first_ts)?),
                    None => None,
                },
                busiest_date_count: busiest_day.map_or(0, |(c, _)| c),
                hour_distribution,
                day_of_week_distribution,
            },
            top_contacts: WrappedTopContacts {
                most_emailed_to_me,
                most_emailed_by_me,
                most_asymmetric,
            },
            storage: WrappedStorage {
                total_bytes: total_bytes.max(0) as u64,
                top_mimetype,
                heaviest_message,
            },
            newsletters: WrappedNewsletters {
                unique_lists,
                top_list,
                list_share_of_inbound_pct,
            },
            superlatives: WrappedSuperlatives {
                longest_thread,
                most_ghosted,
            },
        })
    }
}

fn parse_recipients(json: &str) -> Vec<WrappedRecipient> {
    if json.is_empty() || json == "[]" {
        return Vec::new();
    }
    serde_json::from_str(json).unwrap_or_default()
}

fn is_self_addressed(
    from_lower: &str,
    to_addrs: &str,
    cc_addrs: &str,
    bcc_addrs: &str,
    self_addresses: &HashSet<String>,
) -> bool {
    if !self_addresses.contains(from_lower) {
        return false;
    }
    let mut has_self = false;
    for raw in [to_addrs, cc_addrs, bcc_addrs] {
        for recipient in parse_recipients(raw) {
            let Some(email) = recipient.email.filter(|e| !e.is_empty()) else {
                continue;
            };
            if self_addresses.contains(&email.to_ascii_lowercase()) {
                has_self = true;
            } else {
                return false;
            }
        }
    }
    has_self
}

fn max_opt_str(slot: &mut Option<String>, candidate: Option<&str>) {
    if let Some(value) = candidate {
        if slot.as_deref().is_none_or(|cur| value > cur) {
            *slot = Some(value.to_string());
        }
    }
}

fn percentile(sorted: &[i64], q: f64) -> u32 {
    if sorted.is_empty() {
        return 0;
    }
    let q = q.clamp(0.0, 1.0);
    let idx = ((sorted.len() as f64 - 1.0) * q).round() as usize;
    sorted[idx.min(sorted.len() - 1)].max(0) as u32
}

fn dow_name(d: i64) -> &'static str {
    match d {
        0 => "Sunday",
        1 => "Monday",
        2 => "Tuesday",
        3 => "Wednesday",
        4 => "Thursday",
        5 => "Friday",
        6 => "Saturday",
        _ => "Unknown",
    }
}

#[cfg(test)]
mod tests {
    use crate::test_fixtures::*;
    use crate::Store;
    use chrono::TimeZone;
    use mxr_core::id::*;
    use mxr_core::types::*;
    use mxr_core::Account;

    fn ts(year: i32, month: u32, day: u32, hour: u32) -> chrono::DateTime<chrono::Utc> {
        chrono::Utc
            .with_ymd_and_hms(year, month, day, hour, 0, 0)
            .single()
            .unwrap()
    }

    #[tokio::test]
    async fn wrapped_summary_computes_all_sections_and_excludes_self_addressed_mail() {
        let store = Store::in_memory().await.unwrap();
        let mut account = test_account();
        account.email = "me@example.com".to_string();
        store.insert_account(&account).await.unwrap();
        store
            .add_account_address(&account.id, "me@example.com", true)
            .await
            .unwrap();

        let other_account = Account {
            id: AccountId::new(),
            name: "Other".to_string(),
            email: "other@example.com".to_string(),
            ..test_account()
        };
        store.insert_account(&other_account).await.unwrap();

        let shared_thread = ThreadId::new();
        let mut inbound_ids = Vec::new();
        for i in 0..10u64 {
            let mut env = TestEnvelopeBuilder::new()
                .account_id(account.id.clone())
                .build();
            inbound_ids.push(env.id.as_str());
            env.provider_id = format!("in-alice-{i}");
            env.thread_id = if i < 3 {
                shared_thread.clone()
            } else {
                ThreadId::new()
            };
            env.from = Address {
                name: Some("Alice".to_string()),
                email: "alice@example.com".to_string(),
            };
            env.to = vec![Address {
                name: None,
                email: "me@example.com".to_string(),
            }];
            env.subject = format!("Thread subject {i}");
            env.date = ts(2026, 3, 2, 10);
            env.size_bytes = 1_000 + i * 100;
            env.flags = if i == 0 {
                MessageFlags::READ
            } else {
                MessageFlags::empty()
            };
            store.upsert_envelope(&env).await.unwrap();
            let list_id = if i < 2 {
                Some("news.example.com")
            } else {
                None
            };
            sqlx::query("UPDATE messages SET direction = 'inbound', list_id = ?1 WHERE id = ?2")
                .bind(list_id)
                .bind(env.id.as_str())
                .execute(store.writer())
                .await
                .unwrap();
            if i == 0 {
                sqlx::query(
                    "INSERT INTO attachments (id, message_id, provider_id, filename, mime_type, size_bytes)
                     VALUES (?1, ?2, 'att-1', 'report.pdf', 'application/pdf', 50000)",
                )
                .bind(AttachmentId::new().as_str())
                .bind(env.id.as_str())
                .execute(store.writer())
                .await
                .unwrap();
            }
        }

        let mut out = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .build();
        out.provider_id = "out-bob".to_string();
        out.from = Address {
            name: None,
            email: "me@example.com".to_string(),
        };
        out.to = vec![Address {
            name: Some("Bob".to_string()),
            email: "bob@example.com".to_string(),
        }];
        out.subject = "Hello Bob".to_string();
        out.date = ts(2026, 3, 3, 14);
        out.size_bytes = 2_000;
        store.upsert_envelope(&out).await.unwrap();
        sqlx::query("UPDATE messages SET direction = 'outbound' WHERE id = ?1")
            .bind(out.id.as_str())
            .execute(store.writer())
            .await
            .unwrap();

        let mut self_mail = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .build();
        self_mail.provider_id = "self-note".to_string();
        self_mail.from = Address {
            name: None,
            email: "me@example.com".to_string(),
        };
        self_mail.to = vec![Address {
            name: None,
            email: "me@example.com".to_string(),
        }];
        self_mail.subject = "Note to self".to_string();
        self_mail.date = ts(2026, 3, 4, 15);
        self_mail.size_bytes = 9_999;
        store.upsert_envelope(&self_mail).await.unwrap();
        sqlx::query("UPDATE messages SET direction = 'inbound' WHERE id = ?1")
            .bind(self_mail.id.as_str())
            .execute(store.writer())
            .await
            .unwrap();

        let mut other_msg = TestEnvelopeBuilder::new()
            .account_id(other_account.id.clone())
            .build();
        other_msg.provider_id = "other-in".to_string();
        other_msg.from = Address {
            name: None,
            email: "carol@example.com".to_string(),
        };
        other_msg.to = vec![Address {
            name: None,
            email: "other@example.com".to_string(),
        }];
        other_msg.date = ts(2026, 3, 5, 9);
        other_msg.size_bytes = 500;
        store.upsert_envelope(&other_msg).await.unwrap();
        sqlx::query("UPDATE messages SET direction = 'inbound' WHERE id = ?1")
            .bind(other_msg.id.as_str())
            .execute(store.writer())
            .await
            .unwrap();

        let since = ts(2026, 1, 1, 0).timestamp();
        let until = ts(2026, 12, 31, 23).timestamp();

        let reply_ts = ts(2026, 3, 3, 14).timestamp();
        for (reply_id, parent_id, email, latency, biz) in [
            (
                inbound_ids[1].as_str(),
                inbound_ids[0].as_str(),
                "alice@example.com",
                120i64,
                Some(60i64),
            ),
            (
                inbound_ids[2].as_str(),
                inbound_ids[0].as_str(),
                "bob@example.com",
                3_600,
                Some(1_800),
            ),
            (
                inbound_ids[3].as_str(),
                inbound_ids[0].as_str(),
                "carol@example.com",
                40 * 86_400,
                None,
            ),
            (
                inbound_ids[4].as_str(),
                inbound_ids[0].as_str(),
                "ME@EXAMPLE.COM",
                10,
                Some(10),
            ),
        ] {
            sqlx::query(
                "INSERT INTO reply_pairs
                    (reply_message_id, parent_message_id, account_id, counterparty_email,
                     direction, parent_received_at, replied_at, latency_seconds,
                     business_hours_latency_seconds, created_at)
                 VALUES (?1, ?2, ?3, ?4, 'i_replied', ?5, ?6, ?7, ?8, ?6)",
            )
            .bind(reply_id)
            .bind(parent_id)
            .bind(account.id.as_str())
            .bind(email)
            .bind(reply_ts - latency)
            .bind(reply_ts)
            .bind(latency)
            .bind(biz)
            .execute(store.writer())
            .await
            .unwrap();
        }

        let scoped = store
            .wrapped_summary(Some(&account.id), since, until, "2026")
            .await
            .unwrap();
        let discipline = scoped.reply_discipline.as_ref().unwrap();
        assert_eq!(discipline.sample_count, 3);
        assert_eq!(discipline.fastest.as_ref().unwrap().latency_seconds, 120);
        assert_eq!(discipline.slowest.as_ref().unwrap().latency_seconds, 3_600);
        assert_eq!(discipline.clock_p50_seconds, 3_600);
        assert_eq!(discipline.business_hours_p50_seconds, Some(1_800));
        assert_eq!(scoped.volume.inbound_count, 10);
        assert_eq!(scoped.volume.outbound_count, 1);
        assert_eq!(scoped.volume.thread_count, 9);
        assert_eq!(
            scoped.time_patterns.busiest_day_of_week.as_deref(),
            Some("Monday")
        );
        assert_eq!(scoped.time_patterns.busiest_day_of_week_count, 10);
        assert_eq!(scoped.time_patterns.busiest_hour_utc, Some(10));
        assert_eq!(scoped.time_patterns.busiest_date_count, 10);
        assert_eq!(scoped.top_contacts.most_emailed_to_me.len(), 1);
        assert_eq!(
            scoped.top_contacts.most_emailed_to_me[0].email,
            "alice@example.com"
        );
        assert_eq!(scoped.top_contacts.most_emailed_to_me[0].count, 10);
        assert_eq!(scoped.top_contacts.most_emailed_by_me.len(), 1);
        assert_eq!(
            scoped.top_contacts.most_emailed_by_me[0].email,
            "bob@example.com"
        );
        assert_eq!(scoped.top_contacts.most_asymmetric.len(), 1);
        assert_eq!(
            scoped.top_contacts.most_asymmetric[0].email,
            "alice@example.com"
        );
        assert_eq!(scoped.newsletters.unique_lists, 1);
        let top_list = scoped.newsletters.top_list.as_ref().unwrap();
        assert_eq!(top_list.list_id, "news.example.com");
        assert_eq!(top_list.message_count, 2);
        assert_eq!(top_list.opened_count, 1);
        assert!((scoped.newsletters.list_share_of_inbound_pct - 20.0).abs() < 1e-6);
        let longest = scoped.superlatives.longest_thread.as_ref().unwrap();
        assert_eq!(longest.thread_id, shared_thread);
        assert_eq!(longest.message_count, 3);
        let ghosted = scoped.superlatives.most_ghosted.as_ref().unwrap();
        assert_eq!(ghosted.email, "alice@example.com");
        assert_eq!(ghosted.inbound_count, 10);
        assert_eq!(scoped.storage.total_bytes, 14_500 + 2_000 + 9_999);
        assert_eq!(
            scoped.storage.heaviest_message.as_ref().unwrap().size_bytes,
            9_999
        );
        let mime = scoped.storage.top_mimetype.as_ref().unwrap();
        assert_eq!(mime.key, "application/pdf");
        assert_eq!(mime.bytes, 50_000);
        assert_eq!(mime.count, 1);

        let all = store
            .wrapped_summary(None, since, until, "2026")
            .await
            .unwrap();
        assert_eq!(all.volume.inbound_count, 11);
        assert_eq!(all.volume.outbound_count, 1);

        assert!(store
            .wrapped_mail_dated_between(
                Some(&account.id),
                ts(2026, 3, 2, 0).timestamp(),
                ts(2026, 3, 2, 12).timestamp()
            )
            .await
            .unwrap());
        assert!(!store
            .wrapped_mail_dated_between(
                Some(&other_account.id),
                ts(2026, 3, 2, 0).timestamp(),
                ts(2026, 3, 2, 12).timestamp()
            )
            .await
            .unwrap());
    }
}
