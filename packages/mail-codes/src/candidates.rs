use mail_signs::{is_unspaced, Value};
use regex::Regex;
use std::ops::Range;
use std::sync::LazyLock;

const LONGEST: usize = 64;
const SHORTEST: usize = 4;
const SHORTEST_NUMBER: usize = 3;
const MOST: usize = 200;

const JOINED_BEFORE: &[&str] = &["ngu", "yi", "ngo", "nge"];

static TOKEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?:[A-Za-z0-9][ \t]{1,3}){3,11}[A-Za-z0-9]\b",
        r"|(?:[A-Za-z0-9][ \t]*\r?\n\s*){3,11}[A-Za-z0-9]\b",
        r"|[0-9]{2,4}(?:[ \u{a0}][0-9]{2,4}){1,3}",
        r"|[A-Za-z0-9_]+(?:-[A-Za-z0-9_]+)*",
    ))
    .expect("invariant: the token pattern is valid")
});

static NUMBER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("[0-9]+").expect("invariant: the number pattern is valid"));

static NEVER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)^(?:(?:19|20)[0-9]{2}-[0-9]{1,2}-[0-9]{1,2}",
        r"|[0-9]{1,2}-[0-9]{1,2}-(?:19|20)[0-9]{2}",
        r"|[0-9]{1,2}-[a-z]{3,9}-(?:[0-9]{2}|[0-9]{4})",
        r"|[0-9]+-(?:digits?|characters?|letters?|hours?|minutes?|days?|months?|years?|steps?)",
        r"|[a-z]+-[a-z]+",
        r"|x+-?[0-9]{2,4}",
        r"|1password|win(?:7|8|10|11)|(?:iphone|pixel|galaxy)[0-9]{1,2}",
        r"|(?:office|microsoft)365)$",
    ))
    .expect("invariant: the pattern of other things is valid")
});

static LINK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:https?://|www\.)\S+|\S+@\S+\.\S+|\b[a-z0-9-]+(?:\.[a-z0-9-]+)+(?:/\S*)?")
        .expect("invariant: the link pattern is valid")
});

fn links(text: &str) -> Vec<Range<usize>> {
    LINK.find_iter(text)
        .map(|link| link.range())
        .filter(|link| text[link.clone()].contains(|c: char| c.is_ascii_alphabetic()))
        .filter(|link| !opens_a_sentence(&text[link.clone()]))
        .collect()
}

pub(crate) fn find(text: &str) -> Vec<Value> {
    let links = links(text);
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(token) = TOKEN.find_at(text, from) {
        if found.len() == MOST {
            break;
        }
        let token = glued(token.as_str())
            .and_then(|end| NUMBER.find_at(&text[..token.start() + end], token.start()))
            .or_else(|| {
                NUMBER.find_at(
                    &text[..token.end()],
                    token.start() + prefix(token.as_str())?,
                )
            })
            .unwrap_or(token);
        let single = token.as_str().contains(char::is_whitespace)
            && token
                .as_str()
                .split_whitespace()
                .all(|part| part.len() == 1);
        let candidate = whole(text, token.range())
            .then(|| read(text, token.range(), single))
            .flatten()
            .filter(|candidate| {
                !links
                    .iter()
                    .any(|link| link.start < candidate.at.end && candidate.at.start < link.end)
            });
        from = if candidate.is_none() && token.as_str().contains(char::is_whitespace) {
            token.start()
                + token
                    .as_str()
                    .find(char::is_whitespace)
                    .unwrap_or(token.len())
        } else {
            token.end()
        };
        found.extend(candidate);
    }
    found
}

fn opens_a_sentence(link: &str) -> bool {
    let Some((before, after)) = link.split_once('.') else {
        return false;
    };
    let mut letters = after.chars();
    !before.contains('/')
        && letters.next().is_some_and(|c| c.is_ascii_uppercase())
        && letters.all(|c| c.is_ascii_lowercase())
}

fn glued(token: &str) -> Option<usize> {
    let end = token.find(|c: char| !c.is_ascii_digit())?;
    let mut rest = token[end..].chars();
    let word = rest.next()?.is_ascii_uppercase() && rest.next()?.is_ascii_lowercase();
    (word && (SHORTEST..=8).contains(&end) && rest.all(|c| c.is_ascii_lowercase())).then_some(end)
}

fn prefix(token: &str) -> Option<usize> {
    let (word, number) = token.split_once('-')?;
    let joined = JOINED_BEFORE.contains(&word)
        && number.len() >= SHORTEST
        && number.bytes().all(|b| b.is_ascii_digit());
    joined.then_some(word.len() + 1)
}

