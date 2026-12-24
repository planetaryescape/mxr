use super::desk_lanes::DESK_WINDOW_DAYS;
use super::HandlerError;
use crate::state::AppState;
use chrono::{DateTime, Duration, Utc};
use mxr_core::asks::{
    Act, ActionKind, Actor, AskAnswer, AskAssessment, AskLlmVerdict, AskState, AskTags, AskVote,
    RecipientRole, ZoneKind,
};
use mxr_core::AccountId;
use mxr_llm::{
    guarded_system_prompt, wrap_untrusted_mail, ChatMessage, CompletionRequest, LlmError,
    LlmFeature, LogprobCompletion, LogprobOptions,
};
use mxr_reader::{clean, ReaderConfig};
use mxr_store::AsksLlmCandidate;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration as StdDuration;
use tokio::time::Instant;

const BATCH_CALLS: usize = 6;
const BATCH_BUDGET: StdDuration = StdDuration::from_secs(15);
const WORK_PAGE: u32 = 24;
const MAX_WORK_PAGES: usize = 8;
const MAX_UNIT_CHARS: usize = 600;
const MAX_AUTHORED_MESSAGE_CHARS: usize = 2000;
const MAX_ATTACHMENT_TEXT_CHARS: usize = 950;
const MAX_PREDECESSOR_CHARS: usize = 600;
const MAX_UNITS_SHOWN: usize = 40;
const LLM_VOTE_RULE: &str = "llm:asks:v4";
const VERBALIZER_TOP_LOGPROBS: u8 = 10;
const VERBALIZER_LOGIT_BIAS: f32 = 20.0;
const VERBALIZER_TOKEN_IDS: [&str; 7] = ["6857", "9339", "9851", "1917", "11222", "4588", "8580"];

const VERBALIZER_PROMPT: &str = "Classify this email into one word: none, thanks, reply, action, promise, asked, or waiting.\n\
Inbound: action (concrete task: unpaid bill/invoice/levy, sign, verify, upload, pay, fix payment, provide, book, attend), \
reply (expects direct reply/decision/follow-up), waiting (sender commits to act), thanks (pure thanks/wrap-up), \
none (newsletters, receipts, auto-paid invoices, cold sales/recruiting outreach, optional invites, CC-only threads).\n\
Outbound: asked (owner asks recipient to act/reply), promise (owner commits to act), none (informational/self-sent digests).\n";

#[derive(Debug, Clone, Copy)]
pub(crate) struct VerbalizerCalibration {
    pub(crate) temperature: f32,
    pub(crate) owner_actionable: f32,
    pub(crate) you_promised: f32,
    pub(crate) you_asked_them: f32,
    pub(crate) they_promised_you: f32,
    pub(crate) closing_acknowledgement: f32,
}

pub(crate) const VERBALIZER_CALIBRATION: VerbalizerCalibration = VerbalizerCalibration {
    temperature: 1.1819,
    owner_actionable: 0.50,
    you_promised: 0.45,
    you_asked_them: 0.55,
    they_promised_you: 0.35,
    closing_acknowledgement: 0.50,
};

const SYSTEM_PROMPT: &str = "You judge whether a direct person email contains an ask, follow-up, promise, or closing acknowledgement. \
Output STRICT JSON only with this exact schema:\n\
{\"verdict\":\"asks_you_to_reply|asks_you|you_promised|you_asked_them|they_promised_you|closing_acknowledgement|none\",\"unit\":0,\"action\":\"reply|send|provide|upload|sign|verify|book|attend|pay|contact|other\"}\n\n\
Rules:\n\
- Judge the email as a whole using AUTHORED MESSAGE first, then cite the matching unit index from AUTHORED UNITS. Never treat a wrapped line fragment out of context.\n\
- For inbound mail (from correspondent to owner), valid verdicts are: asks_you_to_reply, asks_you, they_promised_you, closing_acknowledgement, none.\n\
- Use asks_you_to_reply when the sender expects a reply, answer, decision, confirmation, reminder follow-up, or nudge from the owner in this conversation (for example: \"Reminder in this API link so we share with Lendsqr\", \"Checking in on this\", \"Still waiting on the link\", \"Any update?\"), even when phrased without a question mark.\n\
- NEVER return asks_you or asks_you_to_reply for optional, open-ended, or polite invitations, referral offers, or closing remarks (for example: \"feel free to send anyone strong straight over\", \"let me know if anything comes up\", \"if anyone comes to mind, pass them along\", \"happy to chat whenever\", \"reach out if you ever need anything\", \"no pressure / no rush\"), even from a known contact or when thanking the owner for an earlier offer. Classify those as closing_acknowledgement (when wrapping up a conversation) or none.\n\
- For a cold sender (Relationship says the owner has never written to them): unsolicited sales, recruiting, partnership, SEO/growth, marketing, or SaaS onboarding/check-in outreach is ALWAYS none, NEVER asks_you_to_reply and NEVER asks_you, even when it asks for a call, referral, reply, or action (such as \"Worth a quick chat?\", \"Send anyone strong straight over\", \"Open to exploring?\", or \"Bringing my last note back up\"). Only return asks_you_to_reply or asks_you for a cold sender when it is a genuine direct personal message, warm introduction, customer inquiry, or real administrative request.\n\
- Use asks_you only when the sender explicitly expects the owner to complete a concrete external task with a specific action and object (for example: sign a contract, upload a document, pay an invoice, send a requested file) rather than a conversational reply, unsolicited pitch, or optional \"feel free to\" remark.\n\
- Use they_promised_you when the sender commits to doing something themselves.\n\
- Use closing_acknowledgement for pure thanks, polite closings, seasonal wishes, or explicit no-action messages (for example: \"Perfect, thanks BK\", \"Got it\", \"Sounds good\", \"No problem at all, appreciate you getting back to me, feel free to send anyone strong over\", \"FYI, no action needed\").\n\
- Use none for purely informational notes, unsolicited outreach, or a direct answer to the owner's previous question that introduces no new ask or follow-up.\n\
- For outbound mail (from owner to correspondent), valid verdicts are: you_promised, you_asked_them, none. Use you_promised when the owner commits to doing something (for example: \"I'll create a link they can use\").\n\
- Select unit as the integer index from AUTHORED UNITS that best supports the verdict. Never cite PREVIOUS MESSAGE as the unit. Use null for unit and action when verdict is closing_acknowledgement or none.\n\
- Return JSON only.";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct EnrichOutcome {
    pub enriched: usize,
    pub has_more_due: bool,
}

