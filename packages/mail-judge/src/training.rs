//! What the fitter reads. Not part of the stable API.

use crate::{signs, words, Cue, Email, Relationship, Sign};

/// The name of every sign, in the order of the weight table.
pub fn sign_names() -> Vec<String> {
    Sign::ALL
        .iter()
        .map(|sign| format!("{sign:?}"))
        .chain(Cue::ALL.iter().map(|cue| format!("Subject{cue:?}")))
        .chain(Cue::ALL.iter().map(|cue| format!("Opening{cue:?}")))
        .collect()
}

/// How often each sign was seen in an email.
pub fn sign_counts(email: &Email<'_>, you: &Relationship) -> Vec<u8> {
    signs::observe(email, you).counts.to_vec()
}

/// True when the judge bars this email from `Messages`.
pub fn is_barred(email: &Email<'_>, you: &Relationship) -> bool {
    signs::observe(email, you).barred.is_some()
}

/// The hashed words of the subject and of the authored text.
pub fn word_hashes(email: &Email<'_>) -> [Vec<u32>; 2] {
    words::exported(&email.subject.to_lowercase(), email.text.authored())
}
