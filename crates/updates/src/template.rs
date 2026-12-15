//! Which kind of update a message is, from its subject alone: the subject
//! with numbers, ids, dates, times, quoted strings, addresses and links
//! masked. Two weekly summaries from Strava share a template; a weekly
//! summary and a new-follower note don't. No model.

use once_cell::sync::Lazy;
use regex::Regex;

static PREFIX: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(r"(?i)^\s*(?:(?:re|fwd?|aw|sv|notification|alert|reminder)\s*:\s*)+")
});

fn strip_leading_tag(text: &str) -> &str {
    let trimmed = text.trim_start();
    let Some(rest) = trimmed.strip_prefix('[') else {
        return text;
    };
    let Some(close) = rest.find(']') else {
        return text;
    };
    let count = rest[..close].chars().count();
    if (1..=60).contains(&count) {
        rest[close + 1..].trim_start()
    } else {
        text
    }
}

fn mask_quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    while cursor < text.len() {
        let rest = &text[cursor..];
        let Some(ch) = rest.chars().next() else {
            break;
        };
        let close_char = match ch {
            '"' => Some('"'),
            '“' => Some('”'),
            '‘' => Some('’'),
            _ => None,
        };
        if let Some(close_char) = close_char {
            let after_open = cursor + ch.len_utf8();
            if let Some(rel_close) = text[after_open..].find(close_char) {
                let inner = &text[after_open..after_open + rel_close];
                if (1..=80).contains(&inner.chars().count()) {
                    out.push_str("<q>");
                    cursor = after_open + rel_close + close_char.len_utf8();
                    continue;
                }
            }
        }
        out.push(ch);
        cursor += ch.len_utf8();
    }
    out
}

/// The subject a person would read: prefixes and leading tags gone, a
/// brand prefix ("Strava: ") or suffix (" - Strava", " | Vercel") naming
/// the source dropped, whitespace collapsed.
pub fn clean_subject(subject: &str, source_name: &str) -> String {
    let mut text = PREFIX.replace(subject, "").to_string();
    loop {
        let stripped = strip_leading_tag(&text);
        let stripped = PREFIX.replace(stripped, "").to_string();
        if stripped == text {
            break;
        }
        text = stripped;
    }
    let brand = source_name
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_lowercase();
    if !brand.is_empty() {
        let lower = text.to_lowercase();
        if let Some(rest) = lower.strip_prefix(&brand) {
            if let Some(after) = rest.strip_prefix(':').or_else(|| rest.strip_prefix(" -")) {
                let start = text.len() - after.len();
                if lower.len() == text.len() && text.is_char_boundary(start) {
                    text = text[start..].to_string();
                }
            }
        }
        let lower = text.to_lowercase();
        for separator in [" - ", " | ", " · ", " — "] {
            let suffix = format!("{separator}{brand}");
            if lower.ends_with(&suffix) && lower.len() == text.len() && text.len() > suffix.len() {
                let keep = text.len() - suffix.len();
                if text.is_char_boundary(keep) {
                    text.truncate(keep);
                }
                break;
            }
        }
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

static MASKS_BEFORE_QUOTES: Lazy<Vec<(Regex, &'static str)>> = Lazy::new(|| {
    vec![
        (crate::bounded_regex(r"https?://\S+"), "<url>"),
        (
            crate::bounded_regex(r"[\w.+-]+@[\w-]+(?:\.[\w-]+)+"),
            "<email>",
        ),
    ]
});

static MASKS_AFTER_QUOTES: Lazy<Vec<(Regex, &'static str)>> = Lazy::new(|| {
    let month = r"(?:jan(?:uary)?|feb(?:ruary)?|mar(?:ch)?|apr(?:il)?|may|june?|july?|aug(?:ust)?|sep(?:t(?:ember)?)?|oct(?:ober)?|nov(?:ember)?|dec(?:ember)?)";
    let rules: Vec<(String, &'static str)> = vec![
        (
            r"\b[0-9]{4}-[0-9]{2}-[0-9]{2}(?:[t ][0-9]{2}:[0-9]{2}(?::[0-9]{2})?z?)?\b".into(),
            "<date>",
        ),
        (
            r"\b[0-9]{1,2}/[0-9]{1,2}(?:/[0-9]{2,4})?\b|\b[0-9]{1,2}\.[0-9]{1,2}\.[0-9]{2,4}\b"
                .into(),
            "<date>",
        ),
        (
            format!(
                r"\b(?:[0-9]{{1,2}}(?:st|nd|rd|th)?\s+(?:of\s+)?{month}|{month}\.?\s+[0-9]{{1,2}}(?:st|nd|rd|th)?)(?:,?\s+[0-9]{{4}})?\b"
            ),
            "<date>",
        ),
        (format!(r"\b{month}\b(?:\s+[0-9]{{4}})?"), "<date>"),
        (
            r"\b(?:mon|tue|wed|thu|fri|sat|sun)(?:day|sday|nesday|rsday|urday)?\b".into(),
            "<day>",
        ),
        (
            r"\b[0-9]{1,2}:[0-9]{2}(?::[0-9]{2})?\s*(?:[ap]\.?m\.?)?\b".into(),
            "<time>",
        ),
        (r"\b[0-9]{1,2}\s*[ap]\.?m\.?\b".into(), "<time>"),
        (r"#\s?[\w-]*[0-9][\w-]*".into(), "<id>"),
        (r"\b(?:[a-z]+[0-9]|[0-9]+[a-z])[a-z0-9-]*\b".into(), "<id>"),
        (r"\b[0-9]{5,}\b".into(), "<id>"),
        (r"[-+]?[£$€¥₹]\s?[0-9][0-9,]*(?:\.[0-9]+)?".into(), "<n>"),
        (r"[-+]?\b[0-9][0-9,]*(?:\.[0-9]+)?\b".into(), "<n>"),
    ];
    rules
        .into_iter()
        .map(|(pattern, mask)| (crate::bounded_regex(&pattern), mask))
        .collect()
});

