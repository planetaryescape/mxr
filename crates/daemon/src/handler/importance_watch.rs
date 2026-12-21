use super::HandlerError;
use crate::state::AppState;
use chrono::{DateTime, Duration, Utc};
use mxr_core::AccountId;
use mxr_llm::{
    guarded_system_prompt, wrap_untrusted_mail, ChatMessage, CompletionRequest, LlmError,
    LlmFeature,
};
use mxr_protocol::DaemonEvent;
use mxr_reader::{clean, ReaderConfig};
use mxr_store::{ImportanceCandidate, ImportanceLevel, MessageImportance};
use serde::Deserialize;
use std::time::Duration as StdDuration;
use tokio::time::Instant;

pub(crate) const IMPORTANCE_POLICY_VERSION: &str = "imp-v1";
const WATCH_WINDOW_DAYS: i64 = 30;
const BATCH_CALLS: usize = 8;
const BATCH_BUDGET: StdDuration = StdDuration::from_secs(15);
const WORK_PAGE: u32 = 32;
const MAX_WORK_PAGES: usize = 8;
const MAX_BODY_CHARS: usize = 2000;
const MAX_REASON_CHARS: usize = 180;

const SYSTEM_PROMPT: &str = "You watch all incoming inbox email across every category (people, updates, newsletters, receipts, and unclassified mail) to make sure nothing genuinely important or time-sensitive slips through the cracks.\n\
Output STRICT JSON only with this exact schema:\n\
{\"level\":\"urgent|important|normal|low\",\"breakthrough\":true|false,\"reason\":\"one short plain-English sentence naming the concrete stakes\"}\n\n\
Rules:\n\
- Judge real-world consequence, urgency, and personal relevance, not the email's format or category.\n\
- Use urgent + breakthrough:true when missing the email today carries immediate harm or tight deadlines: flight or train cancellation or schedule change, account lock or suspension or security breach, failed payment or fraud alert, medical or school or family emergency, legal or tax or immigration deadline, domain or certificate expiry, or a critical personal update.\n\
- Use important + breakthrough:true when the email has real stakes the user would regret missing even if it is automated, unclassified, or asks no direct question: a substantive email from a real person sharing important news, a job or contract or offer update, an unexpected billing or policy change, a changed appointment or booking, or a high-value unclassified notice.\n\
- Use normal + breakthrough:false for ordinary updates, routine confirmations, regular newsletters, social notifications, or casual non-urgent messages.\n\
- Use low + breakthrough:false for promotions, marketing offers, sales, cold outreach, routine CI passes, and bulk digests.\n\
- Never set breakthrough:true for marketing urgency like 'sale ends tonight', 'last chance to save', or promotional reminders.\n\
- Never set breakthrough:true when level is normal or low.\n\
- Keep reason under 140 characters, specific to this email, plain English, no exclamation marks.\n\
- Return JSON only.";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct WatchOutcome {
    pub evaluated: usize,
    pub breakthroughs: usize,
    pub has_more_due: bool,
}

#[derive(Debug, Deserialize)]
struct LlmImportanceResponse {
    level: String,
    #[serde(default)]
    breakthrough: bool,
    #[serde(default)]
    reason: String,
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
            let deterministic = score_deterministic(candidate, &body);

            let mut used_llm = false;
            let mut decision = deterministic;
            let mut pending_success_attempt: Option<String> = None;

            let wants_llm = llm_active
                && (candidate.unread || candidate.not_sure || decision.1)
                && !is_obvious_bulk_promo(candidate, &body);

