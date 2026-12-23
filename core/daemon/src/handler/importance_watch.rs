use super::HandlerError;
use crate::state::AppState;
use chrono::{DateTime, Duration, Local, NaiveDate, NaiveTime, TimeZone, Utc};
use mxr_core::AccountId;
use mxr_llm::{
    guarded_system_prompt, wrap_untrusted_mail, ChatMessage, CompletionRequest, LlmError,
    LlmFeature,
};
use mxr_protocol::DaemonEvent;
use mxr_reader::{clean, ReaderConfig};
use mxr_store::{
    ImportanceCandidate, ImportanceLevel, MessageImportance, ACT_BY_LEAD_DAYS, URGENT_WITHIN_HOURS,
};
use serde::Deserialize;
use std::time::Duration as StdDuration;
use tokio::time::Instant;

pub(crate) const IMPORTANCE_POLICY_VERSION: &str = "imp-v3";
const WATCH_WINDOW_DAYS: i64 = 30;
const BATCH_CALLS: usize = 8;
const BATCH_BUDGET: StdDuration = StdDuration::from_secs(15);
const WORK_PAGE: u32 = 32;
const MAX_WORK_PAGES: usize = 8;
const MAX_BODY_CHARS: usize = 2000;
const MAX_REASON_CHARS: usize = 180;

