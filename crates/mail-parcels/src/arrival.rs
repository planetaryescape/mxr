use crate::Arrival;
use mail_signs::{Lexicon, Value};
use regex::Regex;
use std::sync::LazyLock;

const MOST: usize = 200;
pub(crate) const HOURS: &str = "hours";
const RANGE: &str = "range";

macro_rules! month {
    () => {
        r"(?:jan(?:uary)?|feb(?:ruary)?|mar(?:ch)?|apr(?:il)?|may|june?|july?|aug(?:ust)?|sept?(?:ember)?|oct(?:ober)?|nov(?:ember)?|dec(?:ember)?)"
    };
}
macro_rules! number {
    () => {
        r"[0-3]?[0-9](?:st|nd|rd|th)?"
    };
}
macro_rules! date {
    () => {
        concat!(
            r"(?:(?:",
            number!(),
            r"\.?(?: of)? ",
            month!(),
            r"\b|",
            month!(),
            r"\.? ",
            number!(),
            r"\b)(?:,? ?(?:19|20)[0-9]{2}\b)?",
            r"|(?:19|20)[0-9]{2}-[01][0-9]-[0-3][0-9]",
            r"|[0-3]?[0-9][/.-][01]?[0-9](?:[/.-](?:20)?[0-9]{2})?)"
        )
    };
}
macro_rules! time {
    () => {
        r"[0-2]?[0-9](?:[:.][0-5][0-9])? ?(?:[ap]\.?m\b\.?)?"
    };
}

const DAYS: &[(&str, &str)] = &[
    (
        "weekday",
        concat!(
            r"(?i)\b(?:mon|tues?|wed(?:nes)?|thu(?:rs?)?|fri|sat(?:ur)?|sun)(?:day)?\b\.?(?:,? (?:the )?",
            date!(),
            r"\b)?"
        ),
    ),
    ("date", concat!(r"(?i)\b", date!(), r"\b")),
    ("today", r"(?i)\b(?:today|tonight)\b"),
    ("tomorrow", r"(?i)\btomorrow\b"),
    (
        "span",
        r"(?i)\b(?:within |up to |in )?(?:[0-9]{1,2}|one|two|three|five|seven|ten)(?: ?(?:-|–|to|or) ?(?:[0-9]{1,2}|two|three|four|five|seven|ten))? (?:working |business )?(?:days?|weeks?)\b",
    ),
    ("next", r"(?i)\bnext (?:working |business )?day\b"),
];

const WINDOW: &str = concat!(
    r"(?i)\b(?:",
    time!(),
    r"\*? ?(?:-|–|—|and|to|until|till) ?\*?",
    time!(),
    r"|(?:by|before|until|from|after) ",
    time!(),
    r")"
);

const CUES: &[(&str, &[&str])] = &[
    (
        "arrives",
        &[
            "arriv*",
            "estimated delivery",
            "expected delivery",
            "delivery date",
            "delivery day",
            "expected",
            "estimated",
            "expect it",
            "with you",
            "get it by",
            "get it",
            "delivered by",
            "be delivered",
            "deliver your",
            "delivering your",
            "deliver it",
            "delivery by",
            "delivery on",
            "for delivery",
            "due",
            "eta",
            "will be there",
            "coming",
        ],
    ),
    (
        "window",
        &[
            "between",
            "time slot",
            "slot",
            "window",
            "timeframe",
            "hours",
        ],
    ),
    (
        "collect",
        &[
            "collect by",
            "collect it by",
            "pick up by",
            "pick it up by",
            "collect before",
            "until",
            "held until",
            "keep it until",
            "ready to collect",
        ],
    ),
    (
        "past",
        &[
            "order date",
            "ordered on",
            "order placed",
            "placed on",
            "date of order",
            "invoice date",
            "dispatched on",
            "shipped on",
            "posted on",
            "sent on",
            "date",
            "received on",
            "created",
            "paid on",
        ],
    ),
    (
        "back",
        &[
            "return*",
            "refund*",
            "cancel*",
            "change your mind",
            "right to",
        ],
    ),
    (
        "open",
        &[
            "open*",
            "opening hours",
            "customer service",
            "call us",
            "phone",
            "lines are",
            "support",
            "reply within",
            "working hours",
        ],
    ),
    (
        "offer",
        &["off", "sale", "offer*", "ends", "expires", "code", "save"],
    ),
];

pub(crate) static WHEN_CUES: LazyLock<Lexicon> = LazyLock::new(|| {
    Lexicon::new(
        CUES,
        &["arrives", "collect", "past", "back", "open", "offer"],
    )
});

static PATTERNS: LazyLock<Vec<(&str, Regex)>> = LazyLock::new(|| {
    DAYS.iter()
        .copied()
        .chain([(HOURS, WINDOW)])
        .map(|(name, pattern)| {
            let found = Regex::new(pattern).expect("invariant: the day patterns are valid");
            (name, found)
        })
        .collect()
});

