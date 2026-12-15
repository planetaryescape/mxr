//! Sorts an email into the piles it belongs to: messages from people, todos,
//! notices, newsletters and records. An email can belong to more than one.
//!
//! It reads the headers, the sender's address and name, the subject, the text
//! and the names of the attached files, adds up fitted weights, and gives the
//! sign that counted most as its reason. It runs on the device, calls no
//! service and reads no clock, so the same email always gets the same answer.
//!
//! ```
//! use mail_judge::{judge, Email, Headers, Pile, Relationship, Text};
//!
//! let verdict = judge(
//!     &Email {
//!         from_name: "Corner Shop",
//!         from_address: "billing@cornershop.example",
//!         subject: "Your receipt from Corner Shop",
//!         headers: &Headers::parse("Auto-Submitted: auto-generated\r\n"),
//!         text: &Text::plain("Thank you for your order 5521. Total paid: £18.40."),
//!         files: &["receipt-5521.pdf"],
//!         ..Email::default()
//!     },
//!     &Relationship::default(),
//! );
//!
//! assert_eq!(verdict.main.pile, Pile::Notices);
//! assert!(verdict.holds(Pile::Records));
//! for placed in verdict.piles() {
//!     println!("{:?}: {:?}", placed.pile, placed.reason);
//! }
//! ```

mod address;
mod cues;
mod headers;
mod notices;
mod sender;
mod signs;
mod text;
#[cfg(feature = "training")]
pub mod training;
mod weights;
mod words;

pub use address::{address_hint, no_reply_address, role_address, AddressHint};
pub use cues::Cue;
pub use headers::{has_reply_reference, header_values, normalize_list_id, Headers};
pub use mail_signs::page_text;
pub use sender::repeats_subjects;
pub use signs::{Reason, Sign};
pub use text::Text;

use signs::{observe, Signs, SIGN_COUNT};
use weights::{BIAS, WEIGHTS};
use words::WordScores;

const SURE: f32 = 0.8;
const ALSO: f32 = 0.2;
const HOLDS: f32 = 0.4;
const PILES: usize = Pile::ALL.len();
const HOMES: usize = 3;

/// One email. Every field has a default, so give what you have.
#[derive(Debug, Clone, Copy)]
pub struct Email<'a> {
    /// The display name in `From`.
    pub from_name: &'a str,
    /// The address in `From`.
    pub from_address: &'a str,
    /// The subject, decoded.
    pub subject: &'a str,
    /// How many addresses are in `To` and `Cc`. 0 when you do not know.
    pub recipients: usize,
    /// What the headers say.
    pub headers: &'a Headers,
    /// What the body says.
    pub text: &'a Text,
    /// The names of the attached files. Leave out images that the body shows.
    pub files: &'a [&'a str],
}

static NO_HEADERS: Headers = Headers::NONE;
static NO_TEXT: Text = Text::NONE;

impl Default for Email<'_> {
    fn default() -> Self {
        Self {
            from_name: "",
            from_address: "",
            subject: "",
            recipients: 0,
            headers: &NO_HEADERS,
            text: &NO_TEXT,
            files: &[],
        }
    }
}

/// What you know about the sender that the email does not say. The default is
/// a stranger. Each fact you can give makes the answer better.
#[derive(Debug, Clone, Copy, Default)]
pub struct Relationship {
    /// You have written to this address before.
    pub wrote_to_sender: bool,
    /// The conversation has an email from you in it.
    pub answers_you: bool,
    /// The sender's domain is your organisation's domain.
    pub same_organisation: bool,
    /// The email asks you, by name or alone, to do something.
    pub asks_you: bool,
    /// One of your addresses is in `To` or `Cc`. `None` when you do not know.
    pub addressed_to_you: Option<bool>,
    /// The sender's recent emails repeat the same few subjects. See
    /// [`repeats_subjects`].
    pub repeats_subjects: bool,
}

/// A place to show an email. `Messages`, `Notices` and `Newsletters` say who
/// is behind it, and every email belongs to one of them. `Todos` and `Records`
/// say what it is good for, and an email can belong to both, one or neither.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Pile {
    /// A person wrote it, to you or to a small group.
    Messages,
    /// A system sent it because of something you did or have: a receipt, a
    /// code, a booking, an alert.
    Notices,
    /// It went to many people: a newsletter, an offer, an announcement.
    Newsletters,
    /// It leaves you with something to do: a bill to pay, a form to sign, a
    /// question that somebody waits on.
    Todos,
    /// It holds something to find again in a year: a receipt, a contract, a
    /// booking, a certificate.
    Records,
}

