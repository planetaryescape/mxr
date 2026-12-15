//! Due dates in an email's text.
//!
//! A due phrase is a trigger ("due", "pay by", "reply by", "expires") and a
//! date. Worded dates ("9 October", "Oct 9, 2026", "Friday") resolve through
//! `mxr_core::natural_time`, anchored at the message's own date so "Friday"
//! means the Friday after it was sent. Numeric dates are read here: the
//! parser doesn't take them, and "09/10/2026" is 9 October in the UK and
//! September 10 in the US. When both readings are real dates, the sender's
//! likely order is used and the date is marked unchecked.

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveTime, TimeZone, Utc};
use mxr_core::natural_time::{resolve_time, TimePrefs, TimeResolveErrorKind};
use once_cell::sync::Lazy;
use regex::Regex;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateOrder {
    DayFirst,
    MonthFirst,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundDate {
    /// End of the named day in the user's zone, or the exact instant for a
    /// lifetime ("expires in 24 hours").
    pub at: DateTime<Utc>,
    pub words: String,
    pub checked: bool,
}

const MONTHS: &str = r"jan(?:uary)?|feb(?:ruary)?|mar(?:ch)?|apr(?:il)?|may|june?|july?|aug(?:ust)?|sep(?:t(?:ember)?)?|oct(?:ober)?|nov(?:ember)?|dec(?:ember)?";
const WEEKDAYS: &str = r"(?:mon|tue(?:s)?|wed(?:nes)?|thu(?:r(?:s)?)?|fri|sat(?:ur)?|sun)(?:day)?";

/// One date expression. Kept in one place so every trigger reads the same
/// dates.
pub static DATE_EXPR: Lazy<String> = Lazy::new(|| {
    format!(
        r"(?:(?:{WEEKDAYS}),?\s+)?(?:[0-9]{{1,2}}(?:st|nd|rd|th)?\s+(?:of\s+)?(?:{MONTHS})\.?(?:,?\s+[0-9]{{4}})?|(?:{MONTHS})\.?\s+[0-9]{{1,2}}(?:st|nd|rd|th)?(?:,?\s+[0-9]{{4}})?|[0-9]{{4}}-[0-9]{{2}}-[0-9]{{2}}|[0-9]{{1,2}}[/.][0-9]{{1,2}}[/.][0-9]{{2,4}}|today|tomorrow|{WEEKDAYS})(?-u:\b)"
    )
});

static NUMERIC: Lazy<Regex> =
    Lazy::new(|| crate::bounded_regex(r"^([0-9]{1,2})[/.]([0-9]{1,2})[/.]([0-9]{2,4})$"));
static ISO: Lazy<Regex> = Lazy::new(|| crate::bounded_regex(r"^([0-9]{4})-([0-9]{2})-([0-9]{2})$"));
static WEEKDAY_PREFIX: Lazy<Regex> =
    Lazy::new(|| crate::bounded_regex(&format!(r"(?i)^(?:{WEEKDAYS}),?\s+([0-9]|(?:{MONTHS}))")));
static ORDINAL: Lazy<Regex> =
    Lazy::new(|| crate::bounded_regex(r"(?i)(?-u:\b)([0-9]{1,2})(?:st|nd|rd|th)(?-u:\b)"));
static HAS_YEAR: Lazy<Regex> = Lazy::new(|| crate::bounded_regex(r"(?-u:\b)[0-9]{4}(?-u:\b)"));

static LIFETIME: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)(?-u:\b)(?:expires?|expiring|valid|active|good)\s+(?:in|for|within)\s+(?:the\s+next\s+)?([0-9]{1,3}|an?|one|two|three|seven)\s+(minutes?|mins?|hours?|hrs?|days?)(?-u:\b)",
    )
});

static DATE_AT_START: Lazy<Regex> =
    Lazy::new(|| crate::bounded_regex(&format!(r"(?i)^(?:{})", *DATE_EXPR)));

pub fn trigger_regex(triggers: &str) -> Regex {
    crate::bounded_regex(&format!(
        r"(?i)(?-u:\b)(?:{triggers})(?:\s*(?:on|is|date|by|:|-))*\s*"
    ))
}

fn date_window(text: &str, start: usize) -> &str {
    let mut end = (start + 48).min(text.len());
    while end < text.len() && !text.is_char_boundary(end) {
        end += 1;
    }
    &text[start..end]
}

