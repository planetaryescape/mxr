//! Notices: notifications as a briefing by source, gathered at fixed cuts
//! and let go in one key (blueprint 22, phase 4).
//!
//! The daemon reads every automated message into one fact line with the
//! numbers it quotes, groups them by source and sorts sources into Needs a
//! look, Changed and Routine. Counts, latest states and deltas are code;
//! there is no model text in this phase. Letting go of a digest takes
//! `dry_run`, and the preview and the run select the same messages.

use mxr_core::id::*;
use serde::{Deserialize, Serialize};

use super::{DeliveryItemData, ModeDoneOutcomeData};

/// The words Notices teaches itself with (D118, the #284 copy).
pub mod updates_copy {
    pub const HEADER: &str = "Notifications gathered twice a day. Read the digest, then let go.";
    pub const NEVER_HAD_ANY: &str = "Notifications from services and apps land here and are gathered into a digest twice a day. Anything that needs you, like a failed payment, shows first with a suggested to-do.";
    /// Filled by code: "Nothing new since 08:00. Next digest at 16:30." A
    /// time that is not today names its day.
    pub const CLEAR_FOR_NOW: &str = "Nothing new since {cut}. Next digest at {next}.";
    pub const ABOUT: &str = "Notices gathers notifications into a digest twice a day, one line per source, like your bank or GitHub, with what changed first. Anything that needs you sits at the top with a suggested to-do that t adds, so you can read this and let it go.";
    pub const LANDS_HERE: &str = "Notifications from services and apps: builds, parcels, sign-in alerts, statements, reports and receipts.";
    pub const WHY: &str = "Here because: {evidence}. In the {cut} digest.";
    pub const FIRST_RUN_LINE: &str = "Notifications, twice a day";
    /// Marks a needs-you line already handed to Todos.
    pub const IN_TODO: &str = "already in Todos";
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum UpdateSignalData {
    Routine,
    Changed,
    NewSource,
    Anomaly,
    NeedsYou,
}

/// Where a line sits in the briefing. Sections never reorder.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum UpdateSectionData {
    NeedsALook,
    Changed,
    Routine,
}

/// How a source is tuned with `K`.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum UpdateSourceSettingData {
    /// In every digest (the default).
    #[default]
    EveryDigest,
    /// Only when something changed or needs a look.
    ChangesOnly,
    /// Never in the digest; mail still reaches Records and search.
    Muted,
    /// Every message sits at the top of Needs a look with a suggested
    /// to-do; nothing goes to Todos until you press `t`.
    Breakthrough,
}

impl UpdateSourceSettingData {
    pub const ALL: [Self; 4] = [
        Self::EveryDigest,
        Self::ChangesOnly,
        Self::Muted,
        Self::Breakthrough,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EveryDigest => "every_digest",
            Self::ChangesOnly => "changes_only",
            Self::Muted => "muted",
            Self::Breakthrough => "breakthrough",
        }
    }

    /// Accepts "muted", "mute", "changes-only", "every digest" and so on.
    pub fn parse(value: &str) -> Option<Self> {
        let wanted: String = value
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|c| c.to_ascii_lowercase())
            .collect();
        Some(match wanted.as_str() {
            "everydigest" | "every" | "default" | "normal" | "unmute" => Self::EveryDigest,
            "changesonly" | "changes" => Self::ChangesOnly,
            "muted" | "mute" => Self::Muted,
            "breakthrough" | "always" => Self::Breakthrough,
            _ => return None,
        })
    }

    /// "Strava: only when something changes."
    pub const fn effect(self) -> &'static str {
        match self {
            Self::EveryDigest => "in every digest",
            Self::ChangesOnly => "only when something changes",
            Self::Muted => "muted, its mail stays in Records and search",
            Self::Breakthrough => "always at the top of Needs a look, with a suggested to-do",
        }
    }
}

/// A number as the message quoted it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UpdateNumberData {
    /// Verbatim: "21.3 km", "R 4,210.00".
    pub raw: String,
    pub value: f64,
    /// "km", "run", "%" or an ISO currency code.
    pub unit: String,
}

/// A change computed by code against the previous message of the same
/// template, only when both numbers share a unit.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UpdateDeltaData {
    pub raw: String,
    pub previous_raw: String,
    /// Percent change; points for a percentage.
    pub change: f64,
    /// "up 12% on last week".
    pub text: String,
    pub against: chrono::DateTime<chrono::Utc>,
}

