//! Describes the place of a value in an email: its line, the words and the
//! phrases around it, and the other values on the page. A model that knows a
//! weight for each sign can then say what the value is.
//!
//! [`mail-codes`](https://github.com/planetaryescape/mxr/tree/main/crates/mail-codes)
//! finds sign-in codes with it, and
//! [`mail-parcels`](https://github.com/planetaryescape/mxr/tree/main/crates/mail-parcels)
//! finds tracking and order numbers.

mod lexicon;
mod page;
mod visible;

pub use lexicon::{is_unspaced, Cues, Found, Lexicon, Phrases};
pub use page::{opening, words, Page, Value};
pub use visible::page_text;

/// The place of a sign in a table of `buckets` weights (FNV-1a).
pub fn bucket(sign: &str, buckets: usize) -> usize {
    let hash = sign.bytes().fold(0x811c_9dc5_u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    });
    hash as usize % buckets
}

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;
