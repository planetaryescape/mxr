//! Display labels project typed actions; the exact quote stays separate evidence.
use crate::text;
use mxr_core::asks::ActionKind;
use once_cell::sync::Lazy;
use regex::Regex;

const MAX_TITLE: usize = 120;
const MAX_THING: usize = 80;

const TAKES_OBJECT: &[&str] = &[
    "accept",
    "acknowledge",
    "action",
    "amend",
    "approve",
    "bring",
    "cancel",
    "check",
    "collect",
    "complete",
    "confirm",
    "correct",
    "countersign",
    "decline",
    "do",
    "download",
    "edit",
    "fill",
    "finalise",
    "finalize",
    "finish",
    "fix",
    "forward",
    "handle",
    "install",
    "open",
    "order",
    "post",
    "print",
    "provide",
    "read",
    "reject",
    "renew",
    "resend",
    "return",
    "review",
    "scan",
    "send",
    "settle",
    "share",
    "sign",
    "sort",
    "submit",
    "test",
    "update",
    "upload",
    "verify",
];

const STANDS_ALONE: &[&str] = &[
    "book", "call", "contact", "deal", "email", "get", "help", "join", "look", "pay", "pick",
    "register", "reply", "respond", "ring", "rsvp", "speak", "take", "talk", "tell", "text",
    "write",
];

const ASKED_OF_YOU: &[&str] = &[
    "add", "answer", "arrange", "ask", "attach", "bring", "change", "choose", "clean", "copy",
    "create", "delete", "draft", "explain", "find", "give", "keep", "leave", "let", "move",
    "organise", "organize", "pass", "prepare", "put", "remind", "remove", "replace", "report",
    "reset", "run", "set", "show", "start", "stop", "switch", "turn", "use",
];
const DETERMINERS: &[&str] = &[
    "a", "an", "any", "his", "her", "it", "my", "our", "some", "sure", "that", "the", "their",
    "these", "this", "those", "your",
];

const ADVERBS: &[&str] = &["also", "just", "kindly", "now", "please", "quickly", "then"];
const LINKS: &[&str] = &["at", "into", "over", "through", "to", "with"];
const PRONOUNS: &[&str] = &["it", "that", "them", "these", "this", "those"];
const MAIL_WORDS: &[&str] = &["email", "mail", "message"];
const PARTICLES: &[&str] = &["back", "in", "off", "on", "out", "over", "through", "up"];
const AFTER_PRONOUN: &[&str] = &[
    "again", "and", "as", "asap", "at", "back", "before", "by", "directly", "for", "from", "if",
    "in", "off", "on", "once", "or", "out", "over", "please", "so", "then", "through", "to",
    "today", "tomorrow", "until", "up", "using", "via", "when", "with",
];

const SAYS_NOTHING: &[&str] = &[
    "a",
    "about",
    "again",
    "and",
    "any",
    "anything",
    "are",
    "as",
    "asap",
    "at",
    "available",
    "back",
    "be",
    "below",
    "but",
    "can",
    "change",
    "changes",
    "could",
    "directly",
    "do",
    "earliest",
    "either",
    "else",
    "for",
    "from",
    "happy",
    "have",
    "here",
    "how",
    "i",
    "if",
    "in",
    "is",
    "it",
    "know",
    "let",
    "like",
    "look",
    "looks",
    "make",
    "me",
    "need",
    "now",
    "of",
    "off",
    "ok",
    "okay",
    "on",
    "once",
    "or",
    "out",
    "over",
    "please",
    "possible",
    "questions",
    "right",
    "so",
    "soon",
    "still",
    "suits",
    "that",
    "the",
    "them",
    "there",
    "these",
    "they",
    "think",
    "this",
    "those",
    "thoughts",
    "through",
    "to",
    "today",
    "up",
    "us",
    "via",
    "want",
    "we",
    "what",
    "when",
    "with",
    "work",
    "works",
    "would",
    "yes",
    "no",
    "you",
    "your",
    "yours",
];

