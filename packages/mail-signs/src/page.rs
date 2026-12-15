use crate::lexicon::{is_unspaced, Cues, Found, Lexicon};
use std::ops::Range;

const BEFORE: usize = 8;
const AFTER: usize = 6;

/// A piece of text that could be the value to find.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Value {
    /// Its place in the text of the page.
    pub at: Range<usize>,
    /// The value without the spaces that only group it.
    pub value: String,
    /// The kind of characters it has, such as "digits".
    pub shape: &'static str,
    /// Whether spaces or new lines separate its characters one by one.
    pub spread: bool,
}

/// An email with the values in it, ready to describe each one.
pub struct Page<'a> {
    lexicon: &'static Lexicon,
    text: &'a str,
    subject_end: usize,
    subject_words: Vec<String>,
    lines: Vec<Range<usize>>,
    /// The values, in the order of the text.
    pub values: Vec<Value>,
    whole: Cues,
    subject: Cues,
    by_line: Vec<Found>,
}

impl<'a> Page<'a> {
    /// `text` starts with the subject, which ends at `subject_end`.
    pub fn new(
        lexicon: &'static Lexicon,
        text: &'a str,
        subject_end: usize,
        values: Vec<Value>,
    ) -> Self {
        let mut lines = Vec::new();
        let mut at = 0;
        for line in text.split_inclusive('\n') {
            if !line.trim().is_empty() {
                lines.push(at..at + line.len());
            }
            at += line.len();
        }
        let mut subject_words = words(&text[..subject_end]);
        subject_words.sort_unstable();
        subject_words.dedup();
        let by_line: Vec<Found> = lines
            .iter()
            .map(|line| lexicon.read(&text[line.clone()]))
            .collect();
        let subject = if lines.first().is_some_and(|first| {
            first.start == 0 && first.end >= subject_end && first.end <= subject_end + 1
        }) {
            by_line[0].cues
        } else if subject_end == 0 {
            Cues::default()
        } else {
            lexicon.read(&text[..subject_end]).cues
        };
        let whole = if lines.len() <= 1 {
            by_line.first().map_or(Cues::default(), |found| found.cues)
        } else {
            lexicon.read(text).cues
        };
        Self {
            lexicon,
            whole,
            subject,
            by_line,
            text,
            subject_end,
            subject_words,
            lines,
            values,
        }
    }
}

/// The first `limit` characters of `text`. A word or number that the limit
/// would split is left out.
pub fn opening(text: &str, limit: usize) -> &str {
    let Some((end, next)) = text.char_indices().nth(limit) else {
        return text;
    };
    let joins = |c: char| (c.is_alphanumeric() && !is_unspaced(c)) || matches!(c, '-' | '_');
    if joins(next) {
        text[..end].trim_end_matches(joins)
    } else {
        &text[..end]
    }
}

/// The words of `text` in small letters. Every number becomes one "0", and the
/// signs `: % £ $ € #` stay.
pub fn words(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut word = String::new();
    for c in text.chars().chain([' ']) {
        let unspaced = is_unspaced(c) && c.is_alphabetic();
        if !unspaced && (c.is_alphabetic() || (c == '\'' && !word.is_empty())) {
            if c.is_ascii() {
                word.push(c.to_ascii_lowercase());
            } else {
                word.extend(c.to_lowercase());
            }
            continue;
        }
        if !word.is_empty() {
            found.push(std::mem::take(&mut word));
        }
        if unspaced {
            found.push(c.to_string());
        } else if c.is_ascii_digit() {
            if found.last().is_none_or(|last| last != "0") {
                found.push("0".into());
            }
        } else if matches!(c, ':' | '%' | '£' | '$' | '€' | '#') {
            found.push(c.to_string());
        }
    }
    found
}

fn fnv32(sign: &str) -> u32 {
    sign.bytes().fold(0x811c_9dc5_u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    })
}

fn fnv64(sign: &str) -> u64 {
    sign.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn emit2(buf: &mut String, a: &str, b: &str, emit: &mut impl FnMut(&str)) {
    buf.clear();
    buf.push_str(a);
    buf.push_str(b);
    emit(buf);
}

fn emit3(buf: &mut String, a: &str, b: &str, c: &str, emit: &mut impl FnMut(&str)) {
    buf.clear();
    buf.push_str(a);
    buf.push_str(b);
    buf.push_str(c);
    emit(buf);
}

fn emit4(buf: &mut String, a: &str, b: &str, c: &str, d: &str, emit: &mut impl FnMut(&str)) {
    buf.clear();
    buf.push_str(a);
    buf.push_str(b);
    buf.push_str(c);
    buf.push_str(d);
    emit(buf);
}

fn digit_str(n: usize) -> &'static str {
    match n {
        0 => "0",
        1 => "1",
        2 => "2",
        3 => "3",
        4 => "4",
        5 => "5",
        6 => "6",
        7 => "7",
        8 => "8",
        9 => "9",
        10 => "10",
        11 => "11",
        12 => "12",
        13 => "13",
        _ => "16",
    }
}

