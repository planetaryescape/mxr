use crate::cues::{self, Cue};
use crate::notices::transaction_alert;
use crate::sender::subject_template;
use crate::{Email, Pile, Relationship};

/// Coarse structural channel of an email, used to scope user corrections so
/// moving one email teaches comparable future mail without affecting unlike mail.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Stream {
    /// Sent to a mailing list (matched by exact `list_id` when present).
    List,
    /// Marketing campaign, newsletter, or broadcast.
    Campaign,
    /// Security alert, verification code, bank alert, or billing document.
    CriticalNotice,
    /// Transactional or work-tool notification (order, receipt, booking, ticket, auto-reply).
    Transactional,
    /// Bulk or unsubscribe-bearing mail without clearer campaign or transactional cues.
    Bulk,
    /// Direct correspondence without bulk or automated markers.
    Direct,
}

/// Compact structural fingerprint of an email for scoped correction learning.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Profile {
    /// Lowercased sender email address.
    pub sender: String,
    /// Lowercased `List-Id`, if present.
    pub list_id: Option<String>,
    /// Coarse structural channel of the email.
    pub stream: Stream,
    /// Normalized subject template (numbers collapsed to `#`, reply prefixes removed).
    pub subject_template: String,
    /// Bitmask of structural signs and wording cues observed in the email.
    pub shape_bits: u64,
}

/// One user correction: the user moved an email matching `profile` to `pile`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Correction {
    /// Structural profile of the corrected email.
    pub profile: Profile,
    /// Main pile chosen by the user (`Messages`, `Notices`, or `Newsletters`).
    pub pile: Pile,
}

const BIT_ORDER: u64 = 1 << 0;
const BIT_MONEY: u64 = 1 << 1;
const BIT_BOOKING: u64 = 1 << 2;
const BIT_ACCOUNT: u64 = 1 << 3;
const BIT_PROJECT: u64 = 1 << 4;
const BIT_CASE: u64 = 1 << 5;
const BIT_ANNOUNCEMENT: u64 = 1 << 6;
const BIT_AWAY: u64 = 1 << 7;
const BIT_CALENDAR: u64 = 1 << 8;
const BIT_CODE: u64 = 1 << 9;
const BIT_SECURITY: u64 = 1 << 10;
const BIT_OFFER: u64 = 1 << 11;
const BIT_BASKET: u64 = 1 << 12;
const BIT_ISSUE: u64 = 1 << 13;
const BIT_INVITATION: u64 = 1 << 14;
const BIT_SUBSCRIPTION: u64 = 1 << 15;
const BIT_OPINION: u64 = 1 << 16;
const BIT_AUTOMATED_NOTICE: u64 = 1 << 17;
const BIT_UNSUBSCRIBE: u64 = 1 << 18;
const BIT_CAMPAIGN: u64 = 1 << 19;
const BIT_TRANSACTIONAL: u64 = 1 << 20;
const BIT_NOTIFIER: u64 = 1 << 21;
const BIT_AUTO_GEN: u64 = 1 << 22;
const BIT_BULK: u64 = 1 << 23;
const BIT_HTML_TEMPLATE: u64 = 1 << 24;
const BIT_LINK_HEAVY: u64 = 1 << 25;

const TRANSACTIONAL_CUES_MASK: u64 = BIT_ORDER
    | BIT_MONEY
    | BIT_BOOKING
    | BIT_ACCOUNT
    | BIT_PROJECT
    | BIT_CASE
    | BIT_ANNOUNCEMENT
    | BIT_AWAY
    | BIT_CALENDAR
    | BIT_NOTIFIER;

const PROMO_CUES_MASK: u64 =
    BIT_OFFER | BIT_BASKET | BIT_ISSUE | BIT_INVITATION | BIT_SUBSCRIPTION | BIT_CAMPAIGN;

const CRITICAL_CUES_MASK: u64 = BIT_CODE | BIT_SECURITY;

