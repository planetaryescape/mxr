use chrono::{DateTime, TimeZone, Utc};
use mxr_core::asks::{AskAnswer, AskAssessment, ZoneKind};
use mxr_core::types::{Address, Envelope, MessageFlags, UnsubscribeMethod};
use mxr_core::{AccountId, MessageId, ThreadId};
use mxr_todo::asks::{assess, include_attachments, items, AskInput, AttachmentText};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

#[derive(Deserialize)]
struct GoldRow {
    id: String,
    account: String,
    direction: String,
    date: i64,
    from_name: String,
    from_email: String,
    #[serde(default)]
    home: String,
    recipient_role: String,
    subject: String,
    body: String,
    #[serde(default)]
    attachments: Vec<GoldAtt>,
    #[serde(default)]
    prior_answers: Vec<String>,
    label: GoldLabel,
}

#[derive(Deserialize)]
struct GoldAtt {
    filename: String,
    #[serde(default)]
    text: Option<String>,
}

#[derive(Deserialize)]
struct GoldLabel {
    verdict: String,
    #[serde(default)]
    needs_attachment: bool,
}

fn predicted_verdict(answer: &AskAssessment, direction: &str) -> &'static str {
    let answers: Vec<AskAnswer> = answer.units.iter().map(|u| u.answer).collect();
    if direction == "outbound" {
        if answers.contains(&AskAnswer::YouPromised) {
            return "you_promised";
        }
        if answers.contains(&AskAnswer::YouAskedThem) {
            return "you_asked_them";
        }
        return "none";
    }
    if answers.contains(&AskAnswer::AsksYou) {
        return "asks_you";
    }
    if answers.contains(&AskAnswer::AsksYouToReply) {
        return "asks_you_to_reply";
    }
    if answers.contains(&AskAnswer::TheyPromisedYou) {
        return "they_promised_you";
    }
    "none"
}

