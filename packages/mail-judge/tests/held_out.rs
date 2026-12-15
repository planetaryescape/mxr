//! Grades the crate alone, with no mail client around it, on invented emails
//! by an author that the fit never saw.

use mail_judge::{judge, repeats_subjects, Email, Headers, Pile, Relationship, Text, Verdict};
use serde::Deserialize;

const HOMES: [&str; 3] = ["messages", "updates", "reading"];

#[derive(Deserialize)]
struct Item {
    id: String,
    headers: Vec<(String, String)>,
    text: Option<String>,
    html: Option<String>,
    #[serde(default)]
    ics: Option<String>,
    #[serde(default)]
    context: Context,
    expect: Expect,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Context {
    wrote_to_sender: bool,
    earlier: Vec<Earlier>,
    sender_subjects: Vec<String>,
}

#[derive(Deserialize)]
struct Earlier {
    from_me: bool,
}

#[derive(Deserialize)]
struct Expect {
    home: String,
    #[serde(default)]
    also_ok: Vec<String>,
    todo: String,
    record: String,
}

impl Item {
    fn header(&self, name: &str) -> &str {
        self.headers
            .iter()
            .find(|(found, _)| found.eq_ignore_ascii_case(name))
            .map_or("", |(_, value)| value)
    }

    fn relationship(&self) -> Relationship {
        let answers_you = self.context.earlier.iter().any(|earlier| earlier.from_me);
        Relationship {
            wrote_to_sender: self.context.wrote_to_sender || answers_you,
            answers_you,
            same_organisation: self.header("from").contains("@demo.mxr.local"),
            addressed_to_you: Some(
                self.header("to").contains("alex@") || self.header("cc").contains("alex@"),
            ),
            repeats_subjects: repeats_subjects(&self.context.sender_subjects),
            ..Relationship::default()
        }
    }

    fn judged(&self, you: &Relationship) -> Verdict {
        let from = self.header("from");
        let (name, address) = from.rsplit_once('<').map_or(("", from), |(name, rest)| {
            (name, rest.trim_end_matches('>'))
        });
        let text = match (&self.text, &self.html) {
            (Some(text), _) if !text.trim().is_empty() => Text::plain(text),
            (_, Some(html)) => Text::html(html),
            _ => Text::default(),
        };
        judge(
            &Email {
                from_name: name.trim().trim_matches('"'),
                from_address: address.trim(),
                subject: self.header("subject"),
                recipients: self.header("to").matches('@').count()
                    + self.header("cc").matches('@').count(),
                headers: &Headers::read(&self.headers),
                text: &text,
                ..Email::default()
            },
            you,
        )
    }