const SYSTEM_PROMPT: &str = "You guard the one alert list that interrupts a busy person. Almost every email must stay out of it: expect about 1 in 100 to qualify, and most days to have none. A false alarm costs trust, and every email you keep out is still visible in its normal place.\n\
Output STRICT JSON only with this exact schema:\n\
{\"kind\":\"code|access_notice|security_incident|own_system_failing|receipt|money_problem|policy_update|service_notice|report|offer|travel_change|calendar_change|deadline|health_family|legal_official|conversation|other\",\"owner_must_act\":true|false,\"harm_if_missed\":\"none|minor|serious\",\"act_by\":\"YYYY-MM-DD or null\",\"reason\":\"one short plain-English sentence\"}\n\
\n\
kind, pick the closest:\n\
- code: verification codes, passcodes, magic links, verify-your-email requests.\n\
- access_notice: a routine record that something was done on an account: new sign-in, new device, new key or token, app connected, permission requested, password or photo changed, package published.\n\
- security_incident: the sender itself says there was a compromise, blocked an attack, exposed a secret or password, or locked the account. A routine sign-in notice with \"if this wasn't you\" is access_notice.\n\
- own_system_failing: monitoring says an app, site, or job the owner runs is broken for its users now. A failed build, test, or code check is report.\n\
- receipt: payment, booking, order, refund, compensation, or transfer that worked or was approved.\n\
- money_problem: a payment that failed, a debt, or a charge the sender itself flags as suspicious.\n\
- policy_update: terms, privacy, price, rate, tariff, plan, or feature changes.\n\
- service_notice: another company's outages, maintenance, deprecations, product or vendor security news, routine progress updates.\n\
- report: scheduled or automated reports, metrics, scores, digests, newsletters.\n\
- offer: marketing, rewards, upgrades, recruiters, sales.\n\
- travel_change: the owner's own trip was cancelled, moved, or disrupted. Check-in reminders are other.\n\
- calendar_change: a meeting, interview, or appointment the owner is attending was cancelled or moved to a new time.\n\
- deadline: something the owner holds will lapse or be lost on a date.\n\
- health_family: medical, school, childcare, or family matters.\n\
- legal_official: courts, tax, immigration, government, insurers, solicitors.\n\
- conversation: a person writing about work or life.\n\
\n\
owner_must_act is true only when the email itself shows that this owner has to do a specific thing. Reviewing, checking, being aware, or \"if this wasn't you\" is not an action. Something already handled, optional, or addressed to someone else is false.\n\
harm_if_missed is serious only for real loss that is hard to undo. Serious: a failed or missed payment on a loan, card, instalment plan, rent, mortgage, insurance, or utility; the owner's flight or main travel moved or cancelled; suspicious activity or a compromise on an account that holds the owner's money, email, identity, or code; a leaked password or key; a domain about to lapse or just lapsed; a production system the owner runs that is failing; a deadline on a contract, tender, or legal, tax, immigration, medical, or insurance matter. Minor: subscriptions, free tiers, rewards, parking, small bookings, routine bills not yet overdue, software updates, sign-in setup, or a breach that exposed only contact details. Never speculate: if the harm depends on something the email does not say happened, it is not serious.\n\
act_by is the date the email gives for acting, or null. Resolve relative dates against Received.\n\
reason names what the owner must do and by when, under 140 characters, or for anything else what the email is. No exclamation marks.\n\
Return JSON only.";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct WatchOutcome {
    pub evaluated: usize,
    pub breakthroughs: usize,
    pub has_more_due: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum StakesKind {
    Code,
    AccessNotice,
    SecurityIncident,
    OwnSystemFailing,
    Receipt,
    MoneyProblem,
    PolicyUpdate,
    ServiceNotice,
    Report,
    Offer,
    TravelChange,
    CalendarChange,
    Deadline,
    HealthFamily,
    LegalOfficial,
    Conversation,
    #[serde(other)]
    Other,
}

impl StakesKind {
    const fn may_interrupt(self) -> bool {
        !matches!(
            self,
            Self::Code
                | Self::AccessNotice
                | Self::Receipt
                | Self::PolicyUpdate
                | Self::ServiceNotice
                | Self::Report
                | Self::Offer
        )
    }

    const fn is_already_happening(self) -> bool {
        matches!(
            self,
            Self::SecurityIncident
                | Self::OwnSystemFailing
                | Self::MoneyProblem
                | Self::TravelChange
                | Self::CalendarChange
        )
    }

    const fn matters_without_an_action(self) -> bool {
        matches!(
            self,
            Self::SecurityIncident | Self::TravelChange | Self::CalendarChange
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Harm {
    None,
    Minor,
    Serious,
}

#[derive(Debug, Deserialize)]
struct Verdict {
    kind: StakesKind,
    owner_must_act: bool,
    harm_if_missed: Harm,
    #[serde(default)]
    act_by: Option<String>,
    #[serde(default)]
    reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Decision {
    level: ImportanceLevel,
    breakthrough: bool,
    reason: String,
    model: Option<String>,
    act_by_at: Option<DateTime<Utc>>,
}

struct ActiveWatchGuard<'a> {
    state: &'a AppState,
    account: AccountId,
}

impl<'a> ActiveWatchGuard<'a> {
    fn try_acquire(state: &'a AppState, account: &AccountId) -> Option<Self> {
        if state.importance_watch_active.lock().insert(account.clone()) {
            Some(Self {
                state,
                account: account.clone(),
            })
        } else {
            None
        }
    }
}

impl Drop for ActiveWatchGuard<'_> {
    fn drop(&mut self) {
        self.state
            .importance_watch_active
            .lock()
            .remove(&self.account);
    }
}

pub(crate) fn judge_ready(state: &AppState) -> bool {
    let pinned = state.llm.for_feature(LlmFeature::Commitments).pin();
    pinned.is_configured() && pinned.blocked_reason().is_none()
}

pub(crate) async fn enrich_account(
    state: &AppState,
    account: &AccountId,
    now: DateTime<Utc>,
) -> Result<WatchOutcome, HandlerError> {
    enrich_account_with_budget(state, account, now, BATCH_CALLS).await
}

pub(crate) async fn enrich_account_with_budget(
    state: &AppState,
    account: &AccountId,
    now: DateTime<Utc>,
    max_calls: usize,
) -> Result<WatchOutcome, HandlerError> {
    if !state.config_snapshot().modes_enabled() {
        return Ok(WatchOutcome::default());
    }
    let Some(_guard) = ActiveWatchGuard::try_acquire(state, account) else {
        return Ok(WatchOutcome {
            evaluated: 0,
            breakthroughs: 0,
            has_more_due: true,
        });
    };

    let runtime = state.llm.for_feature(LlmFeature::Commitments);
    let pinned = runtime.pin();
    let llm_active = max_calls > 0 && pinned.is_configured() && pinned.blocked_reason().is_none();

    let since = now - Duration::days(WATCH_WINDOW_DAYS);
    let deadline = Instant::now() + BATCH_BUDGET;
    let mut llm_calls = 0usize;
    let mut outcome = WatchOutcome::default();
    let mut cursor: Option<(i64, mxr_core::MessageId)> = None;
    let mut llm_stopped = false;
    let mut newly_flagged_events: Vec<DaemonEvent> = Vec::new();
    let push_window = now - Duration::hours(6);

    for _ in 0..MAX_WORK_PAGES {
        let candidates = state
            .store
            .list_importance_candidates(
                account,
                since,
                IMPORTANCE_POLICY_VERSION,
                llm_active,
                WORK_PAGE,
                cursor.as_ref().map(|(date, id)| (*date, id)),
            )
            .await?;
        if candidates.is_empty() {
            break;
        }
        let page_full = candidates.len() >= usize::try_from(WORK_PAGE).unwrap_or(usize::MAX);
        let next_cursor = candidates
            .last()
            .map(|c| (c.date.timestamp(), c.message_id.clone()));

        for candidate in &candidates {
            let body = cleaned_body(candidate);
            let llm_fp = candidate_fingerprint(candidate, &body, llm_active);
            let rule_fp = candidate_fingerprint(candidate, &body, false);
            let deterministic = score_subject(&candidate.subject, candidate.home.as_deref());

            let mut used_llm = false;
            let mut decision = deterministic;
            let mut deferred = false;
            let mut pending_success_attempt: Option<String> = None;

            let wants_llm = llm_active
                && (candidate.unread || candidate.not_sure || decision.breakthrough)
                && !is_obvious_bulk_promo(candidate, &body);

            if wants_llm {
                let attempt_key = format!("importance:v1:{}", candidate.message_id);
                if runtime.background_attempt_due(&attempt_key, &llm_fp) {
                    let out_of_budget = llm_calls >= max_calls || Instant::now() >= deadline;
                    if llm_stopped || out_of_budget {
                        outcome.has_more_due = true;
                        deferred = !llm_stopped;
                    } else {
                        let req = judge_request(candidate, &body);
                        llm_calls += 1;
                        match runtime.complete_background(req).await {
                            Ok(resp) => {
                                if let Some(verdict) = parse_verdict(&resp.content) {
                                    decision = decide(&verdict, candidate.date, now, &Local);
                                    decision.model = Some(resp.model);
                                    used_llm = true;
                                    pending_success_attempt = Some(attempt_key);
                                } else {
                                    runtime.record_background_attempt(&attempt_key, &llm_fp, false);
                                    tracing::warn!(
                                        message = %candidate.message_id,
                                        "importance LLM judge returned invalid JSON"
                                    );
                                }
                            }
                            Err(LlmError::Disabled | LlmError::PrivacyBlocked(_)) => {
                                llm_stopped = true;
                            }
                            Err(error @ LlmError::CircuitOpen { .. }) => {
                                runtime.record_background_failure(&attempt_key, &llm_fp, &error);
                                llm_stopped = true;
                            }
                            Err(error) => {
                                runtime.record_background_failure(&attempt_key, &llm_fp, &error);
                                tracing::warn!(
                                    message = %candidate.message_id,
                                    %error,
                                    "importance LLM judge failed; keeping rule assessment"
                                );
                            }
                        }
                    }
                }
            }

            if deferred {
                continue;
            }

            let stored_fp = if used_llm || !wants_llm {
                llm_fp.clone()
            } else {
                rule_fp
            };

            if !used_llm
                && candidate.existing_fingerprint.as_deref() == Some(stored_fp.as_str())
                && candidate.existing_source.as_deref() == Some("rule")
            {
                continue;
            }

            let record = MessageImportance {
                message_id: candidate.message_id.clone(),
                account_id: candidate.account_id.clone(),
                thread_id: candidate.thread_id.clone(),
                policy_version: IMPORTANCE_POLICY_VERSION.to_string(),
                input_fingerprint: stored_fp,
                level: decision.level,
                breakthrough: decision.breakthrough,
                reason: decision.reason,
                source: if used_llm {
                    "model".to_string()
                } else {
                    "rule".to_string()
                },
                model: decision.model,
                act_by_at: decision.act_by_at,
                dismissed_at: None,
                created_at: now,
                updated_at: now,
            };
            state.store.upsert_message_importance(&record).await?;
            if let Some(attempt_key) = pending_success_attempt {
                runtime.record_background_attempt(&attempt_key, &llm_fp, true);
            }
            outcome.evaluated += 1;
            if record.breakthrough {
                outcome.breakthroughs += 1;
                if candidate.unread
                    && candidate.date >= push_window
                    && !candidate.existing_breakthrough
                    && record
                        .act_by_at
                        .is_none_or(|at| at <= now + Duration::days(ACT_BY_LEAD_DAYS))
                {
                    newly_flagged_events.push(DaemonEvent::ImportantBreakthrough {
                        account_id: candidate.account_id.clone(),
                        message_id: candidate.message_id.clone(),
                        thread_id: candidate.thread_id.clone(),
                        sender_name: candidate.from_name.clone(),
                        sender_email: candidate.from_email.clone(),
                        subject: candidate.subject.clone(),
                        level: record.level.as_str().to_string(),
                        reason: record.reason.clone(),
                    });
                }
            }
        }

        if !page_full {
            break;
        }
        cursor = next_cursor;
    }

    if outcome.breakthroughs > 0 {
        crate::chimes::emit_daemon_event(
            state,
            DaemonEvent::ModesChanged {
                account_id: Some(account.clone()),
            },
        );
    }
    for event in newly_flagged_events {
        crate::chimes::emit_daemon_event(state, event);
    }

    Ok(outcome)
}

fn cleaned_body(candidate: &ImportanceCandidate) -> String {
    let plain = candidate
        .text_plain
        .as_deref()
        .filter(|text| !text.trim().is_empty());
    let html = candidate.text_html.as_deref().filter(|_| plain.is_none());
    let cleaned = if plain.is_some() || html.is_some() {
        clean(plain, html, &ReaderConfig::default()).content
    } else {
        candidate.snippet.clone()
    };
    truncate_chars(cleaned.trim(), MAX_BODY_CHARS).to_string()
}

fn candidate_fingerprint(candidate: &ImportanceCandidate, body: &str, llm_active: bool) -> String {
    let body_tag = if candidate.has_body { "body" } else { "nobod" };
    let mode_tag = if llm_active { "llm" } else { "rule" };
    let digest = mxr_store::assessment_fingerprint(&format!(
        "{IMPORTANCE_POLICY_VERSION}|{}|{}|{}|{}|{}",
        candidate.from_email.to_ascii_lowercase(),
        candidate.subject,
        candidate.home.as_deref().unwrap_or("unplaced"),
        candidate.not_sure,
        body
    ));
    format!("{digest}:{mode_tag}:{body_tag}")
}

fn judge_request(candidate: &ImportanceCandidate, body: &str) -> CompletionRequest {
    CompletionRequest {
        max_tokens: Some(220),
        temperature: Some(0.0),
        messages: vec![
            ChatMessage::system(guarded_system_prompt(SYSTEM_PROMPT)),
            ChatMessage::user(format!(
                "{}\n\nReturn JSON only.",
                wrap_untrusted_mail(&build_user_prompt(candidate, body))
            )),
        ],
    }
}

fn build_user_prompt(candidate: &ImportanceCandidate, body: &str) -> String {
    let from = match candidate.from_name.as_deref().map(str::trim) {
        Some(name) if !name.is_empty() => format!("{name} <{}>", candidate.from_email),
        _ => candidate.from_email.clone(),
    };
    let relationship = if candidate.owner_sent_to > 0 {
        format!(
            "known contact (owner wrote {} times, received {})",
            candidate.owner_sent_to, candidate.sender_inbound
        )
    } else if candidate.sender_inbound > 1 {
        format!(
            "recurring sender (owner never wrote, received {})",
            candidate.sender_inbound
        )
    } else {
        "first-time sender (owner never wrote)".to_string()
    };
    let home = candidate.home.as_deref().unwrap_or("unclassified");
    let audience = if !candidate.cc_addrs.trim().is_empty() && candidate.cc_addrs.trim() != "[]" {
        "cc_present"
    } else if !candidate.to_addrs.trim().is_empty() && candidate.to_addrs.trim() != "[]" {
        "direct_to"
    } else {
        "list_or_bcc"
    };
    format!(
        "Received: {received}\n\
         From: {from}\n\
         Relationship: {relationship}\n\
         Addressing: {audience}\n\
         Current mode: {home}{}\n\
         Subject: {}\n\
         Body:\n{}",
        if candidate.not_sure {
            " (uncertain)"
        } else {
            ""
        },
        candidate.subject.trim(),
        body,
        received = candidate.date.with_timezone(&Local).format("%Y-%m-%d %A"),
    )
}

fn parse_verdict(raw: &str) -> Option<Verdict> {
    serde_json::from_str(extract_json(raw)).ok()
}

fn decide<Tz: TimeZone>(
    verdict: &Verdict,
    received: DateTime<Utc>,
    now: DateTime<Utc>,
    tz: &Tz,
) -> Decision {
    let act_by_at = verdict
        .act_by
        .as_deref()
        .and_then(|raw| NaiveDate::parse_from_str(raw.trim(), "%Y-%m-%d").ok())
        .and_then(|date| {
            tz.from_local_datetime(&date.and_time(NaiveTime::from_hms_opt(23, 59, 59)?))
                .latest()
        })
        .map(|at| at.with_timezone(&Utc))
        .filter(|at| *at >= received);
    let breakthrough = (verdict.owner_must_act || verdict.kind.matters_without_an_action())
        && verdict.harm_if_missed == Harm::Serious
        && verdict.kind.may_interrupt();
    let level = if breakthrough {
        let urgent = match act_by_at {
            Some(at) => at <= now + Duration::hours(URGENT_WITHIN_HOURS),
            None => verdict.kind.is_already_happening(),
        };
        if urgent {
            ImportanceLevel::Urgent
        } else {
            ImportanceLevel::Important
        }
    } else if matches!(verdict.kind, StakesKind::Offer | StakesKind::Report) {
        ImportanceLevel::Low
    } else {
        ImportanceLevel::Normal
    };
    Decision {
        level,
        breakthrough,
        reason: clean_reason(&verdict.reason, level),
        model: None,
        act_by_at,
    }
}

fn clean_reason(raw: &str, level: ImportanceLevel) -> String {
    let collapsed: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed.trim().trim_end_matches('!');
    if trimmed.is_empty() {
        return match level {
            ImportanceLevel::Urgent => "Urgent email needs attention now.".to_string(),
            ImportanceLevel::Important => "Important email flagged for review.".to_string(),
            ImportanceLevel::Normal => "Routine email.".to_string(),
            ImportanceLevel::Low => "Low-priority email.".to_string(),
        };
    }
    truncate_chars(trimmed, MAX_REASON_CHARS).to_string()
}

fn extract_json(raw: &str) -> &str {
    let trimmed = raw.trim();
    let unfenced = trimmed
        .strip_prefix("```json")
        .or_else(|| trimmed.strip_prefix("```"))
        .and_then(|rest| rest.strip_suffix("```"))
        .map_or(trimmed, str::trim);
    match (unfenced.find('{'), unfenced.rfind('}')) {
        (Some(start), Some(end)) if start <= end => &unfenced[start..=end],
        _ => unfenced,
    }
}

fn truncate_chars(text: &str, limit: usize) -> &str {
    match text.char_indices().nth(limit) {
        Some((idx, _)) => &text[..idx],
        None => text,
    }
}

fn is_obvious_bulk_promo(candidate: &ImportanceCandidate, body: &str) -> bool {
    if candidate.home.as_deref() != Some("reading") || candidate.not_sure {
        return false;
    }
    let combined = format!(
        "{}\n{}",
        candidate.subject.to_ascii_lowercase(),
        truncate_chars(body, 600).to_ascii_lowercase()
    );
    let has_promo = [
        "% off",
        "flash sale",
        "shop now",
        "black friday",
        "cyber monday",
        "promo code",
        "coupon code",
        "limited time offer",
    ]
    .iter()
    .any(|needle| combined.contains(needle));
    if !has_promo {
        return false;
    }
    let has_high_stakes = has_any_high_stakes_cue(&combined);
    !has_high_stakes
}

fn has_any_high_stakes_cue(lower: &str) -> bool {
    [
        "flight cancelled",
        "flight canceled",
        "canceled event:",
        "cancelled event:",
        "appointment cancelled",
        "appointment canceled",
        "meeting cancelled",
        "meeting canceled",
        "rescheduled:",
        "payment failed",
        "card declined",
        "account suspended",
        "account locked",
        "unauthorised",
        "unauthorized",
        "suspicious",
        "fraud",
        "security alert",
        "court summons",
        "hmrc",
        "irs notice",
        "visa",
        "medical",
        "lab results",
        "test results",
        "school closed",
        "domain expires",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

pub(crate) fn evaluate_fast_path(
    subject: &str,
    home: Option<&str>,
) -> Option<(ImportanceLevel, bool, String)> {
    let decision = score_subject(subject, home);
    decision
        .breakthrough
        .then_some((decision.level, true, decision.reason))
}

fn score_subject(subject: &str, home: Option<&str>) -> Decision {
    const URGENT_SUBJECTS: &[(&[&str], &str)] = &[
        (
            &[
                "account suspended",
                "account has been suspended",
                "account locked",
                "account has been locked",
                "account compromised",
                "security breach",
            ],
            "Your account is locked, suspended, or compromised.",
        ),
        (
            &[
                "fraud alert",
                "suspicious charge",
                "payment failed",
                "payment declined",
                "card declined",
                "direct debit failed",
                "standing order failed",
                "final notice",
                "disconnection notice",
                "eviction notice",
            ],
            "A payment failed or your bank flagged a problem.",
        ),
        (
            &[
                "school closed",
                "school closure",
                "nursery closed",
                "gas leak",
            ],
            "Emergency or closure notice.",
        ),
        (
            &["court summons", "subpoena", "jury summons"],
            "Legal notice.",
        ),
    ];
    let subject = subject.to_ascii_lowercase();
    let words: Vec<&str> = subject
        .split(|c: char| !c.is_ascii_alphanumeric())
        .collect();
    let has_word = |wanted: &[&str]| words.iter().any(|word| wanted.contains(word));
    let urgent = |reason: &str| Decision {
        level: ImportanceLevel::Urgent,
        breakthrough: true,
        reason: reason.to_string(),
        model: None,
        act_by_at: None,
    };
    if home != Some("reading") {
        if has_word(&["flight", "train"]) && has_word(&["cancelled", "canceled"]) {
            return urgent("Your flight or train was cancelled.");
        }
        for (patterns, reason) in URGENT_SUBJECTS {
            if patterns.iter().any(|pattern| subject.contains(pattern)) {
                return urgent(reason);
            }
        }
    }
    Decision {
        level: if home == Some("reading") {
            ImportanceLevel::Low
        } else {
            ImportanceLevel::Normal
        },
        breakthrough: false,
        reason: "No high-stakes subject found.".to_string(),
        model: None,
        act_by_at: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mxr_core::id::{MessageId, ThreadId};

    fn sample_candidate(subject: &str, home: Option<&str>) -> ImportanceCandidate {
        ImportanceCandidate {
            message_id: MessageId::new(),
            account_id: AccountId::new(),
            thread_id: ThreadId::new(),
            date: Utc::now(),
            from_name: Some("Airline".into()),
            from_email: "noreply@airline.example".into(),
            to_addrs: "me@example.com".into(),
            cc_addrs: String::new(),
            subject: subject.into(),
            snippet: String::new(),
            unread: true,
            home: home.map(str::to_string),
            not_sure: false,
            owner_sent_to: 0,
            sender_inbound: 1,
            has_body: true,
            text_plain: None,
            text_html: None,
            existing_source: None,
            existing_fingerprint: None,
            existing_breakthrough: false,
        }
    }

    fn received() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap()
    }

    fn decide_json(json: &str) -> Decision {
        decide(
            &parse_verdict(json).expect("valid verdict"),
            received(),
            received(),
            &Utc,
        )
    }

    fn verdict(kind: &str, must_act: bool, harm: &str, act_by: &str) -> Decision {
        decide_json(&format!(
            r#"{{"kind":"{kind}","owner_must_act":{must_act},"harm_if_missed":"{harm}","act_by":{act_by},"reason":"Because."}}"#
        ))
    }

    #[test]
    fn only_a_required_action_with_serious_harm_interrupts() {
        assert!(verdict("deadline", true, "serious", "null").breakthrough);
        assert!(!verdict("deadline", false, "serious", "null").breakthrough);
        assert!(!verdict("deadline", true, "minor", "null").breakthrough);
        assert!(!verdict("deadline", true, "none", "null").breakthrough);
    }

    #[test]
    fn a_moved_trip_or_a_compromise_interrupts_without_an_action() {
        assert!(verdict("travel_change", false, "serious", "null").breakthrough);
        assert!(verdict("security_incident", false, "serious", "null").breakthrough);
        assert!(!verdict("security_incident", false, "minor", "null").breakthrough);
    }

    #[test]
    fn routine_kinds_never_interrupt_however_serious_the_model_calls_them() {
        for kind in [
            "code",
            "access_notice",
            "receipt",
            "policy_update",
            "service_notice",
            "report",
            "offer",
        ] {
            assert!(
                !verdict(kind, true, "serious", "null").breakthrough,
                "{kind}"
            );
        }
    }

    #[test]
    fn urgent_means_happening_now_or_due_within_two_days() {
        let level = |kind, act_by| verdict(kind, true, "serious", act_by).level;
        assert_eq!(level("travel_change", "null"), ImportanceLevel::Urgent);
        assert_eq!(level("legal_official", "null"), ImportanceLevel::Important);
        assert_eq!(
            level("legal_official", "\"2026-12-02\""),
            ImportanceLevel::Urgent
        );
        assert_eq!(
            level("money_problem", "\"2026-12-20\""),
            ImportanceLevel::Important
        );
    }

    #[test]
    fn a_date_before_the_email_arrived_is_not_a_deadline() {
        assert_eq!(
            verdict("deadline", true, "serious", "\"2026-11-20\"").act_by_at,
            None
        );
        assert_eq!(
            verdict("deadline", true, "serious", "\"2026-12-01\"").act_by_at,
            Some(Utc.with_ymd_and_hms(2026, 12, 1, 23, 59, 59).unwrap())
        );
    }

    #[test]
    fn a_fenced_reply_parses_and_an_incomplete_one_does_not() {
        assert!(parse_verdict(
            "```json\n{\"kind\":\"newly_invented\",\"owner_must_act\":false,\"harm_if_missed\":\"none\"}\n```"
        )
        .is_some_and(|v| v.kind == StakesKind::Other));
        assert!(parse_verdict(r#"{"level":"urgent","breakthrough":true}"#).is_none());
    }

    #[test]
    fn subject_rules_flag_real_trouble_and_ignore_lookalikes() {
        let alerts = |subject, home| evaluate_fast_path(subject, home).is_some();
        assert!(alerts("Flight BA287 cancelled", Some("updates")));
        assert!(alerts("Payment failed for your mortgage", None));
        assert!(!alerts("Training session cancelled", Some("updates")));
        assert!(!alerts("Final notice: 50% off", Some("reading")));
        assert!(!alerts("New sign-in to your account", Some("updates")));
        assert!(!alerts("Your certificate expires today", Some("updates")));
    }

    #[derive(Deserialize)]
    struct EvalMail {
        date: i64,
        from_name: Option<String>,
        from_email: String,
        to_addrs: String,
        cc_addrs: String,
        subject: String,
        snippet: String,
        home: Option<String>,
        owner_sent_to: i64,
        sender_inbound: i64,
        text_plain: Option<String>,
        text_html: Option<String>,
    }

    #[tokio::test]
    #[ignore = "sends the mail in MXR_IMPORTANCE_EVAL to the configured model"]
    async fn eval_judge_on_exported_mail() {
        use futures::StreamExt;
        let input = std::env::var("MXR_IMPORTANCE_EVAL").expect("path to JSONL mail");
        let config = mxr_config::load_config().expect("config");
        let runtime =
            crate::state::build_llm_runtime(&config.llm).for_feature(LlmFeature::Commitments);
        let mails = std::fs::read_to_string(&input).expect("eval mail");
        let judged: Vec<serde_json::Value> = futures::stream::iter(mails.lines())
            .map(|line| {
                let runtime = &runtime;
                async move {
                    let mail: EvalMail = serde_json::from_str(line).expect("eval row");
                    let mut candidate = sample_candidate(&mail.subject, mail.home.as_deref());
                    candidate.date = DateTime::from_timestamp(mail.date, 0).expect("date");
                    candidate.from_name = mail.from_name;
                    candidate.from_email = mail.from_email;
                    candidate.to_addrs = mail.to_addrs;
                    candidate.cc_addrs = mail.cc_addrs;
                    candidate.snippet = mail.snippet;
                    candidate.owner_sent_to = mail.owner_sent_to;
                    candidate.sender_inbound = mail.sender_inbound;
                    candidate.text_plain = mail.text_plain;
                    candidate.text_html = mail.text_html;
                    let request = judge_request(&candidate, &cleaned_body(&candidate));
                    let reply = runtime.complete(request).await;
                    let raw = reply
                        .as_ref()
                        .map(|r| r.content.clone())
                        .unwrap_or_default();
                    let decision =
                        parse_verdict(&raw).map(|v| decide(&v, candidate.date, Utc::now(), &Local));
                    serde_json::json!({
                        "breakthrough": decision.as_ref().map(|d| d.breakthrough),
                        "level": decision.as_ref().map(|d| d.level.as_str()),
                        "act_by": decision.and_then(|d| d.act_by_at).map(|at| at.timestamp()),
                        "raw": raw,
                        "error": reply.err().map(|e| e.to_string()),
                    })
                }
            })
            .buffered(8)
            .collect()
            .await;
        let lines: Vec<String> = judged.iter().map(ToString::to_string).collect();
        std::fs::write(format!("{input}.judged"), lines.join("\n")).expect("write verdicts");
    }
}