const CANNOT_END: &[&str] = &[
    "a", "an", "and", "are", "at", "be", "between", "deadline", "due", "for", "from", "has",
    "have", "in", "is", "my", "needs", "next", "of", "on", "or", "our", "should", "than", "the",
    "to", "until", "was", "will", "with", "your",
];

const NAMES_A_MEETING: &[&str] = &[
    "appointment",
    "attend",
    "available",
    "book",
    "call",
    "come",
    "confirm",
    "free",
    "join",
    "meet",
    "meeting",
    "visit",
];

const NAMES_NOTHING: &[&str] = &[
    "action required",
    "checking in",
    "follow up",
    "follow-up",
    "following up",
    "fw",
    "fwd",
    "hello",
    "hey",
    "hi",
    "important",
    "no subject",
    "question",
    "quick question",
    "re",
    "reminder",
    "request",
    "update",
    "urgent",
];

const STARTS_A_SENTENCE: &[&str] = &[
    "are", "can", "could", "did", "do", "does", "how", "i", "i'm", "is", "it", "it's", "please",
    "should", "we", "we're", "what", "when", "where", "who", "why", "will", "would", "you",
    "you're",
];

static GREETING: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(r"(?i)^(?:hi|hello|hey|dear)(?:\s+[^\s,]{1,30}){0,3}\s*,\s*")
});

static NAME_THEN_REQUEST: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"^\p{Lu}[\p{L}'’-]{0,30},\s*((?:[Pp]lease|(?:[Cc]an|[Cc]ould|[Ww]ill|[Ww]ould) you)\s)",
    )
});

static SENT_TO_SIGN: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)^(?:.{1,80}?\bsent you\s+)?(?:(?:a|an|the|your)\s+)?(?P<kind>(?:document|form|contract|agreement)(?: [^\s:]+){0,3}?) to review and sign\b(?:\s*[:–-]\s*(?P<thing>.+))?",
    )
});

static MUST_BE_SIGNED: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)^(?P<thing>(?:the|your|this)\s+(?:[^\s.:]+\s+){0,3}(?:form|document|contract|agreement)) must be signed\b",
    )
});

static SIGNATURE_WANTED: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)^(?:your )?(?:signature (?:is )?(?:required|requested)|awaiting your signature)$",
    )
});

static POLITE: Lazy<Regex> =
    Lazy::new(|| crate::bounded_regex(r"(?i)^(?:please|kindly|(?:i|we)(?:['’]ll| will)),?\s+"));

static REQUEST: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)^(?:(?:can|could|will|would) you(?: please| kindly)?|you (?:must|need to|have to)|(?:we|i) need you to),?\s+",
    )
});

static DEADLINE: Lazy<Regex> =
    Lazy::new(|| crate::bounded_regex(r"(?i)\b(?:on or before|no later than|by|before)\b"));

static NOT_A_DEADLINE: Lazy<Regex> =
    Lazy::new(|| crate::bounded_regex(r"(?i)\b(?:until|expires?|due|deadline)\b"));

static AFTER_DEADLINE: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)[\s,]+(?:at the latest|latest|please|if possible|if you can|thanks|thank you)$",
    )
});

static REPLY_PREFIX: Lazy<Regex> =
    Lazy::new(|| crate::bounded_regex(r"(?i)^(?:(?:re|fwd?)(?:\[[0-9]{1,3}\])?\s*:\s*)+"));

static SUBJECT_LABEL: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)^(?:(?:reminder|action required|urgent|important|signature re(?:quested|quired)|please docusign|for your (?:signature|review|approval))\s*[:\-–]\s*)+",
    )
});

