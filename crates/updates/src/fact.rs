//! One message, one fact: what an update says in a line, with the numbers
//! it quotes, its rule signal, its window and, for builds and incidents,
//! the state of the thing it tracks. Rules only (blueprint 22, phase 4);
//! the fast tier arrives in phase 7.

use chrono::{DateTime, TimeZone, Utc};
use mail_codes::find_code;
use once_cell::sync::Lazy;
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::numbers::{extract_numbers, Quoted};
use crate::source::{source_key, source_name};
use crate::template::{clean_subject, template_key};
use crate::text::{capitalise, clip, first_informative_line, pick_link};
use crate::window::{code_window, window, Window, WindowKind};
use crate::Signal;

pub const FACT_MAX: usize = 140;
const NUMBERS_MAX: usize = 6;

#[derive(Debug, Clone, Copy)]
pub struct FactInput<'a> {
    pub subject: &'a str,
    pub body: Option<&'a str>,
    pub snippet: &'a str,
    /// Every text of the email, to find a sign-in code in: its page and its
    /// plain text. A sender often puts the code in only one of them. Empty
    /// means `body`, or the snippet.
    pub texts: &'a [&'a str],
    pub from_email: &'a str,
    pub from_name: Option<&'a str>,
    pub list_id: Option<&'a str>,
    pub date: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FactSource {
    Subject,
    Body,
}

impl FactSource {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Subject => "subject",
            Self::Body => "body",
        }
    }
}

/// Why an update leads Needs a look with a suggested to-do. mxr never
/// adds the to-do itself; `t` does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NeedsYou {
    SignIn,
    PaymentFailed,
    DeliveryException,
}

impl NeedsYou {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SignIn => "sign_in",
            Self::PaymentFailed => "payment_failed",
            Self::DeliveryException => "delivery_exception",
        }
    }

    /// "new sign-in alert", for the why line.
    pub const fn label(self) -> &'static str {
        match self {
            Self::SignIn => "new sign-in alert",
            Self::PaymentFailed => "failed payment",
            Self::DeliveryException => "delivery problem",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackedKind {
    Build,
    Incident,
}

impl TrackedKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Build => "build",
            Self::Incident => "incident",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackedOutcome {
    Good,
    Bad,
    Progress,
}

impl TrackedOutcome {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Good => "good",
            Self::Bad => "bad",
            Self::Progress => "progress",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tracked {
    pub kind: TrackedKind,
    /// The thing, across messages: the template with its state masked,
    /// so "Run failed: CI - main" and "Run succeeded: CI - main" are one.
    pub key: String,
    pub state: String,
    pub outcome: TrackedOutcome,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Fact {
    pub source_key: String,
    pub source_name: String,
    pub template_key: String,
    /// One line: "Run failed: CI - main", "New sign-in from Chrome on
    /// Windows".
    pub text: String,
    pub fact_source: FactSource,
    pub numbers: Vec<Quoted>,
    pub base_signal: Option<Signal>,
    pub needs_you: Option<NeedsYou>,
    pub window: Option<Window>,
    #[serde(default)]
    pub code: Option<String>,
    /// When `code` stops working: the lifetime the message states, else ten
    /// minutes. Apart from `window`, which a sign-in alert sets to two days.
    #[serde(default)]
    pub code_expires: Option<DateTime<Utc>>,
    /// The body was there when this was derived. A fact derived from the
    /// subject and snippet alone is derived again once the body arrives.
    #[serde(default)]
    pub body_read: bool,
    pub tracked: Option<Tracked>,
    /// The one place to go deeper. Never on a needs-you line or a link
    /// about money: those open the email.
    pub link: Option<String>,
    /// What `t` prefills: "Check new sign-in to Google
    /// (accounts.google.com)". The sending host sits beside the display
    /// name so branding is visible.
    pub todo_title: String,
    /// The host the mail came from, as the address says it:
    /// "accounts.google.com".
    #[serde(default)]
    pub sender_host: String,
}

/// A generic subject says nothing on its own: the body's first
/// informative line is the fact instead.
static GENERIC: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?ix)^(
        (your\s+|a\s+|the\s+)?(new\s+|latest\s+|weekly\s+|daily\s+|monthly\s+)?
        (update|notification|summary|digest|report|activity|news|newsletter|alert|message|recap|roundup)s?
        (\s+(is\s+)?(here|ready|available|inside))?
      | you\s+have\s+(a\s+|\d+\s+)?(new\s+|unread\s+)?(notification|message|activity|alert|update)s?
      | (important\s+)?(account\s+)?(update|notice|information)
      | (there'?s|there\s+is)\s+(something\s+)?new.*
      | (hello|hi)\b.*
      | \(no\s+subject\)
    )[.!]?$",
    )
});

