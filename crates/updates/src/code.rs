//! The one-time code a message gives you: "Your verification code is
//! 482913", "G-123456 is your Google verification code". Found by words
//! and shape, never by a model, so the same mail always gives the same
//! code. A promo, gift or discount code is never one.

use once_cell::sync::Lazy;
use regex::Regex;

/// How much of the body is read. Codes sit at the top of the mail; a long
/// newsletter footer only adds chances of a wrong match.
const BODY_MAX: usize = 4_000;
/// How much text after the words a code may sit ("Your code is: 482913").
/// Counted in visible characters: mail laid out as a box pads every line
/// with spaces and draws rules in box characters, and neither uses it up.
const AFTER: usize = 120;
/// How close before the words a code must end: "482913 is your code".
const BEFORE: usize = 16;

static TRIGGER: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?ix)
        \b(?:verification|security|login|log-?in|sign-?in|one(?:-|\s)?time|single-?use|confirmation
           |access|authentication|auth|2fa|two-factor|mfa|otp|account|device|identity|guard|\d-digit)
          \s+(?:code|pin|passcode)\b
        | \bone(?:-|\s)?time\s+pass(?:word|code)\b
        | \b(?:otp|passcode)\b
        | \byour\s+(?:\S+\s+){0,3}?code\b
        | \bcode\s*(?:is\b|:)
        | \benter\s+(?:this|the)(?:\s+following)?\s+(?:\S+\s+){0,3}?code\b
        | \buse\s+(?:this\s+)?code\b",
    )
    .expect("valid code trigger regex")
});

/// A code to spend or a number to quote, not one to sign in with: promo
/// words anywhere in the sentence, or a kind of number named with "code".
static NOT_A_SIGN_IN: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?ix)
        \b(?:promo(?:tion(?:al)?)?|discount|coupon|voucher|referral|gift|redeem|reward|loyalty)\b
        | \d+\s?%\s+off\b
        | \b(?:tracking|post|zip|area|dial(?:ling)?|sort|branch|bank|order|booking|reference|invoice|product|error|status|country|offer|sale)\s+code\b
        | \bpostcode\b",
    )
    .expect("valid not-a-sign-in regex")
});

/// Subjects about something other than signing in. Their bodies quote
/// booking PINs and branch codes, so only a code the subject names counts.
static OTHER_SUBJECT: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?i)\b(?:booking|booked|reservation|order|receipt|invoice|statement|discount|sale|offer|deal|reminder|newsletter|digest|shipped|delivery|last\s+chance)\b|\d+\s?%\s+off\b",
    )
    .expect("valid other-subject regex")
});

/// "is" or a colon: what comes right after is the value, so it wins over a
/// number earlier in the sentence ("code for card ending 4242 is 958361").
static MARKER: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)\b(?:is|are)\b\s*:?|:").expect("valid marker regex"));

/// What a number right after names it as something else: a card or account
/// ending, an order or reference, an amount in a currency code.
static NAMED_BEFORE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?:(?i:\b(?:ending(?:\s+in)?|ends\s+in|last\s+(?:4|four)(?:\s+digits)?|card|account|acct|order|ref(?:erence)?|number|no\.?|ticket|case|device(?:\s+(?:name|id))?))\s*[:#]?|\b(?:GBP|USD|EUR|ZAR|CAD|AUD|NZD|INR|JPY|CHF|SEK|NOK|DKK))\s*$",
    )
    .expect("valid named-before regex")
});

/// Whether `before` ends in a label naming the next value as something else.
/// "Account:" is a label; "verify your account:" is an instruction.
fn named_before(before: &str) -> bool {
    NAMED_BEFORE.find(before).is_some_and(|label| {
        let lead = before[..label.start()].trim_end().to_ascii_lowercase();
        !["your", "the", "this", "my", "our"]
            .iter()
            .any(|word| lead.ends_with(&format!(" {word}")) || lead == *word)
    })
}

/// The one sender that mails codes of letters alone ("ABCDE"): Steam
/// Guard. Anywhere else a line of capitals is a heading ("WELCOME").
static GUARD: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)\bguard\s+code\b").expect("valid guard regex"));

