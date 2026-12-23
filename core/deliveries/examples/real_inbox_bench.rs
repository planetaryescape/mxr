use chrono::{DateTime, Local, TimeZone, Utc};
use mxr_deliveries::{detect, Decision, DeliveryStatus, DetectInput};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Deserialize)]
struct GoldRow {
    id: String,
    direction: String,
    date: i64,
    from_name: String,
    from_email: String,
    sender_domain: String,
    subject: String,
    body_text: String,
    #[serde(default)]
    text_plain: Option<String>,
    #[serde(default)]
    text_html: Option<String>,
    #[serde(default)]
    link_count: u32,
    #[serde(default)]
    body_word_count: u32,
    #[serde(default)]
    has_unsubscribe: bool,
    label: GoldLabel,
}

#[derive(Deserialize)]
struct GoldLabel {
    kind: String,
    #[serde(default)]
    stage: Option<String>,
    #[serde(default)]
    tracking_numbers: Vec<String>,
    #[serde(default)]
    order_number: Option<String>,
    #[serde(default)]
    courier: Option<String>,
    #[serde(default)]
    arrival_day: Option<String>,
    #[serde(default)]
    needs_attachment: bool,
}

fn bare(s: &str) -> String {
    s.chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_lowercase()
}

fn trunc(s: &str, max_chars: usize) -> String {
    s.chars().take(max_chars).collect()
}

fn label_stage_to_status(stage: &str) -> Option<DeliveryStatus> {
    Some(match stage {
        "ordered" => DeliveryStatus::Ordered,
        "preparing" => DeliveryStatus::InfoReceived,
        "moving" => DeliveryStatus::InTransit,
        "today" => DeliveryStatus::OutForDelivery,
        "missed" => DeliveryStatus::AttemptFail,
        "collect" => DeliveryStatus::AvailableForPickup,
        "delivered" => DeliveryStatus::Delivered,
        "problem" => DeliveryStatus::Exception,
        "back" => DeliveryStatus::Returned,
        "cancelled" => DeliveryStatus::Cancelled,
        _ => return None,
    })
}

fn score_linear(val: f64, lo: f64, hi: f64, max_pts: f64) -> f64 {
    if val <= lo {
        0.0
    } else if val >= hi {
        max_pts
    } else {
        max_pts * (val - lo) / (hi - lo)
    }
}