pub(super) fn title(
    action: ActionKind,
    quote: &str,
    subject: &str,
    person: &str,
    due_words: Option<&str>,
) -> String {
    if action == ActionKind::Other {
        if let Some(label) = super::completion::title(quote) {
            return text::clip(&label, MAX_TITLE);
        }
    }
    match action {
        ActionKind::Pay => {
            if let Some(thing) =
                crate::detect::bill_thing(subject).or_else(|| crate::detect::bill_thing(quote))
            {
                return format!("Pay {thing}");
            }
            return format!("Pay {person}");
        }
        ActionKind::FixPayment => return format!("Fix payment for {person}"),
        ActionKind::Verify => {
            let cleaned = without_deadline(&tidy(quote), due_words);
            let lower = cleaned.to_ascii_lowercase();
            for verb in ["verify ", "confirm ", "activate "] {
                if let Some(start) = lower.find(verb) {
                    let words = tidy(cleaned[start..].split(':').next().unwrap_or_default());
                    let label = named(&words, subject, person)
                        .unwrap_or_else(|| format!("{words} for {person}"));
                    return text::capitalise(&text::clip(&label, MAX_TITLE));
                }
            }
        }
        _ => {}
    }
    let words = without_deadline(&tidy(quote), due_words);
    if let Some(label) = signing(&words, subject, person) {
        return text::capitalise(&text::clip(&label, MAX_TITLE));
    }
    let words = if action == ActionKind::Reply {
        without_lead(&words)
    } else {
        without_request(&words)
    };
    let words = words
        .strip_prefix("send you ")
        .map_or_else(|| words.clone(), |rest| format!("send {rest}"));
    let label = named(&words, subject, person).unwrap_or(words);
    text::capitalise(&text::clip(&label, MAX_TITLE))
}

fn signing(words: &str, subject: &str, person: &str) -> Option<String> {
    if let Some(sent) = SENT_TO_SIGN.captures(words) {
        if let Some(thing) = sent.name("thing") {
            return Some(format!("Review and sign {}", thing.as_str()));
        }
        let kind = &sent["kind"];
        if kind.contains(' ') {
            return Some(format!("Review and sign {kind}"));
        }
        return named("Review and sign it", about(subject), person)
            .filter(|label| !label.starts_with("Review and sign it"))
            .or_else(|| Some(format!("Review and sign the {kind} from {person}")));
    }
    if let Some(signed) = MUST_BE_SIGNED.captures(words) {
        return Some(format!("Sign {}", within_a_phrase(&signed["thing"])));
    }
    SIGNATURE_WANTED
        .is_match(words)
        .then(|| named("Sign it", about(subject), person))
        .flatten()
}

fn about(subject: &str) -> &str {
    let bare = subject.trim().trim_end_matches(['.', '!']);
    if SENT_TO_SIGN.is_match(bare) || SIGNATURE_WANTED.is_match(bare) {
        ""
    } else {
        subject
    }
}

fn tidy(value: &str) -> String {
    text::strip_urls(value)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_end_matches(|c: char| c.is_whitespace() || matches!(c, '.' | '!' | '?' | ',' | ';'))
        .to_string()
}

fn normal(word: &str) -> String {
    word.trim_matches(|c: char| !c.is_alphanumeric())
        .replace('’', "'")
        .to_lowercase()
}

fn first_word(value: &str) -> String {
    value
        .split_whitespace()
        .next()
        .map(normal)
        .unwrap_or_default()
}

fn is(list: &[&str], word: &str) -> bool {
    list.contains(&word)
}

fn is_verb(word: &str) -> bool {
    is(TAKES_OBJECT, word) || is(STANDS_ALONE, word)
}

fn without_lead(value: &str) -> String {
    without_lead_before(value, |rest| is_verb(&first_word(rest)))
}

fn without_request(value: &str) -> String {
    without_lead_before(value, |rest| {
        let first = first_word(rest);
        is_verb(&first)
            || is(ASKED_OF_YOU, &first)
            || first == "make"
                && rest
                    .split_whitespace()
                    .nth(1)
                    .is_some_and(|next| is(DETERMINERS, &normal(next)))
    })
}

fn without_lead_before(value: &str, starts_a_title: impl Fn(&str) -> bool) -> String {
    let mut words = GREETING.replace(value, "").into_owned();
    words = NAME_THEN_REQUEST.replace(&words, "$1").into_owned();
    for _ in 0..3 {
        if let Some(polite) = POLITE.find(&words) {
            words = words[polite.end()..].to_string();
            continue;
        }
        let Some(request) = REQUEST.find(&words) else {
            break;
        };
        let rest = &words[request.end()..];
        let asked = request.as_str().to_ascii_lowercase();
        if !asked.contains("please") && !asked.contains("kindly") && !starts_a_title(rest) {
            break;
        }
        words = rest.to_string();
    }
    words
}