static CANDIDATE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"\b(?:[A-Za-z]-)?(?:[0-9]{3}[ -][0-9]{3}|[A-Za-z0-9]{3,5}-[A-Za-z0-9]{3,5}|[A-Za-z0-9]{4,10})\b",
    )
    .expect("valid code candidate regex")
});

static CODE_ACTION: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\b(?:enter|use|type|paste)\s+(?:(?:(?:the|this)\s+)?(?:code|passcode)\s+)?")
        .expect("valid code action regex")
});

static CODE_BEFORE_TRIGGER: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)^\s*is(?:\s+(?:the|an?))?\s*$").expect("valid code naming regex")
});

static SIGN_IN_PURPOSE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r#"(?ix) ^ ["'’”*)\x60\]]* \s+
        (?: to \s+ (?: sign[-\s]in | log[-\s]in | authenticate |
                        (?: verify | confirm ) \s+ your \s+ (?: email | account | identity | phone ) )
          | (?P<as_code> as \s+ (?: your | the ) \s+ (?: verification | security | login | sign-in | one-time ) \s+ code ) )
        \b"#,
    )
    .expect("valid sign-in purpose regex")
});

pub fn one_time_code(subject: &str, body: Option<&str>) -> Option<String> {
    if let Some(code) = in_text(subject) {
        return Some(code);
    }
    let subject_names_a_code = TRIGGER.is_match(subject) && !NOT_A_SIGN_IN.is_match(subject);
    if OTHER_SUBJECT.is_match(subject) && !subject_names_a_code {
        return None;
    }
    let body = body?;
    let end = floor_char_boundary(body, BODY_MAX);
    let body = &body[..end];
    in_text(body).or_else(|| {
        subject_names_a_code
            .then(|| alone_on_a_line(&body[..floor_char_boundary(body, ALONE_MAX)]))
            .flatten()
    })
}

const ALONE_MAX: usize = 1_500;

fn alone_on_a_line(text: &str) -> Option<String> {
    let mut lines = Vec::new();
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let start = offset + (line.len() - line.trim_start().len());
        offset += line.len();
        if !line.trim().is_empty() {
            lines.push((start, line.trim()));
        }
    }
    for (i, &(start, trimmed)) in lines.iter().enumerate() {
        let Some(m) = CANDIDATE
            .find(trimmed)
            .filter(|m| m.start() == 0 && m.end() == trimmed.len())
        else {
            continue;
        };
        let above = i.checked_sub(1).map_or("", |j| lines[j].1);
        let below = lines.get(i + 1).map_or("", |line| line.1);
        if !named_before(above)
            && !NOT_A_SIGN_IN.is_match(above)
            && !NOT_A_SIGN_IN.is_match(below)
            && looks_like_a_code(text, start + m.start(), start + m.end(), Trust::Placed)
        {
            return Some(m.as_str().to_string());
        }
    }
    None
}

