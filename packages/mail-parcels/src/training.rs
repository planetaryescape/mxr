//! What the fitter reads. Not part of the stable API.

use crate::{arrival, cues::THING_CUES, email, joined, signs, values, weights::BUCKETS};
use mail_signs::Page;

/// An email as places in the tables of weights.
pub struct Observed {
    /// The signs of the whole email.
    pub email: Vec<usize>,
    /// Each number in it with its signs.
    pub numbers: Vec<(String, Vec<usize>)>,
    /// Each day and each window of hours in it with its signs.
    pub times: Vec<(String, Vec<usize>)>,
}

/// Reads the signs of one text of an email.
pub fn observe(sender: &str, subject: &str, text: &str) -> Observed {
    let (joined, subject_end) = joined(subject, text);
    let found = values::find(&joined);
    let email = email::buckets(
        sender,
        &joined[..subject_end],
        &joined[subject_end..],
        &found,
    );
    let page = Page::new(&THING_CUES, &joined, subject_end, found);
    let days = Page::new(
        &arrival::WHEN_CUES,
        &joined,
        subject_end,
        arrival::find(&joined),
    );
    Observed {
        email,
        numbers: page
            .values
            .iter()
            .map(|value| (value.value.clone(), signs::buckets(&page, value)))
            .collect(),
        times: days
            .values
            .iter()
            .map(|value| {
                (
                    value.value.clone(),
                    days.sign_buckets(value, BUCKETS, |_| {}),
                )
            })
            .collect(),
    }
}