fn without_deadline(value: &str, due_words: Option<&str>) -> String {
    let Some(due) = due_words.map(tidy).filter(|due| !due.is_empty()) else {
        return value.to_string();
    };
    let (due, bare) = match DEADLINE.find(&due) {
        Some(found) => (&due[found.start()..], false),
        None if NOT_A_DEADLINE.is_match(&due) => return value.to_string(),
        None => (due.as_str(), true),
    };
    let courtesy = AFTER_DEADLINE
        .find(value)
        .map_or(value, |found| &value[..found.start()]);
    if let Some(kept) = [value, courtesy]
        .into_iter()
        .find_map(|whole| strip_end(whole, due))
    {
        let kept = DEADLINE
            .find_iter(kept)
            .last()
            .filter(|found| found.end() == kept.len())
            .map_or(kept, |found| kept[..found.start()].trim_end());
        let kept = kept.trim_end_matches(|c: char| !c.is_alphanumeric() && !matches!(c, ')' | '"'));
        let last = kept.split_whitespace().next_back().map(normal);
        let says_when = bare && {
            let lead = without_lead(kept);
            !is_verb(&first_word(&lead))
                || lead
                    .split_whitespace()
                    .any(|word| is(NAMES_A_MEETING, &normal(word)))
        };
        if !says_when && last.is_some_and(|word| !is(CANNOT_END, &word)) {
            return kept.to_string();
        }
    }
    if !bare {
        if let Some(rest) = value
            .get(..due.len())
            .filter(|start| start.eq_ignore_ascii_case(due))
            .and_then(|_| value[due.len()..].strip_prefix(','))
        {
            return rest.trim_start().to_string();
        }
    }
    value.to_string()
}

fn strip_end<'a>(value: &'a str, end: &str) -> Option<&'a str> {
    let start = value.len().checked_sub(end.len())?;
    let boundary = value.get(..start)?.ends_with([' ', '(', ',']);
    (boundary && value.get(start..)?.eq_ignore_ascii_case(end)).then(|| value[..start].trim_end())
}

fn thing(subject: &str, asked: &[String]) -> Option<String> {
    let subject = tidy(subject);
    let subject = REPLY_PREFIX.replace(&subject, "");
    let subject = SUBJECT_LABEL.replace(&subject, "");
    let subject = REPLY_PREFIX.replace(&subject, "");
    let mut thing = without_lead(&subject);
    if asked.contains(&first_word(&thing)) {
        thing = thing
            .split_once(' ')
            .map(|(_, rest)| rest.to_string())
            .unwrap_or_default();
    }
    let thing = thing.trim_matches(|c: char| c.is_whitespace() || matches!(c, ':' | '-' | '–'));
    let named = thing.trim_matches(|c: char| !c.is_alphanumeric());
    (!named.is_empty() && !is(NAMES_NOTHING, &named.to_lowercase()))
        .then(|| text::clip(thing, MAX_THING))
}

fn reads_as_a_noun(thing: &str) -> bool {
    let first = first_word(thing);
    !is(STARTS_A_SENTENCE, &first) && !is_verb(&first)
}

fn within_a_phrase(thing: &str) -> String {
    if matches!(
        first_word(thing).as_str(),
        "a" | "an" | "my" | "our" | "the" | "your"
    ) {
        text::lower_first(thing)
    } else {
        thing.to_string()
    }
}

struct Word<'a> {
    raw: &'a str,
    normal: String,
    ends_clause: bool,
}