impl Page<'_> {
    /// Visits every sign around `value` without allocating a `String` per sign.
    /// A sign may be visited more than once; callers that need uniqueness should
    /// deduplicate.
    pub fn visit_signs(&self, value: &Value, mut emit: impl FnMut(&str)) {
        let lexicon = self.lexicon;
        let text = self.text;
        let at = value.at.clone();
        let mut buf = String::with_capacity(64);
        emit("=");
        let size = value.value.chars().filter(|c| *c != '-').count();
        let shape = value.shape;
        emit2(&mut buf, "=", shape, &mut emit);
        emit3(&mut buf, "=", shape, digit_str(size.min(13)), &mut emit);
        if value.value.contains('-') {
            emit2(
                &mut buf,
                "=hyphen",
                digit_str(value.value.matches('-').count().min(3)),
                &mut emit,
            );
        }
        if value.spread {
            emit("=spread");
        } else if text[at.clone()].contains(char::is_whitespace) {
            emit("=grouped");
        }
        for (side, next) in [
            ("=<", text[..at.start].chars().next_back()),
            ("=>", text[at.end..].chars().next()),
        ] {
            if let Some(c) = next.filter(|c| !c.is_whitespace() && !c.is_alphanumeric()) {
                buf.clear();
                buf.push_str(side);
                buf.push(c);
                emit(&buf);
            }
        }
        let in_subject = at.start < self.subject_end;
        let line = self
            .lines
            .iter()
            .position(|line| line.contains(&at.start))
            .unwrap_or(0);
        let range = self.lines.get(line).cloned().unwrap_or(0..text.len());
        let end = at.end.min(range.end.max(at.start));
        let lead = words(&text[range.start..at.start]);
        let tail = words(text.get(at.end..range.end.max(at.end)).unwrap_or(""));
        let has_word = |found: &[String]| found.iter().any(|word| word != ":" && word != "#");
        let alone = !has_word(&lead) && !has_word(&tail) && end > 0;
        let place = if in_subject {
            "subject"
        } else if alone {
            "alone"
        } else if !has_word(&lead) {
            "opens"
        } else if !has_word(&tail) {
            "closes"
        } else {
            "inside"
        };
        emit2(&mut buf, "=", place, &mut emit);
        emit4(&mut buf, "=", place, " ", shape, &mut emit);
        emit2(
            &mut buf,
            "=line",
            match line {
                0..=3 => digit_str(line),
                4..=7 => "4",
                8..=15 => "8",
                _ => "16",
            },
            &mut emit,
        );
        let rank = self
            .values
            .iter()
            .filter(|other| other.shape == value.shape && other.at.start < at.start)
            .count();
        emit2(&mut buf, "=rank", digit_str(rank.min(4)), &mut emit);
        let same = self
            .values
            .iter()
            .filter(|other| other.value == value.value)
            .count();
        if same > 1 {
            emit("=repeats");
        }
        if self
            .values
            .iter()
            .any(|other| other.value == value.value && other.at.start < self.subject_end)
            && !in_subject
        {
            emit("=in subject too");
        }
        for (distance, word) in lead.iter().rev().take(BEFORE).enumerate() {
            if distance < 3 {
                emit4(&mut buf, "<", digit_str(distance), " ", word, &mut emit);
            }
            emit2(&mut buf, "< ", word, &mut emit);
        }
        for pair in lead[lead.len().saturating_sub(BEFORE)..].windows(2) {
            emit4(&mut buf, "<< ", &pair[0], " ", &pair[1], &mut emit);
        }
        for (distance, word) in tail.iter().take(AFTER).enumerate() {
            if distance < 2 {
                emit4(&mut buf, ">", digit_str(distance), " ", word, &mut emit);
            }
            emit2(&mut buf, "> ", word, &mut emit);
        }
        for pair in tail[..tail.len().min(AFTER)].windows(2) {
            emit4(&mut buf, ">> ", &pair[0], " ", &pair[1], &mut emit);
        }
        if lead.len() < 3 {
            let above = line
                .checked_sub(1)
                .map(|above| words(&text[self.lines[above].clone()]))
                .unwrap_or_default();
            let below = self
                .lines
                .get(line + 1)
                .map(|below| words(&text[below.clone()]))
                .unwrap_or_default();
            for word in above.iter().rev().take(12) {
                emit2(&mut buf, "^ ", word, &mut emit);
            }
            for pair in above[above.len().saturating_sub(12)..].windows(2) {
                emit4(&mut buf, "^^ ", &pair[0], " ", &pair[1], &mut emit);
            }
            for word in below.iter().take(10) {
                emit2(&mut buf, "_ ", word, &mut emit);
            }
        }
        let lead_cues = lexicon.read(&text[range.start..at.start]);
        let sentence_at = text[range.start..at.start]
            .rfind(['.', '!', '?', '。'])
            .map_or(range.start, |stop| range.start + stop);
        let sentence = lexicon.read(&text[sentence_at..at.start]).cues;
        for name in lexicon.names(sentence) {
            emit2(&mut buf, "=c< ", name, &mut emit);
            emit4(&mut buf, "=c< ", name, " ", shape, &mut emit);
        }
        for name in lexicon.names(lead_cues.cues.without(sentence)) {
            emit2(&mut buf, "=c<< ", name, &mut emit);
        }
        let tail_cues = lexicon
            .read(text.get(at.end..range.end.max(at.end)).unwrap_or(""))
            .cues;
        for name in lexicon.names(tail_cues) {
            emit2(&mut buf, "=c> ", name, &mut emit);
        }
        for distance in 1..=3 {
            let dist = digit_str(distance);
            if let Some(above) = line.checked_sub(distance).filter(|_| !in_subject) {
                for name in lexicon.names(self.by_line[above].cues) {
                    emit4(&mut buf, "=c^", dist, " ", name, &mut emit);
                    if alone {
                        emit2(&mut buf, "=c^a ", name, &mut emit);
                        emit4(&mut buf, "=c^a ", name, " ", shape, &mut emit);
                    }
                }
            }
            for name in self
                .by_line
                .get(line + distance)
                .into_iter()
                .flat_map(|below| lexicon.names(below.cues))
            {
                emit4(&mut buf, "=c_", dist, " ", name, &mut emit);
                if alone {
                    emit2(&mut buf, "=c_a ", name, &mut emit);
                }
            }
        }
        for name in lexicon.names(self.subject) {
            emit2(&mut buf, "=cs ", name, &mut emit);
            emit4(&mut buf, "=cs ", name, " ", place, &mut emit);
        }
        for name in lexicon.names(self.whole) {
            emit2(&mut buf, "=cm ", name, &mut emit);
            emit4(&mut buf, "=cm ", name, " ", shape, &mut emit);
        }
        if let Some(near) = lead_cues.nearest {
            emit2(&mut buf, "=near ", near, &mut emit);
            emit4(&mut buf, "=near ", near, " ", shape, &mut emit);
        } else if let Some(near) = line
            .checked_sub(1)
            .and_then(|above| self.by_line[above].nearest)
        {
            emit2(&mut buf, "=near^ ", near, &mut emit);
            emit4(&mut buf, "=near^ ", near, " ", shape, &mut emit);
        }
        let alike = self
            .values
            .iter()
            .filter(|other| {
                other.shape == value.shape
                    && other.value.len() == value.value.len()
                    && other.value != value.value
            })
            .count();
        emit2(&mut buf, "=alike", digit_str(alike.min(4)), &mut emit);
        if !in_subject {
            for word in &self.subject_words {
                emit2(&mut buf, "s ", word, &mut emit);
                if alone {
                    emit2(&mut buf, "sa ", word, &mut emit);
                }
            }
        }
    }

    /// The signs around `value`.
    pub fn signs(&self, value: &Value) -> Vec<String> {
        let mut out = Vec::new();
        self.visit_signs(value, |sign| out.push(sign.to_owned()));
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Bucket indices for each unique sign around `value`, plus any extra signs
    /// emitted by `extra`, hashed directly without allocating a `String` per sign.
    pub fn sign_buckets(
        &self,
        value: &Value,
        buckets: usize,
        extra: impl FnOnce(&mut dyn FnMut(&str)),
    ) -> Vec<usize> {
        let mut seen: Vec<(u64, usize)> = Vec::with_capacity(128);
        self.visit_signs(value, |sign| {
            seen.push((fnv64(sign), fnv32(sign) as usize % buckets));
        });
        let mut add = |sign: &str| {
            seen.push((fnv64(sign), fnv32(sign) as usize % buckets));
        };
        extra(&mut add);
        seen.sort_unstable_by_key(|(key, _)| *key);
        seen.dedup_by_key(|(key, _)| *key);
        seen.into_iter().map(|(_, bucket)| bucket).collect()
    }
}
