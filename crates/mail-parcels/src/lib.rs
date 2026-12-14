//! Finds the parcel in an email: what is true of it now, its tracking number,
//! its order number and its courier.
//!
//! The crate runs on the device: it calls no service, reads no clock and keeps
//! no state.
//!
//! ```
//! use mail_parcels::{find_parcel, Email, Stage};
//!
//! let parcel = find_parcel(&Email {
//!     sender: "Northside Lamps northside.example",
//!     subject: "Your order is on its way",
//!     texts: &["Good news, we posted your lamp today.\n\
//!         Order number: 48210\n\
//!         Royal Mail tracking number: AB 1234 5678 9GB"],
//! })
//! .unwrap();
//!
//! assert_eq!(parcel.stage, Stage::Moving);
//! assert_eq!(parcel.order.as_deref(), Some("48210"));
//! assert_eq!(parcel.tracking.as_deref(), Some("AB123456789GB"));
//! assert_eq!(parcel.courier, Some("Royal Mail"));
//! ```

macro_rules! month {
    () => {
        r"(?:jan(?:uary)?|feb(?:ruary)?|mar(?:ch)?|apr(?:il)?|may|june?|july?|aug(?:ust)?|sept?(?:ember)?|oct(?:ober)?|nov(?:ember)?|dec(?:ember)?)"
    };
}

mod arrival;
mod couriers;
mod cues;
mod email;
mod signs;
#[cfg(feature = "training")]
pub mod training;
mod values;
mod weights;

use arrival::{HOURS, WHEN_CUES};
use cues::THING_CUES;
use mail_signs::{bucket, opening, Page, Value};
use weights::BUCKETS;

const READ: usize = 8_000;
const READ_SUBJECT: usize = 500;
/// A text shorter than this is a line such as "View in your browser". The next
/// text says what the email is about.
const ENOUGH: usize = 40;
const SHOW: f32 = 0.7;
const SHOW_NUMBER: f32 = 0.0;

/// What the email has. Leave a field empty when you do not know it.
#[derive(Debug, Clone, Copy, Default)]
pub struct Email<'a> {
    /// The sender's name and domain, in any form.
    pub sender: &'a str,
    /// The subject.
    pub subject: &'a str,
    /// Each text that the email has: the visible text of its HTML page with
    /// the line breaks that a reader sees, then its plain text.
    pub texts: &'a [&'a str],
}

/// Goods on their way to the reader of the email.
#[derive(Debug, Clone, PartialEq)]
pub struct Parcel {
    /// What the email says is true now.
    pub stage: Stage,
    /// The number that the courier uses, in capitals and without spaces.
    pub tracking: Option<String>,
    /// The shop's order number, as the email shows it.
    pub order: Option<String>,
    /// The company that carries it, when a name or the form of the tracking
    /// number shows it.
    pub courier: Option<&'static str>,
    /// When it arrives, or the last day to collect it. A delivered parcel has
    /// none.
    pub arrival: Option<Arrival>,
    /// The odds, from 0 to 1, that the email is about a parcel. Below 0.7
    /// [`find_parcel`] returns nothing.
    pub odds: f32,
}

/// The words of the email that say when a parcel arrives, such as "tomorrow"
/// or "Thursday 12 May". Read them from the day the email was sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arrival {
    /// The day, or the first day.
    pub day: String,
    /// The last day, when the email gives two.
    pub last_day: Option<String>,
    /// The start of the hours, such as "10:30am".
    pub from: Option<String>,
    /// The end of the hours.
    pub until: Option<String>,
}

/// Where a parcel is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Stage {
    /// The order is confirmed, and nothing is packed.
    Ordered,
    /// The shop packs it, or the courier expects it.
    Preparing,
    /// It left the shop.
    Moving,
    /// The driver has it, or it arrives today.
    Today,
    /// The courier came and could not deliver it.
    Missed,
    /// It waits for the reader to collect it.
    Collect,
    /// The reader has it.
    Delivered,
    /// It is late, lost, damaged or held, or it needs a payment or an address.
    Problem,
    /// It goes back to the sender.
    Back,
    /// The order or the delivery is cancelled.
    Cancelled,
}

impl Stage {
    /// Every stage, in the order that a parcel goes through them.
    pub const ALL: [Self; 10] = [
        Self::Ordered,
        Self::Preparing,
        Self::Moving,
        Self::Today,
        Self::Missed,
        Self::Collect,
        Self::Delivered,
        Self::Problem,
        Self::Back,
        Self::Cancelled,
    ];
}

/// Finds the parcel that an email is about.
///
/// It returns nothing for an advert, a digital purchase, a hot meal or
/// groceries, goods that the reader sends back, or goods that the reader sends
/// to somebody else.
pub fn find_parcel(email: &Email) -> Option<Parcel> {
    let texts = email.texts;
    let chosen = texts
        .iter()
        .position(|text| text.trim().len() >= ENOUGH)
        .or_else(|| (0..texts.len()).max_by_key(|index| texts[*index].len()));
    let first = Read::new(email, chosen.map_or("", |index| texts[index]));
    let odds = first.odds();
    if odds < SHOW {
        return None;
    }
    let stage = highest(&weights::stages(&first.signs));
    let Read {
        mut tracking,
        mut order,
        mut day,
        mut hours,
        named,
        ..
    } = first;
    for (index, text) in texts.iter().enumerate() {
        if Some(index) == chosen || text.trim().is_empty() {
            continue;
        }
        let more = Read::new(email, text);
        tracking.keep_best(more.tracking);
        order.keep_best(more.order);
        day.keep_best(more.day);
        hours.keep_best(more.hours);
    }
    let tracking = tracking.shown().map(|number| bare(&number));
    let courier = couriers::sending(email.sender)
        .or_else(|| couriers::from_number(tracking.as_deref()?))
        .or(named);
    let stage = Stage::ALL[stage];
    let arrival = day
        .shown()
        .filter(|_| stage != Stage::Delivered)
        .map(|day| arrival::read(&day, hours.shown()));
    Some(Parcel {
        stage,
        arrival,
        courier,
        tracking,
        order: order.shown(),
        odds,
    })
}

