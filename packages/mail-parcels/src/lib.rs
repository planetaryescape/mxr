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
        r"(?:jan(?:uary|uar|vier|uari)?|feb(?:ruary|ruar|braio)?|f[eé]vr?(?:ier)?|fev(?:ereiro)?|mar(?:ch|zo|s)?|m[aä]rz|maart|apr(?:il|ile)?|avr(?:il)?|abr(?:il)?|mayo?|mai|maggio|mei|june?|juni|juin|junho|giugno|july?|juli|juil(?:let)?|julho|luglio|aug(?:ust|usto)?|ao[uû]t|ago(?:sto)?|sept?(?:ember|embre)?|set(?:embro|tembre)?|oct(?:ober|obre|ubre)?|okt(?:ober)?|out(?:ubro)?|ott(?:obre)?|nov(?:ember|embre|iembre|embro)?|dec(?:ember|embre)?|d[eé]c(?:embre)?|dez(?:ember|embro)?|dic(?:iembre|embre)?)"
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
use mail_signs::{opening, Page, Value};
use weights::BUCKETS;

const READ: usize = 8_000;
const RAW_SCAN: usize = 32_000;
const READ_SUBJECT: usize = 500;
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

/// What kind of email the scorer sees.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Kind {
    Parcel,
    Meal,
    Return,
    Sent,
    None,
}

impl Kind {
    pub const ALL: [Self; 5] = [
        Self::Parcel,
        Self::Meal,
        Self::Return,
        Self::Sent,
        Self::None,
    ];
}

/// Full scoring result for an email, including uncertain probabilities, stage
/// margin, and every positive-scoring tracking candidate.
#[derive(Debug, Clone, PartialEq)]
pub struct Assessment {
    pub kind: Kind,
    pub kind_odds: [f32; 5],
    pub parcel_odds: f32,
    pub stage: Stage,
    pub stage_odds: f32,
    pub stage_margin: f32,
    pub tracking: Option<String>,
    pub tracking_numbers: Vec<String>,
    pub order: Option<String>,
    pub courier: Option<&'static str>,
    pub arrival: Option<Arrival>,
    pub parcel: Option<Parcel>,
}

/// Finds the parcel that an email is about.
///
/// It returns nothing for an advert, a digital purchase, a hot meal or
/// groceries, goods that the reader sends back, or goods that the reader sends
/// to somebody else.
pub fn find_parcel(email: &Email) -> Option<Parcel> {
    assess_parcel(email).parcel
}

/// Scores an email for parcel kind, stage, numbers, courier, and arrival, even
/// when its parcel probability stays below the display threshold.
pub fn assess_parcel(email: &Email) -> Assessment {
    let texts = email.texts;
    let primary = texts
        .iter()
        .position(|text| seen_opening(text, ENOUGH).len() >= ENOUGH)
        .or_else(|| (0..texts.len()).max_by_key(|index| texts[*index].len()));
    let mut best_scan = match primary {
        Some(index) => (Some(index), Scan::new(email, texts[index])),
        None => (None, Scan::new(email, "")),
    };
    if best_scan.1.parcel_odds() < SHOW {
        for (index, text) in texts.iter().enumerate() {
            if Some(index) == primary || text.trim().is_empty() {
                continue;
            }
            let alt = Scan::new(email, text);
            if alt.parcel_odds() > best_scan.1.parcel_odds() {
                best_scan = (Some(index), alt);
                if best_scan.1.parcel_odds() >= SHOW {
                    break;
                }
            }
        }
    }
    let (chosen, scan) = best_scan;
    let kind_odds = scan.kind_odds();
    let parcel_odds = kind_odds[0];
    let kind = Kind::ALL[highest(&kind_odds)];
    let stage_probs = odds(&weights::stages(&scan.signs));
    let (stage_index, stage_odds, stage_margin) = top_two(&stage_probs);
    let stage = Stage::ALL[stage_index];
    let Extracted {
        mut tracking,
        mut tracking_candidates,
        mut order,
        mut day,
        mut hours,
        mut named,
    } = scan.extract();
    for (index, text) in texts.iter().enumerate() {
        if Some(index) == chosen || text.trim().is_empty() {
            continue;
        }
        let more = extract_details(email.subject, text);
        tracking.keep_best(more.tracking);
        tracking_candidates.extend(more.tracking_candidates);
        order.keep_best(more.order);
        day.keep_best(more.day);
        hours.keep_best(more.hours);
        if named.is_none() {
            named = more.named;
        }
    }
    tracking_candidates.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut tracking_numbers = Vec::new();
    for (score, raw) in tracking_candidates {
        if score < SHOW_NUMBER {
            continue;
        }
        let normalized = bare(&raw);
        if !normalized.is_empty() && !tracking_numbers.contains(&normalized) {
            tracking_numbers.push(normalized);
        }
    }
    let tracking = tracking.shown().map(|number| bare(&number));
    if let Some(best) = &tracking {
        if let Some(pos) = tracking_numbers.iter().position(|n| n == best) {
            if pos > 0 {
                let item = tracking_numbers.remove(pos);
                tracking_numbers.insert(0, item);
            }
        } else {
            tracking_numbers.insert(0, best.clone());
        }
    }
    let courier = couriers::sending(email.sender)
        .or_else(|| couriers::from_number(tracking.as_deref()?))
        .or(named);
    let order = order.shown();
    let arrival = day
        .shown()
        .filter(|_| stage != Stage::Delivered)
        .map(|day| arrival::read(&day, hours.shown()));
    let parcel = (parcel_odds >= SHOW).then(|| Parcel {
        stage,
        arrival: arrival.clone(),
        courier,
        tracking: tracking.clone(),
        order: order.clone(),
        odds: parcel_odds,
    });
    Assessment {
        kind,
        kind_odds,
        parcel_odds,
        stage,
        stage_odds,
        stage_margin,
        tracking,
        tracking_numbers,
        order,
        courier,
        arrival,
        parcel,
    }
}