#[derive(Debug, Deserialize)]
struct LlmAskResponse {
    verdict: String,
    #[serde(default)]
    unit: Option<usize>,
    #[serde(default)]
    action: Option<String>,
}

pub(crate) async fn enrich_account(
    state: &AppState,
    account: &AccountId,
    now: DateTime<Utc>,
) -> Result<EnrichOutcome, HandlerError> {
    enrich_account_with_budget(state, account, now, BATCH_CALLS).await
}

struct ActiveAccountGuard<'a> {
    state: &'a AppState,
    account: AccountId,
}

impl<'a> ActiveAccountGuard<'a> {
    fn try_acquire(state: &'a AppState, account: &AccountId) -> Option<Self> {
        if state.asks_llm_active.lock().insert(account.clone()) {
            Some(Self {
                state,
                account: account.clone(),
            })
        } else {
            None
        }
    }
}

impl Drop for ActiveAccountGuard<'_> {
    fn drop(&mut self) {
        self.state.asks_llm_active.lock().remove(&self.account);
    }
}

pub(crate) async fn enrich_account_with_budget(
    state: &AppState,
    account: &AccountId,
    now: DateTime<Utc>,
    max_calls: usize,
) -> Result<EnrichOutcome, HandlerError> {
    if !state.config_snapshot().modes_enabled() || max_calls == 0 {
        return Ok(EnrichOutcome::default());
    }
    let runtime = state.llm.for_feature(LlmFeature::Commitments);
    let pinned = runtime.pin();
    if !pinned.is_configured() || pinned.blocked_reason().is_some() {
        return Ok(EnrichOutcome::default());
    }
    let Some(_guard) = ActiveAccountGuard::try_acquire(state, account) else {
        return Ok(EnrichOutcome {
            enriched: 0,
            has_more_due: true,
        });
    };
    let since = now - Duration::days(DESK_WINDOW_DAYS);
    let deadline = Instant::now() + BATCH_BUDGET;
    let mut calls = 0usize;
    let mut outcome = EnrichOutcome::default();
    let mut cursor: Option<(i64, mxr_core::MessageId)> = None;
    let mut stop_paging = false;

    for _ in 0..MAX_WORK_PAGES {
        let candidates = state
            .store
            .list_asks_llm_candidates(
                account,
                since,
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
            .map(|candidate| (candidate.date, candidate.message_id.clone()));

        for (idx, candidate) in candidates.iter().enumerate() {
            let selectable = selectable_units(&candidate.assessment);
            if selectable.is_empty() {
                let mut updated = candidate.assessment.clone();
                updated.llm_verdict = Some(AskLlmVerdict::NoAction);
                if state
                    .store
                    .save_asks_llm_enrichment(
                        account,
                        &candidate.thread_id,
                        candidate.input_revision,
                        &candidate.assessment.input_fingerprint,
                        &updated,
                    )
                    .await?
                {
                    outcome.enriched += 1;
                }
                continue;
            }

            let attempt_key = format!("asks:v4:{}", candidate.message_id);
            if !runtime
                .background_attempt_due(&attempt_key, &candidate.assessment.input_fingerprint)
            {
                continue;
            }

            if calls >= max_calls || Instant::now() >= deadline {
                outcome.has_more_due = candidates[idx..].iter().any(|pending| {
                    let key = format!("asks:v4:{}", pending.message_id);
                    runtime.background_attempt_due(&key, &pending.assessment.input_fingerprint)
                });
                stop_paging = true;
                break;
            }

            let use_verbalizer = is_asks_verbalizer_model(pinned.model_name());
            calls += 1;
            let parsed = if use_verbalizer {
                let attachment_names = load_attachment_names(state, &candidate.message_id).await;
                let prompt = build_verbalizer_prompt(candidate, &attachment_names);
                let req = CompletionRequest {
                    max_tokens: Some(1),
                    temperature: Some(1.0),
                    messages: vec![ChatMessage::user(prompt)],
                };
                let completion = match pinned
                    .complete_background_with_logprobs(req, verbalizer_logprob_options())
                    .await
                {
                    Ok(completion) => completion,
                    Err(LlmError::Disabled | LlmError::PrivacyBlocked(_)) => {
                        stop_paging = true;
                        break;
                    }
                    Err(error @ LlmError::CircuitOpen { .. }) => {
                        runtime.record_background_failure(
                            &attempt_key,
                            &candidate.assessment.input_fingerprint,
                            &error,
                        );
                        stop_paging = true;
                        break;
                    }
                    Err(error) => {
                        runtime.record_background_failure(
                            &attempt_key,
                            &candidate.assessment.input_fingerprint,
                            &error,
                        );
                        tracing::warn!(
                            message = %candidate.message_id,
                            %error,
                            "asks verbalizer judge failed; keeping deterministic assessment"
                        );
                        continue;
                    }
                };
                match decode_verbalizer_completion(
                    &completion,
                    candidate.assessment.facts.owner_authored,
                    candidate.assessment.facts.recipient_role,
                    &VERBALIZER_CALIBRATION,
                ) {
                    Some(verdict) => {
                        let preliminary_action = infer_verbalizer_action(
                            &candidate.assessment,
                            None,
                            verdict,
                            &attachment_names,
                            &candidate.subject,
                        );
                        let unit =
                            preferred_fallback_unit(&candidate.assessment, preliminary_action);
                        let action = infer_verbalizer_action(
                            &candidate.assessment,
                            unit,
                            verdict,
                            &attachment_names,
                            &candidate.subject,
                        );
                        LlmAskResponse {
                            verdict: verdict_wire_name(verdict).to_string(),
                            unit,
                            action: action.map(action_wire_name).map(str::to_string),
                        }
                    }
                    None => {
                        runtime.record_background_attempt(
                            &attempt_key,
                            &candidate.assessment.input_fingerprint,
                            false,
                        );
                        tracing::warn!(
                            message = %candidate.message_id,
                            "asks verbalizer judge returned unrecognized label"
                        );
                        continue;
                    }
                }
            } else {
                let predecessor_context =
                    load_predecessor_context(state, &candidate.assessment).await;
                let prompt =
                    build_user_prompt(candidate, &selectable, predecessor_context.as_deref());
                let req = CompletionRequest {
                    max_tokens: Some(250),
                    temperature: Some(0.0),
                    messages: vec![
                        ChatMessage::system(guarded_system_prompt(SYSTEM_PROMPT)),
                        ChatMessage::user(format!(
                            "{}\n\nReturn JSON only.",
                            wrap_untrusted_mail(&prompt)
                        )),
                    ],
                };
                let resp = match pinned.complete_background(req).await {
                    Ok(resp) => resp,
                    Err(LlmError::Disabled | LlmError::PrivacyBlocked(_)) => {
                        stop_paging = true;
                        break;
                    }
                    Err(error @ LlmError::CircuitOpen { .. }) => {
                        runtime.record_background_failure(
                            &attempt_key,
                            &candidate.assessment.input_fingerprint,
                            &error,
                        );
                        stop_paging = true;
                        break;
                    }
                    Err(error) => {
                        runtime.record_background_failure(
                            &attempt_key,
                            &candidate.assessment.input_fingerprint,
                            &error,
                        );
                        tracing::warn!(
                            message = %candidate.message_id,
                            %error,
                            "asks LLM judge failed; keeping deterministic assessment"
                        );
                        continue;
                    }
                };
                match serde_json::from_str(extract_json(&resp.content)) {
                    Ok(parsed) => parsed,
                    Err(error) => {
                        runtime.record_background_attempt(
                            &attempt_key,
                            &candidate.assessment.input_fingerprint,
                            false,
                        );
                        tracing::warn!(
                            message = %candidate.message_id,
                            %error,
                            "asks LLM judge returned invalid JSON"
                        );
                        continue;
                    }
                }
            };

            let mut updated = candidate.assessment.clone();
            if !apply_llm_response(&mut updated, parsed) {
                runtime.record_background_attempt(
                    &attempt_key,
                    &candidate.assessment.input_fingerprint,
                    false,
                );
                tracing::warn!(
                    message = %candidate.message_id,
                    "asks LLM judge returned unrecognized verdict"
                );
                continue;
            }

            runtime.record_background_attempt(
                &attempt_key,
                &candidate.assessment.input_fingerprint,
                true,
            );

            if state
                .store
                .save_asks_llm_enrichment(
                    account,
                    &candidate.thread_id,
                    candidate.input_revision,
                    &candidate.assessment.input_fingerprint,
                    &updated,
                )
                .await?
            {
                outcome.enriched += 1;
            }
        }

        if stop_paging || !page_full {
            break;
        }
        cursor = next_cursor;
    }

    Ok(outcome)
}

fn selectable_units(assessment: &AskAssessment) -> Vec<(usize, ZoneKind, String)> {
    assessment
        .units
        .iter()
        .enumerate()
        .filter_map(|(index, unit)| {
            let zone = assessment.facts.zones.get(unit.zone)?;
            if !matches!(
                zone.kind,
                ZoneKind::Authored | ZoneKind::Subject | ZoneKind::Attachment
            ) {
                return None;
            }
            let quote = assessment.quote(unit)?.trim();
            if quote.is_empty() {
                return None;
            }
            Some((
                index,
                zone.kind,
                truncate(&collapse_soft_wraps(quote), MAX_UNIT_CHARS),
            ))
        })
        .take(MAX_UNITS_SHOWN)
        .collect()
}

async fn load_attachment_names(state: &AppState, message_id: &mxr_core::MessageId) -> Vec<String> {
    let Ok(Some(body)) = state.store.get_body(message_id).await else {
        return Vec::new();
    };
    body.attachments
        .into_iter()
        .map(|att| att.filename.trim().to_string())
        .filter(|name| !name.is_empty())
        .take(6)
        .collect()
}

async fn load_predecessor_context(state: &AppState, assessment: &AskAssessment) -> Option<String> {
    let predecessor_id = assessment.facts.predecessor.as_ref()?;
    let envelope = state.store.get_envelope(predecessor_id).await.ok()??;
    let body = state.store.get_body(predecessor_id).await.ok().flatten();
    let cleaned = match body {
        Some(body) => {
            clean(
                body.text_plain.as_deref(),
                body.text_html.as_deref(),
                &ReaderConfig {
                    strip_signatures: true,
                    collapse_quotes: true,
                    strip_boilerplate: true,
                    strip_tracking: true,
                    html_command: None,
                },
            )
            .content
        }
        None => envelope.snippet,
    };
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(format!(
        "From: {}\n{}",
        envelope.from.email,
        truncate(trimmed, MAX_PREDECESSOR_CHARS)
    ))
}

fn build_user_prompt(
    candidate: &AsksLlmCandidate,
    units: &[(usize, ZoneKind, String)],
    predecessor: Option<&str>,
) -> String {
    let direction = if candidate.assessment.facts.owner_authored {
        "outbound (from owner to correspondent)"
    } else {
        "inbound (from correspondent to owner)"
    };
    let owner_names = if candidate.assessment.facts.owner_names.is_empty() {
        candidate.assessment.facts.owner_addresses.join(", ")
    } else {
        format!(
            "{} ({})",
            candidate.assessment.facts.owner_names.join(", "),
            candidate.assessment.facts.owner_addresses.join(", ")
        )
    };
    let from = match candidate
        .from_name
        .as_deref()
        .filter(|n| !n.trim().is_empty())
    {
        Some(name) => format!("{name} <{}>", candidate.from_email),
        None => candidate.from_email.clone(),
    };
    let relationship = if candidate.assessment.facts.owner_authored {
        "owner message".to_string()
    } else if candidate.owner_sent_to > 0 {
        format!(
            "known contact (owner has sent {} messages to this sender)",
            candidate.owner_sent_to
        )
    } else {
        format!(
            "cold sender (owner has NEVER written to this sender; {} inbound messages received)",
            candidate.sender_inbound.max(1)
        )
    };
    let mut out = format!(
        "Direction: {direction}\nRelationship: {relationship}\nOwner: {owner_names}\nRecipient role: {:?}\nFrom: {from}\nTo: {}\nCc: {}\nSubject: {}\n",
        candidate.assessment.facts.recipient_role,
        truncate(&candidate.to_addrs, 300),
        truncate(&candidate.cc_addrs, 200),
        truncate(&candidate.subject, 240),
    );
    if let Some(prev) = predecessor {
        out.push_str("\nPREVIOUS MESSAGE (context only, never cite as unit):\n");
        out.push_str(prev);
        out.push('\n');
    }
    let full_authored = authored_message_text(&candidate.assessment);
    if !full_authored.is_empty() {
        out.push_str("\nAUTHORED MESSAGE (full context):\n");
        out.push_str(&truncate(&full_authored, MAX_AUTHORED_MESSAGE_CHARS));
        out.push('\n');
    }
    let att_text = attachment_message_text(&candidate.assessment);
    if !att_text.is_empty() {
        out.push_str("\nATTACHMENT TEXT (extracted from attached documents):\n");
        out.push_str(&truncate(&att_text, MAX_ATTACHMENT_TEXT_CHARS));
        out.push('\n');
    }
    out.push_str("\nAUTHORED UNITS (select an index from this list only):\n");
    for (index, kind, text) in units {
        let label = match kind {
            ZoneKind::Subject => "subject",
            ZoneKind::Attachment => "attachment",
            _ => "authored",
        };
        out.push_str(&format!("[{index}] ({label}) {text}\n"));
    }
    out
}

fn authored_message_text(assessment: &AskAssessment) -> String {
    assessment
        .facts
        .zones
        .iter()
        .filter(|zone| zone.kind == ZoneKind::Authored)
        .map(|zone| unwrap_paragraphs(&zone.text))
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn attachment_message_text(assessment: &AskAssessment) -> String {
    assessment
        .facts
        .zones
        .iter()
        .filter(|zone| zone.kind == ZoneKind::Attachment)
        .map(|zone| unwrap_paragraphs(&zone.text))
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn unwrap_paragraphs(text: &str) -> String {
    let normalized = text.replace("\r\n", "\n");
    normalized
        .split("\n\n")
        .map(collapse_soft_wraps)
        .filter(|paragraph| !paragraph.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn collapse_soft_wraps(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn parse_verdict(raw: &str) -> Option<AskLlmVerdict> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "asks_you_to_reply" => Some(AskLlmVerdict::AsksYouToReply),
        "asks_you" => Some(AskLlmVerdict::AsksYou),
        "you_promised" => Some(AskLlmVerdict::YouPromised),
        "you_asked_them" => Some(AskLlmVerdict::YouAskedThem),
        "they_promised_you" => Some(AskLlmVerdict::TheyPromisedYou),
        "closing_acknowledgement" => Some(AskLlmVerdict::ClosingAcknowledgement),
        "none" | "no_action" => Some(AskLlmVerdict::NoAction),
        _ => None,
    }
}

fn parse_action(raw: Option<&str>) -> ActionKind {
    match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("pay") => ActionKind::Pay,
        Some("fix_payment") => ActionKind::FixPayment,
        Some("sign") => ActionKind::Sign,
        Some("verify") => ActionKind::Verify,
        Some("reply") => ActionKind::Reply,
        Some("send") => ActionKind::Send,
        Some("provide") => ActionKind::Provide,
        Some("upload") => ActionKind::Upload,
        Some("book") => ActionKind::Book,
        Some("attend") => ActionKind::Attend,
        Some("renew_or_cancel") => ActionKind::RenewOrCancel,
        Some("register") => ActionKind::Register,
        Some("contact") => ActionKind::Contact,
        _ => ActionKind::Other,
    }
}

fn valid_authored_unit(assessment: &AskAssessment, idx: usize) -> bool {
    let Some(unit) = assessment.units.get(idx) else {
        return false;
    };
    let Some(zone) = assessment.facts.zones.get(unit.zone) else {
        return false;
    };
    matches!(
        zone.kind,
        ZoneKind::Authored | ZoneKind::Subject | ZoneKind::Attachment
    ) && assessment.quote(unit).is_some_and(|q| !q.trim().is_empty())
}

fn single_authored_body_unit(assessment: &AskAssessment) -> Option<usize> {
    let mut authored = assessment.units.iter().enumerate().filter(|(_, unit)| {
        assessment
            .facts
            .zones
            .get(unit.zone)
            .is_some_and(|zone| matches!(zone.kind, ZoneKind::Authored | ZoneKind::Attachment))
            && assessment.quote(unit).is_some_and(|q| !q.trim().is_empty())
    });
    let (first, _) = authored.next()?;
    authored.next().is_none().then_some(first)
}

pub(crate) fn is_asks_verbalizer_model(model: &str) -> bool {
    let lower = model.trim().to_ascii_lowercase();
    let tail = lower.rsplit('/').next().unwrap_or(lower.as_str());
    tail == "mxr-asks"
        || tail.starts_with("mxr-asks:")
        || tail.starts_with("mxr-asks-")
        || tail.starts_with("mxr-asks_")
}

fn verbalizer_logprob_options() -> LogprobOptions {
    let logit_bias: BTreeMap<String, f32> = VERBALIZER_TOKEN_IDS
        .iter()
        .map(|id| ((*id).to_string(), VERBALIZER_LOGIT_BIAS))
        .collect();
    LogprobOptions {
        top_logprobs: VERBALIZER_TOP_LOGPROBS,
        logit_bias,
        post_sampling_probs: true,
    }
}

pub(crate) fn classify_sender_archetype(from_email: &str, from_name: Option<&str>) -> &'static str {
    let em = from_email.trim().to_ascii_lowercase();
    let mut parts = em.splitn(2, '@');
    let local = parts.next().unwrap_or("");
    let domain = parts.next().unwrap_or("");
    let name = from_name.unwrap_or("").trim().to_ascii_lowercase();

    if [
        "noreply",
        "no-reply",
        "donotreply",
        "do-not-reply",
        "mailer-daemon",
        "bounce",
    ]
    .iter()
    .any(|k| local.contains(k))
    {
        return "automated_noreply";
    }
    if [
        "billing",
        "invoice",
        "invoices",
        "accounts",
        "finance",
        "payments",
        "receipts",
        "levy",
        "statements",
    ]
    .iter()
    .any(|k| local.contains(k))
    {
        return "billing_or_finance";
    }
    if ["calendar", "invite", "booking", "reservations"]
        .iter()
        .any(|k| local.contains(k))
    {
        return "calendar_or_booking";
    }
    if [
        "security",
        "auth",
        "verify",
        "login",
        "account-security",
        "alerts",
        "alert",
    ]
    .iter()
    .any(|k| local.contains(k))
    {
        return "security_or_alert";
    }
    if [
        "support",
        "help",
        "care",
        "service",
        "concierge",
        "tickets",
        "desk",
    ]
    .iter()
    .any(|k| local.contains(k))
    {
        return "support_or_service";
    }
    if [
        "newsletter",
        "digest",
        "news",
        "updates",
        "notifications",
        "notify",
        "marketing",
        "promo",
        "hello",
        "info",
        "team",
        "community",
        "events",
    ]
    .iter()
    .any(|k| local.contains(k))
    {
        return "automated_or_list";
    }
    if ["recruit", "talent", "careers", "jobs", "hr"]
        .iter()
        .any(|k| local.contains(k))
        || name.contains("recruit")
    {
        return "recruiting";
    }
    if matches!(
        domain,
        "gmail.com"
            | "googlemail.com"
            | "icloud.com"
            | "me.com"
            | "mac.com"
            | "outlook.com"
            | "hotmail.com"
            | "live.com"
            | "yahoo.com"
            | "proton.me"
            | "protonmail.com"
            | "fastmail.com"
            | "hey.com"
    ) {
        return "personal_freemail";
    }
    if name.contains(' ')
        && ![
            "team",
            "support",
            "billing",
            "notifications",
            "noreply",
            "no-reply",
        ]
        .iter()
        .any(|k| name.contains(k))
    {
        return "named_person_org";
    }
    "organization_sender"
}

fn recipient_role_label(role: RecipientRole) -> &'static str {
    match role {
        RecipientRole::AloneTo => "alone_to",
        RecipientRole::SharedTo => "shared_to",
        RecipientRole::Cc => "cc",
        RecipientRole::Bcc => "bcc",
        RecipientRole::List => "list",
        RecipientRole::Unknown => "unknown",
    }
}

fn answer_rule_label(answer: AskAnswer) -> Option<&'static str> {
    match answer {
        AskAnswer::Nothing => None,
        AskAnswer::NotSure => Some("not_sure"),
        AskAnswer::AsksYou => Some("asks_you"),
        AskAnswer::AsksYouToReply => Some("asks_you_to_reply"),
        AskAnswer::YouPromised => Some("you_promised"),
        AskAnswer::YouAskedThem => Some("you_asked_them"),
        AskAnswer::TheyPromisedYou => Some("they_promised_you"),
    }
}