impl Pile {
    /// Every pile, in the order of [`Verdict::odds`].
    pub const ALL: [Self; 5] = [
        Self::Messages,
        Self::Notices,
        Self::Newsletters,
        Self::Todos,
        Self::Records,
    ];
}

/// What an email is for, when its text has a form that says so.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Purpose {
    /// A bill or an invoice with a reference, a date and an amount.
    BillingDocument,
    /// Sent for information, with no request.
    Informational,
}

/// One pile that an email belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placement {
    /// The pile.
    pub pile: Pile,
    /// False when the evidence is thin. Treat the pile as a guess then.
    pub sure: bool,
    /// The sign that counted most. `None` when only single words decided.
    pub reason: Option<Reason>,
}

/// The judgment of one email.
#[derive(Debug, Clone, PartialEq)]
pub struct Verdict {
    /// Messages, Notices or Newsletters: the one that costs you least if it is
    /// wrong. Burying a person's email costs more than showing a newsletter,
    /// so this is not always the one with the highest odds.
    pub main: Placement,
    /// The other piles it belongs to, such as Records for a receipt. Empty for
    /// most emails.
    pub others: Vec<Placement>,
    /// The odds of each pile, in the order of [`Pile::ALL`]. The first three
    /// add up to 1. Todos and Records each stand alone.
    pub odds: [f32; 5],
}

impl Verdict {
    /// Every pile the email belongs to, the main one first.
    pub fn piles(&self) -> impl Iterator<Item = &Placement> {
        std::iter::once(&self.main).chain(&self.others)
    }

    /// The email belongs to this pile.
    pub fn holds(&self, pile: Pile) -> bool {
        self.piles().any(|placed| placed.pile == pile)
    }
}

impl Email<'_> {
    /// What this email is for, when its text has a form that says so.
    pub fn purpose(&self, you: &Relationship) -> Option<Purpose> {
        if you.asks_you {
            return None;
        }
        if self.text.billing {
            return Some(Purpose::BillingDocument);
        }
        let several = self.recipients > 1;
        let authored = self.text.authored();
        let delivers_report = || {
            self.subject
                .to_lowercase()
                .split(|c: char| !c.is_alphabetic())
                .any(|word| word == "report")
                && ["attached", "report below", "report is available"]
                    .iter()
                    .any(|phrase| authored.contains(phrase))
        };
        ((self.text.informs && (several || !self.headers.is_reply))
            || (several && delivers_report()))
        .then_some(Purpose::Informational)
    }
}

const COST: [[f32; 3]; 3] = [[0.0, 6.0, 10.0], [2.0, 0.0, 4.0], [2.0, 1.0, 0.0]];

/// Judges one email.
pub fn judge(email: &Email<'_>, you: &Relationship) -> Verdict {
    decide(&observe(email, you))
}

fn strongest(signs: &Signs, pile: usize, rivals: &[usize]) -> Option<Reason> {
    let pull = |index: usize| {
        let weights = WEIGHTS
            .get(index)
            .map_or([0.0; PILES], |weights| weights.map(f32::from));
        let others = rivals
            .iter()
            .filter(|other| **other != pile)
            .map(|other| weights[*other])
            .reduce(f32::max)
            .unwrap_or(0.0);
        f32::from(signs.counts[index]) * (weights[pile] - others)
    };
    (0..SIGN_COUNT)
        .filter(|index| signs.counts[*index] > 0 && pull(*index) > 0.0)
        .max_by(|a, b| pull(*a).total_cmp(&pull(*b)))
        .map(Reason::at)
}

