use crate::dates::{date_matches, order_for, resolve_due_match, trigger_regex};
use chrono::{DateTime, TimeZone};
use mxr_core::asks::*;
use once_cell::sync::Lazy;
use regex::Regex;
use std::ops::Range;

static DUE: Lazy<Regex> = Lazy::new(|| {
    trigger_regex(
        r"due|pay(?:ment)?\s+by|payable\s+by|no\s+later\s+than|deadline|on\s+or\s+before|by|before|until|expires|renew\s+by",
    )
});
static ALTERNATIVE_DATE: Lazy<Regex> = Lazy::new(|| trigger_regex("or"));
static RELATIVE_DUE: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)(?-u:\b)(?:within\s+(?:[0-9]{1,3}|an?|one|two|three|four|five|six|seven|eight|nine|ten|eleven|twelve)\s+(?:hours?|days?|weeks?)|expire(?:s|ing)?\s+(?P<in_rel>in\s+(?:[0-9]{1,3}|an?|one|two|three|four|five|six|seven|eight|nine|ten|eleven|twelve)\s+(?:hours?|days?|weeks?)))(?-u:\b)",
    )
});
static REF_PREFIX: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)(?-u:\b)(?:(?:account|invoice|policy|order)(?-u:\b)|(?:(?:payment|customer|beneficiary|your)\s+)?ref(?:erence)?(?-u:\b)\.?)\s*(?:(?:number|no\.?|reference|ref\.?|\#|:)\s*[:\#]?\s*)?",
    )
});
static BANK_DETAILS_HEAD: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)^(?:(?:banking|bank|payment)\s+(?:details|information|info)(?-u:\b)|pay(?:ments?)?\s+(?:in)?to(?-u:\b)|(?:bank|branch(?:\s+code)?|sort\s+code|beneficiary|payee|account\s+(?:holder|name)|swift|iban)(?-u:\b))",
    )
});
static BANK_WORD: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)(?-u:\b)(?:bank|branch|sort\s+code|iban|swift|beneficiary|payee|bacs|eft|deposit(?:ed)?|into)(?-u:\b)",
    )
});

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn at_word_boundary(text: &str, pos: usize) -> bool {
    let left = text[..pos].chars().next_back().is_some_and(is_word_char);
    let right = text[pos..].chars().next().is_some_and(is_word_char);
    left != right
}

fn extend_digit_groups(rest: &str, start: usize) -> usize {
    let bytes = rest.as_bytes();
    let mut end = start;
    loop {
        let mut cursor = end;
        let mut spaces = 0;
        while bytes.get(cursor) == Some(&b' ') {
            cursor += 1;
            spaces += 1;
        }
        if spaces == 0 {
            break;
        }
        let digit_start = cursor;
        while bytes.get(cursor).is_some_and(u8::is_ascii_digit) && cursor - digit_start < 12 {
            cursor += 1;
        }
        if cursor - digit_start < 2 {
            break;
        }
        end = cursor;
    }
    end
}

fn parse_reference_value(rest: &str) -> Option<usize> {
    let bytes = rest.as_bytes();
    if !bytes.first().is_some_and(u8::is_ascii_alphanumeric) {
        return None;
    }
    let mut ends = Vec::with_capacity(40);
    let mut pos = 1;
    for _ in 0..40 {
        let Some(&b) = bytes.get(pos) else {
            break;
        };
        if b.is_ascii_alphanumeric() || b == b'/' || b == b'-' {
            pos += 1;
        } else if b == b'.' && bytes.get(pos + 1).is_some_and(u8::is_ascii_alphanumeric) {
            pos += 2;
        } else {
            break;
        }
        ends.push(pos);
    }
    for base_end in ends.into_iter().rev() {
        let extended = extend_digit_groups(rest, base_end);
        if at_word_boundary(rest, extended) {
            return Some(extended);
        }
        if extended != base_end && at_word_boundary(rest, base_end) {
            return Some(base_end);
        }
    }
    None
}

struct ReferenceMatch {
    whole: Range<usize>,
    value: Range<usize>,
    kind: String,
    labelled: bool,
}