static PAYMENT_FAILED_DIRECT: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)(?:\bcard\s+(?:was\s+|has\s+been\s+)?declined\b|\b(?:couldn'?t|could\s+not|unable\s+to|were\s+unable\s+to)\s+(?:process|charge|collect|take)\s+(?:your\s+)?(?:latest\s+|recent\s+)?(?:payment|card))",
    )
});
static PAYMENT_FAILED_SUBJECT: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)\b(?:payment|payout|charge|transfer|direct\s+debit|renewal|invoice)\b",
    )
});
static PAYMENT_FAILED_VERB: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)^(?:failed|declined|unsuccessful|didn'?t\s+go\s+through|could\s+not\s+be\s+(?:processed|completed|collected)|was\s+returned|bounced)\b",
    )
});

fn is_payment_failed(text: &str) -> bool {
    if PAYMENT_FAILED_DIRECT.is_match(text) {
        return true;
    }
    for found in PAYMENT_FAILED_SUBJECT.find_iter(text) {
        let rest = &text[found.end()..];
        let mut pos = 0;
        for step in 0..=40 {
            let at_boundary = pos == 0
                || rest[..pos]
                    .chars()
                    .next_back()
                    .is_some_and(|ch| !(ch.is_alphanumeric() || ch == '_'));
            if at_boundary && PAYMENT_FAILED_VERB.is_match(&rest[pos..]) {
                return true;
            }
            if step == 40 {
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

static ANOMALY: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)\b(failed|failing|failure|down|outage|degraded|broken|declined|suspended|blocked|rejected|bounced|overdue|exceeded|critical|errored|could\s+not|couldn'?t|unable\s+to|action\s+required|attention\s+required|immediate\s+action)\b",
    )
});

static BUILD: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)\b(build|run|workflow|pipeline|deploy|deployment|checks?|job|ci|tests?)\b",
    )
});

static INCIDENT: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)\b(incident|outage|degraded|disruption|service\s+issue)\b|^\s*\[(investigating|identified|monitoring|resolved)\]",
    )
});

static STATE: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)\b(still\s+failing|passed|succeeded|successful|success|fixed|green|completed|resolved|recovered|failed|failing|failure|broken|errored|red|cancell?ed|investigating|identified|monitoring|scheduled|update)\b",
    )
});

/// Money in a link: never opened from a row.
static MONEY_LINK: Lazy<Regex> =
    Lazy::new(|| crate::bounded_regex(r"(?i)(pay|billing|checkout|invoice|payment|wallet|bank)"));

fn outcome(state: &str) -> TrackedOutcome {
    match state.to_ascii_lowercase().as_str() {
        "passed" | "succeeded" | "successful" | "success" | "fixed" | "green" | "completed"
        | "resolved" | "recovered" => TrackedOutcome::Good,
        "failed" | "failing" | "failure" | "broken" | "errored" | "red" | "investigating"
        | "identified" => TrackedOutcome::Bad,
        state if state.starts_with("still") => TrackedOutcome::Bad,
        _ => TrackedOutcome::Progress,
    }
}

/// The tracked thing a subject reports on. Read from the subject with its
/// tags, since a status page puts the state in one ("[Resolved]").
fn tracked(subject: &str) -> Option<Tracked> {
    let state = STATE.find(subject)?;
    let outcome = outcome(state.as_str());
    let kind = if INCIDENT.is_match(subject) {
        TrackedKind::Incident
    } else if BUILD.is_match(subject) && outcome != TrackedOutcome::Progress {
        TrackedKind::Build
    } else {
        return None;
    };
    let masked = STATE.replace_all(subject, "<state>");
    Some(Tracked {
        kind,
        key: template_key(&masked),
        state: state.as_str().to_ascii_lowercase(),
        outcome,
    })
}

