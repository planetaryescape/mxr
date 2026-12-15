//! Records from the words of an email, for mail without markup.
//!
//! Precision over recall: a wrong record in a tax export is worse than a
//! missing one. A message files only when its subject names a kind of
//! record and the email gives a reference or an amount to go with it.
//! Marketing ("20% off", "complete your order") never files. Every value
//! shown is quoted from the email (`fields::verbatim`), and a rule's money
//! and dates are unchecked until the user confirms them.

use crate::fields::{day_at, verbatim, FieldName, Found};
use crate::{RecordKind, Source, Stage};
use chrono::{DateTime, Datelike, Months, NaiveDate, TimeZone, Utc};
use mxr_todo::dates::{date_matches, order_for, parse_date, YearIntent};
use mxr_todo::money::find_amounts;
use once_cell::sync::Lazy;
use regex::{Regex, RegexSet, RegexSetBuilder};

pub const EMAIL_DATE: &str = "the email's date";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleRead {
    pub kind: RecordKind,
    pub stage: Stage,
    /// The subject phrase that named the kind, for the why line.
    pub phrase: String,
    pub reference: Option<String>,
    /// An account, customer or policy number: it names the account, not
    /// this bill, so each bill stays its own record and they form a series.
    pub account_ref: Option<String>,
    pub fields: Vec<Found>,
}

#[derive(Debug, Clone, Copy)]
pub struct RuleInput<'a> {
    pub subject: &'a str,
    pub body_text: &'a str,
    pub from_email: &'a str,
    pub sent: DateTime<Utc>,
    /// Mail from a list (List-Id). A list must give a reference and an
    /// amount to file, since newsletters talk about orders and tickets.
    pub list_mail: bool,
}

struct KindRule {
    kind: RecordKind,
    stage: Stage,
    pattern: Regex,
    match_your_order: bool,
}

impl KindRule {
    fn find<'a>(&self, subject: &'a str) -> Option<&'a str> {
        let direct = self.pattern.find(subject).map(|m| m.range());
        let extra = self
            .match_your_order
            .then(|| find_your_order(subject))
            .flatten();
        let range = match (direct, extra) {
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
        Some(&subject[range])
    }
}

fn rule(kind: RecordKind, stage: Stage, pattern: &str) -> KindRule {
    KindRule {
        kind,
        stage,
        pattern: crate::bounded_regex(&format!("(?i){pattern}")),
        match_your_order: false,
    }
}

static YOUR_PREFIX: Lazy<Regex> = Lazy::new(|| crate::bounded_regex(r"(?i)\byour "));
static ORDER_TAIL: Lazy<Regex> = Lazy::new(|| crate::bounded_regex(r"(?i)^order\b"));

fn find_your_order(subject: &str) -> Option<std::ops::Range<usize>> {
    for found in YOUR_PREFIX.find_iter(subject) {
        let rest = &subject[found.end()..];
        let mut pos = 0;
        let mut best_end = None;
        for step in 0..=30 {
            if let Some(tail) = ORDER_TAIL.find(&rest[pos..]) {
                best_end = Some(found.end() + pos + tail.end());
            }
            if step == 30 {
                break;
            }
            let Some(ch) = rest[pos..].chars().next() else {
                break;
            };
            if !(ch.is_alphanumeric() || matches!(ch, '_' | '\'' | ' ')) {
                break;
            }
            pos += ch.len_utf8();
        }
        if let Some(end) = best_end {
            return Some(found.start()..end);
        }
    }
    None
}