pub(crate) fn build_verbalizer_prompt(
    candidate: &AsksLlmCandidate,
    attachment_names: &[String],
) -> String {
    let direction = if candidate.assessment.facts.owner_authored {
        "outbound"
    } else {
        "inbound"
    };
    let home = if candidate.assessment.facts.owner_authored {
        "outbound"
    } else {
        "messages"
    };
    let role = recipient_role_label(candidate.assessment.facts.recipient_role);
    let prior_rules: BTreeSet<&'static str> = candidate
        .assessment
        .units
        .iter()
        .filter_map(|u| answer_rule_label(u.answer))
        .collect();
    let rules = if prior_rules.is_empty() {
        "none".to_string()
    } else {
        prior_rules.into_iter().collect::<Vec<_>>().join(", ")
    };
    let atts = if attachment_names.is_empty() {
        "none".to_string()
    } else {
        attachment_names.join(", ")
    };
    let archetype =
        classify_sender_archetype(&candidate.from_email, candidate.from_name.as_deref());
    let sender_line = match candidate
        .from_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(name) => format!("{name} [{archetype}]"),
        None => format!("[{archetype}]"),
    };
    let authored = truncate(
        &authored_message_text(&candidate.assessment),
        MAX_AUTHORED_MESSAGE_CHARS,
    );
    format!(
        "{VERBALIZER_PROMPT}Direction: {direction} | Role: {role} | Home: {home} | Rules: {rules}\nAttachments: {atts}\nFrom: {sender_line}\nSubject: {}\nMessage:\n{authored}\nLabel:",
        truncate(&candidate.subject, 240),
    )
}