fn find_references(text: &str) -> Vec<ReferenceMatch> {
    let mut matches = Vec::new();
    let mut cursor = 0;
    while cursor < text.len() {
        let Some(found) = REF_PREFIX.find_at(text, cursor) else {
            break;
        };
        let rest = &text[found.end()..];
        if let Some(value_len) = parse_reference_value(rest) {
            let prefix = found.as_str().trim_end().to_ascii_lowercase();
            let (kind, has_marker) = if let Some(after) = prefix.strip_prefix("account") {
                ("account".to_string(), !after.trim().is_empty())
            } else if let Some(after) = prefix.strip_prefix("invoice") {
                ("invoice".to_string(), !after.trim().is_empty())
            } else if let Some(after) = prefix.strip_prefix("policy") {
                ("policy".to_string(), !after.trim().is_empty())
            } else if let Some(after) = prefix.strip_prefix("order") {
                ("order".to_string(), !after.trim().is_empty())
            } else {
                ("reference".to_string(), false)
            };
            let value_end = found.end() + value_len;
            matches.push(ReferenceMatch {
                whole: found.start()..value_end,
                value: found.end()..value_end,
                labelled: has_marker && kind != "reference",
                kind,
            });
            cursor = value_end;
        } else {
            let step = text[found.start()..]
                .chars()
                .next()
                .map_or(1, char::len_utf8);
            cursor = found.start() + step;
        }
    }
    matches
}

fn reference_parts(text: &str, found: &ReferenceMatch) -> Option<(String, String)> {
    let value = text[found.value.clone()].to_ascii_lowercase();
    (found.labelled || value.bytes().any(|b| b.is_ascii_digit()))
        .then_some((found.kind.clone(), value))
}

fn has_cents_suffix(amount: &str) -> bool {
    let b = amount.as_bytes();
    b.len() >= 3
        && matches!(b[b.len() - 3], b'.' | b',')
        && b[b.len() - 2].is_ascii_digit()
        && b[b.len() - 1].is_ascii_digit()
}

/// Byte ranges of the banking-details blocks in `text`.
fn bank_blocks(text: &str) -> Vec<(usize, usize)> {
    let mut blocks: Vec<(usize, usize)> = Vec::new();
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let line_start = offset;
        offset += line.len();
        if blocks.last().is_some_and(|(_, end)| line_start < *end) {
            continue;
        }
        let trimmed = line.trim_start_matches([' ', '\t']);
        if !BANK_DETAILS_HEAD.is_match(trimmed) {
            continue;
        }
        let mut scan = offset;
        let mut end = text.len();
        for next_line in text[scan..].split_inclusive('\n') {
            if next_line.trim().is_empty() {
                end = scan;
                break;
            }
            scan += next_line.len();
        }
        blocks.push((line_start, end));
    }
    blocks
}

/// An account number where the owner is told to pay is the biller's. Every
/// customer of that biller shares it, so it cannot identify one bill.
fn is_billers_account(text: &str, blocks: &[(usize, usize)], label: usize) -> bool {
    let line = text[..label].rfind('\n').map_or(0, |at| at + 1);
    blocks
        .iter()
        .any(|(start, end)| *start <= label && label < *end)
        || BANK_WORD.is_match(&text[line..label])
}

/// "Invoice R953.63" states a price. Only a whole number with no cents, like
/// "Payment reference: R123456", is an identifier.
fn reads_as_money(text: &str, value: Range<usize>, amount: Range<usize>) -> bool {
    amount.start < value.start || amount.end > value.end || has_cents_suffix(&text[amount])
}

fn states_amount(text: &str) -> bool {
    let references = find_references(text);
    crate::money::find_candidates(text)
        .into_iter()
        .any(|(start, amount)| {
            let span = start..start + amount.text.len();
            !references.iter().any(|found| {
                span.start < found.value.end
                    && found.value.start < span.end
                    && !reads_as_money(text, found.value.clone(), span.clone())
            })
        })
}

/// A second amount or deadline means `line` is another bill, not more detail
/// about the bill in `before`.
pub(super) fn restates_billing_terms(before: &str, line: &str) -> bool {
    states_amount(before) && states_amount(line) || has_due(before) && has_due(line)
}

pub(super) fn billing_fields_conflict(before: &str, after: &str) -> bool {
    let amounts = |text: &str| {
        crate::money::find_candidates(text)
            .into_iter()
            .map(|(_, amount)| (amount.currency, amount.minor))
            .collect::<Vec<_>>()
    };
    let references = |text: &str| {
        find_references(text)
            .into_iter()
            .filter_map(|found| reference_parts(text, &found))
            .collect::<Vec<_>>()
    };
    let dates = |text: &str| {
        date_matches(text, &DUE)
            .map(|(_, date)| date.to_ascii_lowercase())
            .collect::<Vec<_>>()
    };
    fn different<T: PartialEq>(before: Vec<T>, after: Vec<T>) -> bool {
        !before.is_empty() && after.iter().any(|value| !before.contains(value))
    }
    different(amounts(before), amounts(after))
        || different(references(before), references(after))
        || different(dates(before), dates(after))
}

pub(super) fn extract<Tz>(facts: &mut AskFacts, anchor: DateTime<Tz>, email: &str)
where
    Tz: TimeZone,
    Tz::Offset: std::fmt::Display,
{
    for zone in 0..facts.zones.len() {
        extract_zone(facts, zone, anchor.clone(), email);
    }
}

