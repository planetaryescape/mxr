use crate::cues::{self, CueCounts};
use crate::notices::billing_document;
use crate::words::{self, WordScores};
use mail_signs::{page_read, HtmlPage};
use regex::Regex;
use std::borrow::Cow;
use std::sync::LazyLock;

const OPENING_CHARS: usize = 1500;
const BRIEF_WORDS: usize = 60;
const FIELD_LINES: usize = 3;
const PAGE_LIMIT: usize = 8192;

/// What an email's body says. Reading it is the costly part of a judgment, so
/// build it once and keep it.
#[derive(Debug, Clone)]
pub struct Text {
    authored: String,
    pub(crate) forwards: bool,
    pub(crate) brief: bool,
    pub(crate) links: usize,
    pub(crate) reports: bool,
    pub(crate) billing: bool,
    pub(crate) informs: bool,
    pub(crate) total: bool,
    pub(crate) html_unsubscribe: bool,
    pub(crate) html_hidden: bool,
    pub(crate) html_template: bool,
    pub(crate) words: WordScores,
    pub(crate) opening: CueCounts,
    pub(crate) whole: CueCounts,
}

impl Text {
    /// No text: the state of an email whose body you do not have.
    pub const NONE: Self = Self {
        authored: String::new(),
        forwards: false,
        brief: false,
        links: 0,
        reports: false,
        billing: false,
        informs: false,
        total: false,
        html_unsubscribe: false,
        html_hidden: false,
        html_template: false,
        words: WordScores::NONE,
        opening: CueCounts::NONE,
        whole: CueCounts::NONE,
    };

    /// Reads a plain-text body. Quoted replies are left out.
    pub fn plain(body: &str) -> Self {
        Self::read(&without_quotes(body), body)
    }

    /// Reads an HTML body: the first 8 KB of the text that a reader sees, plus
    /// structural cues from the HTML markup. Hidden text is left out.
    pub fn html(page: &str) -> Self {
        let parsed = page_read(page, PAGE_LIMIT);
        Self::read_html(&without_quotes(&parsed.text), &parsed.text, &parsed)
    }

    /// Reads a body when you already know which part the sender wrote.
    /// `authored` is that part, and `body` is the text with quotes and all.
    pub fn read(authored: &str, body: &str) -> Self {
        Self::read_with_html(authored, body, None)
    }

    /// Reads a body alongside structural cues extracted by [`mail_signs::page_read`].
    pub fn read_html(authored: &str, body: &str, html: &HtmlPage) -> Self {
        Self::read_with_html(authored, body, Some(html))
    }

    fn read_with_html(authored_raw: &str, body_raw: &str, html: Option<&HtmlPage>) -> Self {
        let authored = authored_raw.to_lowercase();
        let body: Cow<'_, str> = if authored_raw == body_raw {
            Cow::Borrowed(&authored)
        } else {
            Cow::Owned(body_raw.to_lowercase())
        };
        let end = authored
            .char_indices()
            .nth(OPENING_CHARS)
            .map_or(authored.len(), |(at, _)| at);
        let (opening, whole) = cues::count_split(&authored, end);
        let text_links = body.matches("://").count();
        let html_links = html.map_or(0, |page| page.links);
        Self {
            words: words::in_body(&authored),
            opening,
            whole,
            forwards: [
                "forwarded message",
                "begin forwarded message",
                "weitergeleitete nachricht",
            ]
            .iter()
            .any(|marker| body.contains(marker)),
            brief: (1..=BRIEF_WORDS).contains(&authored.split_whitespace().count()),
            links: text_links.max(html_links),
            reports: authored.lines().filter(|line| names_a_field(line)).count() >= FIELD_LINES,
            billing: billing_document(&authored),
            informs: informs(&authored),
            total: has_total(&authored),
            html_unsubscribe: html.is_some_and(|page| page.has_unsubscribe_link),
            html_hidden: html.is_some_and(|page| page.has_hidden_text),
            html_template: html
                .is_some_and(|page| page.layout_tables >= 1 || page.tracking_pixels >= 1),
            authored,
        }
    }

    /// The part the sender wrote, in lower case.
    pub fn authored(&self) -> &str {
        &self.authored
    }

    /// Bytes this holds in memory, for a cache with a limit.
    pub fn size(&self) -> usize {
        size_of::<Self>() + self.authored.len()
    }

    pub(crate) fn is_blank(&self) -> bool {
        self.authored.trim().is_empty()
    }
}

static TOTAL_LABEL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\b(?:sub)?(?:total|amount|paid|balance|vat|price|summe|betrag|montant|importe|totaal|bedrag|bedrae|totale|importo|belopp)\b",
    )
    .expect("invariant: valid total label pattern")
});

fn starts_with_total_amount(s: &str) -> bool {
    let mut rest = s.strip_prefix('\n').unwrap_or(s);
    for _ in 0..4 {
        let Some(ch) = rest.chars().next() else {
            return false;
        };
        if !ch.is_whitespace() {
            break;
        }
        rest = &rest[ch.len_utf8()..];
    }
    let after = ["£", "$", "€", "¥", "usd", "gbp", "eur", "zar", "r"]
        .iter()
        .find_map(|prefix| rest.strip_prefix(prefix));
    let Some(mut after) = after else {
        return false;
    };
    if let Some(ch) = after.chars().next().filter(|c| c.is_whitespace()) {
        after = &after[ch.len_utf8()..];
    }
    after.as_bytes().first().is_some_and(u8::is_ascii_digit)
}