/// The subject with everything that varies between two messages of the
/// same kind masked, lowercased: `"your week: <n> runs, <n> km"`.
pub fn template_key(subject: &str) -> String {
    let mut text = PREFIX.replace(subject, "").to_string();
    loop {
        let stripped = strip_leading_tag(&text);
        let stripped = PREFIX.replace(stripped, "").to_string();
        if stripped == text {
            break;
        }
        text = stripped;
    }
    let mut text = text.to_lowercase();
    for (pattern, mask) in MASKS_BEFORE_QUOTES.iter() {
        text = pattern.replace_all(&text, *mask).into_owned();
    }
    text = mask_quoted(&text);
    for (pattern, mask) in MASKS_AFTER_QUOTES.iter() {
        text = pattern.replace_all(&text, *mask).into_owned();
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_kind_merges_across_numbers_ids_and_dates() {
        let merge = [
            ("Your week: 3 runs, 21.3 km", "Your week: 5 runs, 40.1 km"),
            (
                "[acme/api] Run failed: CI - main (a1b2c3d)",
                "[acme/api] Run failed: CI - main (9f8e7d6)",
            ),
            (
                "Your order #112-3345 has shipped",
                "Your order #987-0001 has shipped",
            ),
            (
                "Payout of R 4,210.00 scheduled for 12 Oct",
                "Payout of R 980.50 scheduled for October 3, 2026",
            ),
            (
                "Weekly report: 1,204 visitors",
                "Weekly report: 998 visitors",
            ),
            (
                "Your verification code is 482913",
                "Your verification code is 100293",
            ),
            (
                "New sign-in from Chrome on Windows at 06:12",
                "New sign-in from Chrome on Windows at 11:40pm",
            ),
            (
                "Statement for \"Main account\" ready Monday",
                "Statement for \"Savings\" ready Friday",
            ),
            (
                "Invoice INV-2026-0042 for alice@example.com",
                "Invoice INV-2026-0043 for bob@example.com",
            ),
        ];
        for (a, b) in merge {
            assert_eq!(template_key(a), template_key(b), "{a} vs {b}");
        }
    }

    #[test]
    fn different_kinds_split() {
        let split = [
            ("Your week: 3 runs, 21.3 km", "New follower on Strava"),
            (
                "[acme/api] Run failed: CI - main",
                "[acme/api] Run succeeded: CI - main",
            ),
            ("Your order has shipped", "Your order was delivered"),
            ("Deployment succeeded", "Deployment failed"),
        ];
        for (a, b) in split {
            assert_ne!(template_key(a), template_key(b), "{a} vs {b}");
        }
        assert_eq!(
            template_key("Your week: 3 runs, 21.3 km"),
            "your week: <n> runs, <n> km"
        );
    }

    #[test]
    fn quote_and_tag_masks_enforce_length_caps() {
        let within_tag = format!("[{}] Deploy ready", "a".repeat(60));
        assert_eq!(clean_subject(&within_tag, ""), "Deploy ready");
        let over_tag = format!("[{}] Deploy ready", "a".repeat(61));
        assert_eq!(clean_subject(&over_tag, ""), over_tag);

        let exact_quote = format!("Read “{}” now", "a".repeat(80));
        assert_eq!(template_key(&exact_quote), "read <q> now");
        let over_quote = format!("Read “{}” now", "a".repeat(81));
        assert_eq!(template_key(&over_quote), over_quote.to_lowercase());
        assert_eq!(template_key("Note ‘short’ done"), "note <q> done");
    }
}