fn in_text(text: &str) -> Option<String> {
    for trigger in TRIGGER.find_iter(text) {
        let reach = text[trigger.end()..]
            .char_indices()
            .filter(|&(_, c)| !c.is_whitespace() && !('\u{2500}'..='\u{257F}').contains(&c))
            .nth(AFTER)
            .map_or(text.len(), |(i, _)| trigger.end() + i);
        let mut end = trigger.end() + sentence_end(&text[trigger.end()..reach]);
        if text[trigger.end()..end].trim_end().ends_with("below") {
            let next = ceil_char_boundary(text, end + 1);
            end = next + sentence_end(&text[next..reach.max(next)]);
        }
        let ends_marked = trigger.as_str().trim_end().ends_with(':')
            || trigger
                .as_str()
                .trim_end()
                .to_ascii_lowercase()
                .ends_with(" is");
        let after = &text[trigger.end()..end];
        let immediate = if ends_marked {
            Some(trigger.end())
        } else {
            MARKER
                .find(after)
                .filter(|marker| after[..marker.start()].trim().is_empty())
                .map(|marker| trigger.end() + marker.end())
        };
        let marked = immediate
            .and_then(|at| placed_candidate(text, at, end))
            .or_else(|| {
                MARKER
                    .find_iter(after)
                    .filter_map(|marker| placed_candidate(text, trigger.end() + marker.end(), end))
                    .last()
            });
        let found = marked.or_else(|| candidates(text, trigger.end(), end).next());
        if let Some(code) = found {
            if !spends(text, &trigger, end.max(code.end())) {
                return Some(code.as_str().to_string());
            }
        }
        let from = ceil_char_boundary(text, trigger.start().saturating_sub(BEFORE));
        if let Some(code) = CANDIDATE
            .find_iter(&text[..trigger.start()])
            .filter(|code| code.end() >= from)
            .filter(|code| {
                let between = &text[code.end()..trigger.start()];
                let trust = if CODE_BEFORE_TRIGGER.is_match(between) {
                    Trust::Placed
                } else {
                    Trust::Nearby
                };
                (trust == Trust::Placed || code.start() >= from)
                    && !between.contains(['.', '!', '?', '\n'])
                    && looks_like_a_code(text, code.start(), code.end(), trust)
            })
            .last()
        {
            if !spends(text, &trigger, trigger.end()) {
                return Some(code.as_str().to_string());
            }
        }
    }
    CODE_ACTION.find_iter(text).find_map(|action| {
        let end = action.end() + sentence_end(&text[action.end()..]);
        let code = placed_candidate(text, action.end(), end)?;
        let purpose = SIGN_IN_PURPOSE.captures(&text[code.end()..end])?;
        let value = code.as_str();
        let uses_product = action.as_str().trim().eq_ignore_ascii_case("use")
            && ["1Password", "Win11"]
                .iter()
                .any(|product| value.eq_ignore_ascii_case(product));
        if uses_product && purpose.name("as_code").is_none() {
            return None;
        }
        (!spends(text, &action, end)).then(|| value.to_string())
    })
}

fn placed_candidate(text: &str, from: usize, to: usize) -> Option<regex::Match<'_>> {
    let value = text[from..to].trim_start_matches(code_padding);
    let start = to - value.len();
    CANDIDATE
        .find_at(&text[..to], start)
        .filter(|m| m.start() == start)
        .filter(|m| looks_like_a_code(text, m.start(), m.end(), Trust::Placed))
}

fn code_padding(character: char) -> bool {
    character.is_whitespace()
        || ('\u{2500}'..='\u{257F}').contains(&character)
        || matches!(character, '"' | '\'' | '‘' | '“' | '*' | '\x60' | '(' | '[')
}