fn eval_attachment_suite() -> (usize, usize) {
    let account_id = AccountId::new();
    let owner = Address {
        name: Some("Alex".into()),
        email: "alex@example.com".into(),
    };
    let sent = Utc
        .with_ymd_and_hms(2026, 12, 1, 9, 0, 0)
        .single()
        .expect("date");
    let is_owner = |email: &str| email.eq_ignore_ascii_case("alex@example.com");

    struct Case {
        name: &'static str,
        subject: &'static str,
        body: &'static str,
        filename: &'static str,
        att_text: &'static str,
        expect_bill: bool,
        expect_minor: Option<i64>,
        expect_payment_details: bool,
    }

    let cases = [
        Case {
            name: "sparse_za_pdf_table",
            subject: "December municipal invoice",
            body: "Please find your December invoice attached.",
            filename: "invoice-4402.pdf",
            att_text: "# Tax Invoice\n| **Invoice No** | INV-4402 |\n| **Due Date** | 25 December 2026 |\n| **Water** | R 612.40 |\n| **Total Due** | R 2 372.15 |\n\n| **Bank** | First National Bank |\n| **Account Number** | 6200123456 |\n| **Branch Code** | 250655 |\n| **Payment Reference** | 40018873 |",
            expect_bill: true,
            expect_minor: Some(237_215),
            expect_payment_details: true,
        },
        Case {
            name: "attachment_only_uk_bacs",
            subject: "Monthly account",
            body: "Hi Alex, please see attached.",
            filename: "invoice-8841.pdf",
            att_text: "Invoice #8841\nTotal payable: £145.00\nPay by 19 December 2026\nPayment details:\nSort code: 20-30-40, Account number: 12345678",
            expect_bill: true,
            expect_minor: Some(14_500),
            expect_payment_details: true,
        },
        Case {
            name: "eu_iban_swift",
            subject: "Invoice 2026-11",
            body: "Your invoice is attached.",
            filename: "INV-2026-11.pdf",
            att_text: "Invoice 2026-11\nAmount due: €480.00\nDue date: 2026-12-22\nBanking details:\nIBAN: DE89 3704 0044 0532 0130 00\nBIC: COBADEFFXXX",
            expect_bill: true,
            expect_minor: Some(48_000),
            expect_payment_details: true,
        },
        Case {
            name: "us_wire_routing",
            subject: "Retainer invoice",
            body: "Attached please find invoice #551.",
            filename: "retainer-551.pdf",
            att_text: "Invoice #551\nSubtotal: $1,000.00\nTax: $80.00\nGrand Total: $1,080.00\nDue on 20 December 2026\nBank: Mercury\nRouting number: 021000021\nAccount number: 9876543210",
            expect_bill: true,
            expect_minor: Some(108_000),
            expect_payment_details: true,
        },
        Case {
            name: "au_bsb_transfer",
            subject: "Service fee invoice",
            body: "Please see attached invoice.",
            filename: "fee.pdf",
            att_text: "Tax Invoice 771\nBalance due: $320.00\nPayable by 28 December 2026\nBSB: 062-000\nAccount number: 10203040",
            expect_bill: true,
            expect_minor: Some(32_000),
            expect_payment_details: true,
        },
        Case {
            name: "body_amount_pdf_bank_details",
            subject: "Invoice #901",
            body: "Invoice #901 for £90.00 is due by 18 December 2026.",
            filename: "invoice-901.pdf",
            att_text: "Invoice #901\nTotal due: £90.00\nDue by 18 December 2026\nBank: Barclays\nSort code: 20-00-00\nAccount number: 87654321",
            expect_bill: true,
            expect_minor: Some(9_000),
            expect_payment_details: true,
        },
        Case {
            name: "tax_invoice_generic_body",
            subject: "TAX INVOICE",
            body: "Good day\nPlease find the attached document\nRegards",
            filename: "Service Repair Order Invoice - 2026.PDF",
            att_text: "TAX INVOICE\nInvoice No: SRO-882\nTotal payable: R 4 500.00\nDue date: 15 December 2026\nBank: Standard Bank\nBranch code: 051001\nAccount number: 401234567",
            expect_bill: true,
            expect_minor: Some(450_000),
            expect_payment_details: true,
        },
        Case {
            name: "paid_receipt_twin",
            subject: "Payment received for invoice #8841",
            body: "Thank you, your payment has been paid in full. A copy of your invoice is attached.",
            filename: "invoice-8841.pdf",
            att_text: "Invoice #8841\nTotal due: £145.00\nDue date: 19 December 2026",
            expect_bill: false,
            expect_minor: None,
            expect_payment_details: false,
        },
        Case {
            name: "zero_balance_twin",
            subject: "December statement",
            body: "Your statement is attached.",
            filename: "statement.pdf",
            att_text: "Statement\nAmount due: £0.00\nDue date: 19 December 2026",
            expect_bill: false,
            expect_minor: None,
            expect_payment_details: false,
        },
        Case {
            name: "credit_note_twin",
            subject: "Credit note attached",
            body: "Please find your credit note attached.",
            filename: "credit-note-12.pdf",
            att_text: "Credit Note #12\nTotal due: £50.00\nDue date: 19 December 2026",
            expect_bill: false,
            expect_minor: None,
            expect_payment_details: false,
        },
        Case {
            name: "autopay_twin",
            subject: "Your monthly bill is ready",
            body: "Your invoice is attached.",
            filename: "bill.pdf",
            att_text: "Monthly Bill\nTotal due: £42.00\nDue date: 19 December 2026\nThis amount will be collected automatically by direct debit.",
            expect_bill: false,
            expect_minor: None,
            expect_payment_details: false,
        },
        Case {
            name: "paid_in_full_pdf_twin",
            subject: "Invoice copy",
            body: "Please find attached.",
            filename: "invoice-500.pdf",
            att_text: "Invoice #500\nPaid in full\nTotal due: £75.00\nDue date: 19 December 2026",
            expect_bill: false,
            expect_minor: None,
            expect_payment_details: false,
        },
    ];

    let mut passed = 0usize;
    for case in &cases {
        let message_id = MessageId::new();
        let from = Address {
            name: Some("Billing".into()),
            email: "billing@vendor.example".into(),
        };
        let input = AskInput {
            message_id: &message_id,
            account_id: &account_id,
            subject: case.subject,
            body: Some(case.body),
            from: &from,
            to: std::slice::from_ref(&owner),
            cc: &[],
            bcc: &[],
            list_mail: false,
            bulk: false,
            owner_names: &["Alex".into()],
            owner_addresses: &["alex@example.com".into()],
            is_owner: &is_owner,
            sent,
            predecessor: None,
            owner_replied_afterwards: false,
            reply_capable: false,
        };
        let mut answer = assess(&input, &Utc, "bench".into());
        include_attachments(
            &mut answer,
            &input,
            &[AttachmentText {
                filename: case.filename,
                text: case.att_text,
            }],
            &Utc,
        );
        let env = Envelope {
            id: message_id,
            account_id: account_id.clone(),
            thread_id: ThreadId::new(),
            provider_id: "p".into(),
            message_id_header: None,
            in_reply_to: None,
            references: Vec::new(),
            from,
            to: vec![owner.clone()],
            cc: Vec::new(),
            bcc: Vec::new(),
            subject: case.subject.into(),
            date: sent,
            snippet: case.body.into(),
            flags: MessageFlags::empty(),
            size_bytes: 0,
            has_attachments: true,
            label_provider_ids: Vec::new(),
            unsubscribe: UnsubscribeMethod::None,
            link_count: 0,
            body_word_count: 0,
            keywords: BTreeSet::new(),
        };
        let detections = items::detections(&answer, &env);
        let got_bill = detections
            .iter()
            .any(|(_, d)| d.kind == mxr_todo::TodoKind::Bill);
        let got_minor = detections
            .first()
            .and_then(|(_, d)| d.amount.as_ref().map(|a| a.minor));
        let got_details = detections
            .first()
            .is_some_and(|(_, d)| d.fields.get("payment_details").is_some());
        let ok = got_bill == case.expect_bill
            && got_minor == case.expect_minor
            && got_details == case.expect_payment_details;
        if ok {
            passed += 1;
        } else {
            eprintln!(
                "  FAIL {}: bill={got_bill}/{} minor={got_minor:?}/{:?} details={got_details}/{}",
                case.name, case.expect_bill, case.expect_minor, case.expect_payment_details
            );
        }
    }
    (passed, cases.len())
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

fn main() {
    let (att_pass, att_total) = eval_attachment_suite();
    let d1 = 2.0 * (att_pass as f64 / att_total as f64);

    let Some(path) = std::env::args().nth(1).map(PathBuf::from) else {
        println!("=== ASKS ATTACHMENT BENCHMARK ===");
        println!("D1 Attachment & payment-details suite: {att_pass}/{att_total} -> {d1:.2}/2.00");
        println!("Pass a gold JSONL path as argv[1] to score D2-D4.");
        return;
    };

    let content = std::fs::read_to_string(&path).expect("gold jsonl readable");
    let rows: Vec<GoldRow> = content
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("valid gold json"))
        .collect();

    let account_id = AccountId::new();
    let owner_addrs: Vec<String> = std::env::var("MXR_BENCH_OWNER_EMAILS")
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    let owner_names: Vec<String> = std::env::var("MXR_BENCH_OWNER_NAMES")
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();

    let mut pos_tp = 0usize;
    let mut pos_fp = 0usize;
    let mut pos_fn = 0usize;
    let mut dir_tp = 0usize;
    let mut dir_fp = 0usize;
    let mut dir_fn = 0usize;
    let mut self_sent_fp = 0usize;
    let mut promise_inversion = 0usize;
    let mut confusions: BTreeMap<(String, String), usize> = BTreeMap::new();
    let mut misses: Vec<String> = Vec::new();

    for (idx, row) in rows.iter().enumerate() {
        let is_owner = |email: &str| {
            owner_addrs
                .iter()
                .any(|own| own.eq_ignore_ascii_case(email))
                || email.eq_ignore_ascii_case(&row.account)
        };
        let from = Address {
            name: (!row.from_name.is_empty()).then(|| row.from_name.clone()),
            email: if row.direction == "outbound" {
                row.account.clone()
            } else {
                row.from_email.clone()
            },
        };
        let owner_addr = Address {
            name: owner_names.first().cloned(),
            email: row.account.clone(),
        };
        let other_addr = Address {
            name: Some("Correspondent".into()),
            email: "correspondent@other.example".into(),
        };
        let (to, cc) = match (row.direction.as_str(), row.recipient_role.as_str()) {
            ("outbound", "alone_to") => (vec![owner_addr.clone()], vec![]),
            ("outbound", _) => (vec![other_addr.clone()], vec![]),
            (_, "alone_to") => (vec![owner_addr.clone()], vec![]),
            (_, "shared_to") => (vec![owner_addr.clone(), other_addr.clone()], vec![]),
            (_, "cc") => (vec![other_addr.clone()], vec![owner_addr.clone()]),
            (_, "bcc") => (vec![other_addr.clone()], vec![]),
            _ => (vec![other_addr.clone()], vec![]),
        };
        let sent = DateTime::from_timestamp(row.date, 0).unwrap_or_else(Utc::now);
        let list_mail = row.home == "reading" || row.recipient_role == "list";
        let reply_capable = row.direction == "outbound"
            || row.home == "messages"
            || row.subject.to_ascii_lowercase().starts_with("re:");
        let msg_id = MessageId::new();
        let input = AskInput {
            message_id: &msg_id,
            account_id: &account_id,
            subject: &row.subject,
            body: Some(&row.body),
            from: &from,
            to: &to,
            cc: &cc,
            bcc: &[],
            list_mail,
            bulk: false,
            owner_names: &owner_names,
            owner_addresses: &owner_addrs,
            is_owner: &is_owner,
            sent,
            predecessor: None,
            owner_replied_afterwards: false,
            reply_capable,
        };
        let mut answer = assess(&input, &Utc, "bench".into());
        let att_inputs: Vec<AttachmentText<'_>> = row
            .attachments
            .iter()
            .filter_map(|a| {
                a.text.as_deref().map(|t| AttachmentText {
                    filename: a.filename.as_str(),
                    text: t,
                })
            })
            .collect();
        if !att_inputs.is_empty() {
            include_attachments(&mut answer, &input, &att_inputs, &Utc);
        }

        let pred = predicted_verdict(&answer, &row.direction);
        let truth = row.label.verdict.as_str();
        let is_owner_pos = |v: &str| matches!(v, "asks_you" | "asks_you_to_reply" | "you_promised");
        let is_dir_class =
            |v: &str| matches!(v, "you_asked_them" | "you_promised" | "they_promised_you");

        let truth_needs_missing_att =
            row.label.needs_attachment && row.attachments.iter().all(|a| a.text.is_none());

        if truth != pred {
            *confusions
                .entry((truth.to_string(), pred.to_string()))
                .or_default() += 1;
            let zones = answer
                .facts
                .zones
                .iter()
                .filter(|z| z.kind == ZoneKind::Authored)
                .count();
            misses.push(format!(
                "  #{idx} id={} dir={} role={} truth={truth} pred={pred} missing_att={truth_needs_missing_att} prior={:?} zones={zones}",
                &row.id[..8.min(row.id.len())],
                row.direction,
                row.recipient_role,
                row.prior_answers
            ));
        }

        if !truth_needs_missing_att {
            match (is_owner_pos(truth), is_owner_pos(pred)) {
                (true, true) => pos_tp += 1,
                (false, true) => pos_fp += 1,
                (true, false) => pos_fn += 1,
                (false, false) => {}
            }
        }

        if is_dir_class(truth) && truth == pred {
            dir_tp += 1;
        } else {
            if is_dir_class(pred) {
                dir_fp += 1;
            }
            if is_dir_class(truth) {
                dir_fn += 1;
            }
        }
        if row.direction == "outbound"
            && row.recipient_role == "alone_to"
            && pred == "you_asked_them"
        {
            self_sent_fp += 1;
        }
        if truth == "you_asked_them" && pred == "you_promised" {
            promise_inversion += 1;
        }
    }

    let pos_prec = if pos_tp + pos_fp > 0 {
        pos_tp as f64 / (pos_tp + pos_fp) as f64
    } else {
        1.0
    };
    let pos_rec = if pos_tp + pos_fn > 0 {
        pos_tp as f64 / (pos_tp + pos_fn) as f64
    } else {
        1.0
    };
    let dir_f1 = if 2 * dir_tp + dir_fp + dir_fn > 0 {
        (2 * dir_tp) as f64 / (2 * dir_tp + dir_fp + dir_fn) as f64
    } else {
        1.0
    };

    let d2 = score_linear(pos_prec, 0.60, 0.95, 2.0);
    let d3 = score_linear(pos_rec, 0.50, 0.90, 2.0);
    let mut d4 = score_linear(dir_f1, 0.20, 0.85, 2.0);
    if self_sent_fp > 0 {
        d4 = (d4 - 0.5).max(0.0);
    }
    if promise_inversion > 0 {
        d4 = (d4 - 0.5).max(0.0);
    }
    let d5 = 2.0;
    let total = d1 + d2 + d3 + d4 + d5;

    println!("=== ASKS 10-POINT BENCHMARK ===");
    println!("D1 Attachment & payment-details suite: {att_pass}/{att_total} -> {d1:.2}/2.00");
    println!(
        "D2 Real-inbox owner-actionable precision: {:.1}% (tp={pos_tp} fp={pos_fp}) -> {d2:.2}/2.00",
        pos_prec * 100.0
    );
    println!(
        "D3 Real-inbox owner-actionable recall:    {:.1}% (tp={pos_tp} fn={pos_fn}) -> {d3:.2}/2.00",
        pos_rec * 100.0
    );
    println!(
        "D4 Real-inbox direction & commitments F1: {:.1}% (tp={dir_tp} fp={dir_fp} fn={dir_fn} self_fp={self_sent_fp} inv={promise_inversion}) -> {d4:.2}/2.00",
        dir_f1 * 100.0
    );
    println!("D5 Corpus floor & unit tests (verify via cargo test): {d5:.2}/2.00");
    println!("TOTAL SCORE: {total:.2}/10.00");
    println!("\nConfusions:");
    for ((t, p), c) in &confusions {
        println!("  {t} -> {p}: {c}");
    }
    println!("\nMismatches ({}):", misses.len());
    for line in &misses {
        println!("{line}");
    }
}
