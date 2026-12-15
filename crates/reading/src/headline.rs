//! The headline an issue is shown under: its subject with the newsletter's
//! own boilerplate removed ("\[AINews\]", "Issue #42 |", the source's name,
//! emoji). A cleaned headline that comes out too short falls back to the
//! subject, because a bad headline is worse than the subject.

use once_cell::sync::Lazy;
use regex::Regex;

fn regex(pattern: &str) -> Regex {
    regex::RegexBuilder::new(pattern)
        .dfa_size_limit(16 * 1024)
        .build()
        .expect("headline regex literals compile")
}

static LEADING_NUMBER: Lazy<Regex> = Lazy::new(|| {
    regex(
        r"(?i)^\s*(?:(?:issue|edition|no\.?|vol\.?|volume|week|episode|ep\.?|part)\s*#?\s*[0-9]+[\w.]*(?:\s*,\s*(?:issue|no\.?)\s*#?[0-9]+)?|#[0-9]+)\s*[:|\-–—·]\s*",
    )
});
static LEADING_ROUNDUP_DIRECT: Lazy<Regex> = Lazy::new(|| {
    regex(
        r"(?i)^\s*(?:new (?:post|essay|article|episode|issue|video)|now live|just published)\s*[:|\-–—]\s+",
    )
});
static ROUNDUP_IN_HEAD: Lazy<Regex> =
    Lazy::new(|| regex(r"(?i)^\s*(?:this week|today|this month) in "));
static ROUNDUP_SEP: Lazy<Regex> = Lazy::new(|| regex(r"^\s*[:|\-–—]\s+"));

fn strip_leading_tag(text: &str) -> &str {
    let trimmed = text.trim_start();
    let Some(rest) = trimmed
        .strip_prefix('[')
        .or_else(|| trimmed.strip_prefix('('))
    else {
        return text;
    };
    let Some(close) = rest.find([']', ')']) else {
        return text;
    };
    if !(1..=40).contains(&rest[..close].chars().count()) {
        return text;
    }
    let after = rest[close + 1..].trim_start();
    let after = after
        .strip_prefix([':', '|', '-', '–', '·'])
        .unwrap_or(after);
    after.trim_start()
}

fn strip_leading_roundup(text: &str) -> &str {
    if let Some(found) = LEADING_ROUNDUP_DIRECT.find(text) {
        return &text[found.end()..];
    }
    if let Some(head) = ROUNDUP_IN_HEAD.find(text) {
        let rest = &text[head.end()..];
        let mut pos = 0;
        let mut best_end = None;
        for step in 0..=30 {
            if step >= 1 {
                if let Some(sep) = ROUNDUP_SEP.find(&rest[pos..]) {
                    best_end = Some(head.end() + pos + sep.end());
                }
            }
            if step == 30 {
                break;
            }
            let Some(ch) = rest[pos..].chars().next() else {
                break;
            };
            if matches!(ch, ':' | '|' | '-' | '–' | '—') {
                break;
            }
            pos += ch.len_utf8();
        }
        if let Some(end) = best_end {
            return &text[end..];
        }
    }
    text
}

fn is_emoji(c: char) -> bool {
    matches!(
        c as u32,
        0x1F000..=0x1FAFF | 0x2600..=0x27BF | 0x2B00..=0x2BFF | 0xFE0F | 0x200D | 0x20E3
    )
}

fn trim_decoration(text: &str) -> &str {
    text.trim_matches(|c: char| {
        c.is_whitespace() || is_emoji(c) || matches!(c, '|' | '-' | '–' | '—' | '·' | ':')
    })
}

fn collapse_spaces(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The headline for an issue with `subject` from `source` (the
/// publication's name, when known).
pub fn clean_headline(subject: &str, source: Option<&str>) -> String {
    let original = collapse_spaces(subject);
    let mut text = original.clone();
    for _ in 0..3 {
        let before = text.clone();
        text = strip_leading_tag(&text).to_string();
        text = LEADING_NUMBER.replace(&text, "").into_owned();
        text = strip_leading_roundup(&text).to_string();
        if let Some(source) = source.map(str::trim).filter(|s| s.len() >= 3) {
            text = strip_source(&text, source);
        }
        text = trim_decoration(&text).to_string();
        if text == before {
            break;
        }
    }
    let text = collapse_spaces(&text);
    let text = if text == original {
        text
    } else {
        capitalize_first(&text)
    };
    if text.chars().filter(|c| c.is_alphanumeric()).count() < 4 {
        let fallback = collapse_spaces(trim_decoration(&original));
        return if fallback.is_empty() {
            original
        } else {
            fallback
        };
    }
    text
}

pub(crate) fn capitalize_first(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// "Platform Weekly: Shipping a sync engine" and "Shipping a sync engine |
/// Platform Weekly" both lose the source's name.
fn strip_source(text: &str, source: &str) -> String {
    let lower = text.to_lowercase();
    let wanted = source.to_lowercase();
    if lower.starts_with(&wanted) {
        let rest = &text[wanted.len()..];
        let next = rest.trim_start();
        if next.starts_with([':', '|', '-', '–', '—', '·']) || LEADING_NUMBER.is_match(next) {
            return rest.to_string();
        }
    }
    if lower.ends_with(&wanted) {
        let head = &text[..text.len() - wanted.len()];
        if head.trim_end().ends_with(['|', '-', '–', '—', '·', ':']) {
            return head.to_string();
        }
    }
    text.to_string()
}

#[cfg(test)]
mod tests {
    use super::clean_headline;

    #[test]
    fn newsletter_boilerplate_comes_off_the_subject() {
        let cases = [
            (
                "[AINews] Reflection ships an open model",
                None,
                "Reflection ships an open model",
            ),
            (
                "Issue #42 | The quiet death of the three-pane layout",
                None,
                "The quiet death of the three-pane layout",
            ),
            ("#563: SQLite 3.51 is out", None, "SQLite 3.51 is out"),
            (
                "Vol. 3, Issue 7 - Shipping a sync engine",
                None,
                "Shipping a sync engine",
            ),
            (
                "Platform Weekly: Shipping a sync engine in 2026",
                Some("Platform Weekly"),
                "Shipping a sync engine in 2026",
            ),
            (
                "Shipping a sync engine in 2026 | Platform Weekly",
                Some("Platform Weekly"),
                "Shipping a sync engine in 2026",
            ),
            (
                "🚀 Local-first mail is having a moment 🎉",
                None,
                "Local-first mail is having a moment",
            ),
            (
                "This week in Rust: async closures land",
                None,
                "Async closures land",
            ),
            (
                "New post: Shipping a sync engine in 2026",
                None,
                "Shipping a sync engine in 2026",
            ),
            (
                "Local-first Links #41: six things worth your time",
                Some("Local-first Links"),
                "Six things worth your time",
            ),
        ];
        for (subject, source, want) in cases {
            assert_eq!(clean_headline(subject, source), want, "{subject}");
        }
    }

    #[test]
    fn tag_and_roundup_enforce_length_caps() {
        let within_tag = format!("[{}] Shipping a sync engine", "a".repeat(40));
        assert_eq!(clean_headline(&within_tag, None), "Shipping a sync engine");
        let over_tag = format!("[{}] Shipping a sync engine", "a".repeat(41));
        assert_eq!(clean_headline(&over_tag, None), over_tag);

        let within_roundup = format!("This week in {}: async closures land", "a".repeat(30));
        assert_eq!(clean_headline(&within_roundup, None), "Async closures land");
        let over_roundup = format!("This week in {}: async closures land", "a".repeat(31));
        assert_eq!(clean_headline(&over_roundup, None), over_roundup);
    }
}