fn has_total(authored: &str) -> bool {
    for found in TOTAL_LABEL.find_iter(authored) {
        let rest = &authored[found.end()..];
        let mut pos = 0;
        for step in 0..=30 {
            if starts_with_total_amount(&rest[pos..]) {
                return true;
            }
            if step == 30 {
                break;
            }
            let Some(ch) = rest[pos..].chars().next() else {
                break;
            };
            if ch == '\n' {
                break;
            }
            pos += ch.len_utf8();
        }
    }
    false
}

impl Default for Text {
    fn default() -> Self {
        Self::NONE
    }
}

fn informs(authored: &str) -> bool {
    authored.lines().take(4).any(|line| {
        [
            "fyi",
            "for your information",
            "for visibility",
            "for your records",
        ]
        .iter()
        .any(|frame| {
            line.trim_start()
                .strip_prefix(*frame)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', ':', ',', '.', '\n']))
        })
    })
}

const ATTRIBUTION_ENDS: &[&str] = &[
    "wrote:",
    "schrieb:",
    "a écrit :",
    "a écrit\u{a0}:",
    "escribió:",
    "escreveu:",
    "ha scritto:",
    "schreef:",
];

fn without_quotes(body: &str) -> String {
    let lines: Vec<&str> = body.lines().collect();
    let mut kept: Vec<&str> = Vec::new();
    let mut at = 0;
    while at < lines.len() {
        let line = lines[at].trim();
        if line.to_lowercase().starts_with("-----original message") {
            break;
        }
        let spans = (1..=2).find(|count| {
            at + count <= lines.len()
                && !lines[at + count - 1].trim().is_empty()
                && line.contains(|c: char| c.is_ascii_digit())
                && ATTRIBUTION_ENDS.iter().any(|end| {
                    lines[at + count - 1]
                        .trim_end()
                        .to_lowercase()
                        .ends_with(end)
                })
        });
        if let Some(count) = spans {
            at += count;
            let quoted = lines[at..]
                .iter()
                .find(|next| !next.trim().is_empty())
                .is_some_and(|next| next.trim_start().starts_with('>'));
            if !quoted {
                break;
            }
            continue;
        }
        if !line.starts_with('>') {
            kept.push(lines[at]);
        }
        at += 1;
    }
    kept.join("\n")
}

const MAIL_FIELDS: &str = "from|sent|to|cc|bcc|date|subject|reply-to|von|gesendet|an|betreff|de|\
     envoyé|à|objet|enviado|para|asunto|assunto|van|verzonden|aan|onderwerp";

fn names_a_field(line: &str) -> bool {
    line.trim()
        .trim_matches('*')
        .split_once(':')
        .is_some_and(|(label, value)| {
            let label = label.trim();
            (2..=28).contains(&label.chars().count())
                && label.split_whitespace().count() <= 4
                && label.chars().any(char::is_alphabetic)
                && !label.contains(['.', ',', '?', '!'])
                && !value.trim().is_empty()
                && !value.starts_with("//")
                && value.split_whitespace().count() <= 12
                && !MAIL_FIELDS.split('|').any(|field| field == label)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_is_a_list_of_fields_and_a_quoted_header_is_not() {
        let fields = |text: &str| {
            text.to_lowercase()
                .lines()
                .filter(|line| names_a_field(line))
                .count()
        };
        assert_eq!(
            fields("Service: tide-api\nHost: beacon\nState: CRITICAL"),
            3
        );
        assert_eq!(fields("From: Ana\nSent: Monday\nTo: Alex\nSubject: Hi"), 0);
        assert_eq!(fields("See https://example.com\nWell, I said this: no"), 0);
    }

    #[test]
    fn a_quoted_email_is_not_the_senders_own_words() {
        for (body, own) in [
            (
                "Yes please.\n\nOn Tue, 3 Nov 2026 at 09:12, Shop <a@shop.example> wrote:\n> Sale ends tonight",
                "Yes please.\n",
            ),
            (
                "Yes please.\n\nOn Tue, 3 Nov 2026 at 09:12, Shop\n<a@shop.example> wrote:\n\nSale ends tonight",
                "Yes please.\n",
            ),
            (
                "On 3 Nov 2026 Shop wrote:\n> Sale ends tonight\nNot for me, thanks.",
                "Not for me, thanks.",
            ),
            ("Danke!\n-----Original Message-----\nSale", "Danke!"),
            (
                "My gran wrote: be kind.\nShe was right.",
                "My gran wrote: be kind.\nShe was right.",
            ),
        ] {
            assert_eq!(without_quotes(body), own, "{body}");
        }
    }

    #[test]
    fn total_matches_within_line_and_spacing_bounds() {
        assert!(has_total("total: £14.99"));
        assert!(has_total("subtotal\n    usd 99"));
        assert!(has_total(&format!("amount:{}£5", "a".repeat(29))));
        assert!(!has_total(&format!("amount:{}£5", "a".repeat(30))));
        assert!(has_total(&format!("amount:{}     £5", "a".repeat(28))));
        assert!(!has_total(&format!("amount:{}     £5", "a".repeat(29))));
        assert!(!has_total("total\n\n\n\n\n\n£5"));
    }
}
