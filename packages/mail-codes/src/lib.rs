//! Finds the code in an email that asks you to sign in or to confirm something.
//!
//! The code can be digits, letters, both, or words with hyphens, and the email
//! does not have to call it a code. The crate runs on the device: it calls no
//! service, reads no clock and keeps no state.
//!
//! ```
//! use mail_codes::find_code;
//!
//! let found = find_code(
//!     "Sign in to Northside",
//!     &["Enter this to finish signing in:\n\n157 392\n\nIt stops working in 10 minutes."],
//! );
//! assert_eq!(found.unwrap().code, "157392");
//!
//! let order = find_code("Order 882154 is on its way", &["Your order number is 882154."]);
//! assert!(order.is_none());
//! ```

mod candidates;
mod cues;
mod pairs;
mod signs;
#[cfg(feature = "training")]
pub mod training;
mod weights;

use cues::LEXICON;
pub use mail_signs::page_text;
use mail_signs::{opening, Page};
use weights::{BIAS, WEIGHTS};

const READ: usize = 6_000;
const READ_SUBJECT: usize = 500;
const SCALE: f32 = 10.0;
const SHOW: f32 = 2.2;

/// A code that an email gives its reader.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    /// The code to copy. Spaces that only group the characters are gone, and
    /// hyphens stay.
    pub code: String,
    /// The odds, from 0 to 1, that this is the code. Below about 0.90
    /// [`find_code`] returns nothing.
    pub odds: f32,
    /// Which of the texts holds it, from 0. An email can give it in the
    /// subject alone, and then there is none.
    pub text: Option<usize>,
}

/// Finds the code to type or paste now, if the email gives one.
///
/// Pass each text that the email has: its plain text, and the visible text of
/// its HTML page from [`page_text`]. Keep the line breaks. Senders often put
/// the code in only one of them.
///
/// It returns nothing for an order number, a booking reference, a voucher, a
/// meeting passcode, or an email that only talks about codes.
pub fn find_code(subject: &str, texts: &[&str]) -> Option<Found> {
    let mut best: Option<(f32, Found)> = None;
    for (at, text) in texts.iter().enumerate() {
        if !text.trim().is_empty() {
            consider(subject, text, at, &mut best);
        }
    }
    if best.is_none() {
        consider(subject, "", 0, &mut best);
    }
    best.filter(|(score, _)| *score >= SHOW)
        .map(|(_, found)| found)
}

/// Reads an explicit `OTP-Token` email header value, if present and well-formed.
pub fn find_code_in_headers<S: AsRef<str>>(headers: &[(S, S)]) -> Option<Found> {
    for (name, value) in headers {
        if !name.as_ref().eq_ignore_ascii_case("otp-token") {
            continue;
        }
        let code: String = value
            .as_ref()
            .trim()
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        let valid = (3..=32).contains(&code.len())
            && code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        if valid {
            return Some(Found {
                code,
                odds: 1.0,
                text: None,
            });
        }
    }
    None
}

fn consider(subject: &str, text: &str, at: usize, best: &mut Option<(f32, Found)>) {
    let (text, subject_end) = joined(subject, text);
    let values = candidates::find(&text);
    if values.is_empty() {
        return;
    }
    let page = Page::new(&LEXICON, &text, subject_end, values);
    for candidate in &page.values {
        let total: i32 = signs::buckets(&page, &text, candidate)
            .into_iter()
            .map(|bucket| i32::from(WEIGHTS[bucket] as i8))
            .sum();
        let score = (total + BIAS) as f32 / SCALE;
        if best.as_ref().is_none_or(|(highest, _)| score > *highest) {
            let found = Found {
                code: candidate.value.clone(),
                odds: 1.0 / (1.0 + (-score).exp()),
                text: (candidate.at.start >= subject_end).then_some(at),
            };
            *best = Some((score, found));
        }
    }
}

fn joined(subject: &str, text: &str) -> (String, usize) {
    let subject = opening(subject, READ_SUBJECT).replace(['\r', '\n'], " ");
    (format!("{subject}\n{}", opening(text, READ)), subject.len())
}

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;