/// Subject phrases, in priority order: the first match decides.
static KIND_RULES: Lazy<Vec<KindRule>> = Lazy::new(|| {
    use RecordKind as K;
    vec![
        rule(K::Order, Stage::Refund, r"\brefund(?:ed)?\b"),
        rule(
            K::Order,
            Stage::Return,
            r"\breturn (?:received|confirmed|label|request)|\byour return\b",
        ),
        rule(
            K::Order,
            Stage::Delivered,
            r"\b(?:has been|was|been) delivered\b|\bdelivered:|\byour (?:order|parcel|package) (?:has )?arrived\b",
        ),
        rule(
            K::Order,
            Stage::Shipped,
            r"\bhas (?:been )?(?:shipped|dispatched)\b|\b(?:shipped|dispatched):|\bis on (?:its|the) way\b|\bout for delivery\b",
        ),
        rule(
            K::Booking,
            Stage::Cancellation,
            r"\b(?:booking|reservation) (?:cancelled|canceled)\b",
        ),
        rule(
            K::Booking,
            Stage::Booking,
            r"\b(?:booking|reservation) (?:confirmation|confirmed|details)\b|\byour (?:booking|reservation|stay|trip|flight|itinerary)\b|\bitinerary\b|\be-?ticket\b|\bboarding pass\b|\bcheck-in (?:is )?open\b",
        ),
        rule(
            K::Ticket,
            Stage::Booking,
            r"\byour tickets?\b|\btickets? for\b|\btickets? confirmed\b",
        ),
        KindRule {
            match_your_order: true,
            ..rule(
                K::Order,
                Stage::Confirmation,
                r"\border (?:confirmation|confirmed|received|placed)\b|\b(?:thanks|thank you) for (?:your )?(?:order|purchase)\b|\border #|\border no\b",
            )
        },
        rule(K::Invoice, Stage::Invoice, r"\binvoice\b"),
        rule(
            K::Receipt,
            Stage::Receipt,
            r"\breceipt\b|\bpayment (?:received|confirmation|confirmed|successful)\b|\b(?:thanks|thank you) for your payment\b|\byou(?:'ve)? paid\b|\byour payment\b",
        ),
        rule(
            K::Statement,
            Stage::Statement,
            r"\bstatement\b|\byour (?:new |latest |monthly )?bill\b|\bbill is (?:ready|available)\b",
        ),
        rule(
            K::Contract,
            Stage::Other,
            r"^completed:|\b(?:fully )?executed\b|\ball parties have signed\b|\bsigned copy of\b",
        ),
        rule(
            K::Warranty,
            Stage::Other,
            r"\bwarranty\b|\bguarantee (?:registration|certificate)\b|\bproduct registration\b",
        ),
        rule(
            K::Account,
            Stage::Other,
            r"\baccount (?:created|opened|number|details)\b|\byour new account\b|\bpolicy (?:documents|schedule)\b",
        ),
    ]
});

static KIND_SET: Lazy<RegexSet> = Lazy::new(|| {
    RegexSetBuilder::new(KIND_RULES.iter().map(|rule| rule.pattern.as_str()))
        .dfa_size_limit(crate::REGEX_DFA_SIZE_LIMIT)
        .build()
        .expect("static kind rule set must compile")
});

static NOT_A_RECORD: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)[0-9]+\s?% off|\bsale\b|\bdeals?\b|\boffers?\b|\bcomplete your (?:order|purchase|booking)\b|\bin your (?:cart|basket)\b|\bforgot something\b|\brate your\b|\breview your\b|\bhow was\b|\bwebinar\b|\bnewsletter\b|\blast chance\b|\bdon'?t miss\b|\bsave [0-9]|\bfree shipping\b|\bdiscount\b|\bwin\b|\bsurvey\b|\bcan'?t process\b|\bcould(?:n'?t| not)\b|\bfailed\b|\bdeclined\b|\bunsuccessful\b|\bproblem with your payment\b|\bupdate your payment\b|\baction required\b",
    )
});

/// A labelled reference: the label words, then the value. Labels are
/// matched in any case; the value must look like an identifier.
static REFERENCE_PREFIX: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?-u:\b)(?i:order|booking|confirmation|reservation|invoice|receipt|document|reference|ref|account|policy|ticket|transaction|customer|membership|itinerary|pnr)\.?\s*(?:(?i:number|no\.?|num|nr|code|id|ref(?:erence)?)\s*)?(?:(?i:is)\s*)?[:#\-]?\s*#?\s*",
    )
});