struct Read {
    signs: Vec<usize>,
    tracking: Best,
    order: Best,
    day: Best,
    hours: Best,
    named: Option<&'static str>,
}

impl Read {
    /// How sure it is that the email is about a parcel.
    fn odds(&self) -> f32 {
        odds(&weights::kinds(&self.signs))[0]
    }

    fn new(email: &Email, text: &str) -> Self {
        let (joined, subject_end) = joined(email.subject, text);
        let values = values::find(&joined);
        let signs = places(email::observe(
            email.sender,
            &joined[..subject_end],
            &joined[subject_end..],
            &values,
        ));
        let named = couriers::named(&joined);
        let days = Page::new(&WHEN_CUES, &joined, subject_end, arrival::find(&joined));
        let (mut day, mut hours) = (Best::default(), Best::default());
        for value in &days.values {
            let [score] = weights::times(&places(days.signs(value)));
            if value.shape == HOURS {
                hours.offer(score, value);
            } else {
                day.offer(score, value);
            }
        }
        let page = Page::new(&THING_CUES, &joined, subject_end, values);
        let (mut tracking, mut order) = (Best::default(), Best::default());
        for value in &page.values {
            let [a_tracking, an_order] = weights::numbers(&places(signs::observe(&page, value)));
            tracking.offer(a_tracking, value);
            order.offer(an_order, value);
        }
        Self {
            signs,
            tracking,
            order,
            day,
            hours,
            named,
        }
    }
}

/// The value with the highest score so far.
#[derive(Default)]
struct Best(Option<(f32, String)>);

impl Best {
    fn offer(&mut self, score: f32, value: &Value) {
        if self.0.as_ref().is_none_or(|(best, _)| score > *best) {
            self.0 = Some((score, value.value.clone()));
        }
    }

    fn keep_best(&mut self, other: Self) {
        if let Some((score, value)) = other.0 {
            if self.0.as_ref().is_none_or(|(best, _)| score > *best) {
                self.0 = Some((score, value));
            }
        }
    }

    fn shown(self) -> Option<String> {
        self.0
            .filter(|(score, _)| *score >= SHOW_NUMBER)
            .map(|(_, value)| value)
    }
}

fn places(signs: Vec<String>) -> Vec<usize> {
    signs.iter().map(|sign| bucket(sign, BUCKETS)).collect()
}

fn odds<const N: usize>(scores: &[f32; N]) -> [f32; N] {
    let top = scores.iter().copied().fold(f32::MIN, f32::max);
    let raised = scores.map(|score| (score - top).exp());
    let total: f32 = raised.iter().sum();
    raised.map(|share| share / total)
}

fn highest(scores: &[f32]) -> usize {
    (0..scores.len())
        .max_by(|a, b| scores[*a].total_cmp(&scores[*b]))
        .unwrap_or_default()
}

fn bare(number: &str) -> String {
    number
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_uppercase()
}

fn joined(subject: &str, text: &str) -> (String, usize) {
    let subject = seen(&opening(subject, READ_SUBJECT).replace(['\r', '\n'], " "));
    (
        format!("{subject}\n{}", seen(opening(text, READ))),
        subject.len(),
    )
}

/// The text without its invisible characters. Shops wrap order numbers in
/// marks for the direction of writing.
fn seen(text: &str) -> String {
    text.chars()
        .filter(|c| {
            !matches!(c,
                '\u{ad}' | '\u{34f}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}' | '\u{feff}')
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(sender: &str, texts: &[&str]) -> Parcel {
        find_parcel(&Email {
            sender,
            subject: "Your parcel is on its way",
            texts,
        })
        .expect("a parcel")
    }

    #[test]
    fn the_plain_text_is_read_when_the_page_has_one_short_line() {
        let parcel = read(
            "Northside Lamps northside.example",
            &[
                "View this email in your browser",
                "Good news, we posted your lamp today.\nOrder number: 48210\n\
                 Tracking number: AB123456789GB",
            ],
        );
        assert_eq!(parcel.order.as_deref(), Some("48210"));
        assert_eq!(parcel.tracking.as_deref(), Some("AB123456789GB"));
    }

    #[test]
    fn a_short_first_line_still_gives_its_number() {
        let parcel = read(
            "Northside Lamps northside.example",
            &[
                "Order number: 48210",
                "Good news, we posted your lamp today and it is on its way to you.",
            ],
        );
        assert_eq!(parcel.order.as_deref(), Some("48210"));
    }

    #[test]
    fn the_courier_that_sends_the_email_comes_before_the_form_of_the_number() {
        let text = "Your parcel is on its way to you.\nTracking number: JJD0002233445566778";
        assert_eq!(read("DHL dhl.example", &[text]).courier, Some("DHL"));
        assert_eq!(read("Yodel yodel.example", &[text]).courier, Some("Yodel"));
        assert_eq!(read("Northside northside.example", &[text]).courier, None);
    }
}

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;
