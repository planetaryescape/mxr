use aho_corasick::AhoCorasick;

/// Named groups of phrases. A phrase is in small letters. It matches whole
/// words, and one that ends with `*` also matches longer words that start
/// with it.
pub type Phrases = [(&'static str, &'static [&'static str])];

/// Up to 32 groups of phrases, ready to find in a text.
pub struct Lexicon {
    phrases: &'static Phrases,
    naming: &'static [&'static str],
    finder: AhoCorasick,
    terms: Vec<Term>,
}

struct Term {
    cue: usize,
    open: bool,
    unspaced: bool,
}

/// The groups that a text has a phrase of.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cues(u32);

/// What [`Lexicon::read`] found.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Found {
    /// Every group with a phrase in the text.
    pub cues: Cues,
    /// The group of the last phrase that names a kind of value.
    pub nearest: Option<&'static str>,
}

impl Lexicon {
    /// `naming` lists the groups whose phrases name a kind of value, such as
    /// "order number".
    ///
    /// # Panics
    ///
    /// When there are more than 32 groups, or the phrases are too many to index.
    pub fn new(phrases: &'static Phrases, naming: &'static [&'static str]) -> Self {
        assert!(phrases.len() <= 32, "a lexicon holds at most 32 groups");
        let mut stems = Vec::new();
        let mut terms = Vec::new();
        for (cue, (_, group)) in phrases.iter().enumerate() {
            for phrase in *group {
                let stem = phrase.strip_suffix('*').unwrap_or(phrase);
                terms.push(Term {
                    cue,
                    open: stem.len() < phrase.len(),
                    unspaced: stem.chars().all(is_unspaced),
                });
                stems.push(stem);
            }
        }
        let finder = AhoCorasick::new(stems).expect("invariant: a short fixed list can be indexed");
        Self {
            phrases,
            naming,
            finder,
            terms,
        }
    }

    /// Finds the phrases in `text`. Letter case and punctuation do not count.
    pub fn read(&self, text: &str) -> Found {
        let low = plain(text);
        let mut found = Found::default();
        let mut nearest = 0;
        for hit in self.finder.find_overlapping_iter(&low) {
            let Term {
                cue,
                open,
                unspaced,
            } = self.terms[hit.pattern().as_usize()];
            let whole = unspaced
                || low[..hit.start()].ends_with(' ') && (open || low[hit.end()..].starts_with(' '));
            if !whole {
                continue;
            }
            found.cues.0 |= 1 << cue;
            let name = self.phrases[cue].0;
            if hit.start() >= nearest && self.naming.contains(&name) {
                nearest = hit.start();
                found.nearest = Some(name);
            }
        }
        found
    }

    /// The names of the groups in `cues`.
    pub fn names(&self, cues: Cues) -> impl Iterator<Item = &'static str> {
        self.phrases
            .iter()
            .enumerate()
            .filter(move |(index, _)| cues.0 & (1 << index) != 0)
            .map(|(_, (name, _))| *name)
    }
}

impl Cues {
    /// These groups, less those in `other`.
    pub fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    /// Every group in either `self` or `other`.
    pub fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// True when no group matched.
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }
}

fn plain(text: &str) -> String {
    let mut low = String::with_capacity(text.len() + 2);
    low.push(' ');
    if text.is_ascii() {
        for &byte in text.as_bytes() {
            if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'\'' | b'%' | b'$') {
                low.push(byte.to_ascii_lowercase() as char);
            } else if !low.ends_with(' ') {
                low.push(' ');
            }
        }
    } else {
        for c in text.chars() {
            if c.is_ascii() {
                let byte = c as u8;
                if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'\'' | b'%' | b'$') {
                    low.push(byte.to_ascii_lowercase() as char);
                } else if !low.ends_with(' ') {
                    low.push(' ');
                }
            } else if c.is_alphanumeric() || matches!(c, '£' | '€' | '©') || is_mark(c) {
                low.extend(c.to_lowercase());
            } else if !low.ends_with(' ') {
                low.push(' ');
            }
        }
    }
    if !low.ends_with(' ') {
        low.push(' ');
    }
    low
}

/// Whether `c` belongs to a script that puts no spaces between words: Chinese,
/// Japanese, Korean or Thai.
pub fn is_unspaced(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{ac00}'..='\u{d7af}' | '\u{e00}'..='\u{e7f}')
}

fn is_mark(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36f}' | '\u{900}'..='\u{97f}' | '\u{e00}'..='\u{e7f}' | '\u{591}'..='\u{5c7}' | '\u{64b}'..='\u{65f}')
}
