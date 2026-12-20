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
    LlmFeature,
};
use mxr_reader::{clean, ReaderConfig};
use mxr_store::AsksLlmCandidate;
use serde::Deserialize;
use std::time::Duration as StdDuration;
use tokio::time::Instant;

const BATCH_CALLS: usize = 6;
const BATCH_BUDGET: StdDuration = StdDuration::from_secs(15);
const WORK_PAGE: u32 = 24;
const MAX_WORK_PAGES: usize = 8;
const MAX_UNIT_CHARS: usize = 600;
const MAX_AUTHORED_MESSAGE_CHARS: usize = 2000;
const MAX_PREDECESSOR_CHARS: usize = 600;
const MAX_UNITS_SHOWN: usize = 40;
const LLM_VOTE_RULE: &str = "llm:asks:v4";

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

            let predecessor_context = load_predecessor_context(state, &candidate.assessment).await;
            let prompt = build_user_prompt(candidate, &selectable, predecessor_context.as_deref());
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

            calls += 1;
            let resp = match runtime.complete_background(req).await {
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

            let parsed: LlmAskResponse = match serde_json::from_str(extract_json(&resp.content)) {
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
            if !matches!(zone.kind, ZoneKind::Authored | ZoneKind::Subject) {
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
    out.push_str("\nAUTHORED UNITS (select an index from this list only):\n");
    for (index, kind, text) in units {
        let label = match kind {
            ZoneKind::Subject => "subject",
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
    matches!(zone.kind, ZoneKind::Authored | ZoneKind::Subject)
        && assessment.quote(unit).is_some_and(|q| !q.trim().is_empty())
}

fn single_authored_body_unit(assessment: &AskAssessment) -> Option<usize> {
    let mut authored = assessment.units.iter().enumerate().filter(|(_, unit)| {
        assessment
            .facts
            .zones
            .get(unit.zone)
            .is_some_and(|zone| zone.kind == ZoneKind::Authored)
            && assessment.quote(unit).is_some_and(|q| !q.trim().is_empty())
    });
    let (first, _) = authored.next()?;
    authored.next().is_none().then_some(first)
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