fn is_upper_code(value: &str) -> bool {
    (5..=8).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn at_word_boundary(text: &str, pos: usize) -> bool {
    let left = text[..pos].chars().next_back().is_some_and(is_word_char);
    let right = text[pos..].chars().next().is_some_and(is_word_char);
    left != right
}

fn parse_record_reference_value(rest: &str) -> Option<usize> {
    let bytes = rest.as_bytes();
    let first = *bytes.first()?;
    if !(first.is_ascii_uppercase() || first.is_ascii_digit()) {
        return None;
    }
    let mut digit_end = None;
    let mut upper_end = None;
    let mut has_digit = first.is_ascii_digit();
    let mut all_upper_alnum = true;
    let mut pos = 1;
    while let Some(&b) = bytes.get(pos) {
        if !(b.is_ascii_alphanumeric() || b == b'/' || b == b'-') {
            break;
        }
        pos += 1;
        if b.is_ascii_digit() {
            has_digit = true;
        }
        if !(b.is_ascii_uppercase() || b.is_ascii_digit()) {
            all_upper_alnum = false;
        }
        if has_digit && at_word_boundary(rest, pos) {
            digit_end = Some(pos);
        }
        if all_upper_alnum && (5..=8).contains(&pos) && at_word_boundary(rest, pos) {
            upper_end = Some(pos);
        }
    }
    digit_end.or(upper_end)
}

static TOTAL_STRONG: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)(grand total|order total|total paid|amount paid|total charged|amount charged|you paid|payment of|total amount|total due|amount due|balance due|total to pay|total \(inc|total incl|total:)",
    )
});
static TOTAL_WEAK: Lazy<Regex> =
    Lazy::new(|| crate::bounded_regex(r"(?i)\b(total|amount|price|cost|fare|charge)\b"));
static NOT_TOTAL: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)\b(sub-?total|tax|vat|shipping|delivery|postage|discount|saving|saved|previous|balance brought|credit limit|minimum payment)\b",
    )
});

static ISSUED_TRIGGER: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)(?-u:\b)(?:order date|order placed|ordered on|date of purchase|purchase date|invoice date|date issued|issue date|issued on|transaction date|payment date|booking date|booked on|statement date)(?:\s*(?:on|is|:|-))*\s*",
    )
});
static RETURN_TRIGGER: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)(?-u:\b)(?:return by|return before|returns? accepted until|return (?:it )?(?:until|by)|return window (?:closes|ends)(?: on)?|eligible for return until)(?:\s*(?:on|is|:|-))*\s*",
    )
});
static WARRANTY_TRIGGER: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)(?-u:\b)warranty (?:valid )?(?:until|expires(?: on)?|ends(?: on)?|to)(?:\s*(?:on|is|:|-))*\s*",
    )
});
static WARRANTY_YEARS: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)(?-u:\b)(?P<n>[0-9]{1,2}|one|two|three|five)[- ]year(?:s)?(?: limited| manufacturer'?s?)? (?:warranty|guarantee)(?-u:\b)",
    )
});
static VALID_TRIGGER: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)(?-u:\b)(?:valid until|valid through|valid to|expires on|expiry date|expiration date)(?:\s*(?:on|is|:|-))*\s*",
    )
});
static SPAN_START_TRIGGER: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)(?-u:\b)(?:check-in|check in|arrival|departs?|departure|pick-?up)(?: date)?(?:\s*(?:on|is|:|-))*\s*",
    )
});
static SPAN_END_TRIGGER: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)(?-u:\b)(?:check-out|check out|checkout|drop-?off)(?: date)?(?:\s*(?:on|is|:|-))*\s*",
    )
});

