use regex::{Regex, RegexBuilder};
use std::sync::LazyLock;

static SUBJECT_PREFIX_RE: LazyLock<Regex> = LazyLock::new(|| {
    RegexBuilder::new(
        r"(?i)^(?:(?:re|fwd?|fw)\s*:\s*)*(?:updated invitation(?: with note)?|invitation|canceled event|cancelled event|accepted|declined|tentative(?:ly accepted)?|new time proposed|reminder|confirmed|booking confirmed|reservation confirmed|appointment confirmed|appointment reminder|cancelled|canceled|rescheduled|awaiting approval|booking submitted)\s*[:\-–—]?\s*",
    )
    .dfa_size_limit(32 * 1024)
    .build()
    .unwrap_or_else(|_| unreachable!())
});

static VIDEO_URL_RE: LazyLock<Regex> = LazyLock::new(|| {
    RegexBuilder::new(
        r#"https?://(?:[a-z0-9-]+\.)?(?:zoom\.us/(?:j|w|my)/[^\s"'<>)]+|meet\.google\.com/[a-z0-9-]+|teams\.microsoft\.com/l/meetup-join/[^\s"'<>)]+|teams\.live\.com/meet/[^\s"'<>)]+|whereby\.com/[^\s"'<>)]+|webex\.com/[^\s"'<>)]+|app\.cal\.com/video/[^\s"'<>)]+)"#,
    )
    .case_insensitive(true)
    .dfa_size_limit(32 * 1024)
    .build()
    .unwrap_or_else(|_| unreachable!())
});

static REF_RE: LazyLock<Regex> = LazyLock::new(|| {
    RegexBuilder::new(
        r"(?i)\b(?:booking(?:\s+ref(?:erence)?)?|confirmation(?:\s+(?:code|number|ref))?|reservation(?:\s+(?:number|code|ref))?|pnr|reference(?:\s+(?:number|code))?|ticket(?:\s+(?:ref|number|code))?)\s*(?:is\s*)?[:#\-]\s*([A-Z0-9][A-Z0-9\-]{3,20})\b",
    )
    .dfa_size_limit(32 * 1024)
    .build()
    .unwrap_or_else(|_| unreachable!())
});

static LOCATION_LINE_RE: LazyLock<Regex> = LazyLock::new(|| {
    RegexBuilder::new(r"(?im)^(?:where|location|venue|address|place)\s*:\s*([^\r\n]{2,120})$")
        .dfa_size_limit(32 * 1024)
        .build()
        .unwrap_or_else(|_| unreachable!())
});

static WHEN_LINE_RE: LazyLock<Regex> = LazyLock::new(|| {
    RegexBuilder::new(r"(?im)^(?:when|date\s*(?:&|and)?\s*time|date|time|departure|check-?in)\s*:\s*([^\r\n]{4,120})$")
        .dfa_size_limit(32 * 1024)
        .build()
        .unwrap_or_else(|_| unreachable!())
});

static INLINE_DATETIME_RE: LazyLock<Regex> = LazyLock::new(|| {
    RegexBuilder::new(
        r"(?i)\b(?:(?:mon|tue|tues|wed|thu|thur|thurs|fri|sat|sun)(?:day)?,?\s+)?(?:\d{4}-\d{2}-\d{2}T\d{2}:\d{2}(?::\d{2})?(?:Z|[+-]\d{2}:?\d{2})?|\d{1,2}\s+(?:jan|feb|mar|apr|may|jun|jul|aug|sep|sept|oct|nov|dec)[a-z]*(?:\s+\d{4})?|(?:jan|feb|mar|apr|may|jun|jul|aug|sep|sept|oct|nov|dec)[a-z]*\s+\d{1,2}(?:st|nd|rd|th)?,?(?:\s+\d{4})?|\d{4}-\d{2}-\d{2})(?:\s*(?:at|@|,|\-|–)?\s*\d{1,2}(?::\d{2})?\s*(?:am|pm)?(?:\s*[\-–]\s*\d{1,2}(?::\d{2})?\s*(?:am|pm)?)?)?",
    )
    .dfa_size_limit(64 * 1024)
    .build()
    .unwrap_or_else(|_| unreachable!())
});

static TZ_RE: LazyLock<Regex> = LazyLock::new(|| {
    RegexBuilder::new(
        r"\b(UTC|GMT|BST|EST|EDT|CST|CDT|MST|MDT|PST|PDT|CET|CEST|SAST|IST|JST|AEST|AEDT|(?:Europe|America|Africa|Asia|Australia|Pacific)/[A-Za-z0-9_+-]+(?:/[A-Za-z0-9_+-]+)*)\b",
    )
    .dfa_size_limit(32 * 1024)
    .build()
    .unwrap_or_else(|_| unreachable!())
});

pub fn clean_title(subject: &str) -> Option<String> {
    let trimmed = subject.trim();
    if trimmed.is_empty() {
        return None;
    }
    let stripped = SUBJECT_PREFIX_RE.replace(trimmed, "");
    let cleaned = stripped
        .trim()
        .trim_matches(|c| c == '-' || c == ':' || c == '|')
        .trim();
    let final_title = if cleaned.is_empty() { trimmed } else { cleaned };
    Some(final_title.chars().take(120).collect())
}

pub fn extract_location_or_url(links: &[&str], text: &str) -> Option<String> {
    for link in links {
        if let Some(m) = VIDEO_URL_RE.find(link) {
            return Some(m.as_str().to_string());
        }
    }
    if let Some(m) = VIDEO_URL_RE.find(text) {
        return Some(m.as_str().to_string());
    }
    if let Some(cap) = LOCATION_LINE_RE.captures(text) {
        let loc = cap.get(1)?.as_str().trim();
        let low = loc.to_ascii_lowercase();
        if !matches!(
            low.as_str(),
            "zoom" | "google meet" | "online" | "phone" | "tbd"
        ) {
            return Some(loc.to_string());
        }
    }
    None
}

pub fn extract_confirmation_ref(text: &str) -> Option<String> {
    let cap = REF_RE.captures(text)?;
    let candidate = cap.get(1)?.as_str().trim();
    let low = candidate.to_ascii_lowercase();
    if matches!(
        low.as_str(),
        "number" | "code" | "email" | "confirm" | "confirmed" | "cancelled" | "canceled"
    ) {
        return None;
    }
    Some(candidate.to_string())
}

pub fn extract_when_and_tz(subject: &str, text: &str) -> (Option<String>, Option<String>) {
    let when = WHEN_LINE_RE
        .captures(text)
        .and_then(|c| c.get(1).map(|m| m.as_str().trim().to_string()))
        .or_else(|| {
            INLINE_DATETIME_RE
                .find(subject)
                .map(|m| m.as_str().trim().to_string())
        })
        .or_else(|| {
            INLINE_DATETIME_RE
                .find(text)
                .map(|m| m.as_str().trim().to_string())
        });
    let tz = when
        .as_deref()
        .and_then(|w| TZ_RE.find(w))
        .or_else(|| TZ_RE.find(subject))
        .or_else(|| TZ_RE.find(text))
        .map(|m| m.as_str().to_string());
    (when, tz)
}
