use mail_signs::Value;
use regex::Regex;
use std::sync::LazyLock;

const FEWEST_DIGITS: usize = 3;
const LONGEST: usize = 40;
const MOST: usize = 200;

static NUMBER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"\b[A-Z]{2} ?[0-9]{4} ?[0-9]{4} ?[0-9][A-Z]{2}\b",
        r"|\b[A-Z]{2} [0-9]{3} [0-9]{3} [0-9]{3} [A-Z]{2}\b",
        r"|\b1Z(?: [A-Z0-9]{2,4}){4,8}\b",
        r"|\b[A-Z]{2,4} ?[0-9]{3,6}(?: [0-9]{3,6}){1,5}(?: [A-Z]{2})?\b",
        r"|\b[0-9]{3,6}(?: [0-9]{2,6}){1,6}\b",
        r"|[A-Za-z0-9]+(?:[-._/][A-Za-z0-9]+)*",
    ))
    .expect("invariant: the number pattern is valid")
});

static OTHER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)^(?:(?:19|20)[0-9]{2}[-./][0-9]{1,2}[-./][0-9]{1,2}(?:t[0-9].*)?",
        r"|[0-9]{1,2}[-./][0-9]{1,2}[-./](?:[0-9]{2}|[0-9]{4})",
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

pub(crate) fn find(text: &str) -> Vec<Value> {
    let links: Vec<_> = LINK.find_iter(text).map(|link| link.range()).collect();
    NUMBER
        .find_iter(text)
        .filter_map(|found| {
            let shown = found.as_str();
            let digits = shown.bytes().filter(u8::is_ascii_digit).count();
            let before = text[..found.start()].chars().next_back();
            let after = text[found.end()..].chars();
            let money = before.is_some_and(|c| matches!(c, '£' | '$' | '€'))
                || after.clone().next() == Some('%');
            let longer = before.is_some_and(char::is_alphanumeric)
                || after.clone().next().is_some_and(char::is_alphanumeric);
            let usable = digits >= FEWEST_DIGITS
                && shown.len() <= LONGEST
                && !money
                && !longer
                && !OTHER.is_match(shown)
                && !links
                    .iter()
                    .any(|link| link.start < found.end() && found.start() < link.end);
            usable.then(|| Value {
                at: found.range(),
                value: shown.to_owned(),
                shape: shape(shown, digits),
                spread: false,
            })
        })
        .take(MOST)
        .collect()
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
    fn a_pattern_counts_runs() {
        assert_eq!(pattern("AB123456789GB"), "A2D9A2");
        assert_eq!(pattern("204-1234567"), "D3-D7");
    }
}
