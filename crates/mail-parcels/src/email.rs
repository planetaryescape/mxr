use crate::arrival;
use crate::couriers;
use crate::cues::{STAGE_CUES, THING_CUES};
use mail_signs::{words, Value};

const TOP: usize = 500;
const STEP_WORDS: usize = 4;
const STEPS: usize = 3;
const HEAD_WORDS: usize = 3;

/// What the whole email shows: its phrases and words, by place.
pub(crate) fn observe(sender: &str, subject: &str, text: &str, values: &[Value]) -> Vec<String> {
    let mut out = vec!["=".to_owned()];
    let lines: Vec<&str> = text
        .split('\n')
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let steps = steps(&lines);
    if steps.iter().any(|step| *step) {
        out.push("=steps".into());
    }
    let mut top = String::new();
    let mut rest = String::new();
    for (line, step) in lines.iter().zip(&steps) {
        if *step {
            continue;
        }
        let part = if top.len() < TOP { &mut top } else { &mut rest };
        part.push_str(line);
        part.push('\n');
    }
    let (spoken, item) = without_item(subject);
    if item {
        out.push("=item in subject".into());
    }
    if let Some((head, _)) = subject.split_once(':') {
        let head = head.trim().to_lowercase();
        if head.split_whitespace().count() <= HEAD_WORDS {
            out.push(format!("=head {head}"));
        }
    }
    let mut first = None;
    for (place, part) in [("S", spoken.as_str()), ("T", &top), ("B", &rest)] {
        for sentence in part.split_inclusive(['.', '!', '?', '\n', '。', '！', '？']) {
            let stages = STAGE_CUES.read(sentence).cues;
            let names: Vec<&str> = STAGE_CUES.names(stages).collect();
            let later = names.contains(&"future");
            for day in arrival::find(sentence) {
                let when = match day.shape {
                    "today" => "today",
                    arrival::HOURS => "hours",
                    _ => "another day",
                };
                out.push(format!("{place}:on {when}"));
                for name in &names {
                    out.push(format!(":{name} on {when}"));
                }
            }
            let things: Vec<&str> = THING_CUES.names(THING_CUES.read(sentence).cues).collect();
            for name in &names {
                let when = if later && *name != "future" {
                    "later "
                } else {
                    ""
                };
                out.push(format!("{place}:{when}{name}"));
                out.push(format!(":{when}{name}"));
                for thing in &things {
                    if matches!(
                        *thing,
                        "parcel" | "order" | "meal" | "return" | "seller" | "digital"
                    ) {
                        out.push(format!("{place}:{when}{name}+{thing}"));
                    }
                }
                if !later && first.is_none() {
                    first = Some(*name);
                    out.push(format!("=first {name}"));
                }
            }
            for thing in things {
                out.push(format!("{place}:{thing}"));
                out.push(format!(":{thing}"));
            }
        }
        let found = words(part);
        for word in &found {
            out.push(format!("{place} {word}"));
            out.push(format!(" {word}"));
        }
        if place != "B" {
            for pair in found.windows(2) {
                out.push(format!("{place} {} {}", pair[0], pair[1]));
                out.push(format!(" {} {}", pair[0], pair[1]));
            }
        }
    }
    if first.is_none() {
        out.push("=first none".into());
    }
    if couriers::named(sender).is_some() {
        out.push("=from a courier".into());
    }
    if couriers::named(subject).is_some() {
        out.push("=courier in subject".into());
    }
    if couriers::named(&top).is_some() || couriers::named(&rest).is_some() {
        out.push("=courier in text".into());
    }
    if values
        .iter()
        .any(|value| couriers::from_number(&value.value).is_some())
    {
        out.push("=known number".into());
    }
    out.push(format!(
        "=lines{}",
        match lines.len() {
            0..=3 => 0,
            4..=8 => 4,
            9..=20 => 9,
            21..=50 => 21,
            _ => 51,
        }
    ));
    out.sort_unstable();
    out.dedup();
    out
}

/// Marks the lines of a progress bar such as "Ordered / Shipped / Delivered",
/// which name stages that are not true yet.
fn steps(lines: &[&str]) -> Vec<bool> {
    let named: Vec<bool> = lines
        .iter()
        .map(|line| {
            line.split_whitespace().count() <= STEP_WORDS
                && (STAGE_CUES.read(line).cues != Default::default()
                    || line.to_lowercase().contains("order"))
        })
        .collect();
    let mut out = vec![false; lines.len()];
    let mut from = 0;
    while from < lines.len() {
        let run = named[from..].iter().take_while(|named| **named).count();
        if run >= STEPS {
            out[from..from + run].fill(true);
        }
        from += run.max(1);
    }
    out
}

/// The subject without the name of the goods, which shops put in quotation
/// marks, and whether it had one.
fn without_item(subject: &str) -> (String, bool) {
    let mut out = String::new();
    let mut close: Option<&str> = None;
    let mut item = false;
    let mut before = ' ';
    for c in subject.chars() {
        match close {
            Some(ends) if str::contains(ends, c) => close = None,
            Some(_) => {}
            None => {
                close = match c {
                    '"' => Some("\""),
                    '“' | '„' => Some("“”"),
                    '‘' => Some("’"),
                    '«' => Some("»"),
                    '「' => Some("」"),
                    '\'' if !before.is_alphanumeric() => Some("'"),
                    _ => None,
                };
                if close.is_some() {
                    item = true;
                    out.push(' ');
                } else {
                    out.push(c);
                }
            }
        }
        before = c;
    }
    (out, item)
}
