use mail_signs::{is_unspaced, Value};
use regex::Regex;
use std::ops::Range;
use std::sync::LazyLock;

const FEWEST_DIGITS: usize = 3;
const LONGEST: usize = 40;
const MOST: usize = 200;
/// The length of a UPS number, which starts with 1Z.
const UPS: usize = 18;

static NUMBER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?-u:\b)[A-Z]{2} ?[0-9]{4} ?[0-9]{4} ?[0-9][A-Z]{2}(?-u:\b)",
        r"|(?-u:\b)[A-Z]{2} [0-9]{3} [0-9]{3} [0-9]{3} [A-Z]{2}(?-u:\b)",
        r"|(?-u:\b)1Z(?: [A-Z0-9]{2,4}){4,8}(?-u:\b)",
        r"|(?-u:\b)[A-Z]{2,4} ?[0-9]{3,6}(?: [0-9]{3,6}){1,5}(?: [A-Z]{2})?(?-u:\b)",
        r"|(?-u:\b)[0-9]{3,6}(?: [0-9]{2,6}){1,6}(?-u:\b)",
        r"|[A-Za-z0-9]+(?:[-._/][A-Za-z0-9]+)*",
    ))
    .expect("invariant: the number pattern is valid")
});

static OTHER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)^(?:(?:19|20)[0-9]{2}[-./][0-9]{1,2}[-./][0-9]{1,2}(?:t[0-9].*)?",
        r"|[0-9]{1,2}[-./][0-9]{1,2}[-./](?:[0-9]{2}|[0-9]{4})",
        r"|[0-3]?[0-9]/[0-3]?[0-9]",
        r"|(?:19|20)[0-9]{2}",
        r"|[0-9]+[.,][0-9]{2}",
        r"|[0-9]+(?:x[0-9]+)*(?:ml|cl|g|kg|mm|cm|m|gb|tb|mb|px|w|v|mah|am|pm|st|nd|rd|th)",
        r"|https?|www)$",
    ))
    .expect("invariant: the pattern of other things is valid")
});

static LINK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:https?://|www\.)\S+|\S+@\S+\.\S+")
        .expect("invariant: the link pattern is valid")
});

/// Words that stand before a number and are no part of it.
static LABEL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:DPD|DHL|UPS|USPS|GLS|TNT|EVRI|BRT|CTT|DSV|DX|NO|NR|REF|ID) ")
        .expect("invariant: the label pattern is valid")
});

/// A year that ends the date before a number: "12 March 2026 48210".
static YEAR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:19|20)[0-9]{2} ").expect("invariant: the year pattern is valid")
});

static MONTH_BEFORE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)\b",
        month!(),
        r"\.?(?: [0-3]?[0-9](?:st|nd|rd|th)?)?,? $"
    ))
    .expect("invariant: the month pattern is valid")
});

/// A date or a time that starts with the last digits of a number.
static WHEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)^(?:[0-3]?[0-9](?:\.? |(?:st|nd|rd|th) (?:of )?)",
        month!(),
        r"\b|[0-3]?[0-9][/.-][01]?[0-9][/.-]|[0-3]?[0-9][/.][0-3]?[0-9]\b|(?:19|20)[0-9]{2}[/.-][01]?[0-9][/.-]|[0-2]?[0-9]:[0-5][0-9])"
    ))
    .expect("invariant: the pattern of a day or a time is valid")
});

pub(crate) fn find(text: &str) -> Vec<Value> {
    let links: Vec<_> = LINK.find_iter(text).map(|link| link.range()).collect();
    ranges(text)
        .filter_map(|at| {
            let shown = &text[at.clone()];
            let digits = shown.bytes().filter(u8::is_ascii_digit).count();
            let before = text[..at.start].chars().next_back();
            let after = text[at.end..].chars();
            let money = before.is_some_and(|c| matches!(c, '£' | '$' | '€'))
                || after.clone().next() == Some('%');
            let longer = before.is_some_and(joins) || after.clone().next().is_some_and(joins);
            let usable = digits >= FEWEST_DIGITS
                && shown.len() <= LONGEST
                && !money
                && !longer
                && !OTHER.is_match(shown)
                && !links
                    .iter()
                    .any(|link| link.start < at.end && at.start < link.end);
            usable.then(|| Value {
                value: shown.to_owned(),
                shape: shape(shown, digits),
                at,
                spread: false,
            })
        })
        .take(MOST)
        .collect()
}

