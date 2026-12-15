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
        Self {
            lexicon,
            whole: lexicon.read(text).cues,
            subject: lexicon.read(&text[..subject_end]).cues,
            by_line: lines
                .iter()
                .map(|line| lexicon.read(&text[line.clone()]))
                .collect(),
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
            word.extend(c.to_lowercase());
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

impl Page<'_> {
    /// The signs around `value`.
    pub fn signs(&self, value: &Value) -> Vec<String> {
        let lexicon = self.lexicon;
        let text = self.text;
        let at = value.at.clone();
        let mut out = vec!["=".to_string()];
        let mut add = |sign: String| out.push(sign);
        let size = value.value.chars().filter(|c| *c != '-').count();
        let shape = value.shape;
        add(format!("={shape}"));
        add(format!("={shape}{}", size.min(13)));
        if value.value.contains('-') {
            add(format!(
                "=hyphen{}",
                value.value.matches('-').count().min(3)
            ));
        }
        if value.spread {
            add("=spread".into());
        } else if text[at.clone()].contains(char::is_whitespace) {
            add("=grouped".into());
        }
        for (side, next) in [
            ("<", text[..at.start].chars().next_back()),
            (">", text[at.end..].chars().next()),
        ] {
            if let Some(c) = next.filter(|c| !c.is_whitespace() && !c.is_alphanumeric()) {
                add(format!("={side}{c}"));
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
        add(format!("={place}"));
        add(format!("={place} {shape}"));
        add(format!(
            "=line{}",
            match line {
                0..=3 => line,
                4..=7 => 4,
                8..=15 => 8,
                _ => 16,
            }
        ));
        let rank = self
            .values
            .iter()
            .filter(|other| other.shape == value.shape && other.at.start < at.start)
            .count();
        add(format!("=rank{}", rank.min(4)));
        let same = self
            .values
            .iter()
            .filter(|other| other.value == value.value)
            .count();
        if same > 1 {
            add("=repeats".into());
        }
        if self
            .values
            .iter()
            .any(|other| other.value == value.value && other.at.start < self.subject_end)
            && !in_subject
        {
            add("=in subject too".into());
        }
        let above = line
            .checked_sub(1)
            .map(|above| words(&text[self.lines[above].clone()]))
            .unwrap_or_default();
        let below = self
            .lines
            .get(line + 1)
            .map(|below| words(&text[below.clone()]))
            .unwrap_or_default();
        for (distance, word) in lead.iter().rev().take(BEFORE).enumerate() {
            if distance < 3 {
                add(format!("<{distance} {word}"));
            }
            add(format!("< {word}"));
        }
        for pair in lead[lead.len().saturating_sub(BEFORE)..].windows(2) {
            add(format!("<< {} {}", pair[0], pair[1]));
        }
        for (distance, word) in tail.iter().take(AFTER).enumerate() {
            if distance < 2 {
                add(format!(">{distance} {word}"));
            }
            add(format!("> {word}"));
        }
        for pair in tail[..tail.len().min(AFTER)].windows(2) {
            add(format!(">> {} {}", pair[0], pair[1]));
        }
        if lead.len() < 3 {
            for word in above.iter().rev().take(12) {
                add(format!("^ {word}"));
            }
            for pair in above[above.len().saturating_sub(12)..].windows(2) {
                add(format!("^^ {} {}", pair[0], pair[1]));
            }
            for word in below.iter().take(10) {
                add(format!("_ {word}"));
            }
        }
        let lead_cues = lexicon.read(&text[range.start..at.start]);
        let sentence_at = text[range.start..at.start]
            .rfind(['.', '!', '?', '。'])
            .map_or(range.start, |stop| range.start + stop);
        let sentence = lexicon.read(&text[sentence_at..at.start]).cues;
        for name in lexicon.names(sentence) {
            add(format!("=c< {name}"));
            add(format!("=c< {name} {shape}"));
        }
        for name in lexicon.names(lead_cues.cues.without(sentence)) {
            add(format!("=c<< {name}"));
        }
        let tail_cues = lexicon
            .read(text.get(at.end..range.end.max(at.end)).unwrap_or(""))
            .cues;
        for name in lexicon.names(tail_cues) {
            add(format!("=c> {name}"));
        }
        for distance in 1..=3 {
            if let Some(above) = line.checked_sub(distance).filter(|_| !in_subject) {
                for name in lexicon.names(self.by_line[above].cues) {
                    add(format!("=c^{distance} {name}"));
                    if alone {
                        add(format!("=c^a {name}"));
                        add(format!("=c^a {name} {shape}"));
                    }
                }
            }
            for name in self
                .by_line
                .get(line + distance)
                .into_iter()
                .flat_map(|below| lexicon.names(below.cues))
            {
                add(format!("=c_{distance} {name}"));
                if alone {
                    add(format!("=c_a {name}"));
                }
            }
        }
        for name in lexicon.names(self.subject) {
            add(format!("=cs {name}"));
            add(format!("=cs {name} {place}"));
        }
        for name in lexicon.names(self.whole) {
            add(format!("=cm {name}"));
            add(format!("=cm {name} {shape}"));
        }
        if let Some(near) = lead_cues.nearest {
            add(format!("=near {near}"));
            add(format!("=near {near} {shape}"));
        } else if let Some(near) = line
            .checked_sub(1)
            .and_then(|above| self.by_line[above].nearest)
        {
            add(format!("=near^ {near}"));
            add(format!("=near^ {near} {shape}"));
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
        add(format!("=alike{}", alike.min(4)));
        if !in_subject {
            for word in &self.subject_words {
                add(format!("s {word}"));
                if alone {
                    add(format!("sa {word}"));
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }
}
