//! One stored answer about an inbound email. Live attention state belongs to projections.
use crate::{AccountId, MessageId};
use serde::{Deserialize, Deserializer, Serialize};

pub const CLASSIFIER_POLICY_VERSION: &str = "r4-1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AssessmentClaim {
    pub rule: String,
    #[serde(deserialize_with = "reason_in_current_words")]
    pub reason: String,
    pub source: String,
    pub evidence: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MailAssessment {
    pub message_id: MessageId,
    pub account_id: AccountId,
    pub policy_version: String,
    pub home: String,
    /// Another mode this email fits too, such as a receipt that is also an
    /// offer. It is in both, and done in one leaves it in the other.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub also: Option<SecondHome>,
    pub facts: AssessmentFacts,
    pub who: String,
    pub deciding: AssessmentClaim,
    pub overridden: Vec<AssessmentClaim>,
    pub not_sure: Option<String>,
    pub fallback: bool,
    pub pending_body: bool,
    /// Digest of the canonical observed inputs, never mail content.
    pub input_fingerprint: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SecondHome {
    pub home: String,
    pub rule: String,
    #[serde(deserialize_with = "reason_in_current_words")]
    pub reason: String,
}

impl MailAssessment {
    pub fn sits_in(&self, mode: &str) -> bool {
        self.home == mode || self.also.as_ref().is_some_and(|also| also.home == mode)
    }
}

pub const UNSURE: &str = "I couldn't tell if this needs you";

pub fn unsure_in(mode: &str) -> String {
    format!("{UNSURE}, so it's in {mode} for now")
}

/// Stored reasons keep the words of the day they were written. This gives
/// the same sentence with the mode names of today, in words that name no
/// mail header.
pub fn in_current_words(reason: String) -> String {
    let plain = match reason.as_str() {
        "you moved this sender to Paper trail" => "you moved this sender to Notices",
        "you moved this sender to Reading" => "you moved this sender to Newsletters",
        "No rule decided" => UNSURE,
        "No rule decided; Messages for now" => return unsure_in("Messages"),
        "No rule decided; Updates for now" | "No rule decided; Notices for now" => {
            return unsure_in("Notices")
        }
        "No rule decided; Reading for now" | "No rule decided; Newsletters for now" => {
            return unsure_in("Newsletters")
        }
        "has List-Unsubscribe" => HAS_UNSUBSCRIBE,
        "mailing list" | "mailing list, has List-Unsubscribe" | "a tagged list post" => {
            MAILING_LIST
        }
        "sends to mailing lists" => "from someone who sends to mailing lists",
        "automated sender, has List-Unsubscribe" | "automated sending domain, has List-Unsubscribe" => {
            "automated sender, with an unsubscribe link"
        }
        "automated sending domain" => "automated sender",
        "automated sending domain, sent to a mailing list" => {
            "automated sender, sent to a mailing list"
        }
        "newsletter address" | "newsletter sending domain" | "from a newsletter domain" => {
            "from a newsletter address"
        }
        "newsletter address, has List-Unsubscribe"
        | "newsletter sending domain, has List-Unsubscribe" => {
            "from a newsletter address, with an unsubscribe link"
        }
        "newsletter address, sent to a mailing list"
        | "newsletter sending domain, sent to a mailing list" => {
            "from a newsletter address, sent to a mailing list"
        }
        "no-reply sender, has List-Unsubscribe" | "no-reply sender, no list headers" => NO_REPLY,
        "from a domain for notices" => "from an address for notices",
        "a role address" | "from an address that a team owns" => TEAM_ADDRESS,
        "a role address you have never written to" => TEAM_ADDRESS_NEVER_WRITTEN_TO,
        "message declares itself automatically generated" => SAYS_AUTOMATIC,
        "structured billing document: document reference, date, order or amount, and delivery framing" => {
            BILLING_DOCUMENT
        }
        "informational update: FYI or report delivery, recipient context, and no directed request" => {
            FOR_INFORMATION
        }
        "automatic message-purpose evidence" => SENT_AUTOMATICALLY,
        "repeated subject templates with bulk precedence, and no correspondence history" => {
            REPEATS_SUBJECTS
        }
        "authored reply with a request directed to an owned recipient" => REPLY_THAT_ASKS,
        "authored reply in existing correspondence; no new directed request detected" => {
            REPLY_TO_YOU
        }
        "authored request directed to an owned recipient" => ASKS_YOU,
        "possible personal mail; no decisive list or automation evidence" => PERHAPS_A_PERSON,
        "conflicting sender and mail client headers" => {
            "the sender's name does not fit how the email was sent"
        }
        "formatted as an automated HTML email" => "laid out like an automatic email",
        _ => return reason,
    };
    plain.into()
}

pub const HAS_UNSUBSCRIBE: &str = "has an unsubscribe link";
pub const MAILING_LIST: &str = "sent to a mailing list";
pub const NO_REPLY: &str = "from an address that takes no replies";
pub const TEAM_ADDRESS: &str = "from an address that a team shares";
pub const TEAM_ADDRESS_NEVER_WRITTEN_TO: &str = "from a team's address you have never written to";
pub const SAYS_AUTOMATIC: &str = "says it was sent automatically";
pub const SENT_AUTOMATICALLY: &str = "sent automatically";
pub const BILLING_DOCUMENT: &str = "a bill with a reference, a date and an amount";
pub const FOR_INFORMATION: &str = "sent for your information";
pub const REPEATS_SUBJECTS: &str = "the sender uses the same subjects again and again";
pub const REPLY_THAT_ASKS: &str = "a reply that asks you for something";
pub const REPLY_TO_YOU: &str = "a reply in a conversation you are part of";
pub const ASKS_YOU: &str = "asks you for something";
pub const PERHAPS_A_PERSON: &str = "looks like a person wrote it";

fn reason_in_current_words<'de, D: Deserializer<'de>>(source: D) -> Result<String, D::Error> {
    String::deserialize(source).map(in_current_words)
}

/// Canonical observations useful for finding missing classifier distinctions.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AssessmentFacts {
    pub sender_shape: String,
    pub has_list_id: bool,
    pub has_unsubscribe: bool,
    pub auto_generated: bool,
    pub bulk: bool,
    pub templated_sender: bool,
    pub written_to: bool,
    pub body_cached: bool,
    pub recipients: usize,
    pub addressed: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stored_reason_reads_in_the_words_of_today() {
        for (stored, shown) in [
            (
                "you moved this sender to Paper trail",
                "you moved this sender to Notices",
            ),
            (
                "No rule decided; Reading for now",
                "I couldn't tell if this needs you, so it's in Newsletters for now",
            ),
            ("sorted by rule: Reading", "sorted by rule: Reading"),
            ("has List-Unsubscribe", HAS_UNSUBSCRIBE),
            (
                "newsletter sending domain, has List-Unsubscribe",
                "from a newsletter address, with an unsubscribe link",
            ),
        ] {
            let claim: AssessmentClaim = serde_json::from_value(serde_json::json!({
                "rule": "decision",
                "reason": stored,
                "source": "you",
                "evidence": [],
            }))
            .expect("a stored claim");
            assert_eq!(claim.reason, shown);
        }
    }
}