pub fn date_matches<'a>(
    text: &'a str,
    triggers: &'a Regex,
) -> impl Iterator<Item = (std::ops::Range<usize>, &'a str)> + 'a {
    let mut cursor = 0;
    std::iter::from_fn(move || {
        while cursor < text.len() {
            let found = triggers.find_at(text, cursor)?;
            let window = date_window(text, found.end());
            if let Some(date) = DATE_AT_START.find(window) {
                let end = found.end() + date.end();
                cursor = end;
                return Some((found.start()..end, &text[found.end()..end]));
            }
            let step = text[found.start()..]
                .chars()
                .next()
                .map_or(1, char::len_utf8);
            cursor = found.start() + step;
        }
        None
    })
}

/// The first due phrase in `text` that `triggers` matches and that resolves
/// to a date. Relative words resolve from `anchor`, the message's date.
pub fn find_due<Tz>(
    text: &str,
    triggers: &Regex,
    anchor: &DateTime<Tz>,
    order: DateOrder,
) -> Option<FoundDate>
where
    Tz: TimeZone,
    Tz::Offset: std::fmt::Display,
{
    date_matches(text, triggers)
        .find_map(|(whole, date)| resolve_due_match(text, whole, date, anchor, order))
}

pub(crate) fn resolve_due_match<Tz>(
    text: &str,
    whole: std::ops::Range<usize>,
    date: &str,
    anchor: &DateTime<Tz>,
    order: DateOrder,
) -> Option<FoundDate>
where
    Tz: TimeZone,
    Tz::Offset: std::fmt::Display,
{
    let words = text[whole.clone()].trim();
    let lead_in = crate::text::floor_char_boundary(text, whole.start.saturating_sub(12));
    let intent = if PAST_INTENT.is_match(&text[lead_in..whole.end]) {
        YearIntent::JustGone
    } else {
        YearIntent::Next
    };
    let (day, checked) = parse_date(date, anchor, order, intent)?;
    Some(FoundDate {
        at: end_of_day(day, &anchor.timezone()),
        words: words.to_string(),
        checked,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum YearIntent {
    /// A deadline or expiry ahead ("due", "renew by", "expires"): the next
    /// occurrence after the message was sent.
    Next,
    /// A date already passed ("was due", "expired on", "overdue since"):
    /// the most recent one on or before the message.
    JustGone,
}

static PAST_INTENT: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)(?-u:\b)(?:was|were)\s+(?:due|payable)|overdue|past\s+due|expired|lapsed",
    )
});
static MONTH_NAME: Lazy<Regex> =
    Lazy::new(|| crate::bounded_regex(&format!(r"(?i)(?-u:\b)(?:{MONTHS})(?-u:\b)")));

pub fn find_lifetime(text: &str, sent: DateTime<Utc>) -> Option<FoundDate> {
    let caps = LIFETIME.captures(text)?;
    let count = match caps.get(1)?.as_str().to_ascii_lowercase().as_str() {
        "a" | "an" | "one" => 1,
        "two" => 2,
        "three" => 3,
        "seven" => 7,
        digits => digits.parse::<i64>().ok()?,
    };
    let unit = caps.get(2)?.as_str().to_ascii_lowercase();
    let lifetime = if unit.starts_with("min") {
        Duration::minutes(count)
    } else if unit.starts_with('h') {
        Duration::hours(count)
    } else {
        Duration::days(count)
    };
    Some(FoundDate {
        at: sent + lifetime,
        words: caps.get(0)?.as_str().to_string(),
        checked: true,
    })
}