fn decide(signs: &Signs) -> Verdict {
    let mut scores = signs.words.plus(WordScores(BIAS.map(f32::from))).0;
    for (count, weights) in signs.counts.iter().zip(WEIGHTS) {
        for (score, weight) in scores.iter_mut().zip(weights) {
            *score += f32::from(*count) * f32::from(*weight);
        }
    }
    if signs.barred.is_some() {
        scores[0] = f32::NEG_INFINITY;
    }
    let highest = scores[..HOMES].iter().copied().fold(f32::MIN, f32::max);
    let total: f32 = scores[..HOMES]
        .iter()
        .map(|score| ((score - highest) / 10.0).exp())
        .sum();
    let mut odds = scores.map(|score| 1.0 / (1.0 + (-score / 10.0).exp()));
    for (share, score) in odds.iter_mut().zip(scores).take(HOMES) {
        *share = ((score - highest) / 10.0).exp() / total;
    }
    let expected = |home: usize| -> f32 {
        (0..HOMES)
            .map(|truth| odds[truth] * COST[truth][home])
            .sum()
    };
    let best = (usize::from(signs.barred.is_some())..HOMES)
        .min_by(|a, b| expected(*a).total_cmp(&expected(*b)))
        .unwrap_or(0);
    let reason = strongest(signs, best, &[0, 1, 2]).or_else(|| signs.barred.map(Reason::Sign));
    let second = (0..HOMES)
        .filter(|home| *home != best && odds[*home] >= ALSO)
        .max_by(|a, b| odds[*a].total_cmp(&odds[*b]))
        .and_then(|home| Some((home, Some(strongest(signs, home, &[best])?))));
    let uses = (HOMES..PILES)
        .filter(|pile| odds[*pile] >= HOLDS)
        .map(|pile| (pile, strongest(signs, pile, &[])));
    Verdict {
        main: Placement {
            pile: Pile::ALL[best],
            sure: reason.is_some() && odds[best] >= SURE,
            reason,
        },
        others: second
            .into_iter()
            .chain(uses)
            .map(|(pile, reason)| Placement {
                pile: Pile::ALL[pile],
                sure: odds[pile] >= SURE,
                reason,
            })
            .collect(),
        odds,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mixed(seen: &[Sign], words: [f32; PILES], barred: Option<Sign>) -> Verdict {
        let mut counts = [0; SIGN_COUNT];
        let mut scores = BIAS.map(|bias| -f32::from(bias));
        for sign in seen {
            counts[*sign as usize] = 1;
            for (score, weight) in scores.iter_mut().zip(WEIGHTS[*sign as usize]) {
                *score -= f32::from(weight);
            }
        }
        for (score, word) in scores.iter_mut().zip(words) {
            *score += word;
        }
        decide(&Signs {
            counts,
            words: WordScores(scores),
            barred,
        })
    }

    const NO_USE: [f32; PILES] = [0.0, 0.0, 0.0, -60.0, -60.0];

    #[test]
    fn every_sign_has_a_weight() {
        assert_eq!(WEIGHTS.len(), SIGN_COUNT, "run training/fit.py write");
    }

    #[test]
    fn an_email_with_nothing_known_is_a_guess() {
        let verdict = judge(&Email::default(), &Relationship::default());
        assert!(!verdict.main.sure);
        assert!((verdict.odds[..HOMES].iter().sum::<f32>() - 1.0).abs() < 1e-5);
    }

    #[test]
    fn a_second_sender_pile_has_a_reason_and_is_never_the_first_or_barred() {
        let seen = [Sign::PersonName, Sign::Campaign];
        let verdict = mixed(&seen, NO_USE, None);
        assert_eq!(
            verdict.others.len(),
            1,
            "equal odds and a sign for each pile"
        );
        assert_ne!(verdict.others[0].pile, verdict.main.pile);
        assert!(verdict.others[0].reason.is_some());
        let barred = mixed(&seen, NO_USE, Some(Sign::AutoReply));
        assert!(!barred.holds(Pile::Messages));
        let clear = mixed(&seen, [0.0, 60.0, 0.0, -60.0, -60.0], None);
        assert_eq!((clear.main.pile, clear.others), (Pile::Notices, Vec::new()));
        assert_eq!(
            mixed(&[], NO_USE, None).others,
            Vec::new(),
            "nothing points to it"
        );
    }

    #[test]
    fn todos_and_records_join_the_main_pile_and_do_not_move_it() {
        let verdict = mixed(&[], [60.0, 0.0, 0.0, 60.0, 0.0], None);
        let piles: Vec<_> = verdict
            .piles()
            .map(|placed| (placed.pile, placed.sure))
            .collect();
        assert_eq!(piles[0].0, Pile::Messages);
        assert_eq!(piles[1..], [(Pile::Todos, true), (Pile::Records, false)]);
        assert!(verdict.holds(Pile::Records) && !verdict.holds(Pile::Newsletters));
    }
}

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;