fn eval_deterministic_suite() -> (usize, usize) {
    let sent = Local
        .with_ymd_and_hms(2026, 3, 12, 9, 0, 0)
        .single()
        .expect("valid local date")
        .with_timezone(&Utc);

    let make = |name: &'static str,
                domain: &'static str,
                subject: &'static str,
                body: &'static str,
                html: Option<&'static str>| {
        DetectInput {
            from_name: name,
            from_domain: domain,
            subject,
            body_text: body,
            texts: &[],
            body_html: html,
            link_count: 1,
            body_word_count: 40,
            has_unsubscribe: false,
            received_at: sent,
        }
    };

    let mut passed = 0usize;
    let mut total = 0usize;
    let mut check = |name: &str, ok: bool| {
        total += 1;
        if ok {
            passed += 1;
        } else {
            eprintln!("  SUITE FAIL: {name}");
        }
    };

    let de = detect(&make(
        "DHL Paket",
        "dhl.de",
        "Ihr Paket ist unterwegs",
        "Voraussichtliche Zustellung morgen zwischen 10:00 und 14:00 Uhr.\nSendungsnummer: 00340434161094042557",
        None,
    ));
    check(
        "german_morgen_eta",
        de.decision == Decision::Create && de.eta_until.is_some(),
    );

    let fr = detect(&make(
        "Colissimo",
        "laposte.fr",
        "Votre colis est en route",
        "Livraison prévue le 16 mars 2026.\nNuméro de suivi: CB123456789FR",
        None,
    ));
    check(
        "french_date_eta",
        fr.decision == Decision::Create && fr.eta_until.is_some(),
    );

    let jp = detect(&make(
        "Yamato",
        "kuronekoyamato.co.jp",
        "お荷物お届けのお知らせ",
        "お届け予定日: 2026年3月16日\nお問い合わせ番号: 1234-5678-9012",
        None,
    ));
    check(
        "japanese_date_eta",
        jp.decision == Decision::Create && jp.eta_until.is_some(),
    );

    let span = detect(&make(
        "Northside Lamps",
        "northside.example",
        "Your order has been dispatched",
        "Your lamp is on its way and should arrive within 3-5 working days.\nOrder number: 48210",
        None,
    ));
    check(
        "working_days_span_eta",
        span.decision == Decision::Create && span.eta_from.is_some() && span.eta_until.is_some(),
    );

    let href_only = detect(&make(
        "Northside Lamps",
        "northside.example",
        "Your order is on its way",
        "Good news, we posted your lamp today. Track your parcel below.\nOrder number: 48210",
        Some(
            r#"<html><body><p>Good news, we posted your lamp today.</p><a href="https://www.ups.com/track?tracknum=1Z5R89390357567127">Track package</a></body></html>"#,
        ),
    ));
    check(
        "html_href_tracking_extraction",
        href_only.decision == Decision::Create
            && href_only.primary_tracking_number().as_deref() == Some("1Z5R89390357567127")
            && href_only.tracking_url.is_some(),
    );

    let evri = detect(&make(
        "Evri",
        "evri.com",
        "We've got your parcel",
        "Your parcel from Northside is with us.\nTracking number: H00A1B1234567890",
        None,
    ));
    check(
        "evri_carrier_and_tracking",
        evri.decision == Decision::Create
            && evri.carrier.as_deref() == Some("evri")
            && evri.primary_tracking_number().as_deref() == Some("H00A1B1234567890"),
    );

    let numberless = detect(&make(
        "Local Couriers",
        "localcouriers.example",
        "Your parcel is out for delivery",
        "Your driver is 3 stops away and will deliver your parcel today between 14:00 and 16:00.",
        None,
    ));
    check(
        "numberless_parcel_not_rejected",
        numberless.decision != Decision::Reject,
    );

    let meal = detect(&make(
        "Deliveroo",
        "deliveroo.co.uk",
        "Your order is on its way",
        "Your rider is bringing your burger and fries from Five Guys.\nOrder #88412",
        None,
    ));
    check("meal_rejected", meal.decision == Decision::Reject);

    let review = detect(&make(
        "Northside Lamps",
        "northside.example",
        "How was your delivery?",
        "Your order #48210 was delivered last week. Leave a review and tell us what you think.",
        None,
    ));
    check(
        "review_survey_rejected",
        review.decision == Decision::Reject,
    );

    let digital = detect(&make(
        "CloudApp",
        "cloudapp.example",
        "Order confirmation #99201",
        "Thank you for your subscription renewal. Download your licence key below.",
        None,
    ));
    check(
        "digital_order_rejected",
        digital.decision == Decision::Reject,
    );

    (passed, total)
}