pub(super) fn extract_zone<Tz>(facts: &mut AskFacts, zone: usize, anchor: DateTime<Tz>, email: &str)
where
    Tz: TimeZone,
    Tz::Offset: std::fmt::Display,
{
    let Some(source) = facts.zones.get(zone) else {
        return;
    };
    let text = source.text.clone();
    let amount_start = facts.amounts.len();
    for (start, amount) in crate::money::find_candidates(&text) {
        facts.amounts.push(AskAmount {
            zone,
            span: AskSpan {
                start,
                end: start + amount.text.len(),
            },
            minor: amount.minor,
            currency: amount.currency,
        });
    }
    for (matched, date_str) in date_matches(&text, &DUE) {
        if let Some(date) = resolve_due_match(
            &text,
            matched.clone(),
            date_str,
            &anchor,
            order_for(
                &crate::action_link::email_domain(email).unwrap_or_default(),
                facts
                    .amounts
                    .iter()
                    .find(|a| a.zone == zone)
                    .map(|a| a.currency.as_str()),
            ),
        ) {
            facts.dates.push(AskDate {
                zone,
                span: AskSpan {
                    start: matched.start,
                    end: matched.end,
                },
                at: date.at,
                checked: date.checked,
            });
        }
    }
    let units = super::facts::unit_spans(&text);
    for (matched, date_str) in date_matches(&text, &ALTERNATIVE_DATE) {
        let Some(unit) = units
            .iter()
            .find(|unit| matched.start >= unit.start && matched.end <= unit.end)
        else {
            continue;
        };
        if !facts
            .dates
            .iter()
            .any(|date| inside(zone, unit, date.zone, &date.span) && date.span.end <= matched.start)
        {
            continue;
        }
        if let Some(date) = resolve_due_match(
            &text,
            matched.clone(),
            date_str,
            &anchor,
            order_for(
                &crate::action_link::email_domain(email).unwrap_or_default(),
                facts
                    .amounts
                    .iter()
                    .find(|a| a.zone == zone)
                    .map(|a| a.currency.as_str()),
            ),
        ) {
            facts.dates.push(AskDate {
                zone,
                span: AskSpan {
                    start: matched.start,
                    end: matched.end,
                },
                at: date.at,
                checked: date.checked,
            });
        }
    }
    for captures in RELATIVE_DUE.captures_iter(&text) {
        let Some(whole) = captures.get(0) else {
            continue;
        };
        let phrase = captures
            .name("in_rel")
            .map_or(whole.as_str(), |m| m.as_str());
        if let Some(at) = mxr_core::natural_time::due_words(
            &text,
            phrase,
            &anchor,
            &mxr_core::natural_time::TimePrefs::default(),
        )
        .and_then(|d| d.unambiguous_at())
        {
            facts.dates.push(AskDate {
                zone,
                span: AskSpan {
                    start: whole.start(),
                    end: whole.end(),
                },
                at,
                checked: true,
            });
        }
    }
    let blocks = bank_blocks(&text);
    for found in find_references(&text) {
        let Some((kind, normalized)) = reference_parts(&text, &found) else {
            continue;
        };
        if kind == "account" && is_billers_account(&text, &blocks, found.whole.start) {
            continue;
        }
        let is_money = facts.amounts.iter().any(|amount| {
            let span = amount.span.start..amount.span.end;
            amount.zone == zone
                && span.start < found.value.end
                && found.value.start < span.end
                && reads_as_money(&text, found.value.clone(), span)
        });
        if is_money {
            continue;
        }
        if [
            "amount", "due", "total", "payment", "your", "our", "the", "this", "none",
        ]
        .contains(&normalized.as_str())
        {
            continue;
        }
        facts.references.push(AskReference {
            zone,
            span: AskSpan {
                start: found.whole.start,
                end: found.whole.end,
            },
            kind,
            value: normalized,
        });
    }
    let references = &facts.references;
    let mut index = amount_start;
    while index < facts.amounts.len() {
        let amount = &facts.amounts[index];
        if references
            .iter()
            .any(|reference| inside(reference.zone, &reference.span, amount.zone, &amount.span))
        {
            facts.amounts.remove(index);
        } else {
            index += 1;
        }
    }
}

pub(super) fn inside(
    zone: usize,
    span: &AskSpan,
    candidate_zone: usize,
    candidate: &AskSpan,
) -> bool {
    zone == candidate_zone && candidate.start >= span.start && candidate.end <= span.end
}

pub(super) fn has_due(text: &str) -> bool {
    date_matches(text, &DUE).next().is_some() || RELATIVE_DUE.is_match(text)
}
