//! The answer box: a few remembered words ("lisbon booking ref", "dell
//! receipt 2025") matched against record fields, with no model.
//!
//! A query splits into what it asks for (a reference, an amount, a date, a
//! document), kinds it names ("booking", "receipt", "bills"), a year or
//! month, and the remaining words. Every remaining word has to match a
//! field of the record (issuer, title, place, reference, its trip or
//! series), so an answer is never a loose guess; when no record matches
//! every word, the caller falls back to `mxr ask` and says so.
//!
//! A query that asks for a field, or that one record wins clearly, is an
//! answer: one card. A query that only names something ("anthropic",
//! "lisbon", "octopus bills 2025") that several records match about as
//! well is a list: every match, so a broad query never hides the rest.

use crate::RecordKind;
use chrono::{DateTime, Datelike, Utc};
use mxr_store::ArchiveRecord;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    Reference,
    Amount,
    Date,
    Document,
    /// Nothing in particular: the card leads with the reference, else the
    /// amount.
    Any,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    pub asked: Asked,
    pub kinds: Vec<RecordKind>,
    /// The words that named those kinds. A record with one in its title is
    /// a match whatever kind it was filed as.
    pub kind_words: Vec<String>,
    pub year: Option<i32>,
    pub month: Option<u32>,
    /// Lowercased words that must each match a field.
    pub terms: Vec<String>,
    /// Types of booking it names, such as `hotel`.
    pub booking_types: Vec<&'static str>,
}

const STOPWORDS: &[&str] = &[
    "the", "a", "an", "my", "for", "of", "in", "on", "at", "to", "from", "with", "what", "whats",
    "what's", "was", "is", "it", "me", "show", "find", "get", "give", "last", "i", "did", "do",
    "and", "or", "that", "this", "which", "where", "our", "your",
];

const ASKED_WORDS: &[(&str, Asked)] = &[
    ("booking ref", Asked::Reference),
    ("booking reference", Asked::Reference),
    ("order number", Asked::Reference),
    ("confirmation number", Asked::Reference),
    ("how much", Asked::Amount),
    ("reference", Asked::Reference),
    ("ref", Asked::Reference),
    ("number", Asked::Reference),
    ("code", Asked::Reference),
    ("confirmation", Asked::Reference),
    ("pnr", Asked::Reference),
    ("amount", Asked::Amount),
    ("total", Asked::Amount),
    ("cost", Asked::Amount),
    ("price", Asked::Amount),
    ("paid", Asked::Amount),
    ("spent", Asked::Amount),
    ("date", Asked::Date),
    ("when", Asked::Date),
    ("pdf", Asked::Document),
    ("document", Asked::Document),
    ("copy", Asked::Document),
];

fn kind_words(word: &str) -> Option<&'static [RecordKind]> {
    use RecordKind as K;
    Some(match word {
        "receipt" | "receipts" => &[K::Receipt, K::Order],
        "order" | "orders" | "purchase" | "purchases" => &[K::Order, K::Receipt],
        "booking" | "bookings" | "reservation" | "reservations" | "trip" | "trips" => {
            &[K::Booking, K::Ticket]
        }
        "ticket" | "tickets" => &[K::Ticket, K::Booking],
        "invoice" | "invoices" => &[K::Invoice],
        "bill" | "bills" => &[K::Invoice, K::Statement],
        "statement" | "statements" => &[K::Statement],
        "contract" | "contracts" | "agreement" | "lease" => &[K::Contract],
        "warranty" | "warranties" | "guarantee" => &[K::Warranty, K::Order],
        "account" | "policy" => &[K::Account],
        _ => return None,
    })
}

/// Words that name one type of booking. They are looked for in the record, and
/// only when no record has them do they mean any booking.
fn booking_type(word: &str) -> Option<&'static str> {
    Some(match word {
        "flight" | "flights" => "flight",
        "hotel" | "hotels" => "hotel",
        _ => return None,
    })
}