/// A thing with a state: a parcel, a build or an incident.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UpdateTrackerData {
    /// `parcel`, `build` or `incident`.
    pub kind: String,
    /// As stored: "out_for_delivery", "failed", "resolved".
    pub state: String,
    /// "out for delivery".
    pub state_label: String,
    /// `good` (ended well), `bad` (ended badly), `progress`, or `quiet`
    /// (a parcel with no news for too long).
    pub outcome: String,
    /// A parcel's steps, "ordered" to "delivered", and where it is.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<u32>,
    /// "Expected by Thu 8 Oct · DHL · 3 emails".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery_id: Option<String>,
    /// Available item records are useful identifiers, but may not be the
    /// complete contents of a parcel.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<DeliveryItemData>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tracking_number: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order_number: Option<String>,
}

/// The one place a line opens with `L`. Never a pay link.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UpdateLinkData {
    pub url: String,
    /// Shown before it opens: "github.com".
    pub domain: String,
}

/// Where one field of a line came from.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UpdateProvenanceData {
    /// "fact", "numbers", "delta", "window", "state", "link".
    pub field: String,
    /// "rule", "schema", "code" or "default".
    pub source: String,
    /// "the subject", "21.3 km quoted from the body", "against 30 Sep".
    pub evidence: String,
}

/// One line of the briefing: a source's latest fact per template, or one
/// tracker.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UpdateLineData {
    /// Stable within a digest: source, template or tracker.
    pub id: String,
    pub section: UpdateSectionData,
    pub account_id: AccountId,
    pub source_key: String,
    /// "GitHub acme/api", "Strava".
    pub source_name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sender_email: String,
    /// The fact, written by rules from the subject or the body's first
    /// line: "Run failed: CI - main".
    pub fact: String,
    /// "subject" or "body".
    pub fact_source: String,
    /// The one-time code the newest message gives, to copy: "482913".
    /// Only while the code is in its window; expired lines never show.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub numbers: Vec<UpdateNumberData>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delta: Option<UpdateDeltaData>,
    pub signal: UpdateSignalData,
    /// Messages the line folds.
    pub count: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub message_ids: Vec<MessageId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub thread_ids: Vec<ThreadId>,
    /// The newest message, for `o`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_message_id: Option<MessageId>,
    /// Whether the exact latest email is pinned in the local store. Older
    /// digest payloads omit this and are deliberately treated as unpinned.
    #[serde(default)]
    pub latest_message_pinned: bool,
    /// This line revision has not been opened or peeked, including trackers.
    /// Independent of the source email's READ flag. Omitted by older daemons.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unread: Option<bool>,
    /// Opaque version to acknowledge with `SetModeRowSeen`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen_revision: Option<String>,
    /// The newest email left the inbox outside mxr; the update is still here.
    /// Absent for parcel trackers, which represent a delivery, not one email.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_filed_at: Option<chrono::DateTime<chrono::Utc>>,
    /// The message `fact` and `todo_title` came from, for `t`. In Changed
    /// it can be older than the newest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fact_message_id: Option<MessageId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_thread_id: Option<ThreadId>,
    pub latest_at: chrono::DateTime<chrono::Utc>,
    /// Only when the time is the fact (a sign-in, a failing build): "06:12".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<UpdateLinkData>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tracker: Option<UpdateTrackerData>,
    /// The open to-do this line already went to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub todo_id: Option<String>,
    /// `updates_copy::IN_TODO` when `todo_id` is set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_todo: Option<String>,
    /// What `t` prefills: "Check new sign-in to Google
    /// (accounts.google.com)", the sending host beside the display name.
    pub todo_title: String,
    /// A sign-in alert, failed payment or delivery problem not yet in
    /// Todos: "Suggested to-do: new sign-in alert. t adds it." mxr
    /// makes it automatically only with verified receiver evidence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub todo_suggestion: Option<String>,
    /// Whether mxr made this alert's to-do itself, and if not, why not.
    /// Only on alerts (new sign-in, failed payment, delivery problem).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_todo: Option<AutoTodoData>,
    /// "Here because: automated sender, not a person. In the 08:00
    /// digest."
    pub why: String,
    pub setting: UpdateSourceSettingData,
    /// Asked once a month at most: "You've let go of Strava 8 digests in a
    /// row without opening it. Mute it, or changes only?"
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub provenance: Vec<UpdateProvenanceData>,
    /// The clock times in `time_label`, `why` and the tracker's `detail`, for a client that writes them its own way.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clock_times: Vec<super::ClockTimeData>,
}

