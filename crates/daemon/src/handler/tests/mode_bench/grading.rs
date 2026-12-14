use super::{Outcome, HOMES};
use std::collections::BTreeMap;

pub(super) fn percent(part: usize, whole: usize) -> f64 {
    if whole == 0 {
        0.0
    } else {
        part as f64 * 100.0 / whole as f64
    }
}

pub(super) fn macro_f1(outcomes: &[Outcome]) -> f64 {
    let scores: Vec<f64> = HOMES
        .iter()
        .filter_map(|home| {
            let tp = outcomes
                .iter()
                .filter(|o| o.expected == *home && o.graded_home() == *home)
                .count();
            let expected = outcomes.iter().filter(|o| o.expected == *home).count();
            let found = outcomes.iter().filter(|o| o.graded_home() == *home).count();
            (expected + found > 0).then(|| 2.0 * percent(tp, expected + found))
        })
        .collect();
    scores.iter().sum::<f64>() / scores.len().max(1) as f64
}

pub(super) fn summary(outcomes: &[Outcome]) -> String {
    let total = outcomes.len();
    let right = outcomes.iter().filter(|o| o.right()).count();
    let who = outcomes.iter().filter(|o| o.who == o.expected_who).count();
    let decided = outcomes.iter().filter(|o| !o.fallback).count();
    let cost: f64 = outcomes.iter().map(|o| o.cost).sum();
    let mut lines = vec![format!(
        "emails {total}  home {:.1}%  macro-F1 {:.1}  who {:.1}%  cost/100 {:.1}  decided {:.1}%  not sure {:.1}%",
        percent(right, total),
        macro_f1(outcomes),
        percent(who, total),
        cost * 100.0 / total.max(1) as f64,
        percent(decided, total),
        percent(outcomes.iter().filter(|o| o.not_sure).count(), total),
    )];
    for home in HOMES {
        let of: Vec<_> = outcomes.iter().filter(|o| o.expected == home).collect();
        let got: BTreeMap<&str, usize> = of.iter().fold(BTreeMap::new(), |mut acc, o| {
            *acc.entry(o.graded_home()).or_default() += 1;
            acc
        });
        lines.push(format!(
            "expected {home:<9} {:>4}  recall {:.1}%  {got:?}",
            of.len(),
            percent(of.iter().filter(|o| o.right()).count(), of.len())
        ));
    }
    let kept_out: Vec<_> = outcomes
        .iter()
        .filter(|o| o.expected != "messages" && !o.also_ok.iter().any(|ok| ok == "messages"))
        .collect();
    lines.push(format!(
        "kept out of Messages {:.1}% of {}",
        percent(
            kept_out.iter().filter(|o| o.home != "messages").count(),
            kept_out.len()
        ),
        kept_out.len()
    ));
    type Slice = (&'static str, fn(&Outcome) -> bool);
    let slices: [Slice; 4] = [
        ("critical", |o| o.critical),
        ("html only", |o| o.html_only),
        ("not English", |o| !o.lang.starts_with("en")),
        ("decided", |o| !o.fallback),
    ];
    for (name, keep) in slices {
        let of: Vec<_> = outcomes.iter().filter(|o| keep(o)).collect();
        lines.push(format!(
            "slice {name:<12} {:>4}  home {:.1}%",
            of.len(),
            percent(of.iter().filter(|o| o.right()).count(), of.len())
        ));
    }
    lines.join("\n")
}