fn named(words: &str, subject: &str, person: &str) -> Option<String> {
    let tokens: Vec<Word> = words
        .split_whitespace()
        .map(|raw| Word {
            raw,
            normal: normal(raw),
            ends_clause: raw.ends_with([',', ';', ':', '.', '!', '?', ')']),
        })
        .collect();
    let word = |at: usize| tokens.get(at).map_or("", |token| token.normal.as_str());
    let is_pronoun = |at: usize| {
        if !is(PRONOUNS, word(at)) {
            return 0;
        }
        let len = if matches!(word(at), "this" | "that") && is(MAIL_WORDS, word(at + 1)) {
            2
        } else {
            1
        };
        let end = at + len;
        let closed = end >= tokens.len()
            || tokens[end - 1].ends_clause
            || is(AFTER_PRONOUN, word(end)) && (word(at) != "that" || len == 2);
        if closed {
            len
        } else {
            0
        }
    };

    let mut asked = Vec::new();
    let mut dropped = Vec::new();
    let mut place = None;
    let mut replaces_pronoun = false;
    let mut at = 0;
    loop {
        let mut next = at;
        if !asked.is_empty() {
            if !matches!(word(next), "and" | "then" | "or" | "&") {
                break;
            }
            next += 1;
        }
        while is(ADVERBS, word(next)) {
            next += 1;
        }
        let verb = word(next).to_string();
        if !is_verb(&verb) {
            break;
        }
        next += 1;
        if matches!(verb.as_str(), "take" | "look") && word(next) == "a" && word(next + 1) == "look"
        {
            next += 2;
        }
        if is(LINKS, word(next)) && is_pronoun(next + 1) > 0 {
            next += 1;
        }
        let pronoun = is_pronoun(next);
        let clause_end = tokens.get(next.max(1) - 1).is_some_and(|t| t.ends_clause) && pronoun == 0;
        let mut taken: Vec<usize> = (next..next + pronoun).collect();
        next += pronoun;
        if !clause_end && is(PARTICLES, word(next)) {
            next += 1;
        }
        if pronoun > 0 && word(next) == "to" && matches!(word(next + 1), "me" | "us") {
            taken.extend([next, next + 1]);
            next += 2;
        }
        let objectless =
            next >= tokens.len() || matches!(word(next), "and" | "then" | "&") || clause_end;
        if pronoun == 0 && !objectless {
            if asked.is_empty() && !tokens.iter().all(|t| says_nothing(&t.normal)) {
                return None;
            }
            break;
        }
        asked.push(verb.clone());
        dropped.append(&mut taken);
        if pronoun > 0 || is(TAKES_OBJECT, &verb) {
            place = Some(next);
            replaces_pronoun |= pronoun > 0;
        }
        at = next;
    }

    let empty = tokens.iter().all(|token| says_nothing(&token.normal));
    if tokens.is_empty() || (!empty && !replaces_pronoun) {
        return None;
    }
    let Some(thing) = thing(subject, &asked) else {
        return (!person.is_empty()).then(|| format!("{words} · {person}"));
    };
    if words.to_lowercase().contains(&thing.to_lowercase()) {
        return None;
    }
    let Some(place) = place.filter(|_| reads_as_a_noun(&thing)) else {
        return Some(format!("{words} · {thing}"));
    };
    if !replaces_pronoun && place < tokens.len() && word(place) != "and" {
        return Some(format!("{words} · {thing}"));
    }
    let thing = within_a_phrase(&thing);
    let mut out: Vec<String> = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        if index == place {
            out.push(thing.clone());
        }
        if !dropped.contains(&index) {
            out.push(token.raw.to_string());
        }
    }
    if place >= tokens.len() {
        out.push(thing);
    }
    Some(out.join(" "))
}