pub fn derive<Tz: TimeZone>(input: &FactInput<'_>, tz: &Tz) -> Fact {
    let key = source_key(input.from_email, input.list_id, input.subject);
    let name = source_name(input.from_name, input.from_email, &key);
    let cleaned = clean_subject(input.subject, &name);
    let body_line = input
        .body
        .and_then(|body| first_informative_line(body, FACT_MAX))
        .or_else(|| first_informative_line(input.snippet, FACT_MAX));
    let generic = cleaned.is_empty() || GENERIC.is_match(&cleaned);
    let tracked = tracked(input.subject);
    let (text, fact_source) = match (&body_line, generic) {
        (Some(line), true) => (line.clone(), FactSource::Body),
        _ if cleaned.is_empty() => ("(no subject)".to_string(), FactSource::Subject),
        _ => match &tracked {
            Some(t) if !cleaned.to_lowercase().contains(&t.state) => (
                clip(&format!("{}: {cleaned}", capitalise(&t.state)), FACT_MAX),
                FactSource::Subject,
            ),
            _ => (clip(&cleaned, FACT_MAX), FactSource::Subject),
        },
    };

    let mut numbers = extract_numbers(&text, NUMBERS_MAX);
    if fact_source == FactSource::Subject {
        if let Some(line) = &body_line {
            for quoted in extract_numbers(line, NUMBERS_MAX) {
                if numbers.len() < NUMBERS_MAX && !numbers.iter().any(|n| n.raw == quoted.raw) {
                    numbers.push(quoted);
                }
            }
        }
    }

    let rule_text = match &body_line {
        Some(line) => format!("{cleaned}\n{line}"),
        None => cleaned.clone(),
    };
    let body_or_snippet = [input.body.unwrap_or(input.snippet)];
    let texts = match input.texts {
        [] => &body_or_snippet[..],
        texts => texts,
    };
    let found = find_code(input.subject, texts);
    let window = window(
        &cleaned,
        body_line.as_deref().unwrap_or_default(),
        input.date,
        tz,
    );
    let code_life = found.as_ref().map(|found| {
        let beside = found.text.map_or("", |at| texts[at]);
        let primary = code_window(beside, input.date);
        if primary.source == "rule" {
            primary
        } else {
            let mut rest = String::from(&cleaned);
            for (index, part) in texts.iter().enumerate() {
                if found.text != Some(index) {
                    rest.push('\n');
                    rest.push_str(part);
                }
            }
            code_window(&rest, input.date)
        }
    });
    let code_expires = code_life.as_ref().map(|life| life.until);
    let code = found.map(|found| found.code);
    let window = match window {
        Some(w) if w.kind == WindowKind::Code => code_life.or(Some(w)),
        Some(w) => Some(w),
        None => code_life,
    };
    let needs_you = if is_payment_failed(&rule_text) {
        Some(NeedsYou::PaymentFailed)
    } else if window
        .as_ref()
        .is_some_and(|w| w.kind == WindowKind::SignIn)
    {
        Some(NeedsYou::SignIn)
    } else {
        None
    };
    let base_signal = if needs_you.is_some() {
        Some(Signal::NeedsYou)
    } else {
        match &tracked {
            Some(t) if t.outcome == TrackedOutcome::Bad => Some(Signal::Anomaly),
            Some(_) => None,
            None => ANOMALY.is_match(&cleaned).then_some(Signal::Anomaly),
        }
    };
    let link = if needs_you.is_some() {
        None
    } else {
        input
            .body
            .and_then(pick_link)
            .filter(|url| !MONEY_LINK.is_match(url))
    };
    let sender_host = sender_host(input.from_email);
    let branded = branded_name(&name, &sender_host);
    let todo_title = match needs_you {
        Some(NeedsYou::SignIn) => format!("Check new sign-in to {branded}"),
        Some(NeedsYou::PaymentFailed) => format!("Fix failed payment to {branded}"),
        Some(NeedsYou::DeliveryException) => format!("Check delivery from {branded}"),
        None => clip(&format!("Check {branded}: {text}"), 120),
    };
    Fact {
        template_key: template_key(input.subject),
        source_key: key,
        source_name: name,
        text,
        fact_source,
        numbers,
        base_signal,
        needs_you,
        window,
        code,
        code_expires,
        body_read: input.body.is_some(),
        tracked,
        link,
        todo_title,
        sender_host,
    }
}

pub fn sender_host(from_email: &str) -> String {
    from_email
        .trim()
        .rsplit_once('@')
        .map(|(_, host)| host.trim_end_matches(['.', '>']).to_ascii_lowercase())
        .unwrap_or_default()
}

