use mail_events::{assess_event, Email, EventKind};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufRead, BufReader};

#[derive(Deserialize)]
struct Link {
    url: String,
}

#[derive(Deserialize)]
struct ExistingCal {
    method: Option<String>,
    status: Option<String>,
}

#[derive(Deserialize)]
struct GoldLabel {
    kind: String,
    stage: Option<String>,
}

#[derive(Deserialize)]
struct Row {
    id: String,
    from_name: String,
    from_email: String,
    subject: String,
    body_text: String,
    text_plain: Option<String>,
    text_html: Option<String>,
    #[serde(default)]
    html_links: Vec<Link>,
    #[serde(default)]
    has_unsubscribe: bool,
    existing_calendar: Option<ExistingCal>,
    label: GoldLabel,
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let path = args
        .get(1)
        .expect("usage: eval_calendar <gold.jsonl> [--errors]");
    let show_errors = args.iter().any(|a| a == "--errors");
    let dump_jsonl = args.iter().any(|a| a == "--dump");
    let reader = BufReader::new(File::open(path).expect("open jsonl"));

    let mut total = 0usize;
    let mut tp = 0usize;
    let mut fp = 0usize;
    let mut fn_cnt = 0usize;
    let mut tn = 0usize;
    let mut kind_right = 0usize;
    let mut stage_right = 0usize;
    let mut base_tp = 0usize;
    let mut base_fp = 0usize;
    let mut base_fn = 0usize;
    let mut err_buckets: BTreeMap<String, usize> = BTreeMap::new();

    for line in reader.lines() {
        let line = line.expect("read line");
        if line.trim().is_empty() {
            continue;
        }
        let row: Row = serde_json::from_str(&line).expect("parse row");
        total += 1;

        let gold_is_event = row.label.kind != "none";
        let base_pred = row.existing_calendar.is_some();
        match (gold_is_event, base_pred) {
            (true, true) => base_tp += 1,
            (false, true) => base_fp += 1,
            (true, false) => base_fn += 1,
            (false, false) => {}
        }

        let sender = if row.from_name.is_empty() {
            row.from_email.clone()
        } else {
            format!("{} <{}>", row.from_name, row.from_email)
        };
        let mut texts: Vec<&str> = Vec::new();
        if !row.body_text.is_empty() {
            texts.push(row.body_text.as_str());
        }
        if let Some(plain) = row.text_plain.as_deref().filter(|s| !s.is_empty()) {
            texts.push(plain);
        }
        let links: Vec<&str> = row.html_links.iter().map(|l| l.url.as_str()).collect();
        let assessment = assess_event(&Email {
            sender: &sender,
            subject: &row.subject,
            texts: &texts,
            links: &links,
            html: row.text_html.as_deref(),
            has_unsubscribe: row.has_unsubscribe,
            has_ics: row.existing_calendar.is_some(),
            ics_method: row
                .existing_calendar
                .as_ref()
                .and_then(|c| c.method.as_deref()),
            ics_status: row
                .existing_calendar
                .as_ref()
                .and_then(|c| c.status.as_deref()),
        });

        let pred_kind = assessment
            .event
            .as_ref()
            .map_or(EventKind::None, |e| e.kind)
            .as_str();
        let pred_stage = assessment.event.as_ref().map(|e| e.stage.as_str());
        let pred_is_event = pred_kind != "none";
        let uncertain =
            assessment.uncertain || assessment.event.as_ref().is_some_and(|e| e.uncertain);
        if dump_jsonl {
            let obj = serde_json::json!({
                "id": row.id,
                "gold_kind": row.label.kind,
                "gold_stage": row.label.stage,
                "has_ics": row.existing_calendar.is_some(),
                "t1_kind": pred_kind,
                "t1_stage": pred_stage,
                "t1_uncertain": uncertain,
                "t1_signs": assessment.signs,
            });
            println!("{obj}");
            continue;
        }

        match (gold_is_event, pred_is_event) {
            (true, true) => {
                tp += 1;
                if pred_kind == row.label.kind {
                    kind_right += 1;
                }
                if pred_stage == row.label.stage.as_deref() {
                    stage_right += 1;
                }
            }
            (false, true) => fp += 1,
            (true, false) => fn_cnt += 1,
            (false, false) => tn += 1,
        }

        if pred_kind != row.label.kind || pred_stage != row.label.stage.as_deref() {
            let bucket = format!(
                "{}/{} -> {}/{}",
                row.label.kind,
                row.label.stage.as_deref().unwrap_or("none"),
                pred_kind,
                pred_stage.unwrap_or("none")
            );
            *err_buckets.entry(bucket).or_default() += 1;
            if show_errors {
                println!(
                    "ERR {} | gold={}/{} pred={}/{} | from={} | subj={}",
                    row.id,
                    row.label.kind,
                    row.label.stage.as_deref().unwrap_or("none"),
                    pred_kind,
                    pred_stage.unwrap_or("none"),
                    row.from_email,
                    row.subject
                );
            }
        }
    }

    if dump_jsonl {
        return;
    }

    let prec = if tp + fp == 0 {
        1.0
    } else {
        tp as f64 / (tp + fp) as f64
    };
    let rec = if tp + fn_cnt == 0 {
        1.0
    } else {
        tp as f64 / (tp + fn_cnt) as f64
    };
    let f1 = if prec + rec == 0.0 {
        0.0
    } else {
        2.0 * prec * rec / (prec + rec)
    };
    let kind_acc = if tp == 0 {
        0.0
    } else {
        kind_right as f64 / tp as f64
    };
    let stage_acc = if tp == 0 {
        0.0
    } else {
        stage_right as f64 / tp as f64
    };
    let base_prec = if base_tp + base_fp == 0 {
        1.0
    } else {
        base_tp as f64 / (base_tp + base_fp) as f64
    };
    let base_rec = if base_tp + base_fn == 0 {
        1.0
    } else {
        base_tp as f64 / (base_tp + base_fn) as f64
    };

    println!(
        "Total={total} | Baseline(ICS-only): P={:.1}% R={:.1}% (tp={base_tp} fp={base_fp} fn={base_fn})",
        base_prec * 100.0,
        base_rec * 100.0
    );
    println!(
        "mail-events Tier1: P={:.1}% R={:.1}% F1={:.1}% | Kind={:.1}% ({kind_right}/{tp}) Stage={:.1}% ({stage_right}/{tp}) | tp={tp} fp={fp} fn={fn_cnt} tn={tn}",
        prec * 100.0,
        rec * 100.0,
        f1 * 100.0,
        kind_acc * 100.0,
        stage_acc * 100.0
    );
    if show_errors {
        println!("Error buckets:");
        for (k, v) in err_buckets {
            println!("  {v:>3}  {k}");
        }
    }
}
