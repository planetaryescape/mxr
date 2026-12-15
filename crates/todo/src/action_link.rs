//! The one link a to-do is about, picked so the email can be opened with
//! it highlighted.
//!
//! A to-do never opens the link itself. A pay link is the classic phishing
//! payload, and two review rounds found ways around every gate tried
//! (forged authentication headers, primed sender history, subdomains,
//! lookalikes, redirects), so the row's action opens the email in mxr and
//! points at the link there. The one-click link is deferred until a design
//! survives review: docs/issues/one-click-pay-link.md.

use crate::text::floor_char_boundary;
use crate::TodoKind;
use once_cell::sync::Lazy;
use regex::Regex;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkCandidate {
    pub url: String,
    pub anchor: String,
    pub host: String,
}

/// The registrable domain ("camden.gov.uk" for "www.camden.gov.uk"),
/// lowercased. Falls back to the host itself when the public suffix list
/// doesn't know it (an internal or test host).
pub fn registrable_domain(host: &str) -> Option<String> {
    let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    Some(psl::domain_str(&host).map_or_else(|| host.clone(), str::to_string))
}

pub fn email_domain(email: &str) -> Option<String> {
    registrable_domain(email.rsplit_once('@')?.1)
}

static BARE_URL: Lazy<Regex> = Lazy::new(|| crate::bounded_regex(r#"https?://[^\s<>"')\]]+"#));

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn find_ascii_ci(haystack: &str, needle: &[u8]) -> Option<usize> {
    let bytes = haystack.as_bytes();
    if needle.is_empty() || bytes.len() < needle.len() {
        return None;
    }
    bytes
        .windows(needle.len())
        .position(|window| window.eq_ignore_ascii_case(needle))
}

fn extract_href(attrs: &str) -> Option<&str> {
    let mut offset = 0;
    while let Some(rel) = find_ascii_ci(&attrs[offset..], b"href") {
        let start = offset + rel;
        let end = start + 4;
        let left_ok = attrs[..start]
            .chars()
            .next_back()
            .is_none_or(|ch| !is_word_char(ch));
        let right_ok = attrs[end..]
            .chars()
            .next()
            .is_none_or(|ch| !is_word_char(ch));
        if left_ok && right_ok {
            let rest = attrs[end..].trim_start();
            if let Some(after_eq) = rest.strip_prefix('=') {
                let after_eq = after_eq.trim_start();
                if let Some(after_quote) = after_eq
                    .strip_prefix('"')
                    .or_else(|| after_eq.strip_prefix('\''))
                {
                    if let Some(close) = after_quote.find(['"', '\'']) {
                        if close > 0 {
                            return Some(&after_quote[..close]);
                        }
                    }
                }
            }
        }
        offset = start + 1;
    }
    None
}

fn strip_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(open) = rest.find('<') {
        out.push_str(&rest[..open]);
        let after_open = &rest[open + 1..];
        if let Some(close) = after_open.find('>') {
            out.push(' ');
            rest = &after_open[close + 1..];
        } else {
            out.push_str(&rest[open..]);
            return out;
        }
    }
    out.push_str(rest);
    out
}

fn iter_anchors(html: &str) -> impl Iterator<Item = (&str, &str)> {
    let mut cursor = 0;
    std::iter::from_fn(move || {
        while let Some(rel) = find_ascii_ci(&html[cursor..], b"<a") {
            let start = cursor + rel;
            let after_a = start + 2;
            let boundary_ok = html[after_a..]
                .chars()
                .next()
                .is_none_or(|ch| !is_word_char(ch));
            if !boundary_ok {
                cursor = after_a;
                continue;
            }
            let Some(rel_close_tag) = html[after_a..].find('>') else {
                cursor = html.len();
                return None;
            };
            let open_end = after_a + rel_close_tag;
            let attrs = &html[after_a..open_end];
            let Some(href) = extract_href(attrs) else {
                cursor = open_end + 1;
                continue;
            };
            let inner_start = open_end + 1;
            let Some(rel_end_a) = find_ascii_ci(&html[inner_start..], b"</a>") else {
                cursor = html.len();
                return None;
            };
            let inner_end = inner_start + rel_end_a;
            cursor = inner_end + 4;
            return Some((href, &html[inner_start..inner_end]));
        }
        None
    })
}
static NOT_ACTION: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)unsubscribe|opt[\s-]?out|e?mail\s+preferences|privacy|terms|cookie|facebook\.|twitter\.|instagram\.|linkedin\.|youtube\.|tiktok\.|\bx\.com|apps\.apple\.com|play\.google\.com|view\s+(this\s+)?(email\s+)?in\s+(your\s+)?browser",
    )
});