/// A date expression to a calendar day, and whether it is unambiguous.
/// A yearless day and month ("9 October") is a guess about the year, so
/// it comes back unchecked; `intent` picks which year.
pub fn parse_date<Tz>(
    expr: &str,
    anchor: &DateTime<Tz>,
    order: DateOrder,
    intent: YearIntent,
) -> Option<(NaiveDate, bool)>
where
    Tz: TimeZone,
    Tz::Offset: std::fmt::Display,
{
    let expr = expr.trim();
    if let Some(caps) = NUMERIC.captures(expr) {
        return parse_numeric(&caps[1], &caps[2], &caps[3], order);
    }
    if let Some(caps) = ISO.captures(expr) {
        let day = NaiveDate::from_ymd_opt(
            caps[1].parse().ok()?,
            caps[2].parse().ok()?,
            caps[3].parse().ok()?,
        )?;
        return Some((day, true));
    }
    let lower = expr.to_ascii_lowercase();
    if lower == "today" {
        return Some((anchor.date_naive(), true));
    }
    let mut normalized = lower.clone();
    if let Some(caps) = WEEKDAY_PREFIX.captures(&lower) {
        if let Some(rest) = caps.get(1) {
            normalized = lower[rest.start()..].to_string();
        }
    }
    let normalized = ORDINAL.replace_all(&normalized, "$1");
    let normalized = normalized
        .replace(" of ", " ")
        .replace([',', '.'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let year_guessed = !HAS_YEAR.is_match(&normalized) && MONTH_NAME.is_match(&normalized);
    let resolution = match resolve_time(&normalized, anchor, &TimePrefs::default()) {
        Ok(resolution) => resolution,
        Err(error)
            if error.kind == TimeResolveErrorKind::InPast && HAS_YEAR.is_match(&normalized) =>
        {
            let before = anchor
                .timezone()
                .with_ymd_and_hms(1900, 1, 1, 0, 0, 0)
                .earliest()?;
            resolve_time(&normalized, &before, &TimePrefs::default()).ok()?
        }
        Err(_) => return None,
    };
    let mut day = resolution.at.with_timezone(&anchor.timezone()).date_naive();
    if year_guessed && intent == YearIntent::JustGone && day > anchor.date_naive() {
        day = day.with_year(day.year() - 1)?;
    }
    Some((day, !year_guessed))
}

fn parse_numeric(
    first: &str,
    second: &str,
    year: &str,
    order: DateOrder,
) -> Option<(NaiveDate, bool)> {
    let first: u32 = first.parse().ok()?;
    let second: u32 = second.parse().ok()?;
    let mut year: i32 = year.parse().ok()?;
    if year < 100 {
        year += 2000;
    }
    let day_first = NaiveDate::from_ymd_opt(year, second, first);
    let month_first = NaiveDate::from_ymd_opt(year, first, second);
    match (day_first, month_first) {
        (Some(a), Some(b)) if a == b => Some((a, true)),
        (Some(a), Some(b)) => Some(match order {
            DateOrder::DayFirst => (a, false),
            DateOrder::MonthFirst => (b, false),
        }),
        (Some(a), None) => Some((a, true)),
        (None, Some(b)) => Some((b, true)),
        (None, None) => None,
    }
}

/// The last second of `day` in `tz`, as UTC: a bill due on the 9th is not
/// late until the 9th is over.
pub fn end_of_day<Tz: TimeZone>(day: NaiveDate, tz: &Tz) -> DateTime<Utc> {
    let time = NaiveTime::from_hms_opt(23, 59, 59).unwrap_or(NaiveTime::MIN);
    tz.from_local_datetime(&day.and_time(time))
        .latest()
        .map_or_else(
            || Utc.from_utc_datetime(&day.and_time(time)),
            |local| local.with_timezone(&Utc),
        )
}

/// The likely numeric date order for a sender: month first for US mail,
/// day first otherwise.
pub fn order_for(sender_domain: &str, currency: Option<&str>) -> DateOrder {
    let us_domain = sender_domain.ends_with(".us") || sender_domain.ends_with(".gov");
    let uk_domain = sender_domain.ends_with(".uk");
    if us_domain || (currency == Some("USD") && !uk_domain) {
        DateOrder::MonthFirst
    } else {
        DateOrder::DayFirst
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono_tz::Europe::London;

    fn sent(y: i32, m: u32, d: u32) -> DateTime<chrono_tz::Tz> {
        London
            .with_ymd_and_hms(y, m, d, 10, 0, 0)
            .single()
            .expect("valid date")
    }

    fn due_regex() -> Regex {
        trigger_regex(r"payment\s+due|due|pay\s+by|by")
    }

    #[test]
    fn a_worded_date_with_its_year_is_that_day_even_once_it_has_passed() {
        let day = |y, m, d| NaiveDate::from_ymd_opt(y, m, d).expect("valid date");
        for (text, sent_on, expected) in [
            ("1 November 2026", sent(2026, 11, 4), day(2026, 11, 1)),
            (
                "Friday 30 October 2026",
                sent(2026, 11, 4),
                day(2026, 10, 30),
            ),
            ("1 December 2026", sent(2026, 12, 1), day(2026, 12, 1)),
            ("1 December 2026", sent(2027, 6, 15), day(2026, 12, 1)),
            ("1 December 2026", sent(2026, 11, 4), day(2026, 12, 1)),
        ] {
            assert_eq!(
                parse_date(text, &sent_on, DateOrder::DayFirst, YearIntent::Next),
                Some((expected, true)),
                "{text} sent {sent_on}"
            );
        }
        assert_eq!(
            parse_date(
                "1 November",
                &sent(2026, 11, 4),
                DateOrder::DayFirst,
                YearIntent::Next
            ),
            Some((day(2027, 11, 1), false))
        );
    }

    #[test]
    fn a_deadline_without_a_year_rolls_forward_and_is_unchecked() {
        let found = find_due(
            "Your passport expires 3 March",
            &trigger_regex("expires"),
            &sent(2026, 12, 1),
            DateOrder::DayFirst,
        )
        .expect("due");
        assert_eq!(
            found.at.with_timezone(&London).date_naive(),
            NaiveDate::from_ymd_opt(2027, 3, 3).expect("date")
        );
        assert!(!found.checked, "the year is a guess");
        let stated = find_due(
            "Your passport expires 3 March 2027",
            &trigger_regex("expires"),
            &sent(2026, 12, 1),
            DateOrder::DayFirst,
        )
        .expect("due");
        assert!(stated.checked);
    }

    #[test]
    fn ambiguous_numeric_dates_follow_the_order_and_are_unchecked() {
        let anchor = sent(2026, 9, 28);
        let uk =
            find_due("due 09/10/2026", &due_regex(), &anchor, DateOrder::DayFirst).expect("due");
        assert_eq!(
            uk.at.with_timezone(&London).date_naive(),
            NaiveDate::from_ymd_opt(2026, 10, 9).expect("date")
        );
        assert!(!uk.checked);
        let us = find_due(
            "due 09/10/2026",
            &due_regex(),
            &anchor,
            DateOrder::MonthFirst,
        )
        .expect("due");
        assert_eq!(
            us.at.with_timezone(&London).date_naive(),
            NaiveDate::from_ymd_opt(2026, 9, 10).expect("date")
        );
        assert!(!us.checked);
    }
}