static TITLE_NOISE: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)^(?:re|fwd?|fw):\s*|\b(?:your|thanks for your|thank you for your)\b|\b(?:order|booking|reservation) (?:confirmation|confirmed|details)\b|\b(?:has been|has|was) (?:shipped|dispatched|delivered)\b|\breceipt (?:for|from)\b|#\s*[A-Za-z0-9\-]+|\b(?:no\.?|number)\s*[A-Za-z0-9\-]+|[!:|]+",
    )
});

/// Reads one message. `None` when it isn't a record by these rules.
pub fn read<Tz>(input: &RuleInput<'_>, tz: &Tz) -> Option<RuleRead>
where
    Tz: TimeZone,
    Tz::Offset: std::fmt::Display,
{
    let subject = input.subject.trim();
    if NOT_A_RECORD.is_match(subject) {
        return None;
    }
    let matched_kinds = KIND_SET.matches(subject);
    let (kind_rule, phrase) = KIND_RULES.iter().enumerate().find_map(|(idx, rule)| {
        let hit = if matched_kinds.matched(idx) {
            rule.find(subject)
        } else if rule.match_your_order {
            find_your_order(subject).map(|range| &subject[range])
        } else {
            None
        };
        hit.map(|found| (rule, found.trim().to_lowercase()))
    })?;
    let text = format!("{subject}\n{}", input.body_text);
    let (reference, amount, mut fields) =
        reference_and_total(&text, input.body_text, kind_rule.kind);
    let enough = match kind_rule.kind {
        RecordKind::Order | RecordKind::Booking | RecordKind::Ticket | RecordKind::Account => {
            reference.is_some()
        }
        _ => reference.is_some() || amount.is_some(),
    };
    if !enough || (input.list_mail && (reference.is_none() || amount.is_none())) {
        return None;
    }

    let anchor = input.sent.with_timezone(tz);
    let domain = input
        .from_email
        .rsplit_once('@')
        .map_or("", |(_, domain)| domain)
        .to_ascii_lowercase();
    let order = order_for(&domain, None);
    let date_at = |re: &Regex, intent: YearIntent| -> Option<(DateTime<Utc>, String)> {
        date_matches(&text, re).find_map(|(whole, date)| {
            let day = match intent {
                YearIntent::JustGone => numeric_day(date, &anchor, order)
                    .or_else(|| past_day(date, anchor.date_naive()))?,
                YearIntent::Next => parse_date(date, &anchor, order, intent)?.0,
            };
            Some((day_at(day), text[whole].trim().to_string()))
        })
    };
    let issued = date_at(&ISSUED_TRIGGER, YearIntent::JustGone);
    match &issued {
        Some((at, words)) => fields.push(Found::at(
            FieldName::IssuedAt,
            Source::Rule,
            *at,
            words.clone(),
        )),
        None => fields.push(
            Found::at(
                FieldName::IssuedAt,
                Source::Rule,
                day_at(anchor.date_naive()),
                EMAIL_DATE,
            )
            .unchecked(),
        ),
    }
    for (re, field) in [
        (&*RETURN_TRIGGER, FieldName::ReturnBy),
        (&*WARRANTY_TRIGGER, FieldName::WarrantyUntil),
        (&*VALID_TRIGGER, FieldName::ValidUntil),
        (&*SPAN_START_TRIGGER, FieldName::SpanStart),
        (&*SPAN_END_TRIGGER, FieldName::SpanEnd),
    ] {
        if let Some((at, words)) = date_at(re, YearIntent::Next) {
            fields.push(Found::at(field, Source::Rule, at, words));
        }
    }
    let warranty_words: Vec<String> = fields
        .iter()
        .filter(|f| f.field == FieldName::WarrantyUntil)
        .filter_map(|f| f.evidence.clone())
        .collect();
    fields.retain(|f| {
        f.field != FieldName::ValidUntil
            || f.evidence.as_ref().is_none_or(|words| {
                !warranty_words
                    .iter()
                    .any(|w| w.contains(words.as_str()) || words.contains(w.as_str()))
            })
    });
    if !fields.iter().any(|f| f.field == FieldName::WarrantyUntil) {
        if let Some(found) =
            warranty_from_years(&text, issued.as_ref().map_or(input.sent, |(at, _)| *at))
        {
            fields.push(found);
        }
    }
    if let Some(title) = title_from_subject(subject) {
        fields.push(Found::text(FieldName::Title, Source::Rule, title));
    }
    fields.retain(|found| {
        let quoted = matches!(found.field, FieldName::Reference) || found.field.needs_checking();
        !quoted
            || found
                .evidence
                .as_deref()
                .is_none_or(|evidence| evidence == EMAIL_DATE || verbatim(&text, evidence))
    });
    Some(RuleRead {
        kind: kind_rule.kind,
        stage: kind_rule.stage,
        phrase,
        account_ref: reference
            .as_ref()
            .filter(|found| found.names_account)
            .map(|found| found.value.clone()),
        reference: reference
            .filter(|found| !found.names_account)
            .map(|found| found.value),
        fields,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundReference {
    pub value: String,
    pub words: String,
    /// An account, customer, policy or membership number: it names the
    /// account, not one transaction.
    pub names_account: bool,
}

/// The labelled reference that fits the kind best: an order number on an
/// order, a booking reference on a booking.
pub fn find_reference(text: &str, kind: RecordKind) -> Option<FoundReference> {
    let preferred: &[&str] = match kind {
        RecordKind::Order | RecordKind::Receipt => &[
            "order",
            "receipt",
            "transaction",
            "document",
            "confirmation",
        ],
        RecordKind::Booking | RecordKind::Ticket => &[
            "booking",
            "confirmation",
            "reservation",
            "pnr",
            "itinerary",
            "ticket",
            "reference",
            "ref",
        ],
        RecordKind::Invoice => &["invoice", "reference", "ref", "account"],
        RecordKind::Statement | RecordKind::Account => {
            &["account", "customer", "policy", "reference", "ref"]
        }
        RecordKind::Contract | RecordKind::Warranty => {
            &["reference", "ref", "policy", "order", "account"]
        }
    };
    let mut best: Option<(usize, FoundReference)> = None;
    let mut cursor = 0;
    while cursor < text.len() {
        let Some(found) = REFERENCE_PREFIX.find_at(text, cursor) else {
            break;
        };
        let rest = &text[found.end()..];
        let Some(value_len) = parse_record_reference_value(rest) else {
            let step = text[found.start()..]
                .chars()
                .next()
                .map_or(1, char::len_utf8);
            cursor = found.start() + step;
            continue;
        };
        let value_end = found.end() + value_len;
        cursor = value_end;
        let value = rest[..value_len].trim_end_matches(['-', '/', '.']);
        if !(value.bytes().any(|b| b.is_ascii_digit()) || is_upper_code(value))
            || is_common_word(value)
        {
            continue;
        }
        let label = found
            .as_str()
            .split(|c: char| !c.is_ascii_alphabetic())
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        let rank = preferred
            .iter()
            .position(|p| *p == label)
            .unwrap_or(preferred.len());
        let words = text[found.start()..value_end].trim().to_string();
        if best.as_ref().is_none_or(|(best_rank, _)| rank < *best_rank) {
            best = Some((
                rank,
                FoundReference {
                    value: value.to_string(),
                    words,
                    names_account: matches!(
                        label.as_str(),
                        "account" | "customer" | "policy" | "membership"
                    ),
                },
            ));
        }
    }
    best.map(|(_, found)| found)
}

pub fn reference_and_total(
    text: &str,
    body: &str,
    kind: RecordKind,
) -> (
    Option<FoundReference>,
    Option<mxr_todo::money::Amount>,
    Vec<Found>,
) {
    let reference = find_reference(text, kind);
    let amount = find_total(body);
    let mut fields = Vec::new();
    if let Some(found) = &reference {
        fields.push(Found {
            evidence: Some(found.words.clone()),
            ..Found::text(FieldName::Reference, Source::Rule, found.value.clone())
        });
    }
    if let Some(amount) = &amount {
        fields.push(Found::money(
            Source::Rule,
            amount.minor,
            &amount.currency,
            amount.text.clone(),
        ));
    }
    (reference, amount, fields)
}

fn is_common_word(value: &str) -> bool {
    matches!(
        value.to_ascii_uppercase().as_str(),
        "NUMBER" | "DETAILS" | "STATUS" | "CONFIRMED" | "SUMMARY" | "UPDATE" | "HTTPS" | "HTTP"
    )
}

/// The total an email states, by the label just before it. A rule's total
/// is always unchecked; this only picks which number to show.
pub fn find_total(text: &str) -> Option<mxr_todo::money::Amount> {
    let mut ranked: Vec<(u8, mxr_todo::money::Amount)> = Vec::new();
    for (start, amount) in find_amounts(text) {
        let line_start = text[..start].rfind('\n').map_or(0, |i| i + 1);
        let from =
            mxr_todo::text::floor_char_boundary(text, start.saturating_sub(48)).max(line_start);
        let before = &text[from..start];
        if NOT_TOTAL.is_match(before) {
            continue;
        }
        let rank = if TOTAL_STRONG.is_match(before) {
            3
        } else if TOTAL_WEAK.is_match(before) {
            2
        } else {
            1
        };
        ranked.push((rank, amount));
    }
    let best = ranked.iter().map(|(rank, _)| *rank).max()?;
    ranked.retain(|(rank, _)| *rank == best);
    let differs = ranked.iter().any(|(_, other)| {
        other.minor != ranked[0].1.minor || other.currency != ranked[0].1.currency
    });
    if differs && best == 1 {
        return None;
    }
    ranked
        .into_iter()
        .map(|(_, amount)| amount)
        .max_by_key(|amount| amount.minor)
        .map(|mut amount| {
            amount.checked = false;
            amount
        })
}

fn warranty_from_years(text: &str, from: DateTime<Utc>) -> Option<Found> {
    let caps = WARRANTY_YEARS.captures(text)?;
    let years: u32 = match caps.name("n")?.as_str().to_ascii_lowercase().as_str() {
        "one" => 1,
        "two" => 2,
        "three" => 3,
        "five" => 5,
        digits => digits.parse().ok()?,
    };
    if years == 0 || years > 25 {
        return None;
    }
    let until = from
        .date_naive()
        .checked_add_months(Months::new(years * 12))?;
    Some(
        Found::at(
            FieldName::WarrantyUntil,
            Source::Rule,
            day_at(until),
            caps.get(0)?.as_str(),
        )
        .unchecked(),
    )
}

/// A subject without its boilerplate, or `None` when nothing is left.
pub fn title_from_subject(subject: &str) -> Option<String> {
    let cleaned = TITLE_NOISE.replace_all(subject, " ");
    let cleaned = cleaned
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_matches(|c: char| c == '-' || c == ',' || c == '.' || c.is_whitespace())
        .to_string();
    if cleaned.chars().filter(|c| c.is_alphanumeric()).count() < 3 {
        return None;
    }
    Some(mxr_todo::text::capitalise(
        &cleaned.chars().take(80).collect::<String>(),
    ))
}

/// The issuer from the sender: the display name without "via", "no-reply"
/// and quotes, else the sending domain's name ("dell.com" is "Dell").
pub fn issuer_from_sender(from_name: Option<&str>, from_email: &str) -> String {
    let name = from_name
        .map(|name| {
            let name = name.trim().trim_matches('"').trim();
            let name = name.split(" via ").next().unwrap_or(name);
            name.split(['|', '<'])
                .next()
                .unwrap_or(name)
                .trim()
                .trim_matches('"')
                .trim()
                .to_string()
        })
        .filter(|name| {
            let lower = name.to_ascii_lowercase();
            !name.is_empty()
                && !name.contains('@')
                && ![
                    "no-reply",
                    "noreply",
                    "no reply",
                    "do not reply",
                    "donotreply",
                    "notifications",
                    "info",
                    "orders",
                    "billing",
                    "support",
                    "receipts",
                ]
                .contains(&lower.as_str())
        });
    if let Some(name) = name {
        return name;
    }
    let domain = from_email
        .rsplit_once('@')
        .map_or(from_email, |(_, domain)| domain)
        .to_ascii_lowercase();
    let registrable = psl::domain_str(&domain).unwrap_or(&domain);
    let label = registrable.split('.').next().unwrap_or(registrable);
    let mut chars = label.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().collect::<String>() + chars.as_str()
    })
}

static WORDED_DAY: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)^(?:[a-z]+,?\s+)?(?:(?P<d1>[0-9]{1,2})(?:st|nd|rd|th)?\s+(?:of\s+)?(?P<m1>[a-z]+)\.?|(?P<m2>[a-z]+)\.?\s+(?P<d2>[0-9]{1,2})(?:st|nd|rd|th)?)(?:,?\s+(?P<y>[0-9]{4}))?$",
    )
});