fn verbalizer_index(token: &str) -> Option<usize> {
    match token.trim().to_ascii_lowercase().as_str() {
        "none" => Some(0),
        "thanks" => Some(1),
        "reply" => Some(2),
        "action" => Some(3),
        "promise" => Some(4),
        "asked" => Some(5),
        "waiting" => Some(6),
        _ => None,
    }
}

pub(crate) fn decode_verbalizer_completion(
    completion: &LogprobCompletion,
    owner_authored: bool,
    recipient_role: RecipientRole,
    cal: &VerbalizerCalibration,
) -> Option<AskLlmVerdict> {
    if owner_authored && recipient_role == RecipientRole::AloneTo {
        return Some(AskLlmVerdict::NoAction);
    }

    let allowed: &[usize] = if owner_authored {
        &[0, 4, 5]
    } else {
        &[0, 1, 2, 3, 6]
    };

    let mut logits = [f32::NEG_INFINITY; 7];
    let mut seen_any = false;
    for entry in &completion.top_logprobs {
        if let Some(idx) = verbalizer_index(&entry.token) {
            if entry.logprob.is_finite() && entry.logprob > logits[idx] {
                logits[idx] = entry.logprob;
                seen_any = true;
            }
        }
    }
    if !seen_any {
        let first_word = completion
            .response
            .content
            .split(|c: char| !c.is_ascii_alphabetic())
            .find(|s| !s.is_empty())?;
        let idx = verbalizer_index(first_word)?;
        if !allowed.contains(&idx) {
            return Some(AskLlmVerdict::NoAction);
        }
        return match idx {
            0 => Some(AskLlmVerdict::NoAction),
            1 => Some(AskLlmVerdict::ClosingAcknowledgement),
            2 => Some(AskLlmVerdict::AsksYouToReply),
            3 => Some(AskLlmVerdict::AsksYou),
            4 => Some(AskLlmVerdict::YouPromised),
            5 => Some(AskLlmVerdict::YouAskedThem),
            6 => Some(AskLlmVerdict::TheyPromisedYou),
            _ => None,
        };
    }

    let floor_lp = logits
        .iter()
        .copied()
        .filter(|v| v.is_finite())
        .fold(0.0_f32, f32::min)
        - 4.0;
    let temp = cal.temperature.max(0.1);
    let mut scaled = [f32::NEG_INFINITY; 7];
    let mut max_s = f32::NEG_INFINITY;
    for &idx in allowed {
        let raw = if logits[idx].is_finite() {
            logits[idx]
        } else {
            floor_lp
        };
        let s = raw / temp;
        scaled[idx] = s;
        if s > max_s {
            max_s = s;
        }
    }
    let mut probs = [0.0_f32; 7];
    let mut denom = 0.0_f32;
    for &idx in allowed {
        let e = (scaled[idx] - max_s).exp();
        probs[idx] = e;
        denom += e;
    }
    if denom > 0.0 {
        for &idx in allowed {
            probs[idx] /= denom;
        }
    }

    if owner_authored {
        if probs[4] >= cal.you_promised && probs[4] >= probs[5] {
            return Some(AskLlmVerdict::YouPromised);
        }
        if probs[5] >= cal.you_asked_them {
            return Some(AskLlmVerdict::YouAskedThem);
        }
        return Some(AskLlmVerdict::NoAction);
    }

    let p_owner = probs[2] + probs[3];
    if p_owner >= cal.owner_actionable {
        return Some(if probs[3] >= probs[2] {
            AskLlmVerdict::AsksYou
        } else {
            AskLlmVerdict::AsksYouToReply
        });
    }
    if probs[6] >= cal.they_promised_you {
        return Some(AskLlmVerdict::TheyPromisedYou);
    }
    if probs[1] >= cal.closing_acknowledgement {
        return Some(AskLlmVerdict::ClosingAcknowledgement);
    }
    Some(AskLlmVerdict::NoAction)
}