pub fn parse(text: &str) -> Query {
    let mut lower = format!(
        " {} ",
        text.to_lowercase().replace(['?', ',', '"', '\''], " ")
    );
    let mut asked = Asked::Any;
    let mut kinds: Vec<RecordKind> = Vec::new();
    for (phrase, field) in ASKED_WORDS {
        let padded = format!(" {phrase} ");
        if lower.contains(&padded) {
            if asked == Asked::Any {
                asked = *field;
            }
            for word in phrase.split_whitespace() {
                for kind in kind_words(word).unwrap_or_default() {
                    if !kinds.contains(kind) {
                        kinds.push(*kind);
                    }
                }
            }
            lower = lower.replace(&padded, " ");
        }
    }
    let mut year = None;
    let mut month = None;
    let mut terms = Vec::new();
    let mut booking_types = Vec::new();
    let mut named = Vec::new();
    for word in lower.split_whitespace() {
        if STOPWORDS.contains(&word) {
            continue;
        }
        if let Some(found) = kind_words(word) {
            for kind in found {
                if !kinds.contains(kind) {
                    kinds.push(*kind);
                }
            }
            named.push(word.strip_suffix('s').unwrap_or(word).to_string());
            continue;
        }
        if let Some(found) = booking_type(word) {
            booking_types.push(found);
            continue;
        }
        if word.len() == 4 && word.chars().all(|c| c.is_ascii_digit()) {
            if let Ok(value) = word.parse::<i32>() {
                if (1990..=2100).contains(&value) {
                    year = Some(value);
                    continue;
                }
            }
        }
        if let Some(value) = crate::rules::month_of(word) {
            month = Some(value);
            continue;
        }
        terms.extend(tokens(word));
    }
    Query {
        asked,
        kinds,
        kind_words: named,
        year,
        month,
        terms,
        booking_types,
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Candidate<'a> {
    pub record: &'a ArchiveRecord,
    pub group_title: Option<&'a str>,
}

type TieBreak = (Option<DateTime<Utc>>, Option<DateTime<Utc>>);

#[derive(Debug, Clone, PartialEq)]
pub struct Ranked {
    pub index: usize,
    pub score: f32,
}

fn tokens(value: &str) -> Vec<String> {
    value
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(str::to_string)
        .collect()
}

/// How well `term` matches `haystack`'s tokens: exact, or a prefix of at
/// least three letters ("lis" for Lisbon).
fn matches(term: &str, haystack: &[String]) -> bool {
    haystack
        .iter()
        .any(|token| token == term || (term.len() >= 3 && token.starts_with(term)))
}

/// Every candidate that matches every term, best first. Score sums each
/// term's best field (reference 5, issuer 3, place 2.5, group 2, title 2),
/// plus 1.5 for a named kind, which also filters.
pub fn rank(query: &Query, candidates: &[Candidate<'_>]) -> Vec<Ranked> {
    if query.booking_types.is_empty() {
        return rank_as(query, candidates);
    }
    let mut named = query.clone();
    let types = std::mem::take(&mut named.booking_types);
    named.terms.extend(types.iter().map(ToString::to_string));
    let found = rank_as(&named, candidates);
    if !found.is_empty() {
        return found;
    }
    let mut any_booking = query.clone();
    any_booking
        .kinds
        .extend([RecordKind::Booking, RecordKind::Ticket]);
    rank_as(&any_booking, candidates)
}

fn rank_as(query: &Query, candidates: &[Candidate<'_>]) -> Vec<Ranked> {
    let mut ranked: Vec<(Ranked, TieBreak)> = Vec::new();
    for (index, candidate) in candidates.iter().enumerate() {
        let record = candidate.record;
        let date = record.ledger_date();
        if let Some(year) = query.year {
            if date.is_none_or(|d| d.year() != year)
                && record.span_start.is_none_or(|d| d.year() != year)
            {
                continue;
            }
        }
        if let Some(month) = query.month {
            if date.is_none_or(|d| d.month() != month)
                && record.span_start.is_none_or(|d| d.month() != month)
            {
                continue;
            }
        }
        let kind = RecordKind::parse(&record.kind);
        let title = record.title.as_deref().map(tokens).unwrap_or_default();
        let kind_hit = kind.is_some_and(|kind| query.kinds.contains(&kind))
            || query.kind_words.iter().any(|word| matches(word, &title));
        if !query.kinds.is_empty() && !kind_hit {
            continue;
        }
        if query.terms.is_empty() && !kind_hit && query.year.is_none() && query.month.is_none() {
            continue;
        }
        let fields: [(f32, Vec<String>); 6] = [
            (
                5.0,
                record.reference.as_deref().map(tokens).unwrap_or_default(),
            ),
            (
                3.0,
                record.issuer.as_deref().map(tokens).unwrap_or_default(),
            ),
            (2.5, record.place.as_deref().map(tokens).unwrap_or_default()),
            (2.0, candidate.group_title.map(tokens).unwrap_or_default()),
            (2.0, title),
            (1.0, tokens(&record.reason)),
        ];
        let mut score = 0.0;
        let mut all = true;
        for term in &query.terms {
            let best = fields
                .iter()
                .filter(|(_, haystack)| matches(term, haystack))
                .map(|(weight, _)| *weight)
                .fold(0.0_f32, f32::max);
            if best == 0.0 {
                all = false;
                break;
            }
            score += best;
        }
        if !all {
            continue;
        }
        if kind_hit {
            score += 1.5;
        }
        if query.asked == Asked::Reference && record.reference.is_some() {
            score += 0.5;
        }
        if query.asked == Asked::Amount && record.amount_minor.is_some() {
            score += 0.5;
        }
        ranked.push((Ranked { index, score }, (record.span_start, date)));
    }
    ranked.sort_by(|a, b| {
        let (a_id, b_id) = (
            &candidates[a.0.index].record.id,
            &candidates[b.0.index].record.id,
        );
        b.0.score
            .partial_cmp(&a.0.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| match (a.1 .0, b.1 .0) {
                (Some(x), Some(y)) => x.cmp(&y),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => std::cmp::Ordering::Equal,
            })
            .then_with(|| b.1 .1.cmp(&a.1 .1))
            .then_with(|| b_id.cmp(a_id))
    });
    ranked.into_iter().map(|(ranked, _)| ranked).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Answer,
    List,
}

/// How far the best match must lead the next to be the answer to a query
/// that only names something: one stronger field, such as a reference
/// over an issuer (5 against 3).
pub const CLEAR_LEAD: f32 = 2.0;

/// A query that asks for a field is an answer, and so is one where the
/// best match leads the next by `CLEAR_LEAD`. Otherwise several records
/// match about as well, and the query is a list.
pub fn mode(query: &Query, ranked: &[Ranked]) -> Mode {
    if query.asked != Asked::Any {
        return Mode::Answer;
    }
    match ranked {
        [first, second, ..] if first.score - second.score < CLEAR_LEAD => Mode::List,
        _ => Mode::Answer,
    }
}

pub fn answer_field(asked: Asked, record: &ArchiveRecord) -> AnswerField {
    match asked {
        Asked::Reference if record.reference.is_some() => AnswerField::Reference,
        Asked::Amount if record.amount_minor.is_some() => AnswerField::Amount,
        Asked::Date => AnswerField::Date,
        Asked::Document => AnswerField::Document,
        _ if record.reference.is_some() => AnswerField::Reference,
        _ if record.amount_minor.is_some() => AnswerField::Amount,
        _ => AnswerField::Date,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnswerField {
    Reference,
    Amount,
    Date,
    Document,
}

impl AnswerField {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Reference => "reference",
            Self::Amount => "amount",
            Self::Date => "issued_at",
            Self::Document => "document",
        }
    }
}

#[cfg(test)]
mod tests;