fn main() {
    let (suite_pass, suite_total) = eval_deterministic_suite();
    let d5 = 2.0 * (suite_pass as f64 / suite_total.max(1) as f64);

    let Some(path) = std::env::args().nth(1).map(PathBuf::from) else {
        println!("=== PARCELS DETERMINISTIC SUITE ===");
        println!("D5 Deterministic edge-case suite: {suite_pass}/{suite_total} -> {d5:.2}/2.00");
        println!("Pass a gold JSONL path as argv[1] to score D1-D4.");
        return;
    };

    let content = std::fs::read_to_string(&path).expect("gold jsonl readable");
    let rows: Vec<GoldRow> = content
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("valid gold json"))
        .collect();

    let mut tp = 0usize;
    let mut fp = 0usize;
    let mut fn_reject = 0usize;
    let mut fn_shortlist = 0usize;
    let mut tn_shortlist = 0usize;
    let mut stage_ok = 0usize;
    let mut stage_total = 0usize;
    let mut track_ok = 0usize;
    let mut track_total = 0usize;
    let mut order_ok = 0usize;
    let mut order_total = 0usize;
    let mut courier_ok = 0usize;
    let mut courier_total = 0usize;
    let mut eta_ok = 0usize;
    let mut eta_total = 0usize;
    let mut stage_confusions: BTreeMap<(String, String), usize> = BTreeMap::new();
    let mut misses: Vec<String> = Vec::new();

    for (idx, row) in rows.iter().enumerate() {
        let is_parcel = row.label.kind == "p";
        let sent = DateTime::from_timestamp(row.date, 0).unwrap_or_else(Utc::now);

        let (decision, signal) = if row.direction == "outbound" {
            (Decision::Reject, None)
        } else {
            let mut texts: Vec<&str> = Vec::new();
            if !row.body_text.trim().is_empty() {
                texts.push(row.body_text.as_str());
            }
            if let Some(plain) = row.text_plain.as_deref() {
                if !plain.trim().is_empty() {
                    texts.push(plain);
                }
            }
            let sig = detect(&DetectInput {
                from_name: &row.from_name,
                from_domain: &row.sender_domain,
                subject: &row.subject,
                body_text: &row.body_text,
                texts: &texts,
                body_html: row.text_html.as_deref(),
                link_count: row.link_count,
                body_word_count: row.body_word_count,
                has_unsubscribe: row.has_unsubscribe,
                received_at: sent,
            });
            (sig.decision, Some(sig))
        };

        let pred_create = decision == Decision::Create;
        let pred_shortlist = decision == Decision::ShortlistLlm;

        match (is_parcel, pred_create) {
            (true, true) => tp += 1,
            (false, true) => {
                fp += 1;
                misses.push(format!(
                    "  FP #{idx} id={} kind={} from={} subj={:?} sig_stage={:?} key={:?}",
                    trunc(&row.id, 8),
                    row.label.kind,
                    row.from_email,
                    trunc(&row.subject, 60),
                    signal.as_ref().and_then(|s| s.stage),
                    signal.as_ref().and_then(|s| s.dedup_key.as_deref()),
                ));
            }
            (true, false) => {
                if pred_shortlist {
                    fn_shortlist += 1;
                } else {
                    fn_reject += 1;
                }
                misses.push(format!(
                    "  FN({}) #{idx} id={} stage={:?} from={} subj={:?} need_att={} key={:?}",
                    if pred_shortlist {
                        "shortlist"
                    } else {
                        "reject"
                    },
                    trunc(&row.id, 8),
                    row.label.stage,
                    row.from_email,
                    trunc(&row.subject, 60),
                    row.label.needs_attachment,
                    signal.as_ref().and_then(|s| s.dedup_key.as_deref()),
                ));
            }
            (false, false) => {
                if pred_shortlist {
                    tn_shortlist += 1;
                }
            }
        }

        if is_parcel {
            if let Some(sig) = signal.as_ref().filter(|s| s.decision == Decision::Create) {
                if let Some(want_stage) = row.label.stage.as_deref().and_then(label_stage_to_status)
                {
                    stage_total += 1;
                    if sig.stage == Some(want_stage) {
                        stage_ok += 1;
                    } else {
                        let got = sig
                            .stage
                            .map_or_else(|| "none".to_string(), |s| s.as_str().to_string());
                        *stage_confusions
                            .entry((want_stage.as_str().to_string(), got.clone()))
                            .or_default() += 1;
                        misses.push(format!(
                            "  STAGE #{idx} id={} want={} got={} subj={:?}",
                            trunc(&row.id, 8),
                            want_stage.as_str(),
                            got,
                            trunc(&row.subject, 60),
                        ));
                    }
                }
                if !row.label.tracking_numbers.is_empty() {
                    track_total += 1;
                    let want: Vec<String> =
                        row.label.tracking_numbers.iter().map(|s| bare(s)).collect();
                    let got: Vec<String> = sig
                        .tracking_numbers
                        .iter()
                        .map(|t| bare(&t.number))
                        .collect();
                    if want.iter().any(|w| got.contains(w)) {
                        track_ok += 1;
                    } else {
                        misses.push(format!(
                            "  TRACK #{idx} id={} want={:?} got={:?}",
                            &row.id[..8.min(row.id.len())],
                            row.label.tracking_numbers,
                            got,
                        ));
                    }
                }
                if let Some(want_order) = row.label.order_number.as_deref() {
                    order_total += 1;
                    let ok = sig
                        .order_number
                        .as_deref()
                        .is_some_and(|g| bare(g) == bare(want_order));
                    if ok {
                        order_ok += 1;
                    } else {
                        misses.push(format!(
                            "  ORDER #{idx} id={} want={want_order:?} got={:?}",
                            &row.id[..8.min(row.id.len())],
                            sig.order_number,
                        ));
                    }
                }
                if let Some(want_courier) = row.label.courier.as_deref() {
                    courier_total += 1;
                    let want_norm = mxr_deliveries::data::normalize_carrier(want_courier);
                    let ok = sig
                        .carrier
                        .as_deref()
                        .is_some_and(|g| mxr_deliveries::data::normalize_carrier(g) == want_norm);
                    if ok {
                        courier_ok += 1;
                    } else {
                        misses.push(format!(
                            "  COURIER #{idx} id={} want={want_norm} got={:?}",
                            &row.id[..8.min(row.id.len())],
                            sig.carrier,
                        ));
                    }
                }
                if let Some(want_day) = row.label.arrival_day.as_deref() {
                    eta_total += 1;
                    let expected = mxr_deliveries::arrival::moments(
                        &mail_parcels::Arrival {
                            day: want_day.to_string(),
                            last_day: None,
                            from: None,
                            until: None,
                        },
                        sent,
                    );
                    let got_dates = (
                        sig.eta_from.map(|d| d.date_naive()),
                        sig.eta_until.map(|d| d.date_naive()),
                    );
                    let want_dates = (
                        expected.0.map(|d| d.date_naive()),
                        expected.1.map(|d| d.date_naive()),
                    );
                    let ok = match want_dates {
                        (None, None) => sig.eta_from.is_some() || sig.eta_until.is_some(),
                        (wf, wu) => {
                            let target = wu.or(wf);
                            let actual = got_dates.1.or(got_dates.0);
                            actual.is_some() && (actual == target || got_dates == want_dates)
                        }
                    };
                    if ok {
                        eta_ok += 1;
                    } else {
                        misses.push(format!(
                            "  ETA #{idx} id={} want={want_day:?} ({want_dates:?}) got={got_dates:?}",
                            trunc(&row.id, 8),
                        ));
                    }
                }
            }
        }
    }

    let prec = if tp + fp > 0 {
        tp as f64 / (tp + fp) as f64
    } else {
        1.0
    };
    let fn_total = fn_reject + fn_shortlist;
    let rec = if tp + fn_total > 0 {
        tp as f64 / (tp + fn_total) as f64
    } else {
        1.0
    };
    let stage_acc = if stage_total > 0 {
        stage_ok as f64 / stage_total as f64
    } else {
        1.0
    };
    let field_ok = track_ok + order_ok + courier_ok + eta_ok;
    let field_total = track_total + order_total + courier_total + eta_total;
    let field_acc = if field_total > 0 {
        field_ok as f64 / field_total as f64
    } else {
        1.0
    };

    let d1 = score_linear(prec, 0.70, 0.96, 2.0);
    let d2 = score_linear(rec, 0.50, 0.95, 2.0);
    let d3 = score_linear(stage_acc, 0.65, 0.94, 2.0);
    let d4 = score_linear(field_acc, 0.55, 0.92, 2.0);
    let total = d1 + d2 + d3 + d4 + d5;

    println!(
        "=== PARCELS & DELIVERIES 10-POINT BENCHMARK ({} emails) ===",
        rows.len()
    );
    println!(
        "D1 Real-inbox parcel precision: {:.1}% (tp={tp} fp={fp}) -> {d1:.2}/2.00",
        prec * 100.0
    );
    println!(
        "D2 Real-inbox parcel recall:    {:.1}% (tp={tp} fn_reject={fn_reject} fn_shortlist={fn_shortlist}) -> {d2:.2}/2.00",
        rec * 100.0
    );
    println!(
        "D3 Real-inbox stage accuracy:   {:.1}% ({stage_ok}/{stage_total}) -> {d3:.2}/2.00",
        stage_acc * 100.0
    );
    println!(
        "D4 Real-inbox field extraction: {:.1}% (track={track_ok}/{track_total} order={order_ok}/{order_total} courier={courier_ok}/{courier_total} eta={eta_ok}/{eta_total}) -> {d4:.2}/2.00",
        field_acc * 100.0
    );
    println!("D5 Deterministic edge-case suite: {suite_pass}/{suite_total} -> {d5:.2}/2.00");
    println!("Non-parcel shortlist noise (would hit LLM): {tn_shortlist}");
    println!("TOTAL SCORE: {total:.2}/10.00");

    if !stage_confusions.is_empty() {
        println!("\nStage confusions:");
        for ((w, g), c) in &stage_confusions {
            println!("  {w} -> {g}: {c}");
        }
    }
    if !misses.is_empty() {
        println!("\nMismatches ({}):", misses.len());
        for line in &misses {
            println!("{line}");
        }
    }
}