    fn fits(&self, pile: Pile) -> bool {
        let home = HOMES[pile as usize];
        self.expect.home == home || self.expect.also_ok.iter().any(|ok| ok == home)
    }
}

fn held_out() -> Vec<Item> {
    include_str!("../training/emails/held-out/s1.jsonl")
        .replace("@gmail.example", "@gmail.com")
        .lines()
        .map(|line| serde_json::from_str(line).expect("the held-out file is valid"))
        .filter(|item: &Item| item.ics.is_none())
        .collect()
}

fn percent(right: usize, of: usize) -> f64 {
    right as f64 * 100.0 / of as f64
}

#[test]
fn an_author_the_fit_never_saw_is_judged_above_the_floors() {
    let items = held_out();
    let count = |known: bool| {
        let mut wrong = Vec::new();
        for item in &items {
            let you = if known {
                item.relationship()
            } else {
                Relationship::default()
            };
            let verdict = item.judged(&you);
            if !item.fits(verdict.main.pile) {
                wrong.push(format!(
                    "{} {:?} {:?}",
                    item.id, verdict.main.pile, verdict.main.reason
                ));
            }
        }
        let right = percent(items.len() - wrong.len(), items.len());
        eprintln!(
            "history known {known}: {right:.1}% right\n{}",
            wrong.join("\n")
        );
        right
    };
    assert!(count(true) >= 93.0);
    assert!(count(false) >= 92.0);
}

#[test]
fn a_second_sender_pile_is_rare_and_usually_fits() {
    let items = held_out();
    let placed: Vec<(&Item, Vec<Pile>)> = items
        .iter()
        .map(|item| {
            let verdict = item.judged(&item.relationship());
            let homes = verdict
                .piles()
                .map(|placed| placed.pile)
                .filter(|pile| !matches!(pile, Pile::Todos | Pile::Records));
            (item, homes.collect())
        })
        .collect();
    let twice = placed.iter().filter(|(_, homes)| homes.len() > 1).count();
    let in_a_right_pile = placed
        .iter()
        .filter(|(item, homes)| homes.iter().any(|home| item.fits(*home)))
        .count();
    eprintln!(
        "shown twice {:.1}%, in a right pile {:.1}%",
        percent(twice, items.len()),
        percent(in_a_right_pile, items.len())
    );
    assert!(percent(twice, items.len()) <= 15.0);
    assert!(percent(in_a_right_pile, items.len()) >= 95.0);
}

#[test]
fn todos_and_records_are_found_above_the_floors() {
    let items = held_out();
    let harmonic = |pile: Pile, answer: fn(&Expect) -> &str| {
        let (mut both, mut found, mut due) = (0, 0, 0);
        for item in &items {
            let expected = answer(&item.expect);
            if expected == "maybe" {
                continue;
            }
            let held = item.judged(&item.relationship()).holds(pile);
            found += usize::from(held);
            due += usize::from(expected == "yes");
            both += usize::from(held && expected == "yes");
            if held != (expected == "yes") {
                eprintln!("{} {pile:?}: expected {expected}", item.id);
            }
        }
        let score = percent(2 * both, found + due);
        eprintln!("{pile:?}: F1 {score:.1}, {found} found, {due} expected");
        score
    };
    assert!(harmonic(Pile::Todos, |expect| &expect.todo) >= 60.0);
    assert!(harmonic(Pile::Records, |expect| &expect.record) >= 60.0);
}

#[test]
#[ignore = "measures release-mode per-email latency"]
fn release_latency_per_email() {
    let items = held_out();
    let prepared: Vec<_> = items
        .iter()
        .map(|item| {
            let from = item.header("from").to_string();
            let (name, address) =
                from.rsplit_once('<')
                    .map_or((String::new(), from.clone()), |(n, r)| {
                        (
                            n.trim().trim_matches('"').to_string(),
                            r.trim_end_matches('>').trim().to_string(),
                        )
                    });
            let subject = item.header("subject").to_string();
            let headers = Headers::read(&item.headers);
            let text = match (&item.text, &item.html) {
                (Some(t), _) if !t.trim().is_empty() => Text::plain(t),
                (_, Some(h)) => Text::html(h),
                _ => Text::default(),
            };
            let you = item.relationship();
            (name, address, subject, headers, text, you)
        })
        .collect();

    let rounds = 200;
    let started = std::time::Instant::now();
    let mut sink = 0usize;
    for _ in 0..rounds {
        for (name, address, subject, headers, text, you) in &prepared {
            let v = judge(
                &Email {
                    from_name: name,
                    from_address: address,
                    subject,
                    headers,
                    text,
                    recipients: 1,
                    files: &[],
                },
                you,
            );
            sink += v.main.pile as usize;
        }
    }
    let judge_us = started.elapsed().as_secs_f64() * 1e6 / (rounds * prepared.len()) as f64;

    let full_rounds = 40;
    let started = std::time::Instant::now();
    for _ in 0..full_rounds {
        for item in &items {
            let v = item.judged(&item.relationship());
            sink += v.main.pile as usize;
        }
    }
    let full_us = started.elapsed().as_secs_f64() * 1e6 / (full_rounds * items.len()) as f64;
    eprintln!(
        "mail-judge release latency ({} emails, sink={sink}): judge={judge_us:.2} us/email, end-to-end(parse+judge)={full_us:.2} us/email",
        items.len()
    );
}