/// The outcome of automatic to-do creation for one alert (blueprint 22,
/// D193).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AutoTodoData {
    /// `created` or `not_created`.
    pub state: String,
    /// Stable code: `verified_alert`, or why not (`imap_gives_no_verdict`,
    /// `not_dmarc_pass`, `thin_history`, `lookalike`, `mailing_list`,
    /// `too_old`, `parcel_not_tied`, `switched_off`, ...).
    pub reason_code: String,
    /// The sentence the row shows.
    pub reason_text: String,
}

/// A one-time code a message gave, for `Request::ListOneTimeCodes`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct OneTimeCodeData {
    /// As the message wrote it: "482913", "G-123456", "739 204".
    pub code: String,
    /// Whether it is still in its window: the lifetime the message states,
    /// else ten minutes.
    pub current: bool,
    pub expires_at: chrono::DateTime<chrono::Utc>,
    pub received_at: chrono::DateTime<chrono::Utc>,
    /// "Acme", as Notices names the source. Shown with `sender_host`: the
    /// name is the sender's choice, the host is where the mail came from.
    pub sender_name: String,
    /// "accounts.acme.example", from the address.
    pub sender_host: String,
    pub sender_email: String,
    pub subject: String,
    pub account_id: AccountId,
    pub message_id: MessageId,
    pub thread_id: ThreadId,
}

/// The cut a digest shows.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UpdatesCutData {
    pub at: chrono::DateTime<chrono::Utc>,
    /// "08:00" in your zone.
    pub label: String,
    /// "This morning's digest".
    pub title: String,
    pub previous_at: chrono::DateTime<chrono::Utc>,
    pub next_at: chrono::DateTime<chrono::Utc>,
    /// "16:30", or "08:00 tomorrow" when the next digest is not today.
    pub next_label: String,
    /// Every cut of the day, from `notices.cuts`: ["08:00", "16:30"].
    pub cuts: Vec<String>,
}

/// What arrived after the cut: always current, quiet and uncounted.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UpdatesSinceData {
    /// "arriving for 16:30", or "arriving for 08:00 tomorrow".
    pub label: String,
    pub message_count: u32,
    pub source_count: u32,
    /// One line per source, newest first.
    pub lines: Vec<UpdateLineData>,
}

/// An update whose window closed: it never shows in a cut.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UpdateExpiredData {
    pub account_id: AccountId,
    pub message_id: MessageId,
    pub thread_id: ThreadId,
    pub source_name: String,
    pub fact: String,
    /// "one-time code", "sign-in alert", "offer", "verify link".
    pub kind: String,
    pub expired_at: chrono::DateTime<chrono::Utc>,
}

/// Returned by `Request::GetUpdatesDigest`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UpdatesDigestData {
    pub generated_at: chrono::DateTime<chrono::Utc>,
    /// `updates_copy::HEADER`.
    pub header: String,
    pub cut: UpdatesCutData,
    /// "2 changed, 1 needs a look. 23 routine from 9 sources." Empty when
    /// the digest is.
    pub headline: String,
    /// Notices on the page. Hidden ones are in `hidden_line`.
    pub message_count: u32,
    pub source_count: u32,
    pub needs_a_look: Vec<UpdateLineData>,
    pub changed: Vec<UpdateLineData>,
    pub routine: Vec<UpdateLineData>,
    pub since: UpdatesSinceData,
    /// "3 more notices are hidden: 1 from sources you muted; 2 out of date.
    /// Letting go of the digest clears them too."
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hidden_line: Option<String>,
    /// "3 expired since you last looked."
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expired_line: Option<String>,
    pub expired_count: u32,
    /// With `expired: true`: every expired update still in the mode.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub expired: Vec<UpdateExpiredData>,
    /// What letting go of this digest would do: "Let go of 31 notices from
    /// 12 sources." Counts what the digest shows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub let_go_line: Option<String>,
    /// What `let_go_line` leaves out: "It also clears 1 that this page does
    /// not show. 2 are in Todos too and stay there."
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub let_go_detail: Option<String>,
    /// Pass back to `LetGoDigest` so it acts only on what was shown.
    pub selection_token: String,
    /// Set when the digest is empty: the never-had-any or the clear line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub empty_state: Option<String>,
    /// Sources seen in this account's Notices, and how many are muted.
    pub source_total: u32,
    pub muted_total: u32,
    /// The clock times in `cut`, `since.label` and `empty_state`, for a client that writes them its own way.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clock_times: Vec<super::ClockTimeData>,
}