/// A numeric or ISO date, which the shared parser reads without the time
/// resolver.
fn numeric_day<Tz>(
    expr: &str,
    anchor: &DateTime<Tz>,
    order: mxr_todo::dates::DateOrder,
) -> Option<NaiveDate>
where
    Tz: TimeZone,
    Tz::Offset: std::fmt::Display,
{
    let expr = expr.trim();
    if !expr.starts_with(|c: char| c.is_ascii_digit()) || !expr.contains(['/', '-', '.']) {
        return None;
    }
    if expr.chars().any(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    parse_date(expr, anchor, order, YearIntent::JustGone).map(|(day, _)| day)
}

/// A worded day on or before `anchor` ("3 March 2025", "Mar 1st", "Friday
/// 28 February"). A yearless day after the anchor is last year's.
pub fn past_day(expr: &str, anchor: NaiveDate) -> Option<NaiveDate> {
    let expr = expr.trim();
    if let Ok(day) = NaiveDate::parse_from_str(expr, "%Y-%m-%d") {
        return Some(day);
    }
    let caps = WORDED_DAY.captures(expr)?;
    let (day, month) = match (
        caps.name("d1"),
        caps.name("m1"),
        caps.name("m2"),
        caps.name("d2"),
    ) {
        (Some(d), Some(m), _, _) | (_, _, Some(m), Some(d)) => (d.as_str(), m.as_str()),
        _ => return None,
    };
    let month = month_of(month)?;
    let day: u32 = day.parse().ok()?;
    match caps.name("y") {
        Some(year) => NaiveDate::from_ymd_opt(year.as_str().parse().ok()?, month, day),
        None => {
            let this_year = NaiveDate::from_ymd_opt(anchor.year(), month, day)?;
            if this_year > anchor {
                NaiveDate::from_ymd_opt(anchor.year() - 1, month, day)
            } else {
                Some(this_year)
            }
        }
    }
}

/// The month a word names: "mar", "March", "sept". Used for dates in
/// emails and in answer-box queries alike.
pub fn month_of(word: &str) -> Option<u32> {
    let word = word.to_ascii_lowercase();
    if word.len() < 3 || !word.is_char_boundary(3) {
        return None;
    }
    [
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
    ]
    .iter()
    .position(|name| name.starts_with(&word))
    .and_then(|index| u32::try_from(index + 1).ok())
}

#[cfg(test)]
mod tests;