fn verdict_wire_name(verdict: AskLlmVerdict) -> &'static str {
    match verdict {
        AskLlmVerdict::AsksYouToReply => "asks_you_to_reply",
        AskLlmVerdict::AsksYou => "asks_you",
        AskLlmVerdict::YouPromised => "you_promised",
        AskLlmVerdict::YouAskedThem => "you_asked_them",
        AskLlmVerdict::TheyPromisedYou => "they_promised_you",
        AskLlmVerdict::ClosingAcknowledgement => "closing_acknowledgement",
        AskLlmVerdict::NoAction => "none",
    }
}

fn action_wire_name(action: ActionKind) -> &'static str {
    match action {
        ActionKind::Pay => "pay",
        ActionKind::FixPayment => "fix_payment",
        ActionKind::Sign => "sign",
        ActionKind::Verify => "verify",
        ActionKind::Reply => "reply",
        ActionKind::Send => "send",
        ActionKind::Provide => "provide",
        ActionKind::Upload => "upload",
        ActionKind::Book => "book",
        ActionKind::Attend => "attend",
        ActionKind::RenewOrCancel => "renew_or_cancel",
        ActionKind::Register => "register",
        ActionKind::Contact => "contact",
        ActionKind::Other => "other",
    }
}

fn infer_verbalizer_action(
    assessment: &AskAssessment,
    chosen_unit: Option<usize>,
    verdict: AskLlmVerdict,
    attachment_names: &[String],
    subject: &str,
) -> Option<ActionKind> {
    match verdict {
        AskLlmVerdict::NoAction | AskLlmVerdict::ClosingAcknowledgement => None,
        AskLlmVerdict::AsksYouToReply => Some(ActionKind::Reply),
        _ => {
            if let Some(unit) = chosen_unit.and_then(|idx| assessment.units.get(idx)) {
                if unit.answer != AskAnswer::Nothing {
                    if let Some(tags) = unit.tags.as_ref() {
                        if matches!(tags.state, AskState::Pending | AskState::Failed)
                            && tags.action != ActionKind::Other
                        {
                            return Some(tags.action);
                        }
                    }
                }
            }
            let lower_subj = subject.to_ascii_lowercase();
            let lower_atts = attachment_names.join(" ").to_ascii_lowercase();
            if [
                "invoice",
                "levy",
                "statement",
                "bill",
                "payment due",
                "amount due",
            ]
            .iter()
            .any(|k| lower_subj.contains(k) || lower_atts.contains(k))
            {
                return Some(ActionKind::Pay);
            }
            if ["sign", "signature", "docusign", "agreement", "contract"]
                .iter()
                .any(|k| lower_subj.contains(k) || lower_atts.contains(k))
            {
                return Some(ActionKind::Sign);
            }
            if ["verify", "confirm your email", "verification"]
                .iter()
                .any(|k| lower_subj.contains(k))
            {
                return Some(ActionKind::Verify);
            }
            Some(ActionKind::Other)
        }
    }
}