fn says_nothing(word: &str) -> bool {
    word.is_empty() || is_verb(word) || is(SAYS_NOTHING, word) || is(ADVERBS, word)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEASE: &str = "Lease renewal";

    #[test]
    fn verification_labels_bound_long_text_without_editing_evidence() {
        let long = format!(
            "Please verify your email address {}",
            "details ".repeat(100)
        );
        assert!(
            title(ActionKind::Verify, &long, "", "Acme", None)
                .chars()
                .count()
                <= 120
        );
        assert!(long.len() > 700, "source evidence remains complete");
    }

    #[test]
    fn an_ask_that_names_nothing_takes_its_thing_from_the_subject() {
        use ActionKind::*;
        let cases = [
            (
                Sign,
                "Please sign and send it back by 26 December 2026.",
                LEASE,
                Some("by 26 December 2026"),
                "Sign and send back Lease renewal",
            ),
            (
                Sign,
                "Sign it and send it back to me",
                "Re: Fwd: Lease renewal",
                None,
                "Sign and send back Lease renewal",
            ),
            (
                Sign,
                "Could you sign this?",
                "RE: Lease renewal",
                None,
                "Sign Lease renewal",
            ),
            (Sign, "Please sign.", LEASE, None, "Sign Lease renewal"),
            (
                Sign,
                "Please review and sign by Friday",
                "Fw: Your new contract",
                Some("by Friday"),
                "Review and sign your new contract",
            ),
            (
                Sign,
                "Please sign it",
                "Please sign: Lease renewal",
                None,
                "Sign Lease renewal",
            ),
            (
                Sign,
                "Sign it and send the original to the office",
                LEASE,
                None,
                "Sign Lease renewal and send the original to the office",
            ),
            (
                Send,
                "Can you send them to Priya before Monday?",
                "Site photos",
                Some("before Monday"),
                "Send Site photos to Priya",
            ),
            (
                Send,
                "Hi Sam, please forward this to the landlord",
                "Fwd: Boiler certificate",
                None,
                "Forward Boiler certificate to the landlord",
            ),
            (
                Other,
                "Please take a look at this",
                "Q3 plan",
                None,
                "Take a look at Q3 plan",
            ),
            (
                Other,
                "Please check these and confirm",
                "Meter readings",
                None,
                "Check and confirm Meter readings",
            ),
            (
                Other,
                "Please approve it by 5 January at the latest",
                "Expense claim 88",
                Some("by 5 January"),
                "Approve Expense claim 88",
            ),
            (
                Reply,
                "Please reply by Friday",
                LEASE,
                Some("by Friday"),
                "Reply · Lease renewal",
            ),
            (
                Reply,
                "Please reply to this email",
                LEASE,
                None,
                "Reply to Lease renewal",
            ),
            (
                Reply,
                "Let me know if this works",
                "Dinner on the 9th",
                None,
                "Let me know if this works · Dinner on the 9th",
            ),
            (
                Reply,
                "Please get back to me as soon as possible.",
                "Re: Quote for the roof",
                None,
                "Get back to me as soon as possible · Quote for the roof",
            ),
            (
                Contact,
                "Please call me",
                "Your claim",
                None,
                "Call me · Your claim",
            ),
            (
                Sign,
                "Please sign it",
                "Can we finish the lease today?",
                None,
                "Sign it · Can we finish the lease today",
            ),
            (
                Sign,
                "Please sign and return it",
                "Re:",
                None,
                "Sign and return it · Priya Shah",
            ),
            (
                Sign,
                "Please sign it",
                "(no subject)",
                None,
                "Sign it · Priya Shah",
            ),
            (
                Verify,
                "Please confirm this by Friday",
                "Delivery address",
                Some("by Friday"),
                "Confirm Delivery address",
            ),
            (
                Other,
                "I'll send it over tomorrow",
                "Re: Pitch deck",
                Some("tomorrow"),
                "Send over Pitch deck",
            ),
            (
                Other,
                "We’ll review this and reply",
                "Supplier terms",
                None,
                "Review Supplier terms and reply",
            ),
        ];
        for (action, quote, subject, due, wanted) in cases {
            let before = quote.to_string();
            let made = title(action, quote, subject, "Priya Shah", due);
            assert_eq!(made, wanted, "{quote:?} / {subject:?}");
            assert_eq!(quote, before);
            let source = format!("{quote} {subject} Priya Shah").to_lowercase();
            for word in made.to_lowercase().split_whitespace().map(normal) {
                assert!(
                    source.contains(&word),
                    "{word:?} is in none of the sources: {made:?}"
                );
            }
        }
    }

    #[test]
    fn a_title_starts_with_what_to_do() {
        use ActionKind::*;
        let cases = [
            (
                Other,
                "Alex, can you make the change?",
                "Re: Pricing copy",
                "Make the change · Pricing copy",
            ),
            (
                Other,
                "Sam, could you add the photos to the album?",
                "Holiday",
                "Add the photos to the album",
            ),
            (
                Reply,
                "Alex, can you make Thursday?",
                "Dinner",
                "Can you make Thursday",
            ),
            (
                Sign,
                "Foxtons sent you a document to review and sign: Tenancy renewal for Flat 2.",
                "Tenancy renewal",
                "Review and sign Tenancy renewal for Flat 2",
            ),
            (
                Sign,
                "Priya sent you document 3 to review and sign.",
                "Please DocuSign: Engagement letter",
                "Review and sign document 3",
            ),
            (
                Sign,
                "Priya sent you a document to review and sign.",
                "Please DocuSign: Engagement letter",
                "Review and sign Engagement letter",
            ),
            (
                Sign,
                "Priya sent you a document to review and sign.",
                "Priya sent you a document to review and sign",
                "Review and sign the document from Priya Shah",
            ),
            (
                Sign,
                "The tenancy agreement must be signed.",
                "Flat 2",
                "Sign the tenancy agreement",
            ),
            (
                Sign,
                "Signature required",
                "Lease renewal",
                "Sign Lease renewal",
            ),
        ];
        for (action, quote, subject, wanted) in cases {
            assert_eq!(
                title(action, quote, subject, "Priya Shah", None),
                wanted,
                "{quote:?}"
            );
        }
    }

    #[test]
    fn an_ask_that_names_its_thing_loses_only_its_deadline_and_courtesy() {
        use ActionKind::*;
        let cases = [
            (Send, "Send the contract", None, "Send the contract"),
            (
                Send,
                "Please send the signed form by 12 May 2026.",
                Some("by 12 May 2026"),
                "Send the signed form",
            ),
            (
                Send,
                "By Friday, please send the signed form",
                Some("By Friday"),
                "Send the signed form",
            ),
            (
                Provide,
                "I need you to provide two references no later than 3 March",
                Some("no later than 3 March"),
                "Provide two references",
            ),
            (
                RenewOrCancel,
                "To keep your space, renew by 3 March",
                Some("renew by 3 March"),
                "To keep your space, renew",
            ),
            (
                Other,
                "Please review this document",
                None,
                "Review this document",
            ),
            (
                Other,
                "Review the contract and sign it",
                None,
                "Review the contract and sign it",
            ),
            (
                Reply,
                "Can you make Thursday?",
                Some("Thursday"),
                "Can you make Thursday",
            ),
            (
                Reply,
                "Are you free tomorrow?",
                Some("tomorrow"),
                "Are you free tomorrow",
            ),
            (
                Book,
                "Please book a table for Friday",
                Some("Friday"),
                "Book a table for Friday",
            ),
            (
                Other,
                "Keep the old boiler until 5 January",
                Some("until 5 January"),
                "Keep the old boiler until 5 January",
            ),
            (
                Other,
                "The form is due by 5 January",
                Some("due by 5 January"),
                "The form is due by 5 January",
            ),
            (
                Send,
                "Send the files by Friday 5pm",
                Some("by Friday"),
                "Send the files by Friday 5pm",
            ),
            (
                Send,
                "Send the files by Friday",
                None,
                "Send the files by Friday",
            ),
            (
                Reply,
                "Reply this week with your choice",
                None,
                "Reply this week with your choice",
            ),
            (
                Other,
                "Confirm that we can start on Monday",
                None,
                "Confirm that we can start on Monday",
            ),
            (
                Verify,
                "Please verify your email address",
                None,
                "Verify your email address for Priya Shah",
            ),
            (
                Pay,
                "Please pay it by Friday",
                Some("by Friday"),
                "Pay Priya Shah",
            ),
            (
                Other,
                "Sign the lease renewal",
                None,
                "Sign the lease renewal",
            ),
        ];
        for (action, quote, due, wanted) in cases {
            assert_eq!(
                title(action, quote, LEASE, "Priya Shah", due),
                wanted,
                "{quote:?}"
            );
        }
    }
}