fn whole(text: &str, at: Range<usize>) -> bool {
    let joined = |c: char| (c.is_alphanumeric() && !is_unspaced(c)) || c == '_';
    let after = &text[at.end..];
    !text[..at.start].ends_with(joined)
        && (!after.starts_with(joined)
            || after.starts_with(|c: char| c.is_ascii_uppercase())
                && text[at].bytes().all(|byte| byte.is_ascii_digit()))
}

fn read(text: &str, at: Range<usize>, spread: bool) -> Option<Value> {
    let shown = &text[at.clone()];
    let code: String = shown.chars().filter(|c| !c.is_whitespace()).collect();
    let plain: String = code.chars().filter(|c| *c != '-').collect();
    if spread
        && !plain.contains(|c: char| c.is_ascii_digit())
        && !plain.chars().all(|c| c.is_ascii_uppercase())
    {
        return None;
    }
    let shape = shape(&code, &plain);
    let shortest = if shape == "digits" {
        SHORTEST_NUMBER
    } else {
        SHORTEST
    };
    if !(shortest..=LONGEST).contains(&plain.len()) {
        return None;
    }
    if NEVER.is_match(&code) && !plain.bytes().all(|b| b.is_ascii_uppercase()) {
        return None;
    }
    if shape == "lower" && !placed(text, &at) && crate::pairs::wordlike(&code) >= -2 {
        return None;
    }
    Some(Value {
        at,
        value: code,
        shape,
        spread,
    })
}

fn shape(code: &str, plain: &str) -> &'static str {
    let digits = plain.bytes().filter(u8::is_ascii_digit).count();
    let upper = plain.bytes().any(|b| b.is_ascii_uppercase());
    let lower = plain.bytes().any(|b| b.is_ascii_lowercase());
    if digits == plain.len() {
        "digits"
    } else if digits > 0 {
        "mixed"
    } else if code.contains('-') && lower {
        "words"
    } else if upper && !lower {
        "upper"
    } else if lower && !upper || plain[1..].bytes().all(|b| b.is_ascii_lowercase()) {
        "lower"
    } else {
        "letters"
    }
}

fn placed(text: &str, at: &Range<usize>) -> bool {
    let before = text[..at.start].trim_end_matches([' ', '\t', '"', '\'', '“', '‘', '*']);
    let after = text[at.end..].trim_start_matches([' ', '\t', '\r', '"', '\'', '”', '’', '*', '.']);
    let opens = before.is_empty() || before.ends_with('\n');
    let closes = after.is_empty() || after.starts_with('\n');
    let named = before.ends_with(':') || before.ends_with(" is");
    (opens || named) && closes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(text: &str) -> Vec<String> {
        find(text)
            .into_iter()
            .map(|candidate| candidate.value)
            .collect()
    }

    #[test]
    fn every_kind_of_code_is_a_candidate() {
        for (text, expected) in [
            ("Your code is 157392.", "157392"),
            ("Use 157 392 to sign in", "157392"),
            ("1 5 7 3 9 2", "157392"),
            ("1\n5\n7\n3\n9\n2\n", "157392"),
            ("G-123456 is your code", "G-123456"),
            ("Access code: GSOW", "GSOW"),
            ("Your code\nqcltu\nEnter it", "qcltu"),
            ("Enter aB39kd to continue", "aB39kd"),
            ("Your one-time code:086254Please keep it", "086254"),
            ("Your code is 297", "297"),
            ("Ikhodi ngu-326203", "326203"),
            ("Your code is abc-482913", "abc-482913"),
            (
                "Login code is drane-iorpa-glaes-aloa",
                "drane-iorpa-glaes-aloa",
            ),
        ] {
            assert!(
                codes(text).iter().any(|code| code == expected),
                "{text}: {:?}",
                codes(text)
            );
        }
    }

    #[test]
    fn links_addresses_and_ordinary_words_are_not_candidates() {
        assert_eq!(
            codes("See https://shop.example/a1b2c3d4 or mail x1y2z3@shop.example"),
            Vec::<String>::new()
        );
        assert_eq!(
            codes("Please sign in to continue reading"),
            Vec::<String>::new()
        );
        assert_eq!(codes("Ваш код"), Vec::<String>::new());
        for text in [
            "Reply before 2025-01-08",
            "Due 08-Aug-2026",
            "Turn on two-factor sign-in",
            "Enter the 6-digit number",
            "Card XXXX-4563",
        ] {
            assert_eq!(codes(text), Vec::<String>::new(), "{text}");
        }
        assert_eq!(codes("ASL-PSL"), ["ASL-PSL"]);
    }
}
