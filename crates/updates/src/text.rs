//! Text helpers: clipping, the first informative line of a body, and the
//! one link worth opening.

use once_cell::sync::Lazy;
use regex::Regex;

/// At most `max` characters, whitespace collapsed, with an ellipsis when
/// cut.
pub fn clip(value: &str, max: usize) -> String {
    let collapsed = value.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= max {
        return collapsed;
    }
    let cut: String = collapsed.chars().take(max.saturating_sub(1)).collect();
    format!("{}…", cut.trim_end())
}

/// Lines that say nothing about the update itself: greetings, view in
/// browser, unsubscribe and legal footers, sign-offs.
static GREETING_HEAD: Lazy<Regex> =
    Lazy::new(|| crate::bounded_regex(r"(?i)^(?:hi|hello|hey|dear|greetings)\b"));
static SIGNOFF_HEAD: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(r"(?i)^(?:thanks|thank\s+you|cheers|regards|best|sincerely)\b")
});
static BOILERPLATE_PHRASE: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?ix)\b(?:
            (?:view|read|open)\s+(?:this|it|the\s+email|in\s+(?:your\s+)?(?:web\s+)?browser|online)
          | unsubscribe
          | (?:manage|update)\s+(?:your\s+)?(?:email\s+)?(?:preferences|notification\s+settings|settings)
          | (?:do\s+not|don'?t|please\s+do\s+not)\s+reply
          | this\s+(?:is\s+an?\s+)?(?:automated|automatic)
          | having\s+trouble\s+(?:viewing|reading)
          | privacy\s+policy|terms\s+of\s+(?:service|use)|all\s+rights\s+reserved
        )\b",
    )
});

fn is_bare_http_url(line: &str) -> bool {
    let has_scheme = line
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("http://"))
        || line
            .get(..8)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("https://"));
    has_scheme && !line.chars().any(char::is_whitespace)
}

fn is_team_signoff(line: &str) -> bool {
    let rest = line.strip_suffix(['.', '!']).unwrap_or(line);
    let bytes = rest.as_bytes();
    if bytes.len() < 10
        || !bytes[..3].eq_ignore_ascii_case(b"the")
        || !bytes[bytes.len() - 4..].eq_ignore_ascii_case(b"team")
    {
        return false;
    }
    let inner = &rest[3..rest.len() - 4];
    let (Some(first_ws), Some(last_ws)) = (inner.chars().next(), inner.chars().next_back()) else {
        return false;
    };
    if !first_ws.is_whitespace()
        || !last_ws.is_whitespace()
        || first_ws.len_utf8() + last_ws.len_utf8() >= inner.len()
    {
        return false;
    }
    let mid = &inner[first_ws.len_utf8()..inner.len() - last_ws.len_utf8()];
    let trimmed = mid.trim();
    if trimmed.is_empty() {
        return mid.contains(' ');
    }
    trimmed.len() <= 30
        && trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b' ' | b'.' | b'&' | b'-'))
}

fn is_boilerplate(line: &str) -> bool {
    if !line.chars().any(char::is_alphanumeric) || is_bare_http_url(line) || is_team_signoff(line) {
        return true;
    }
    if let Some(found) = GREETING_HEAD.find(line) {
        let rest = &line[found.end()..];
        let body = rest.strip_suffix([',', '!', ':']).unwrap_or(rest);
        if body.chars().count() <= 40 && !body.contains(['.', '!', '?']) {
            return true;
        }
    }
    if let Some(found) = SIGNOFF_HEAD.find(line) {
        let rest = &line[found.end()..];
        let body = rest.strip_suffix([',', '.', '!']).unwrap_or(rest);
        if body.chars().count() <= 30 && !body.contains('.') {
            return true;
        }
    }
    BOILERPLATE_PHRASE.is_match(line)
}

/// The first line of `body` that says something: not a greeting, footer,
/// bare link or a fragment of fewer than three words. Clipped to `max`
/// characters.
pub fn first_informative_line(body: &str, max: usize) -> Option<String> {
    body.lines()
        .map(str::trim)
        .map(|line| line.trim_start_matches(['>', '*', '-', '#', '|']).trim())
        .filter(|line| !line.is_empty())
        .take(40)
        .find(|line| line.split_whitespace().count() >= 3 && !is_boilerplate(line))
        .map(|line| clip(line, max))
}