struct Scan {
    joined: String,
    subject_end: usize,
    values: Vec<Value>,
    signs: Vec<usize>,
}

struct Extracted {
    tracking: Best,
    tracking_candidates: Vec<(f32, String)>,
    order: Best,
    day: Best,
    hours: Best,
    named: Option<&'static str>,
}

impl Scan {
    fn new(email: &Email, text: &str) -> Self {
        let (joined, subject_end) = joined(email.subject, text);
        let values = values::find(&joined);
        let signs = email::buckets(
            email.sender,
            &joined[..subject_end],
            &joined[subject_end..],
            &values,
        );
        Self {
            joined,
            subject_end,
            values,
            signs,
        }
    }

    fn kind_odds(&self) -> [f32; 5] {
        odds(&weights::kinds(&self.signs))
    }

    fn parcel_odds(&self) -> f32 {
        self.kind_odds()[0]
    }

    fn extract(self) -> Extracted {
        extract_from(&self.joined, self.subject_end, self.values)
    }
}

fn extract_details(subject: &str, text: &str) -> Extracted {
    let (joined, subject_end) = joined(subject, text);
    let values = values::find(&joined);
    extract_from(&joined, subject_end, values)
}

fn extract_from(joined: &str, subject_end: usize, values: Vec<Value>) -> Extracted {
    let named = couriers::named(joined);
    let days_found = arrival::find(joined);
    let (mut day, mut hours) = (Best::default(), Best::default());
    if !days_found.is_empty() {
        let days = Page::new(&WHEN_CUES, joined, subject_end, days_found);
        for value in &days.values {
            let [score] = weights::times(&days.sign_buckets(value, BUCKETS, |_| {}));
            if value.shape == HOURS {
                hours.offer(score, value);
            } else {
                day.offer(score, value);
            }
        }
    }
    let (mut tracking, mut order) = (Best::default(), Best::default());
    let mut tracking_candidates = Vec::new();
    if !values.is_empty() {
        let page = Page::new(&THING_CUES, joined, subject_end, values);
        for value in &page.values {
            let [a_tracking, an_order] = weights::numbers(&signs::buckets(&page, value));
            tracking.offer(a_tracking, value);
            if a_tracking >= SHOW_NUMBER {
                tracking_candidates.push((a_tracking, value.value.clone()));
            }
            order.offer(an_order, value);
        }
    }
    Extracted {
        tracking,
        tracking_candidates,
        order,
        day,
        hours,
        named,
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

fn top_two(scores: &[f32]) -> (usize, f32, f32) {
    let mut best_i = 0;
    let mut best = f32::NEG_INFINITY;
    let mut second = f32::NEG_INFINITY;
    for (i, &score) in scores.iter().enumerate() {
        if score > best {
            second = best;
            best = score;
            best_i = i;
        } else if score > second {
            second = score;
        }
    }
    let margin = if second.is_finite() {
        (best - second).max(0.0)
    } else {
        best
    };
    (best_i, best, margin)
}

fn bare(number: &str) -> String {
    number
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_uppercase()
}

fn joined(subject: &str, text: &str) -> (String, usize) {
    let subject = seen_opening(&subject.replace(['\r', '\n'], " "), READ_SUBJECT);
    let body = seen_opening(text, READ);
    (format!("{subject}\n{body}"), subject.len())
}

fn is_invisible(c: char) -> bool {
    matches!(
        c,
        '\u{ad}'
            | '\u{34f}'
            | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{feff}'
    )
}

fn seen_opening(text: &str, limit: usize) -> String {
    let scanned = opening(text, RAW_SCAN);
    let mut out = String::with_capacity(limit.min(scanned.len()));
    let mut prev: Option<char> = None;
    let mut chars = scanned.chars().peekable();
    let mut line_has_content = false;
    let mut pending_space = false;

    while let Some(c) = chars.next() {
        if out.len() >= limit {
            break;
        }
        if is_invisible(c) {
            continue;
        }
        if c == '\r' || c == '\n' {
            if line_has_content {
                out.push('\n');
                line_has_content = false;
            }
            pending_space = false;
            prev = Some('\n');
            continue;
        }
        if c == ' ' || c == '\t' || c == '\u{a0}' {
            if line_has_content {
                pending_space = true;
            }
            prev = Some(' ');
            continue;
        }
        let mapped = if c == '\u{2019}'
            && prev.is_some_and(char::is_alphanumeric)
            && chars.peek().copied().is_some_and(char::is_alphabetic)
        {
            '\''
        } else {
            c
        };
        if pending_space {
            out.push(' ');
            pending_space = false;
        }
        out.push(mapped);
        line_has_content = true;
        prev = Some(mapped);
    }
    if out.ends_with('\n') {
        out.pop();
    }
    out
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

    #[test]
    fn a_later_text_is_checked_when_the_first_long_text_is_boilerplate() {
        let parcel = read(
            "Northside Lamps northside.example",
            &[
                "Home | Shop | Support | Account | Unsubscribe | View in your web browser now",
                "Good news, we posted your lamp today.\nOrder number: 48210\nTracking number: AB123456789GB",
            ],
        );
        assert_eq!(parcel.order.as_deref(), Some("48210"));
        assert_eq!(parcel.tracking.as_deref(), Some("AB123456789GB"));
    }

    #[test]
    fn invisible_preheader_and_inline_progress_bar_do_not_hide_dispatched_stage() {
        let filler = "\u{034f} \u{200c} \u{00ad} ".repeat(400);
        let body = format!(
            "Dispatched: \u{2018}Ceramic Kettle...\u{2019}{filler}\n\
             Your package was dispatched!\n\
             Ordered Dispatched Out for delivery Delivered\n\
             Arriving tomorrow\n\
             Order # 202-5998110-1956353"
        );
        let got = find_parcel(&Email {
            sender: "Amazon amazon.co.uk",
            subject: "Dispatched: \u{2018}Ceramic Kettle...\u{2019}",
            texts: &[&body],
        })
        .expect("a parcel");
        assert_eq!(got.stage, Stage::Moving);
        assert_eq!(got.order.as_deref(), Some("202-5998110-1956353"));
    }

    #[test]
    fn curly_apostrophe_dpd_expecting_parcel_stays_preparing() {
        let got = find_parcel(&Email {
            sender: "DPD dpd.co.uk",
            subject: "We're expecting your IKEA parcel",
            texts: &[
                "We\u{2019}re expecting your IKEA parcel. We'll be in touch when we have it and it's out for delivery.\n\
                 We won't ask you to sign for your parcel, we'll take a photo of it instead in your open doorway as proof it has been delivered.\n\
                 Your parcel: 1550 1797 031 176",
            ],
        })
        .expect("a parcel");
        assert_eq!(got.stage, Stage::Preparing);
        assert_eq!(got.tracking.as_deref(), Some("15501797031176"));
    }

    #[test]
    fn assess_parcel_exposes_kind_for_meals_and_multiple_tracking_numbers() {
        let meal = assess_parcel(&Email {
            sender: "Deliveroo deliveroo.co.uk",
            subject: "Your order is on its way",
            texts: &["Your rider is bringing your burger and fries.\nOrder #88412"],
        });
        assert_ne!(meal.kind, Kind::Parcel);
        assert!(meal.parcel.is_none());

        let multi = assess_parcel(&Email {
            sender: "Northside northside.example",
            subject: "Your order has shipped in two parcels",
            texts: &["Good news, your order #48210 shipped today.\n\
                 Tracking number: AB123456789GB\n\
                 Tracking number: CD987654321GB"],
        });
        assert!(multi.parcel.is_some());
        assert!(multi.tracking_numbers.len() >= 2);
    }
}

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;