fn joins(c: char) -> bool {
    c.is_alphanumeric() && !is_unspaced(c)
}

/// The places of the numbers, each without the label before it and without the
/// date or the courier that follows it.
fn ranges(text: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    let mut from = 0;
    std::iter::from_fn(move || loop {
        let found = NUMBER.find_at(text, from)?;
        let shown = found.as_str();
        let extra = LABEL.find(shown).or_else(|| {
            YEAR.find(shown)
                .filter(|_| MONTH_BEFORE.is_match(&text[..found.start()]))
        });
        if let Some(extra) = extra {
            from = found.start() + extra.end();
            continue;
        }
        let end = end(text, found.range());
        from = end;
        return Some(found.start()..end);
    })
}

fn end(text: &str, at: Range<usize>) -> usize {
    let shown = &text[at.clone()];
    let mut groups = shown.match_indices(' ').map(|(space, _)| at.start + space);
    if shown.starts_with("1Z ") {
        for group in groups.chain([at.end]) {
            let number = &text[at.start..group];
            if number.len() - number.matches(' ').count() >= UPS {
                return group;
            }
        }
        return at.end;
    }
    groups
        .rfind(|space| WHEN.is_match(&text[space + 1..]))
        .unwrap_or(at.end)
}

fn shape(shown: &str, digits: usize) -> &'static str {
    let letters = shown.bytes().filter(u8::is_ascii_alphabetic).count();
    let small = shown.bytes().any(|byte| byte.is_ascii_lowercase());
    match (letters, small) {
        (0, _) if shown.contains(['-', '.', '/', '_']) => "parts",
        (0, _) => "digits",
        (_, true) => "small",
        _ if digits >= letters => "code",
        _ => "letters",
    }
}

/// The pattern of `value`: "D" for a run of digits and "A" for a run of
/// letters, each with its length.
pub(crate) fn pattern(value: &str) -> String {
    let mut out = String::new();
    let mut last = ' ';
    let mut run = 0;
    for c in value.chars().chain([' ']) {
        let kind = match c {
            _ if c.is_ascii_digit() => 'D',
            _ if c.is_ascii_alphabetic() => 'A',
            _ => c,
        };
        if kind != last {
            if run > 0 {
                out.push(last);
                if last != ' ' && last.is_ascii_alphabetic() {
                    out.push_str(&run.to_string());
                }
            }
            run = 0;
            last = kind;
        }
        run += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_found_whole_and_prices_dates_and_links_are_not() {
        let text = "Order #204-1234567-1234567 on 12/05/2025, £548.43\n\
            Tracking: AB 1234 5678 9GB or 1Z5R89390357567127\n\
            https://track.example/998877 and 1550 0272 126 200, 500ml, 2024";
        let found: Vec<String> = find(text).into_iter().map(|value| value.value).collect();
        assert_eq!(
            found,
            [
                "204-1234567-1234567",
                "AB 1234 5678 9GB",
                "1Z5R89390357567127",
                "1550 0272 126 200"
            ]
        );
    }

    #[test]
    fn a_number_stops_at_the_words_next_to_it() {
        for (text, wanted) in [
            ("Order 48210 12 March", "48210"),
            ("Order 48210 12/03/2026", "48210"),
            ("Order 48210 12/03", "48210"),
            ("Order 48210 2026-03-12", "48210"),
            ("Placed 12 March 2026 48210", "48210"),
            ("Parcel 48210 14:30", "48210"),
            ("DPD 1550 0272 126 200", "1550 0272 126 200"),
            ("1Z 5R8 939 03 5756 7127 UPS", "1Z 5R8 939 03 5756 7127"),
            ("追踪号码1550027212620已发货", "1550027212620"),
            ("注文番号250-1234567-7654321です", "250-1234567-7654321"),
        ] {
            let found: Vec<String> = find(text).into_iter().map(|value| value.value).collect();
            assert_eq!(found, [wanted], "{text}");
        }
    }

    #[test]
    fn a_pattern_counts_runs() {
        assert_eq!(pattern("AB123456789GB"), "A2D9A2");
        assert_eq!(pattern("204-1234567"), "D3-D7");
    }
}