/// Returned by `Request::LetGoDigest`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UpdatesLetGoData {
    pub dry_run: bool,
    pub cut_at: chrono::DateTime<chrono::Utc>,
    /// "Let go of 31 notices from 12 sources." Counts what the digest shows.
    pub line: String,
    /// What `line` leaves out: "It also clears 1 that this page does not
    /// show. 2 are in Todos too and stay there."
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Every message it clears, `hidden_count` included.
    pub message_count: u32,
    /// Sources with a notice on the page.
    pub source_count: u32,
    /// Of `message_count`, those the page hides.
    pub hidden_count: u32,
    /// Threads Todos also holds: they stay in the inbox.
    pub in_todo_count: u32,
    pub thread_ids: Vec<ThreadId>,
    pub message_ids: Vec<MessageId>,
    pub selection_token: String,
    /// One per thread, as `SetModeDone` reports it.
    pub items: Vec<ModeDoneOutcomeData>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mutation_id: Option<String>,
    #[serde(default)]
    pub undo_unavailable: bool,
}

/// Returned by `Request::SetUpdateSource`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UpdateSourceChangeData {
    pub dry_run: bool,
    pub account_id: AccountId,
    pub source_key: String,
    pub setting: UpdateSourceSettingData,
    /// What it was, for undo.
    pub prior: UpdateSourceSettingData,
    /// "Strava: only when something changes."
    pub copy: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracker_identity_is_optional_and_keeps_existing_fields() {
        let old: UpdateTrackerData = serde_json::from_value(serde_json::json!({
            "kind": "parcel",
            "state": "in_transit",
            "state_label": "on its way",
            "outcome": "progress",
            "steps": [],
            "step": null,
            "detail": "Expected by Thu 8 Oct",
            "delivery_id": "d1"
        }))
        .expect("old UpdateTrackerData payload should deserialize");
        assert!(old.items.is_empty());
        assert_eq!(old.detail.as_deref(), Some("Expected by Thu 8 Oct"));

        let json = serde_json::to_value(UpdateTrackerData {
            kind: old.kind,
            state: old.state,
            state_label: old.state_label,
            outcome: old.outcome,
            steps: old.steps,
            step: old.step,
            detail: old.detail,
            delivery_id: old.delivery_id,
            items: vec![DeliveryItemData {
                name: "Book".into(),
                quantity: Some(2),
            }],
            tracking_number: Some("TRACK-123".into()),
            order_number: Some("ORDER-9".into()),
        })
        .expect("UpdateTrackerData should serialize");
        assert_eq!(json["tracking_number"], "TRACK-123");
        assert_eq!(json["order_number"], "ORDER-9");
        assert_eq!(json["items"][0]["name"], "Book");
        assert_eq!(json["detail"], "Expected by Thu 8 Oct");
    }

    #[test]
    fn an_old_update_line_payload_defaults_its_latest_email_to_unpinned() {
        let old_payload = serde_json::json!({
            "id": "strava|weekly-distance",
            "section": "changed",
            "account_id": mxr_core::AccountId::new(),
            "source_key": "strava",
            "source_name": "Strava",
            "fact": "21.3 km over 3 runs",
            "fact_source": "subject",
            "signal": "changed",
            "count": 1,
            "latest_at": "2026-10-07T07:00:00Z",
            "todo_title": "Check Strava",
            "why": "Here because: automated sender.",
            "setting": "every_digest"
        });
        let line: UpdateLineData =
            serde_json::from_value(old_payload).expect("pre-pin digest payloads remain readable");
        assert!(!line.latest_message_pinned);
        assert_eq!(
            serde_json::to_value(line).expect("update line serializes to JSON")
                ["latest_message_pinned"],
            false,
            "new payloads state the value explicitly"
        );
    }
}