fn preferred_fallback_unit(
    assessment: &AskAssessment,
    action: Option<ActionKind>,
) -> Option<usize> {
    if let Some((idx, _)) =
        assessment.units.iter().enumerate().find(|(idx, u)| {
            u.answer != AskAnswer::Nothing && valid_authored_unit(assessment, *idx)
        })
    {
        return Some(idx);
    }
    if action == Some(ActionKind::Pay) {
        if let Some((idx, _)) = assessment.units.iter().enumerate().find(|(_, u)| {
            assessment
                .facts
                .zones
                .get(u.zone)
                .is_some_and(|z| z.kind == ZoneKind::Attachment)
                && assessment.quote(u).is_some_and(|q| !q.trim().is_empty())
        }) {
            return Some(idx);
        }
    }
    if let Some((idx, _)) = assessment.units.iter().enumerate().find(|(_, u)| {
        assessment
            .facts
            .zones
            .get(u.zone)
            .is_some_and(|z| z.kind == ZoneKind::Authored)
            && assessment.quote(u).is_some_and(|q| !q.trim().is_empty())
    }) {
        return Some(idx);
    }
    assessment
        .units
        .iter()
        .enumerate()
        .find_map(|(idx, _u)| valid_authored_unit(assessment, idx).then_some(idx))
}