fn verb_regex(kind: TodoKind) -> &'static Regex {
    static BILL: Lazy<Regex> = Lazy::new(|| {
        crate::bounded_regex(
            r"(?i)\b(pay(\s+(now|online|here|it|your\s+bill|(your\s+)?invoice|bill))?|make\s+a\s+payment|view\s+(and\s+pay\s+)?(your\s+)?(bill|invoice)|settle)\b",
        )
    });
    static FIX: Lazy<Regex> = Lazy::new(|| {
        crate::bounded_regex(
            r"(?i)\b(update|fix|retry|try\s+again|payment\s+(method|details)|billing|card\s+details)\b",
        )
    });
    static RENEW: Lazy<Regex> = Lazy::new(|| {
        crate::bounded_regex(
            r"(?i)\b(renew|renewal|get\s+(a\s+)?quote|review\s+your\s+(policy|renewal|plan|cover))\b",
        )
    });
    static VERIFY: Lazy<Regex> =
        Lazy::new(|| crate::bounded_regex(r"(?i)\b(verify|confirm|activate|validate)\b"));
    static SIGN: Lazy<Regex> = Lazy::new(|| {
        crate::bounded_regex(
            r"(?i)\b(sign|review\s+(and|&)\s+sign|review\s+document|view\s+document|docusign)\b",
        )
    });
    static RSVP: Lazy<Regex> = Lazy::new(|| {
        crate::bounded_regex(r"(?i)\b(rsvp|accept|respond|reply|register|attend|let\s+us\s+know)\b")
    });
    static OTHER: Lazy<Regex> =
        Lazy::new(|| crate::bounded_regex(r"(?i)\b(confirm|manage|view)\b"));
    match kind {
        TodoKind::Bill => &BILL,
        TodoKind::PaymentFailed => &FIX,
        TodoKind::Renewal | TodoKind::Document | TodoKind::Lease => &RENEW,
        TodoKind::Verify => &VERIFY,
        TodoKind::Sign => &SIGN,
        TodoKind::Rsvp => &RSVP,
        TodoKind::Return | TodoKind::Promise | TodoKind::Other => &OTHER,
    }
}

const NEARBY: usize = 80;

/// The link whose words best match what the to-do asks, if any. Links in
/// the HTML win over bare URLs in the text, since their anchor text says
/// what they do.
pub fn pick_link(html: Option<&str>, text: &str, kind: TodoKind) -> Option<LinkCandidate> {
    let verb = verb_regex(kind);
    let mut best: Option<(u8, LinkCandidate)> = None;
    let mut consider = |score: u8, url: &str, anchor: String| {
        if score == 0 || NOT_ACTION.is_match(url) || NOT_ACTION.is_match(&anchor) {
            return;
        }
        let Some(host) = url::Url::parse(url)
            .ok()
            .filter(|parsed| matches!(parsed.scheme(), "https" | "http"))
            .and_then(|parsed| parsed.host_str().map(str::to_ascii_lowercase))
        else {
            return;
        };
        if best.as_ref().is_none_or(|(top, _)| score > *top) {
            best = Some((
                score,
                LinkCandidate {
                    url: url.to_string(),
                    anchor,
                    host,
                },
            ));
        }
    };
    if let Some(html) = html {
        for (raw_url, raw_inner) in iter_anchors(html) {
            let url = decode_entities(raw_url.trim());
            let anchor = strip_tags(raw_inner);
            let anchor = decode_entities(&anchor.split_whitespace().collect::<Vec<_>>().join(" "));
            let score = if verb.is_match(&anchor) {
                3
            } else {
                u8::from(verb.is_match(&url))
            };
            consider(score, &url, anchor);
        }
    }
    for found in BARE_URL.find_iter(text) {
        let from = floor_char_boundary(text, found.start().saturating_sub(NEARBY));
        let before = last_clause(&text[from..found.start()]);
        let score = if verb.is_match(&before) {
            2
        } else {
            u8::from(verb.is_match(found.as_str()))
        };
        consider(score, found.as_str(), before);
    }
    best.map(|(_, candidate)| candidate)
}

/// The words just before a bare URL, from the last sentence break: "Update
/// your payment details to keep listening".
fn last_clause(before: &str) -> String {
    let clause = before
        .rsplit(['.', '\n', '!', '?'])
        .find(|part| !part.trim().is_empty())
        .unwrap_or(before);
    clause.trim().trim_end_matches(':').trim().to_string()
}

fn decode_entities(value: &str) -> String {
    value
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ")
}

/// The action's words: "Open email to pay". The email opens with the
/// link highlighted; the link is never opened from the row.
pub fn action_label(kind: TodoKind) -> String {
    let verb = match kind {
        TodoKind::Bill => "pay",
        TodoKind::PaymentFailed => "update payment",
        TodoKind::Renewal | TodoKind::Document => "renew",
        TodoKind::Verify => "verify",
        TodoKind::Sign => "sign",
        TodoKind::Rsvp => "reply",
        TodoKind::Lease | TodoKind::Return | TodoKind::Promise | TodoKind::Other => "do it",
    };
    format!("Open email to {verb}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registrable_domains_follow_the_public_suffix_list() {
        assert_eq!(
            registrable_domain("www.camden.gov.uk").as_deref(),
            Some("camden.gov.uk")
        );
        assert_eq!(
            registrable_domain("mail.spotify.com").as_deref(),
            Some("spotify.com")
        );
        assert_eq!(
            email_domain("billing@email.octopus.energy").as_deref(),
            Some("octopus.energy")
        );
    }

    #[test]
    fn picks_the_link_whose_words_match_the_verb() {
        let html = r#"<p><a href="https://www.camden.gov.uk/help">Help</a>
            <a href="https://www.camden.gov.uk/pay?ref=1&amp;y=2"><b>Pay now</b></a>
            <a href="https://camden.gov.uk/unsubscribe">Pay less by unsubscribing</a></p>"#;
        let link = pick_link(Some(html), "", TodoKind::Bill).expect("link");
        assert_eq!(link.url, "https://www.camden.gov.uk/pay?ref=1&y=2");
        assert_eq!(link.anchor, "Pay now");
        assert_eq!(link.host, "www.camden.gov.uk");
    }

    #[test]
    fn anchor_scanner_handles_mixed_case_single_quotes_and_non_anchors() {
        let html = r#"<article><a name="top"><A class="btn" HREF = 'https://bill.example.com/pay'><span>Pay</span>\nNow</A></article>"#;
        let link = pick_link(Some(html), "", TodoKind::Bill).expect("link");
        assert_eq!(link.url, "https://bill.example.com/pay");
        assert_eq!(link.host, "bill.example.com");
    }
}
