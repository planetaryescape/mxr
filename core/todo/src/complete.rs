//! A later message that looks like a to-do's confirmation: the receipt for
//! a bill, the "you're verified" for a verify link, the completed envelope
//! for a signature.
//!
//! Matching only offers: the row reads "Looks done: payment received 3
//! Oct" and the user ticks it off. A strong match (same sender domain, the
//! same amount and a receipt word) is marked strong so a later slice can
//! complete it with a day of undo; nothing here closes a row.

use crate::TodoKind;
use chrono::{DateTime, Duration, Utc};
use once_cell::sync::Lazy;
use regex::Regex;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LooksDone {
    pub reason: String,
    pub strong: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct OpenRow {
    pub kind: TodoKind,
    pub amount_minor: Option<i64>,
    pub source_date: Option<DateTime<Utc>>,
}

/// What matching needs from the later message, which the caller has
/// already checked comes from the row's sender domain.
#[derive(Debug, Clone, Copy)]
pub struct LaterMessage<'a> {
    pub subject: &'a str,
    pub text: &'a str,
    pub date: DateTime<Utc>,
}

static RECEIPT: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)\b(payment (received|confirmation|confirmed|successful|complete)|thank(s| you) for (your )?payment|we('ve| have) received your payment|your receipt|receipt for|has been paid|paid in full)",
    )
});
static RECEIPT_OF_PREFIX: Lazy<Regex> = Lazy::new(|| crate::bounded_regex(r"(?i)\bpayment of "));
static RECEIPT_OF_SUFFIX: Lazy<Regex> =
    Lazy::new(|| crate::bounded_regex(r"(?i)^(?:received|successful)"));

fn find_receipt(text: &str) -> Option<&str> {
    let direct = RECEIPT.find(text).map(|m| m.range());
    let gap = crate::find_bounded_gap(text, &RECEIPT_OF_PREFIX, &RECEIPT_OF_SUFFIX, 0, 40, |ch| {
        !matches!(ch, '.' | '\n')
    });
    let chosen = match (direct, gap) {
        (Some(a), Some(b)) => {
            if b.start < a.start {
                b
            } else {
                a
            }
        }
        (Some(r), None) | (None, Some(r)) => r,
        (None, None) => return None,
    };
    Some(&text[chosen])
}
static RENEWED: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)\b(renewed|thank(s| you) for renewing|renewal (confirmation|confirmed)|your new (policy|cover|documents)|policy documents)",
    )
});
static VERIFIED: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)\b(verified|email (address )?confirmed|account (is )?(now )?active|welcome to)",
    )
});
static SIGNED: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)^(completed|signed)\b|has been (signed|completed)|signed by all|all parties have signed",
    )
});
static CONFIRMED: Lazy<Regex> =
    Lazy::new(|| crate::bounded_regex(r"(?i)\b(booking|reservation) (is )?confirmed"));

pub fn looks_done(row: &OpenRow, later: &LaterMessage<'_>) -> Option<LooksDone> {
    if row.source_date.is_some_and(|source| later.date <= source) {
        return None;
    }
    let text = format!("{}\n{}", later.subject, later.text);
    let matched = match row.kind {
        TodoKind::Bill | TodoKind::PaymentFailed => {
            find_receipt(later.subject).or_else(|| find_receipt(&text))?
        }
        TodoKind::Renewal | TodoKind::Document => RENEWED
            .find(later.subject)
            .or_else(|| RENEWED.find(&text))?
            .as_str(),
        TodoKind::Verify => {
            if row
                .source_date
                .is_some_and(|source| later.date - source > Duration::days(1))
            {
                return None;
            }
            VERIFIED
                .find(later.subject)
                .or_else(|| VERIFIED.find(&text))?
                .as_str()
        }
        TodoKind::Sign => SIGNED
            .find(later.subject)
            .or_else(|| SIGNED.find(&text))?
            .as_str(),
        TodoKind::Other => CONFIRMED
            .find(later.subject)
            .or_else(|| CONFIRMED.find(&text))?
            .as_str(),
        TodoKind::Rsvp | TodoKind::Promise | TodoKind::Lease | TodoKind::Return => return None,
    }
    .to_lowercase();
    let amount_matches = row.amount_minor.is_some_and(|minor| {
        crate::money::find_amounts(&text)
            .iter()
            .any(|(_, amount)| amount.minor == minor)
    });
    Some(LooksDone {
        reason: format!("{matched} {}", later.date.format("%-d %b")),
        strong: amount_matches && matches!(row.kind, TodoKind::Bill | TodoKind::PaymentFailed),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(d: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 10, d, 9, 0, 0)
            .single()
            .expect("valid time")
    }

    fn bill() -> OpenRow {
        OpenRow {
            kind: TodoKind::Bill,
            amount_minor: Some(14200),
            source_date: Some(at(1)),
        }
    }

    #[test]
    fn a_receipt_with_the_same_amount_is_a_strong_match() {
        let later = LaterMessage {
            subject: "Payment received",
            text: "Thank you. We received £142.00 for your council tax.",
            date: at(3),
        };
        let done = looks_done(&bill(), &later).expect("looks done");
        assert_eq!(done.reason, "payment received 3 Oct");
        assert!(done.strong);
    }

    #[test]
    fn a_receipt_for_another_amount_is_only_an_offer() {
        let later = LaterMessage {
            subject: "Thank you for your payment",
            text: "We received £20.00.",
            date: at(3),
        };
        let done = looks_done(&bill(), &later).expect("looks done");
        assert!(!done.strong);
    }

    #[test]
    fn earlier_or_unrelated_mail_does_not_match() {
        let earlier = LaterMessage {
            subject: "Payment received",
            text: "",
            date: at(1),
        };
        assert_eq!(looks_done(&bill(), &earlier), None);
        let newsletter = LaterMessage {
            subject: "Your October newsletter",
            text: "News from the council.",
            date: at(5),
        };
        assert_eq!(looks_done(&bill(), &newsletter), None);
    }
}