fn apply_llm_response(assessment: &mut AskAssessment, response: LlmAskResponse) -> bool {
    let Some(raw_verdict) = parse_verdict(&response.verdict) else {
        return false;
    };
    let verdict = enforce_direction_invariants(assessment, raw_verdict);

    for unit in &mut assessment.units {
        let had_prior_llm_vote = unit
            .votes
            .iter()
            .any(|vote| vote.rule.starts_with("llm:asks"));
        if had_prior_llm_vote {
            unit.votes.retain(|vote| !vote.rule.starts_with("llm:asks"));
            unit.tags = unit
                .votes
                .first()
                .map(|vote| vote.tags.clone())
                .filter(|first| unit.votes.iter().all(|vote| &vote.tags == first));
            unit.answer = AskAnswer::Nothing;
        }
        if unit.answer == AskAnswer::NotSure {
            unit.answer = AskAnswer::Nothing;
        }
    }

    let final_verdict = match verdict {
        AskLlmVerdict::ClosingAcknowledgement | AskLlmVerdict::NoAction => verdict,
        actionable => {
            let chosen = response
                .unit
                .filter(|&idx| valid_authored_unit(assessment, idx))
                .or_else(|| single_authored_body_unit(assessment));
            match chosen {
                Some(idx) => {
                    let parsed_action = parse_action(response.action.as_deref());
                    let (tags, answer) = match actionable {
                        AskLlmVerdict::AsksYouToReply => (
                            AskTags {
                                act: Act::Request,
                                actor: Actor::Owner,
                                state: AskState::Pending,
                                action: ActionKind::Reply,
                                amount: None,
                                due: None,
                                reference: None,
                            },
                            AskAnswer::AsksYouToReply,
                        ),
                        AskLlmVerdict::AsksYou => (
                            AskTags {
                                act: Act::Request,
                                actor: Actor::Owner,
                                state: AskState::Pending,
                                action: if parsed_action == ActionKind::Reply {
                                    ActionKind::Other
                                } else {
                                    parsed_action
                                },
                                amount: None,
                                due: None,
                                reference: None,
                            },
                            AskAnswer::AsksYou,
                        ),
                        AskLlmVerdict::YouPromised => (
                            AskTags {
                                act: Act::Commitment,
                                actor: Actor::Owner,
                                state: AskState::Pending,
                                action: parsed_action,
                                amount: None,
                                due: None,
                                reference: None,
                            },
                            AskAnswer::YouPromised,
                        ),
                        AskLlmVerdict::YouAskedThem => (
                            AskTags {
                                act: Act::Request,
                                actor: Actor::Correspondent,
                                state: AskState::Pending,
                                action: parsed_action,
                                amount: None,
                                due: None,
                                reference: None,
                            },
                            AskAnswer::YouAskedThem,
                        ),
                        AskLlmVerdict::TheyPromisedYou => (
                            AskTags {
                                act: Act::Commitment,
                                actor: Actor::Correspondent,
                                state: AskState::Pending,
                                action: parsed_action,
                                amount: None,
                                due: None,
                                reference: None,
                            },
                            AskAnswer::TheyPromisedYou,
                        ),
                        AskLlmVerdict::ClosingAcknowledgement | AskLlmVerdict::NoAction => {
                            unreachable!()
                        }
                    };
                    let unit = &mut assessment.units[idx];
                    unit.votes.push(AskVote {
                        rule: LLM_VOTE_RULE.into(),
                        tags: tags.clone(),
                    });
                    unit.tags = Some(tags);
                    unit.answer = answer;
                    actionable
                }
                None => AskLlmVerdict::NoAction,
            }
        }
    };

    assessment.llm_verdict = Some(final_verdict);
    true
}

