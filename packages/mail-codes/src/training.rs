//! What the fitter reads. Not part of the stable API.

use crate::{candidates, cues::LEXICON, joined, signs};
use mail_signs::Page;

/// How many weights the table holds.
pub const BUCKETS: usize = signs::BUCKETS;

/// The place of a sign in the weight table.
pub fn bucket(sign: &str) -> usize {
    signs::bucket(sign)
}

/// Every candidate in an email, with its signs.
pub fn candidates(subject: &str, text: &str) -> Vec<(String, Vec<String>)> {
    let (text, subject_end) = joined(subject, text);
    let page = Page::new(&LEXICON, &text, subject_end, candidates::find(&text));
    page.values
        .iter()
        .map(|candidate| {
            (
                candidate.value.clone(),
                signs::observe(&page, &text, candidate),
            )
        })
        .collect()
}
