//! An explicit completion and its anaphoric proof delivery are one request.
use once_cell::sync::Lazy;
use regex::Regex;

const MAX_OBJECT_TAIL_CHARS: usize = 100;

static REQUIRED_TAIL_ANY: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)\s+(?:must|needs to|is required to)\s+be\s+(?:completed|finished|submitted)(?-u:\b)",
    )
});
static REQUIRED_HEAD: Lazy<Regex> =
    Lazy::new(|| crate::bounded_regex(r"(?i)(?-u:\b)(?:the|your|this|our|my)\s+"));
static REQUIRED_TAIL: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)^\s+(?:must|needs to|is required to)\s+be\s+(?P<verb>completed|finished|submitted)(?-u:\b)",
    )
});
static FOLLOWUP: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(r"(?i)^(?:please\s+)?(?:finish|complete|submit)\s+(?:it|this|that)\b")
});
static DELIVERY: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)^(?:send|provide|upload|return)\s+(?:(?:me|us)\s+)?(?:the|a|your|its)\s+(?:certificate|confirmation|proof|copy|results?)\b",
    )
});
static LINK: Lazy<Regex> = Lazy::new(|| crate::bounded_regex(r"(?i)\s+(?:and|then)\s+"));

fn is_object_char(ch: char) -> bool {
    ch.is_alphanumeric() || matches!(ch, ' ' | '\'' | '\u{2019}' | '-')
}

fn find_required(text: &str) -> Option<(&str, &str)> {
    if !REQUIRED_TAIL_ANY.is_match(text) {
        return None;
    }
    for head in REQUIRED_HEAD.find_iter(text) {
        let rest = &text[head.end()..];
        let Some(first) = rest.chars().next() else {
            continue;
        };
        if !first.is_alphanumeric() {
            continue;
        }
        let mut pos = first.len_utf8();
        for step in 0..=MAX_OBJECT_TAIL_CHARS {
            let tail = &rest[pos..];
            if tail.chars().next().is_some_and(char::is_whitespace) {
                if let Some(captures) = REQUIRED_TAIL.captures(tail) {
                    if let Some(verb) = captures.name("verb") {
                        return Some((&rest[..pos], verb.as_str()));
                    }
                }
            }
            if step == MAX_OBJECT_TAIL_CHARS {
                break;
            }
            let Some(ch) = tail.chars().next() else {
                break;
            };
            if !is_object_char(ch) {
                break;
            }
            pos += ch.len_utf8();
        }
    }
    None
}

pub(super) fn required(text: &str) -> bool {
    find_required(text).is_some()
}

pub(super) fn continues(before: &str, after: &str) -> bool {
    required(before) && FOLLOWUP.is_match(after.trim_start()) && !super::candidates::has_due(after)
}

pub(super) fn delivery_tail(before: &str, after: &str, link: &str) -> bool {
    let link = link.trim_start().to_ascii_lowercase();
    (link.starts_with("and ") || link.starts_with("then "))
        && required(before)
        && FOLLOWUP.is_match(
            before
                .rsplit(['.', '?', '!', ';', '\n'])
                .next()
                .unwrap_or_default()
                .trim(),
        )
        && DELIVERY.is_match(after.trim_start())
        && !super::candidates::has_due(after)
}

pub(super) fn includes_delivery(text: &str) -> bool {
    LINK.find_iter(text)
        .any(|link| delivery_tail(&text[..link.start()], &text[link.end()..], link.as_str()))
}

pub(super) fn title(text: &str) -> Option<String> {
    let (object, verb) = find_required(text)?;
    let verb = match verb.to_ascii_lowercase().as_str() {
        "submitted" => "Submit",
        "finished" => "Finish",
        _ => "Complete",
    };
    Some(format!("{verb} {object}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn required_enforces_object_length_cap_and_unicode_chars() {
        let exact = format!("Your {} must be submitted by Friday.", "a".repeat(101));
        assert_eq!(title(&exact), Some(format!("Submit {}", "a".repeat(101))));

        let over = format!("Your {} must be submitted by Friday.", "a".repeat(102));
        assert!(!required(&over));

        let unicode = "The café’s Q1-onboarding   needs to be completed soon.";
        assert_eq!(
            title(unicode).as_deref(),
            Some("Complete café’s Q1-onboarding")
        );

        let punctuated = "Your form, draft must be finished.";
        assert!(!required(punctuated));

        let single_char = "My X is required to be finished.";
        assert_eq!(title(single_char).as_deref(), Some("Finish X"));
    }
}