fn enforce_direction_invariants(
    assessment: &AskAssessment,
    verdict: AskLlmVerdict,
) -> AskLlmVerdict {
    if assessment.facts.owner_authored {
        match verdict {
            AskLlmVerdict::YouPromised | AskLlmVerdict::YouAskedThem => verdict,
            _ => AskLlmVerdict::NoAction,
        }
    } else {
        match verdict {
            AskLlmVerdict::AsksYouToReply | AskLlmVerdict::AsksYou => {
                if assessment.facts.owner_replied_afterwards
                    || !matches!(
                        assessment.facts.recipient_role,
                        RecipientRole::AloneTo | RecipientRole::SharedTo
                    )
                {
                    AskLlmVerdict::NoAction
                } else {
                    verdict
                }
            }
            AskLlmVerdict::TheyPromisedYou
            | AskLlmVerdict::ClosingAcknowledgement
            | AskLlmVerdict::NoAction => verdict,
            AskLlmVerdict::YouPromised | AskLlmVerdict::YouAskedThem => AskLlmVerdict::NoAction,
        }
    }
}

fn extract_json(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("```") {
        let rest = rest
            .strip_prefix("json")
            .or_else(|| rest.strip_prefix("JSON"))
            .unwrap_or(rest);
        if let Some(end) = rest.rfind("```") {
            return rest[..end].trim();
        }
    }
    trimmed
}

fn truncate(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max_chars).collect();
    out.push('…');
    out
}
