//! One stored answer about an inbound email. Live attention state belongs to projections.
use crate::{AccountId, MessageId};
use serde::{Deserialize, Deserializer, Serialize};

pub const CLASSIFIER_POLICY_VERSION: &str = "r4-1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AssessmentClaim {
    pub rule: String,
    #[serde(deserialize_with = "reason_in_current_names")]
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

/// Stored reasons keep the mode names of the day they were written. This
/// gives the same sentence with the names the modes have now.
pub fn in_current_mode_names(reason: String) -> String {
    match reason.as_str() {
        "you moved this sender to Paper trail" => "you moved this sender to Notices".into(),
        "you moved this sender to Reading" => "you moved this sender to Newsletters".into(),
        "No rule decided" => UNSURE.into(),
        "No rule decided; Messages for now" => unsure_in("Messages"),
        "No rule decided; Updates for now" | "No rule decided; Notices for now" => {
            unsure_in("Notices")
        }
        "No rule decided; Reading for now" | "No rule decided; Newsletters for now" => {
            unsure_in("Newsletters")
        }
        _ => reason,
    }
}

fn reason_in_current_names<'de, D: Deserializer<'de>>(source: D) -> Result<String, D::Error> {
    String::deserialize(source).map(in_current_mode_names)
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
    fn a_stored_reason_reads_with_the_current_mode_names() {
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
