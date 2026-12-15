use crate::PILES;

const TABLE: &[u8] = include_bytes!("words.bin");
const BUCKETS: usize = TABLE.len() / PILES;
const SCALE: f32 = 4.0;
const WORD_LIMIT: usize = 250;
const SUBJECT: u32 = fnv(0x811c_9dc5, b"s:");
const BODY: u32 = fnv(0x811c_9dc5, b"b:");

const fn fnv(mut hash: u32, bytes: &[u8]) -> u32 {
    let mut index = 0;
    while index < bytes.len() {
        hash = (hash ^ bytes[index] as u32).wrapping_mul(0x0100_0193);
        index += 1;
    }
    hash
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct WordScores(pub [f32; PILES]);

impl WordScores {
    pub(crate) const NONE: Self = Self([0.0; PILES]);

    pub(crate) fn plus(self, other: Self) -> Self {
        let mut sum = self.0;
        for (total, part) in sum.iter_mut().zip(other.0) {
            *total += part;
        }
        Self(sum)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Script {
    Letters,
    Digits,
    Unspaced,
    Symbol,
    Other,
}

fn script(c: char) -> Script {
    match c {
        '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{ac00}'..='\u{d7af}' => {
            Script::Unspaced
        }
        '0'..='9' => Script::Digits,
        '%' | '£' | '$' | '€' | '!' | '?' => Script::Symbol,
        _ if c.is_alphabetic() => Script::Letters,
        _ => Script::Other,
    }
}

fn words(lower: &str) -> impl Iterator<Item = &str> {
    let mut rest = lower;
    std::iter::from_fn(move || loop {
        let first = rest.chars().next()?;
        let kind = script(first);
        let end = if matches!(kind, Script::Letters | Script::Digits | Script::Other) {
            rest.find(|c| script(c) != kind).unwrap_or(rest.len())
        } else {
            first.len_utf8()
        };
        let (word, tail) = rest.split_at(end);
        rest = tail;
        match kind {
            Script::Other => {}
            Script::Digits => return Some("0"),
            _ => return Some(word),
        }
    })
}

fn visit_hashes(seed: u32, lower: &str, parts: bool, mut emit: impl FnMut(u32)) {
    let mut previous: Option<u32> = None;
    for word in words(lower).take(WORD_LIMIT) {
        let alone = fnv(seed, word.as_bytes());
        emit(alone);
        if let Some(previous) = previous {
            emit(fnv(fnv(previous, b" "), word.as_bytes()));
        }
        previous = Some(alone);
        if parts {
            let mut starts = [0usize; 65];
            let mut len = 0usize;
            for (at, _) in word.char_indices() {
                if len < 64 {
                    starts[len] = at;
                    len += 1;
                } else {
                    break;
                }
            }
            if len >= 6 {
                starts[len] = word.len();
                let prefix = fnv(seed, b"~");
                for window in starts[..=len].windows(5) {
                    emit(fnv(prefix, &word.as_bytes()[window[0]..window[4]]));
                }
            }
        }
    }
}

fn score(seed: u32, lower: &str, parts: bool) -> WordScores {
    if lower.is_empty() {
        return WordScores::NONE;
    }
    let mut buckets: Vec<usize> = Vec::with_capacity(128);
    visit_hashes(seed, lower, parts, |hash| {
        buckets.push(hash as usize % BUCKETS);
    });
    if buckets.is_empty() {
        return WordScores::NONE;
    }
    buckets.sort_unstable();
    buckets.dedup();
    let mut scores = [0.0; PILES];
    for bucket in &buckets {
        let base = bucket * PILES;
        for (score, weight) in scores.iter_mut().zip(&TABLE[base..base + PILES]) {
            *score += f32::from(i8::from_ne_bytes([*weight]));
        }
    }
    let spread = (buckets.len() as f32).sqrt();
    WordScores(scores.map(|score| score * SCALE / spread))
}

pub(crate) fn in_subject(lower: &str) -> WordScores {
    score(SUBJECT, lower, true)
}

pub(crate) fn in_body(lower: &str) -> WordScores {
    score(BODY, lower, false)
}

#[cfg(feature = "training")]
pub(crate) fn exported(subject: &str, body: &str) -> [Vec<u32>; 2] {
    let mut sub = Vec::new();
    visit_hashes(SUBJECT, subject, true, |h| sub.push(h));
    let mut bod = Vec::new();
    visit_hashes(BODY, body, false, |h| bod.push(h));
    let mut out = [sub, bod];
    for found in &mut out {
        found.sort_unstable();
        found.dedup();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hashes(seed: u32, lower: &str, parts: bool) -> Vec<u32> {
        let mut out = Vec::new();
        visit_hashes(seed, lower, parts, |h| out.push(h));
        out
    }

    #[test]
    fn words_split_by_script_and_numbers_look_alike() {
        let found: Vec<_> = words("your order #5521: 20% off, ご注文!").collect();
        assert_eq!(
            found,
            ["your", "order", "0", "0", "%", "off", "ご", "注", "文", "!"]
        );
        assert_eq!(in_body(""), WordScores::default());
        assert_eq!(
            hashes(BODY, "order 11", false),
            hashes(BODY, "order 99", false)
        );
    }
}
