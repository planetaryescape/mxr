use crate::arrival;
use crate::couriers;
use crate::cues::{STAGE_CUES, THING_CUES};
use crate::weights::BUCKETS;
use mail_signs::{words, Value};

const TOP: usize = 500;
const STEP_WORDS: usize = 4;
const STEPS: usize = 3;
const HEAD_WORDS: usize = 3;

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

fn emit_parts(buf: &mut String, parts: &[&str], emit: &mut impl FnMut(&str)) {
    buf.clear();
    for part in parts {
        buf.push_str(part);
    }
    emit(buf);
}

fn visit(sender: &str, subject: &str, text: &str, values: &[Value], mut emit: impl FnMut(&str)) {
    let mut buf = String::with_capacity(64);
    emit("=");
    let lines: Vec<&str> = text
        .split('\n')
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let steps = steps(&lines);
    if steps.iter().any(|step| *step) {
        emit("=steps");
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
        emit("=item in subject");
    }
    if let Some((head, _)) = subject.split_once(':') {
        let head = head.trim().to_lowercase();
        if head.split_whitespace().count() <= HEAD_WORDS {
            emit_parts(&mut buf, &["=head ", &head], &mut emit);
        }
    }
    if !sender.is_empty() {
        for word in words(sender).iter().take(12) {
            emit_parts(&mut buf, &["F ", word], &mut emit);
        }
    }
    let mut first = None;
    let mut last = None;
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
                emit_parts(&mut buf, &[place, ":on ", when], &mut emit);
                for name in &names {
                    emit_parts(&mut buf, &[":", name, " on ", when], &mut emit);
                }
            }
            let things: Vec<&str> = THING_CUES.names(THING_CUES.read(sentence).cues).collect();
            for name in &names {
                let when = if later && *name != "future" {
                    "later "
                } else {
                    ""
                };
                emit_parts(&mut buf, &[place, ":", when, name], &mut emit);
                emit_parts(&mut buf, &[":", when, name], &mut emit);
                for thing in &things {
                    if matches!(
                        *thing,
                        "parcel" | "order" | "meal" | "return" | "seller" | "digital"
                    ) {
                        emit_parts(&mut buf, &[place, ":", when, name, "+", thing], &mut emit);
                    }
                }
                if !later {
                    if place == "S" {
                        emit_parts(&mut buf, &["=subject_stage ", name], &mut emit);
                    }
                    if first.is_none() {
                        first = Some(*name);
                        emit_parts(&mut buf, &["=first ", name], &mut emit);
                    }
                    if place != "B" {
                        last = Some(*name);
                    }
                }
            }
            for thing in things {
                emit_parts(&mut buf, &[place, ":", thing], &mut emit);
                emit_parts(&mut buf, &[":", thing], &mut emit);
            }
        }
        let found = words(part);
        for word in &found {
            emit_parts(&mut buf, &[place, " ", word], &mut emit);
            emit_parts(&mut buf, &[" ", word], &mut emit);
        }
        if place != "B" {
            for pair in found.windows(2) {
                emit_parts(&mut buf, &[place, " ", &pair[0], " ", &pair[1]], &mut emit);
                emit_parts(&mut buf, &[" ", &pair[0], " ", &pair[1]], &mut emit);
            }
        }
    }
    if first.is_none() {
        emit("=first none");
    }
    if let Some(name) = last {
        emit_parts(&mut buf, &["=last ", name], &mut emit);
    }
    if couriers::sending(sender).is_some() {
        emit("=from a courier");
    }
    if couriers::named(subject).is_some() {
        emit("=courier in subject");
    }
    if couriers::named(&top).is_some() || couriers::named(&rest).is_some() {
        emit("=courier in text");
    }
    if values
        .iter()
        .any(|value| couriers::is_tracking(&value.value))
    {
        emit("=known number");
    }
    emit(match lines.len() {
        0..=3 => "=lines0",
        4..=8 => "=lines4",
        9..=20 => "=lines9",
        21..=50 => "=lines21",
        _ => "=lines51",
    });
}

pub(crate) fn buckets(sender: &str, subject: &str, text: &str, values: &[Value]) -> Vec<usize> {
    let mut seen: Vec<(u64, usize)> = Vec::with_capacity(256);
    visit(sender, subject, text, values, |sign| {
        seen.push((fnv64(sign), fnv32(sign) as usize % BUCKETS));
    });
    seen.sort_unstable_by_key(|(key, _)| *key);
    seen.dedup_by_key(|(key, _)| *key);
    seen.into_iter().map(|(_, bucket)| bucket).collect()
}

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
    for (idx, line) in lines.iter().enumerate() {
        if out[idx] || line.split_whitespace().count() > 10 {
            continue;
        }
        let stage_count = STAGE_CUES
            .names(STAGE_CUES.read(line).cues)
            .filter(|name| *name != "future")
            .count();
        if stage_count >= STEPS {
            out[idx] = true;
        }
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