/// "Google (accounts.google.com)": a display name anyone can choose,
/// with the host the mail really came from beside it.
pub fn branded_name(name: &str, host: &str) -> String {
    if host.is_empty() || name.eq_ignore_ascii_case(host) {
        name.to_string()
    } else {
        format!("{name} ({host})")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, FixedOffset};

    fn input<'a>(
        from: &'a str,
        name: Option<&'a str>,
        subject: &'a str,
        body: Option<&'a str>,
    ) -> FactInput<'a> {
        FactInput {
            subject,
            body,
            snippet: "",
            texts: &[],
            from_email: from,
            from_name: name,
            list_id: None,
            date: DateTime::UNIX_EPOCH + Duration::days(20_000),
        }
    }

    fn derive_utc(input: &FactInput<'_>) -> Fact {
        derive(input, &FixedOffset::east_opt(0).unwrap())
    }

    #[test]
    fn a_message_that_gives_a_code_carries_it_and_lasts_as_long_as_it() {
        let fact = derive_utc(&input(
            "security@bank.example",
            Some("Bank"),
            "MFA Login Authentication",
            Some("Your one-time passcode is 882308. It is valid for 5 minutes."),
        ));
        assert_eq!(fact.code.as_deref(), Some("882308"));
        assert!(fact.body_read);
        assert_eq!(fact.code_expires, fact.window.as_ref().map(|w| w.until));
        let window = fact.window.expect("a code window");
        assert_eq!(window.kind, WindowKind::Code);
        assert_eq!(window.source, "rule", "{}", window.evidence);

        let alert = derive_utc(&input(
            "no-reply@accounts.example",
            Some("Accounts"),
            "New sign-in to your account",
            Some("Someone signed in from Chrome.\n\nYour security code is 551204.\nIt expires in 5 minutes."),
        ));
        assert_eq!(alert.code.as_deref(), Some("551204"));
        let alert_window = alert.window.expect("a sign-in window");
        assert_eq!(alert_window.kind, WindowKind::SignIn);
        let date = DateTime::UNIX_EPOCH + Duration::days(20_000);
        assert_eq!(alert.code_expires, Some(date + Duration::minutes(5)));
        assert_eq!(alert_window.until, date + Duration::days(2));

        let both = derive_utc(&FactInput {
            texts: &[
                "Your session is valid for 2 hours.",
                "Your one-time passcode is 882308. It is valid for 5 minutes.",
            ],
            ..input(
                "security@bank.example",
                Some("Bank"),
                "MFA Login Authentication",
                None,
            )
        });
        assert_eq!(both.code.as_deref(), Some("882308"));
        assert_eq!(both.code_expires, Some(date + Duration::minutes(5)));

        let none = derive_utc(&input(
            "deals@shop.example",
            Some("Shop"),
            "Your promo code is SAVE20NOW",
            None,
        ));
        assert_eq!(none.code, None);
    }

    #[test]
    fn sign_ins_and_failed_payments_need_you_and_lose_their_link() {
        let sign_in = derive_utc(&input(
            "no-reply@accounts.google.com",
            Some("Google"),
            "Security alert: New sign-in from Chrome on Windows",
            Some("Check activity https://myaccount.google.com/notifications"),
        ));
        assert_eq!(sign_in.needs_you, Some(NeedsYou::SignIn));
        assert_eq!(sign_in.base_signal, Some(Signal::NeedsYou));
        assert_eq!(sign_in.link, None);
        assert_eq!(
            sign_in.todo_title,
            "Check new sign-in to Google (accounts.google.com)"
        );
        assert_eq!(sign_in.window.map(|w| w.kind), Some(WindowKind::SignIn));

        let payout = derive_utc(&input(
            "notifications@stripe.com",
            Some("Stripe"),
            "Payout of R 4,210.00 failed: bank declined",
            None,
        ));
        assert_eq!(payout.needs_you, Some(NeedsYou::PaymentFailed));
        assert_eq!(payout.numbers[0].raw, "R 4,210.00");
    }

    #[test]
    fn a_borrowed_brand_shows_the_host_it_came_from() {
        let fake = derive_utc(&input(
            "alerts@g00gle-security.example",
            Some("Google"),
            "Security alert: New sign-in from Chrome on Windows",
            None,
        ));
        assert_eq!(
            fake.todo_title,
            "Check new sign-in to Google (g00gle-security.example)"
        );
        assert_eq!(fake.sender_host, "g00gle-security.example");
    }

    #[test]
    fn money_links_are_never_kept() {
        let fact = derive_utc(&input(
            "billing@example.com",
            None,
            "Your receipt",
            Some("View invoice https://example.com/billing/invoice/12"),
        ));
        assert_eq!(fact.link, None);
    }
}