/// Computes the structural [`Profile`] of `email` for matching user corrections.
pub fn profile(email: &Email<'_>, _you: &Relationship) -> Profile {
    let headers = email.headers;
    let text = email.text;
    let subject_lower = email.subject.to_lowercase();
    let subject_cues = cues::count_subject(&subject_lower);
    let has = |cue: Cue| subject_cues.has(cue) || text.whole.has(cue);

    let mut bits = 0u64;
    if has(Cue::Order) {
        bits |= BIT_ORDER;
    }
    if has(Cue::Money) || text.billing || text.total {
        bits |= BIT_MONEY;
    }
    if has(Cue::Booking) {
        bits |= BIT_BOOKING;
    }
    if has(Cue::Account) {
        bits |= BIT_ACCOUNT;
    }
    if has(Cue::Project) {
        bits |= BIT_PROJECT;
    }
    if has(Cue::CaseRecord) {
        bits |= BIT_CASE;
    }
    if has(Cue::Announcement) {
        bits |= BIT_ANNOUNCEMENT;
    }
    if has(Cue::AwayReply) || headers.auto_replied {
        bits |= BIT_AWAY;
    }
    if has(Cue::CalendarReply) {
        bits |= BIT_CALENDAR;
    }
    if has(Cue::Code) {
        bits |= BIT_CODE;
    }
    if has(Cue::Security) || transaction_alert(email.subject) {
        bits |= BIT_SECURITY;
    }
    if has(Cue::Offer) {
        bits |= BIT_OFFER;
    }
    if has(Cue::Basket) {
        bits |= BIT_BASKET;
    }
    if has(Cue::Issue) {
        bits |= BIT_ISSUE;
    }
    if has(Cue::Invitation) {
        bits |= BIT_INVITATION;
    }
    if has(Cue::Subscription) || text.html_unsubscribe {
        bits |= BIT_SUBSCRIPTION;
    }
    if has(Cue::Opinion) {
        bits |= BIT_OPINION;
    }
    if has(Cue::AutomatedNotice) {
        bits |= BIT_AUTOMATED_NOTICE;
    }
    if headers.unsubscribe || headers.one_click_unsubscribe {
        bits |= BIT_UNSUBSCRIBE;
    }
    if headers.campaign {
        bits |= BIT_CAMPAIGN;
    }
    if headers.transactional_stream {
        bits |= BIT_TRANSACTIONAL;
    }
    if headers.notifier.is_some() {
        bits |= BIT_NOTIFIER;
    }
    if headers.auto_generated || headers.auto_replied {
        bits |= BIT_AUTO_GEN;
    }
    if headers.bulk {
        bits |= BIT_BULK;
    }
    if text.html_template || text.html_hidden {
        bits |= BIT_HTML_TEMPLATE;
    }
    if text.links >= 3 {
        bits |= BIT_LINK_HEAVY;
    }

    let is_critical = (bits & CRITICAL_CUES_MASK) != 0 || text.billing;
    let is_transactional = (bits & TRANSACTIONAL_CUES_MASK) != 0
        || headers.transactional_stream
        || headers.auto_replied
        || headers.notifier.is_some();
    let is_bulk = headers.unsubscribe || headers.bulk || text.html_unsubscribe;
    let is_campaign = headers.campaign
        || headers.one_click_unsubscribe
        || ((bits & (BIT_SUBSCRIPTION | BIT_ISSUE)) != 0 && !is_transactional)
        || ((bits & PROMO_CUES_MASK) != 0
            && !is_transactional
            && (is_bulk || text.html_template || text.links >= 3));

    let strong_campaign = headers.campaign
        || (headers.one_click_unsubscribe
            && !headers.transactional_stream
            && headers.notifier.is_none());

    let stream = if headers.list_id.is_some() {
        Stream::List
    } else if is_critical {
        Stream::CriticalNotice
    } else if strong_campaign || (is_campaign && !is_transactional) {
        Stream::Campaign
    } else if is_transactional {
        Stream::Transactional
    } else if is_campaign {
        Stream::Campaign
    } else if is_bulk {
        Stream::Bulk
    } else {
        Stream::Direct
    };

    Profile {
        sender: email.from_address.trim().to_ascii_lowercase(),
        list_id: headers.list_id.clone(),
        stream,
        subject_template: subject_template(email.subject),
        shape_bits: bits,
    }
}

/// Returns how comparable two email profiles are, from `0.0` (unlike) to `1.0`
/// (same stream/template). Corrections only generalize when similarity is high.
pub fn profile_similarity(past: &Profile, current: &Profile) -> f32 {
    if past.list_id.is_some() || current.list_id.is_some() {
        return if past.list_id == current.list_id {
            if past.sender == current.sender {
                1.0
            } else {
                0.95
            }
        } else {
            0.0
        };
    }

    if past.sender.is_empty() || past.sender != current.sender {
        return 0.0;
    }

    if (past.stream == Stream::CriticalNotice) != (current.stream == Stream::CriticalNotice) {
        return 0.0;
    }

    if !past.subject_template.is_empty() && past.subject_template == current.subject_template {
        return 1.0;
    }

    if past.stream == current.stream {
        return match past.stream {
            Stream::List => 1.0,
            Stream::Campaign => 0.95,
            Stream::CriticalNotice => {
                let a = past.shape_bits & CRITICAL_CUES_MASK;
                let b = current.shape_bits & CRITICAL_CUES_MASK;
                if a == b || (a & b) != 0 {
                    0.9
                } else {
                    0.0
                }
            }
            Stream::Bulk => 0.9,
            Stream::Direct => {
                let past_auto = (past.shape_bits & (BIT_HTML_TEMPLATE | BIT_AUTOMATED_NOTICE)) != 0;
                let curr_auto =
                    (current.shape_bits & (BIT_HTML_TEMPLATE | BIT_AUTOMATED_NOTICE)) != 0;
                if past_auto == curr_auto {
                    0.9
                } else {
                    0.0
                }
            }
            Stream::Transactional => {
                let a = past.shape_bits & TRANSACTIONAL_CUES_MASK;
                let b = current.shape_bits & TRANSACTIONAL_CUES_MASK;
                if a == 0 && b == 0 {
                    0.85
                } else if (a & b) != 0 {
                    let inter = (a & b).count_ones() as f32;
                    let union = (a | b).count_ones() as f32;
                    0.8 + 0.15 * (inter / union)
                } else {
                    0.0
                }
            }
        };
    }

    let both_newsletter_like = matches!(
        (past.stream, current.stream),
        (Stream::Campaign, Stream::Bulk) | (Stream::Bulk, Stream::Campaign)
    );
    if both_newsletter_like
        && (past.shape_bits & TRANSACTIONAL_CUES_MASK) == 0
        && (current.shape_bits & TRANSACTIONAL_CUES_MASK) == 0
    {
        return 0.85;
    }

    0.0
}

pub(crate) fn match_correction(
    current: &Profile,
    corrections: &[Correction],
) -> Option<(Pile, f32)> {
    let mut best: Option<(Pile, f32)> = None;
    for correction in corrections.iter().rev() {
        if !matches!(
            correction.pile,
            Pile::Messages | Pile::Notices | Pile::Newsletters
        ) {
            continue;
        }
        let sim = profile_similarity(&correction.profile, current);
        if sim >= 0.75 && best.is_none_or(|(_, prev)| sim > prev + 0.05) {
            best = Some((correction.pile, sim));
            if sim >= 0.99 {
                break;
            }
        }
    }
    best
}