            if wants_llm {
                let attempt_key = format!("importance:v1:{}", candidate.message_id);
                if runtime.background_attempt_due(&attempt_key, &llm_fp) {
                    if llm_stopped || llm_calls >= max_calls || Instant::now() >= deadline {
                        llm_stopped = true;
                        outcome.has_more_due = true;
                    } else {
                        let prompt = build_user_prompt(candidate, &body);
                        let req = CompletionRequest {
                            max_tokens: Some(180),
                            temperature: Some(0.0),
                            messages: vec![
                                ChatMessage::system(guarded_system_prompt(SYSTEM_PROMPT)),
                                ChatMessage::user(format!(
                                    "{}\n\nReturn JSON only.",
                                    wrap_untrusted_mail(&prompt)
                                )),
                            ],
                        };
                        llm_calls += 1;
                        match runtime.complete_background(req).await {
                            Ok(resp) => {
                                if let Some(parsed) = parse_llm_response(&resp.content) {
                                    let level = parsed.0;
                                    let breakthrough = parsed.1;
                                    let reason = parsed.2;
                                    decision = (level, breakthrough, reason, Some(resp.model));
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

            let prior_was_rule = candidate.existing_source.as_deref() == Some("rule");
            let record = MessageImportance {
                message_id: candidate.message_id.clone(),
                account_id: candidate.account_id.clone(),
                thread_id: candidate.thread_id.clone(),
                policy_version: IMPORTANCE_POLICY_VERSION.to_string(),
                input_fingerprint: stored_fp,
                level: decision.0,
                breakthrough: decision.1,
                reason: decision.2,
                source: if used_llm {
                    "model".to_string()
                } else {
                    "rule".to_string()
                },
                model: decision.3,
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
                    && (candidate.existing_source.is_none() || (used_llm && prior_was_rule))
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
        "From: {from}\n\
         Relationship: {relationship}\n\
         Addressing: {audience}\n\
         Current mode: {home}{}\n\
         Unread: {}\n\
         Subject: {}\n\
         Body:\n{}",
        if candidate.not_sure {
            " (uncertain)"
        } else {
            ""
        },
        candidate.unread,
        candidate.subject.trim(),
        body
    )
}

fn parse_llm_response(raw: &str) -> Option<(ImportanceLevel, bool, String)> {
    let parsed: LlmImportanceResponse = serde_json::from_str(extract_json(raw)).ok()?;
    let level = ImportanceLevel::parse(&parsed.level)?;
    let breakthrough = parsed.breakthrough
        && matches!(level, ImportanceLevel::Urgent | ImportanceLevel::Important);
    let reason = clean_reason(&parsed.reason, level);
    Some((level, breakthrough, reason))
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
    snippet: &str,
    home: Option<&str>,
) -> Option<(ImportanceLevel, bool, String)> {
    let (level, breakthrough, reason) = score_text_deterministic(subject, snippet, home);
    breakthrough.then_some((level, true, reason))
}

pub(crate) fn score_deterministic(
    candidate: &ImportanceCandidate,
    body: &str,
) -> (ImportanceLevel, bool, String, Option<String>) {
    let (level, breakthrough, reason) =
        score_text_deterministic(&candidate.subject, body, candidate.home.as_deref());
    (level, breakthrough, reason, None)
}

fn score_text_deterministic(
    subject: &str,
    body: &str,
    home: Option<&str>,
) -> (ImportanceLevel, bool, String) {
    let subject_lower = subject.to_ascii_lowercase();
    let body_lower = truncate_chars(body, 1200).to_ascii_lowercase();
    let combined = format!("{subject_lower}\n{body_lower}");

    let is_promo = [
        "% off",
        "save up to",
        "promo code",
        "coupon",
        "flash sale",
        "shop now",
        "black friday",
        "cyber monday",
        "free shipping",
    ]
    .iter()
    .any(|needle| combined.contains(needle));

    let travel_subject = ["flight", "train", "boarding pass", "itinerary", "rail"]
        .iter()
        .any(|needle| combined.contains(needle));
    let travel_disruption = [
        "cancelled",
        "canceled",
        "delayed",
        "gate change",
        "boarding gate changed",
        "rebooked",
        "schedule change",
        "rail replacement",
    ]
    .iter()
    .any(|needle| combined.contains(needle));
    if travel_subject && travel_disruption && !is_promo {
        return (
            ImportanceLevel::Urgent,
            true,
            "Travel disruption or schedule change.".to_string(),
        );
    }

    const URGENT_RULES: &[(&[&str], &str)] = &[
        (
            &[
                "flight cancelled",
                "flight canceled",
                "flight delayed",
                "gate change",
                "train cancelled",
                "train canceled",
                "booking cancelled",
                "booking canceled",
                "rebooked on",
                "schedule change for your flight",
            ],
            "Travel disruption or schedule change.",
        ),
        (
            &[
                "suspicious sign-in",
                "suspicious login",
                "unauthorized access",
                "unauthorised access",
                "unusual sign-in",
                "unusual login",
                "security breach",
                "password was changed",
                "two-factor authentication disabled",
                "mfa disabled",
                "account compromised",
            ],
            "Account security alert.",
        ),
        (
            &[
                "account suspended",
                "account has been suspended",
                "account locked",
                "account will be closed",
                "account termination",
                "service suspended",
                "access revoked",
            ],
            "Account suspension or access lock warning.",
        ),
        (
            &[
                "fraud alert",
                "suspicious charge",
                "unrecognized charge",
                "unrecognised charge",
                "payment failed",
                "payment declined",
                "card declined",
                "direct debit failed",
                "standing order failed",
                "chargeback",
                "insufficient funds",
                "overdraft",
                "final notice",
                "collection notice",
                "disconnection notice",
                "service disconnection",
                "eviction notice",
            ],
            "Urgent payment or financial alert.",
        ),
        (
            &[
                "school closed",
                "school closure",
                "emergency closure",
                "nursery closed",
                "power outage",
                "water shutoff",
                "gas leak",
            ],
            "Emergency or closure notice.",
        ),
        (
            &[
                "court summons",
                "subpoena",
                "jury summons",
                "tax return rejected",
                "visa decision",
                "immigration decision",
                "biometric appointment",
            ],
            "Legal, tax, or immigration notice.",
        ),
        (
            &[
                "delivery failed",
                "unable to deliver",
                "customs hold",
                "delivery exception",
                "returned to sender",
            ],
            "Delivery problem needs action.",
        ),
    ];

    for (patterns, reason) in URGENT_RULES {
        if patterns.iter().any(|p| combined.contains(p)) {
            return (ImportanceLevel::Urgent, true, (*reason).to_string());
        }
    }

    if is_promo {
        return (
            ImportanceLevel::Low,
            false,
            "Promotional message.".to_string(),
        );
    }

    const IMPORTANT_RULES: &[(&[&str], &str)] = &[
        (
            &[
                "appointment cancelled",
                "appointment canceled",
                "appointment rescheduled",
                "lab results",
                "test results ready",
                "medical results",
                "prescription ready",
                "referral appointment",
            ],
            "Medical or appointment update.",
        ),
        (
            &[
                "domain expires",
                "domain will expire",
                "certificate expires",
                "ssl certificate expired",
                "api key expires",
                "token expires",
            ],
            "Domain, certificate, or credential expiry warning.",
        ),
        (
            &[
                "past due",
                "overdue invoice",
                "overdue balance",
                "action required within",
                "immediate action required",
                "expires today",
                "deadline today",
                "dispute opened",
            ],
            "Time-sensitive action required.",
        ),
        (
            &[
                "production outage",
                "service outage",
                "sev1",
                "sev-1",
                "major incident",
            ],
            "Service outage or major incident.",
        ),
    ];

    for (patterns, reason) in IMPORTANT_RULES {
        if patterns.iter().any(|p| combined.contains(p)) {
            return (ImportanceLevel::Important, true, (*reason).to_string());
        }
    }

    if home == Some("reading") {
        (ImportanceLevel::Low, false, "Reading item.".to_string())
    } else {
        (
            ImportanceLevel::Normal,
            false,
            "No urgent or high-stakes signal detected.".to_string(),
        )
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
        }
    }

    #[test]
    fn deterministic_flags_flight_cancellation_and_ignores_promo() {
        let flight = sample_candidate(
            "Flight BA287 cancelled - rebooking options",
            Some("updates"),
        );
        let (level, breakthrough, reason, _) =
            score_deterministic(&flight, "Your flight was cancelled.");
        assert_eq!(level, ImportanceLevel::Urgent);
        assert!(breakthrough);
        assert!(reason.contains("Travel"));

        let promo = sample_candidate("Flash sale: 50% off expires today!", Some("reading"));
        let (level, breakthrough, _, _) = score_deterministic(&promo, "Use promo code SAVE50 now.");
        assert_eq!(level, ImportanceLevel::Low);
        assert!(!breakthrough);
    }

    #[test]
    fn llm_parser_rejects_breakthrough_on_normal_or_low() {
        let parsed = parse_llm_response(
            r#"```json
            {"level":"normal","breakthrough":true,"reason":"Routine digest"}
            ```"#,
        )
        .expect("valid json");
        assert_eq!(parsed.0, ImportanceLevel::Normal);
        assert!(!parsed.1);

        let urgent = parse_llm_response(
            r#"{"level":"important","breakthrough":true,"reason":"Your clinic moved tomorrow's appointment to 09:00."}"#,
        )
        .expect("valid json");
        assert_eq!(urgent.0, ImportanceLevel::Important);
        assert!(urgent.1);
        assert_eq!(
            urgent.2,
            "Your clinic moved tomorrow's appointment to 09:00."
        );
    }
}