static URL: Lazy<Regex> = Lazy::new(|| crate::bounded_regex(r#"https?://[^\s<>"')\]]+"#));

static LINK_CUE: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)\b(view|open|see|track|details|review|check|read|status|report|dashboard|order|build|run|incident|activity)\b",
    )
});

/// Links that are never the update: unsubscribing, settings, legal and
/// help pages, images and tracking pixels.
static LINK_NOISE: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)(unsubscribe|preferences|opt-?out|privacy|terms|/help\b|support\.|/settings|\.(png|jpe?g|gif|svg)(\?|$)|/pixel|/open\?|/o/|mailto:)",
    )
});

/// The one link a source line opens: the first in the body on a line that
/// names what it opens ("View order", "Open build"), else the first link
/// that isn't noise. Never a pay link: the caller drops links on money
/// lines.
pub fn pick_link(body: &str) -> Option<String> {
    let mut fallback: Option<String> = None;
    let mut previous = "";
    for line in body.lines().take(200) {
        for found in URL.find_iter(line) {
            let url = found.as_str().trim_end_matches(['.', ',', ';', ':']);
            if LINK_NOISE.is_match(url) {
                continue;
            }
            if LINK_CUE.is_match(&line[..found.start()]) || LINK_CUE.is_match(previous) {
                return Some(url.to_string());
            }
            fallback.get_or_insert_with(|| url.to_string());
        }
        if !line.trim().is_empty() {
            previous = line;
        }
    }
    fallback
}

pub fn link_domain(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1;
    let host = rest
        .split(['/', '?', '#'])
        .next()?
        .rsplit('@')
        .next()?
        .split(':')
        .next()?;
    registrable_domain(host)
}

/// The registrable domain of a host ("github.com" for "www.github.com"),
/// lowercased; the host itself when the public suffix list doesn't know it.
pub(crate) fn registrable_domain(host: &str) -> Option<String> {
    let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    Some(psl::domain_str(&host).map_or_else(|| host.clone(), str::to_string))
}

pub(crate) fn capitalise(value: &str) -> String {
    let mut chars = value.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_link_named_by_its_line_and_skips_noise() {
        let body = "Logo https://cdn.example.com/logo.png\n\
                    Manage preferences https://example.com/preferences\n\
                    https://example.com/about\n\
                    View order\nhttps://shop.example.com/orders/123\n";
        assert_eq!(
            pick_link(body).as_deref(),
            Some("https://shop.example.com/orders/123")
        );
        assert_eq!(
            pick_link("see https://ci.example.com/run/9.").as_deref(),
            Some("https://ci.example.com/run/9")
        );
        assert_eq!(
            pick_link("hello https://example.com/x").as_deref(),
            Some("https://example.com/x")
        );
        assert_eq!(pick_link("unsubscribe https://x.example/unsubscribe"), None);
        assert_eq!(
            link_domain("https://www.github.com:443/acme/api").as_deref(),
            Some("github.com")
        );
    }

    #[test]
    fn boilerplate_enforces_greeting_signoff_and_team_bounds() {
        assert!(is_boilerplate("Hi there, Alex!"));
        assert!(!is_boilerplate("Hi there!!"));
        assert!(is_boilerplate(&format!("Hello {}!", "a".repeat(39))));
        assert!(!is_boilerplate(&format!("Hello {}!", "a".repeat(40))));
        assert!(is_boilerplate("Thanks so much, Alice."));
        assert!(!is_boilerplate("Thanks, Dr. Alice."));
        assert!(is_boilerplate("The Acme & Co. Team!"));
        assert!(!is_boilerplate(&format!("The {} Team!", "a".repeat(31))));
        assert!(is_boilerplate("https://example.com/path"));
        assert!(is_boilerplate("--- *** ---"));
        assert!(!is_boilerplate("Your build passed on main branch"));
    }
}