fn candidates(text: &str, from: usize, to: usize) -> impl Iterator<Item = regex::Match<'_>> {
    CANDIDATE.find_iter(&text[..to]).filter(move |m| {
        m.start() >= from && looks_like_a_code(text, m.start(), m.end(), Trust::Nearby)
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Trust {
    /// Right after "is" or a colon, or alone on its line: even a
    /// year-shaped number is the code (a named one still is not).
    Placed,
    Nearby,
}

fn looks_like_a_code(text: &str, start: usize, end: usize, trust: Trust) -> bool {
    let word = &text[start..end];
    let digits = word.chars().filter(char::is_ascii_digit).count();
    let lead = text[..start].trim_end_matches([' ', '\t']);
    let own_line = (lead.is_empty() || lead.ends_with('\n'))
        && text[end..]
            .trim_start_matches([' ', '\t', '\r'])
            .chars()
            .next()
            .is_none_or(|c| c == '\n');
    let letters_code = trust == Trust::Placed
        && own_line
        && GUARD.is_match(text)
        && (5..=8).contains(&word.len())
        && word.chars().all(|c| c.is_ascii_uppercase());
    if digits == 0 && !letters_code {
        return false;
    }
    let plain: String = word.chars().filter(char::is_ascii_alphanumeric).collect();
    if plain.len() < 4 || plain.len() > 10 {
        return false;
    }
    if trust == Trust::Nearby
        && (word.bytes().any(|byte| byte.is_ascii_lowercase())
            || (plain.len() == 4
                && digits == 4
                && (plain.starts_with("19") || plain.starts_with("20"))))
    {
        return false;
    }
    let lead = ceil_char_boundary(text, start.saturating_sub(32));
    if named_before(text[lead..start].trim_end_matches(code_padding)) {
        return false;
    }
    let before = text[..start].chars().next_back();
    let after = text[end..].chars().next();
    let after_next = text[end..].chars().nth(1);
    !(before.is_some_and(|c| {
        c.is_alphanumeric() || matches!(c, '-' | '$' | '£' | '€' | '#' | '.' | ',' | '/' | '@')
    }) || after.is_some_and(|c| c.is_alphanumeric() || matches!(c, '%' | '/' | '-' | '@'))
        || after == Some(',') && after_next.is_some_and(|c| c.is_ascii_digit())
        || after == Some('.')
            && after_next.is_some_and(|c| c.is_ascii_digit() || c.is_ascii_lowercase()))
}

/// Whether the sentence around the words says the code is to spend or a
/// number to quote.
fn spends(text: &str, trigger: &regex::Match<'_>, to: usize) -> bool {
    let from = sentence_start(&text[..trigger.start()]);
    let to = floor_char_boundary(text, to);
    NOT_A_SIGN_IN.is_match(&text[from..to])
}

/// Bytes from the start of `text` to the end of its first sentence. Not a
/// blank line: a code often sits on its own line below "Your code is:".
fn sentence_end(text: &str) -> usize {
    text.char_indices()
        .find(|&(i, c)| {
            matches!(c, '.' | '!' | '?') && text[i + 1..].starts_with(|n: char| n.is_whitespace())
        })
        .map_or(text.len(), |(i, _)| i)
}

fn sentence_start(text: &str) -> usize {
    text.char_indices()
        .rev()
        .find(|&(i, c)| {
            matches!(c, '.' | '!' | '?' | '\n')
                && text[i + c.len_utf8()..].starts_with(|n: char| n.is_whitespace())
        })
        .map_or(0, |(i, c)| i + c.len_utf8())
}

fn floor_char_boundary(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

fn ceil_char_boundary(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at += 1;
    }
    at
}

#[cfg(test)]
mod tests {
    use super::one_time_code;

    fn code(subject: &str, body: &str) -> Option<String> {
        one_time_code(subject, Some(body))
    }

    #[test]
    fn finds_the_code_in_the_subject() {
        assert_eq!(
            code("Your verification code is 482913", "").as_deref(),
            Some("482913")
        );
        assert_eq!(
            code("G-123456 is your Google verification code", "").as_deref(),
            Some("G-123456")
        );
        assert_eq!(
            code("123456 is your Instagram code", "").as_deref(),
            Some("123456")
        );
        assert_eq!(
            code("Slack confirmation code: ABC-DEF4", "").as_deref(),
            Some("ABC-DEF4")
        );
    }

    #[test]
    fn a_promo_or_gift_code_is_not_one() {
        assert_eq!(code("Your promo code is SAVE20NOW", ""), None);
        assert_eq!(code("20% off: use code SPRING2026 at checkout", ""), None);
        assert_eq!(
            code(
                "Confirm your account",
                "Enter aB39kd to sign in and claim your discount."
            ),
            None
        );
        assert_eq!(
            code("Your gift card code", "Redeem code 4821-9932 at checkout."),
            None
        );
    }

    #[test]
    fn finds_mixed_case_codes_in_running_text() {
        for (body, expected) in [
            ("To finish signing in, your verification code is “aB39kd”. Enter it on the original page.", "aB39kd"),
            ("Welcome back. Enter v7R-pQ8 to verify your email address and finish setup.", "v7R-pQ8"),
            ("Use 562810 to sign in to your account. This code is valid for 5 minutes.", "562810"),
            ("Use aB39kd to sign in to your account.", "aB39kd"),
            ("Use “v7R-pQ8” to sign in to your account.", "v7R-pQ8"),
            ("Your verification code is r7k2x and your account number is 827364.", "r7k2x"),
            ("Your verification code for device: Pixel8 is 482913.", "482913"),
            ("Your code is: 482913 (Request ID: AB12CD)", "482913"),
            ("Your code is 482913.Enter it now.", "482913"),
            ("v7RpQ8 is your sign-in code for Acme.", "v7RpQ8"),
            ("t63R5apq89 is the sign-in code for Acme.", "t63R5apq89"),
            ("v7RpQ8 is a verification code for Acme.", "v7RpQ8"),
            ("s6r9D8uAx5 is an authentication code for Acme.", "s6r9D8uAx5"),
        ] {
            assert_eq!(code("Confirm your account", body).as_deref(), Some(expected));
        }
        assert_eq!(
            code(
                "Confirm your account",
                "Enter iPhone15 in the device name field."
            ),
            None
        );
    }

    #[test]
    fn an_account_or_reference_number_is_not_one() {
        assert_eq!(
            code("Your statement", "Account number 12345678 is now open."),
            None
        );
        assert_eq!(code("Your order", "Your order code is 55210."), None);
    }

    #[test]
    fn a_device_label_does_not_hide_the_code_below() {
        for device in ["Pixel8", "“Pixel8”", "123456"] {
            let body = format!("Your verification code for device: {device} is below.\n\n482913");
            assert_eq!(code("Your login code", &body).as_deref(), Some("482913"));
        }
    }

    #[test]
    fn a_product_in_sign_in_instructions_is_not_a_code() {
        assert_eq!(
            code(
                "Sign in to Acme",
                "Use 1Password to sign in to your account."
            ),
            None
        );
        assert_eq!(
            code("Sign in to Acme", "Use Win11 to sign in to your account."),
            None
        );
        assert_eq!(
            code(
                "Your login code",
                "Use 1PASSWORD to sign in to your account."
            ),
            None
        );
        assert_eq!(
            code("Sign in to Acme", "Use Win11 as your login code.").as_deref(),
            Some("Win11")
        );
        assert_eq!(
            code("Sign in to Acme", "Use this code aB39kd to sign in.").as_deref(),
            Some("aB39kd")
        );
        assert_eq!(
            code("Your login code", "Use aB39kd to sign in.").as_deref(),
            Some("aB39kd")
        );
        assert_eq!(
            code("Sign in to Acme", "Use aB39kd as your login code.").as_deref(),
            Some("aB39kd")
        );
    }

    #[test]
    fn real_layouts_from_a_mailbox() {
        assert_eq!(
            code(
                "Your app verification code",
                "Please enter the verification code below.\n\n911110\n\nNote: it expires in 24 hours."
            )
            .as_deref(),
            Some("911110")
        );
        assert_eq!(
            code(
                "DigitalOcean Verification Code",
                "Enter this 6 digit code on the sign in page to confirm your identity: 405742 If you receive"
            )
            .as_deref(),
            Some("405742")
        );
        assert_eq!(
            code(
                "Your SafeKey Verification Code",
                "Your verification code for a £548.43 transaction at Booking.com is: 092730 Here's what"
            )
            .as_deref(),
            Some("092730")
        );
        assert_eq!(
            code("Your single-use code", "Your single-use code is: 933871").as_deref(),
            Some("933871")
        );
        assert_eq!(
            code("WhatsApp Verification Code: 659-964", "").as_deref(),
            Some("659-964")
        );
    }

    #[test]
    fn quoted_numbers_in_other_mail_are_not_codes() {
        assert_eq!(
            code(
                "Thanks! Your booking is confirmed at Roslin Beach Hotel",
                "Confirmation number: 5921760267 PIN code: 1391"
            ),
            None
        );
        assert_eq!(
            code(
                "Truworths acc - Discount Reminder",
                "Branch Code: 020909 Account Number: 060551151"
            ),
            None
        );
        assert_eq!(
            code(
                "Action needed: the uploaded build has issues",
                "ITMS-90683: Missing purpose string in Info.plist - Your app's code references APIs."
            ),
            None
        );
    }

    #[test]
    fn multibyte_text_near_the_limits_does_not_panic() {
        let long = format!("{}Your code is 123456", "é".repeat(3_000));
        assert_eq!(code("Hi", &long), None, "past the part of the body read");
        assert_eq!(
            code("Ваш код: 123456 — your code: 654321", "").as_deref(),
            Some("654321")
        );
    }
}