static TIME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(r"(?i)", time!())).expect("invariant: the time pattern is valid")
});

/// The days and the hours that `text` names, in the order of the text. Where
/// two patterns meet, the earlier and then the longer one stays.
pub(crate) fn find(text: &str) -> Vec<Value> {
    joined(text, apart(text))
}

fn apart(text: &str) -> Vec<Value> {
    let mut found: Vec<Value> = PATTERNS
        .iter()
        .flat_map(|(shape, pattern)| {
            pattern.find_iter(text).map(move |found| Value {
                at: found.range(),
                value: found.as_str().trim().to_owned(),
                shape,
                spread: false,
            })
        })
        .filter(|value| value.shape != HOURS || is_clock(&value.value))
        .collect();
    found.sort_by_key(|value| (value.at.start, std::cmp::Reverse(value.at.end)));
    let mut end = 0;
    found.retain(|value| {
        let free = value.at.start >= end;
        if free {
            end = value.at.end;
        }
        free
    });
    found.truncate(MOST);
    found
}

/// Makes one value of two days that a dash or a word joins: "17 Jul - 20 Jul".
fn joined(text: &str, found: Vec<Value>) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::with_capacity(found.len());
    for value in found {
        let is_day = |value: &Value| !matches!(value.shape, HOURS | RANGE | "span");
        if let Some(last) = out.last_mut().filter(|last| is_day(last) && is_day(&value)) {
            let between = text[last.at.end..value.at.start].trim().to_lowercase();
            if matches!(between.as_str(), "-" | "–" | "—" | "to" | "and" | "until") {
                last.at.end = value.at.end;
                last.value = text[last.at.clone()].to_owned();
                last.shape = RANGE;
                continue;
            }
        }
        out.push(value);
    }
    out
}

/// The days and the hours apart.
pub(crate) fn read(day: &str, hours: Option<String>) -> Arrival {
    let days: Vec<String> = apart(day).into_iter().map(|day| day.value).collect();
    let (day, last_day) = match days.as_slice() {
        [first, .., last] => (first.clone(), Some(last.clone())),
        _ => (day.to_owned(), None),
    };
    let (from, until) = hours.map_or((None, None), |hours| ends(&hours));
    Arrival {
        day,
        last_day,
        from,
        until,
    }
}

/// Whether the hours have a minute or an "am" or "pm": "2 to 5" can count
/// anything.
fn is_clock(hours: &str) -> bool {
    let low = hours.to_lowercase();
    low.contains([':', '.']) || low.contains("am") || low.contains("pm")
}

/// The first and the last time in a window such as "2pm - 4pm" or "by 10pm".
fn ends(hours: &str) -> (Option<String>, Option<String>) {
    let mut times = TIME
        .find_iter(hours)
        .map(|time| time.as_str().trim().to_owned());
    let first = times.next();
    match times.next() {
        Some(last) => (first, Some(last)),
        None if hours.to_lowercase().starts_with(['f', 'a']) => (first, None),
        None => (None, first),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str) -> Vec<(&'static str, String)> {
        find(text)
            .into_iter()
            .map(|value| (value.shape, value.value))
            .collect()
    }

    #[test]
    fn days_and_hours_are_found_and_counts_and_numbers_are_not() {
        assert_eq!(
            found("Arriving Thursday, 12 May 2026 between 10:30am and 2:30pm, not 2 to 5 items"),
            [
                ("weekday", "Thursday, 12 May 2026".into()),
                (HOURS, "10:30am and 2:30pm".into())
            ]
        );
        assert_eq!(
            found("today by 10pm or 18. March 2026 or 2026-03-18 or 3-5 working days"),
            [
                ("today", "today".into()),
                (HOURS, "by 10pm".into()),
                ("date", "18. March 2026".into()),
                ("date", "2026-03-18".into()),
                ("span", "3-5 working days".into())
            ]
        );
    }

    #[test]
    fn two_days_with_a_dash_are_one_arrival() {
        assert_eq!(
            found("Arriving Fri, 17 Jul - Mon, 20 Jul"),
            [("range", "Fri, 17 Jul - Mon, 20 Jul".into())]
        );
        let arrival = read("Fri, 17 Jul - Mon, 20 Jul", Some("by 10pm".into()));
        assert_eq!(arrival.day, "Fri, 17 Jul");
        assert_eq!(arrival.last_day.as_deref(), Some("Mon, 20 Jul"));
        assert_eq!(arrival.until.as_deref(), Some("10pm"));
    }

    #[test]
    fn a_window_has_two_ends_or_one() {
        let some = |time: &str| Some(time.to_owned());
        assert_eq!(ends("2pm - 4:30pm"), (some("2pm"), some("4:30pm")));
        assert_eq!(ends("by 10pm"), (None, some("10pm")));
        assert_eq!(ends("from 3 pm"), (some("3 pm"), None));
    }
}
