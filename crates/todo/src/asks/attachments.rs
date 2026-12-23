use super::{candidates, document, votes, AskInput};
use chrono::TimeZone;
use mxr_core::asks::*;
use once_cell::sync::Lazy;
use regex::Regex;

static TOTAL_DUE_LINE: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)(?-u:\b)(?:amount\s+(?:due|payable|owed|outstanding)|total\s+(?:amount\s+)?(?:due|payable|to\s+pay|owing)|balance\s+(?:due|payable|outstanding)|net\s+payable|please\s+pay|minimum\s+(?:payment|amount)|invoice\s+total|grand\s+total|total\s+amount)(?-u:\b)",
    )
});
static DUE_LINE: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)(?-u:\b)(?:due(?:\s+date|\s+by|\s+on)?|pay(?:ment|able)?\s+(?:by|due|before|date|terms)|no\s+later\s+than|deadline|within\s+[0-9]{1,3}\s+days)(?-u:\b)",
    )
});
static BILL_FILENAME: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)(?:invoice|inv[-_ ]?[0-9]|bill|statement|levy|account|utility|rates|tax|rent|tuition|fee|remittance|notice)",
    )
});
static ATTACH_HINT: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)(?-u:\b)(?:attach(?:ed|ment|ing)|enclosed|invoice|bill|statement|levy|payment|remittance|fee|account|pay|due)(?-u:\b)",
    )
});
static CREDIT_OR_PAID_HEADER: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)(?-u:\b)(?:paid\s+in\s+full|payment\s+(?:received|confirmed|successful|complete)|amount\s+paid\s*[:=]\s*total|tax\s+receipt|receipt\s+(?:no|number|#)|credit\s+note|refund\s+advice|will\s+be\s+(?:collected|debited|taken)\s+(?:automatically|by\s+direct\s+debit)|paid\s+by\s+direct\s+debit)(?-u:\b)",
    )
});

#[derive(Debug, Clone, Copy)]
pub struct AttachmentText<'a> {
    pub filename: &'a str,
    pub text: &'a str,
}

pub fn include_attachments<Tz>(
    answer: &mut AskAssessment,
    input: &AskInput<'_>,
    attachments: &[AttachmentText<'_>],
    tz: &Tz,
) where
    Tz: TimeZone,
    Tz::Offset: std::fmt::Display,
{
    if attachments.is_empty() || answer.facts.owner_authored || input.list_mail || input.bulk {
        return;
    }

    let anchor = input.sent.with_timezone(tz);
    let mut added = Vec::new();
    for attachment in attachments {
        let normalized = normalize_attachment_text(attachment.text);
        if normalized.is_empty() {
            continue;
        }
        let zone = answer.facts.zones.len();
        answer.facts.zones.push(AskZone {
            kind: ZoneKind::Attachment,
            author: Some(input.from.email.clone()),
            text: normalized,
        });
        answer.attachments.push(AskAttachmentEvidence {
            zone,
            filename: attachment.filename.to_string(),
        });
        candidates::extract_zone(&mut answer.facts, zone, anchor.clone(), &input.from.email);
        added.push((zone, attachment.filename));
    }

    if added.is_empty() {
        return;
    }

    let settled_non_bill = answer.units.iter().any(|unit| {
        matches!(
            answer.facts.zones[unit.zone].kind,
            ZoneKind::Authored | ZoneKind::Subject
        ) && matches!(
            unit.document.kind,
            DocumentKind::PaymentConfirmation
                | DocumentKind::Credit
                | DocumentKind::AutomaticPayment
                | DocumentKind::Offer
        )
    });
    if settled_non_bill {
        return;
    }

    let readings: Vec<AttachmentBillReading> = added
        .iter()
        .filter_map(|(zone, filename)| read_attachment_bill(&answer.facts, *zone, filename))
        .collect();
    if readings.is_empty() {
        return;
    }

    let incomplete_bills: Vec<usize> = answer
        .units
        .iter()
        .enumerate()
        .filter(|(_, unit)| {
            answer.facts.zones[unit.zone].kind == ZoneKind::Authored
                && matches!(
                    unit.document.kind,
                    DocumentKind::Bill | DocumentKind::Statement
                )
                && matches!(
                    unit.document.status,
                    PaymentStatus::Due | PaymentStatus::PastDue
                )
                && !unit.document.required_fields_present
        })
        .map(|(index, _)| index)
        .collect();

    if let [unit_index] = incomplete_bills.as_slice() {
        let unit_index = *unit_index;
        if let Some(reading) = pick_single_bill(&readings) {
            if supplement_authored_bill(answer, input, unit_index, reading) {
                suppress_duplicate_subject_bill(answer);
                return;
            }
        }
    }

    let complete_bills: Vec<usize> = answer
        .units
        .iter()
        .enumerate()
        .filter(|(_, unit)| {
            answer.facts.zones[unit.zone].kind == ZoneKind::Authored
                && unit.answer == AskAnswer::AsksYou
                && unit
                    .tags
                    .as_ref()
                    .is_some_and(|tags| tags.action == ActionKind::Pay)
        })
        .map(|(index, _)| index)
        .collect();

    if !complete_bills.is_empty() {
        if let [unit_index] = complete_bills.as_slice() {
            if let Some(reading) = pick_single_bill(&readings) {
                if let Some(reference) = reading.reference {
                    let unit = &mut answer.units[*unit_index];
                    if unit
                        .tags
                        .as_ref()
                        .is_some_and(|tags| tags.reference.is_none())
                    {
                        for vote in &mut unit.votes {
                            if vote.tags.reference.is_none() {
                                vote.tags.reference = Some(reference);
                            }
                        }
                        if let Some(tags) = &mut unit.tags {
                            tags.reference = Some(reference);
                        }
                    }
                }
            }
        }
        return;
    }

    let has_failed_payment = answer.units.iter().any(|unit| {
        matches!(
            answer.facts.zones[unit.zone].kind,
            ZoneKind::Authored | ZoneKind::Subject
        ) && unit.document.kind == DocumentKind::FailedPayment
    });
    if has_failed_payment {
        return;
    }

    let authored_text = answer
        .facts
        .zones
        .iter()
        .filter(|zone| matches!(zone.kind, ZoneKind::Subject | ZoneKind::Authored))
        .map(|zone| zone.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let sparse_or_hinted =
        authored_text.trim().chars().count() <= 160 || ATTACH_HINT.is_match(&authored_text);

    for reading in readings {
        if !reading.complete() {
            continue;
        }
        if !sparse_or_hinted && !reading.filename_hints_bill {
            continue;
        }
        let Some(amount) = reading.amount else {
            continue;
        };
        let tags = AskTags {
            act: Act::Obligation,
            actor: Actor::Owner,
            state: AskState::Pending,
            action: ActionKind::Pay,
            amount: Some(amount),
            due: reading.due,
            reference: reading.reference,
        };
        let resolved = super::resolve(Some(&tags), input.owner_replied_afterwards);
        answer.units.push(AskUnit {
            zone: reading.zone,
            span: reading.span,
            votes: vec![AskVote {
                rule: "attachment_bill_document".into(),
                tags: tags.clone(),
            }],
            tags: Some(tags),
            document: DocumentReading {
                kind: reading.kind,
                status: reading.status,
                required_fields_present: true,
            },
            answer: resolved,
        });
    }
    if answer.units.iter().any(|unit| {
        answer.facts.zones[unit.zone].kind == ZoneKind::Attachment
            && unit.answer == AskAnswer::AsksYou
    }) {
        suppress_duplicate_subject_bill(answer);
    }
}

struct AttachmentBillReading {
    zone: usize,
    span: AskSpan,
    kind: DocumentKind,
    status: PaymentStatus,
    amount: Option<usize>,
    due: Option<usize>,
    due_now: bool,
    reference: Option<usize>,
    filename_hints_bill: bool,
}

impl AttachmentBillReading {
    const fn complete(&self) -> bool {
        self.amount.is_some() && (self.due.is_some() || self.due_now)
    }
}

fn pick_single_bill(readings: &[AttachmentBillReading]) -> Option<&AttachmentBillReading> {
    let mut complete = readings.iter().filter(|reading| reading.complete());
    if let (Some(first), None) = (complete.next(), complete.next()) {
        return Some(first);
    }
    if readings.len() == 1 {
        return readings.first();
    }
    None
}

fn supplement_authored_bill(
    answer: &mut AskAssessment,
    input: &AskInput<'_>,
    unit_index: usize,
    reading: &AttachmentBillReading,
) -> bool {
    let unit = &answer.units[unit_index];
    let existing_amounts: Vec<usize> = answer
        .facts
        .amounts
        .iter()
        .enumerate()
        .filter(|(_, amount)| candidates::inside(unit.zone, &unit.span, amount.zone, &amount.span))
        .map(|(index, _)| index)
        .collect();
    let chosen_amount = match existing_amounts.as_slice() {
        [] => reading.amount,
        [first, rest @ ..] => {
            let first_amount = &answer.facts.amounts[*first];
            let consistent = first_amount.minor > 0
                && rest.iter().all(|idx| {
                    let other = &answer.facts.amounts[*idx];
                    other.minor == first_amount.minor && other.currency == first_amount.currency
                });
            if !consistent {
                return false;
            }
            if let Some(att_idx) = reading.amount {
                let att_amount = &answer.facts.amounts[att_idx];
                if att_amount.minor != first_amount.minor
                    || att_amount.currency != first_amount.currency
                {
                    return false;
                }
            }
            Some(*first)
        }
    };
    let Some(amount) = chosen_amount else {
        return false;
    };

    let existing_dates: Vec<usize> = answer
        .facts
        .dates
        .iter()
        .enumerate()
        .filter(|(_, date)| candidates::inside(unit.zone, &unit.span, date.zone, &date.span))
        .map(|(index, _)| index)
        .collect();
    let chosen_due = match existing_dates.as_slice() {
        [] => reading.due,
        [first, rest @ ..] => {
            let first_date = &answer.facts.dates[*first];
            if !rest
                .iter()
                .all(|idx| answer.facts.dates[*idx].at == first_date.at)
            {
                return false;
            }
            if let Some(att_idx) = reading.due {
                if answer.facts.dates[att_idx].at != first_date.at {
                    return false;
                }
            }
            Some(*first)
        }
    };
    let due_now = reading.due_now
        || document::NOW
            .is_match(&answer.facts.zones[unit.zone].text[unit.span.start..unit.span.end]);
    if chosen_due.is_none() && !due_now {
        return false;
    }

    let source_text = &answer.facts.zones[unit.zone].text;
    let mut doc = unit.document.clone();
    doc.required_fields_present = true;
    if reading.status == PaymentStatus::PastDue {
        doc.status = PaymentStatus::PastDue;
    }
    let mut readings = votes::label(
        &source_text[unit.span.start..unit.span.end],
        &source_text[..unit.span.start],
        unit.zone,
        &unit.span,
        &answer.facts,
        &doc,
        input,
    );
    for vote in &mut readings {
        if vote.tags.action == ActionKind::Pay {
            vote.tags.amount = Some(amount);
            vote.tags.due = chosen_due;
            if vote.tags.reference.is_none() {
                vote.tags.reference = reading.reference;
            }
            vote.rule = format!("attachment_{}", vote.rule);
        }
    }
    let tags = readings
        .first()
        .map(|vote| vote.tags.clone())
        .filter(|first| readings.iter().all(|vote| &vote.tags == first));
    let resolved = super::resolve(tags.as_ref(), input.owner_replied_afterwards);
    let unit = &mut answer.units[unit_index];
    unit.document = doc;
    unit.votes = readings;
    unit.tags = tags;
    unit.answer = resolved;
    resolved == AskAnswer::AsksYou
}

fn suppress_duplicate_subject_bill(answer: &mut AskAssessment) {
    for unit in &mut answer.units {
        if answer.facts.zones[unit.zone].kind == ZoneKind::Subject
            && matches!(
                unit.document.kind,
                DocumentKind::Bill | DocumentKind::Statement
            )
            && !answer.facts.references.iter().any(|r| r.zone == unit.zone)
        {
            unit.answer = AskAnswer::Nothing;
        }
    }
}

fn read_attachment_bill(
    facts: &AskFacts,
    zone: usize,
    filename: &str,
) -> Option<AttachmentBillReading> {
    let text = facts.zones.get(zone)?.text.as_str();
    if CREDIT_OR_PAID_HEADER.is_match(text) || document::CREDIT.is_match(text) {
        return None;
    }
    if document::COMPLETE.is_match(text) && !TOTAL_DUE_LINE.is_match(text) {
        return None;
    }
    if document::AUTO.is_match(text) && !document::is_failed(text) {
        return None;
    }
    let filename_hints_bill = BILL_FILENAME.is_match(filename);
    let looks_like_bill = filename_hints_bill
        || document::is_bill(text)
        || document::STATEMENT.is_match(text)
        || TOTAL_DUE_LINE.is_match(text);
    if !looks_like_bill {
        return None;
    }
    let (amount, amount_span) = pick_attachment_amount(facts, zone, text)?;
    if facts.amounts[amount].minor <= 0 {
        return None;
    }
    let due = pick_attachment_due(facts, zone, text);
    let due_now = document::NOW.is_match(text);
    let reference = pick_attachment_reference(facts, zone);
    let kind = if document::STATEMENT.is_match(text) && !document::is_bill(text) {
        DocumentKind::Statement
    } else {
        DocumentKind::Bill
    };
    let status = if due_now {
        PaymentStatus::PastDue
    } else {
        PaymentStatus::Due
    };
    Some(AttachmentBillReading {
        zone,
        span: amount_span,
        kind,
        status,
        amount: Some(amount),
        due,
        due_now,
        reference,
        filename_hints_bill,
    })
}

fn pick_attachment_amount(facts: &AskFacts, zone: usize, text: &str) -> Option<(usize, AskSpan)> {
    let zone_amounts: Vec<(usize, &AskAmount)> = facts
        .amounts
        .iter()
        .enumerate()
        .filter(|(_, amount)| amount.zone == zone)
        .collect();
    if zone_amounts.is_empty() {
        return None;
    }

    let mut total_candidates: Vec<(usize, AskSpan)> = Vec::new();
    let mut offset = 0usize;
    for raw_line in text.split_inclusive('\n') {
        let line_start = offset;
        let line_end = offset + raw_line.trim_end_matches(['\r', '\n']).len();
        offset += raw_line.len();
        let line = &text[line_start..line_end];
        if !TOTAL_DUE_LINE.is_match(line) {
            continue;
        }
        let line_span = AskSpan {
            start: line_start,
            end: line_end,
        };
        let on_line: Vec<(usize, &AskAmount)> = zone_amounts
            .iter()
            .copied()
            .filter(|(_, amount)| candidates::inside(zone, &line_span, amount.zone, &amount.span))
            .collect();
        if let Some((idx, amount)) = on_line.last().copied() {
            if amount.minor <= 0 {
                return None;
            }
            total_candidates.push((idx, line_span));
        }
    }

    if let Some(last) = total_candidates.last() {
        return Some(last.clone());
    }

    let (first_idx, first) = zone_amounts[0];
    if first.minor > 0
        && zone_amounts
            .iter()
            .all(|(_, amount)| amount.minor == first.minor && amount.currency == first.currency)
    {
        return Some((first_idx, line_span_containing(text, first.span.start)));
    }

    None
}

fn pick_attachment_due(facts: &AskFacts, zone: usize, text: &str) -> Option<usize> {
    let zone_dates: Vec<(usize, &AskDate)> = facts
        .dates
        .iter()
        .enumerate()
        .filter(|(_, date)| date.zone == zone)
        .collect();
    if zone_dates.is_empty() {
        return None;
    }
    let mut due_line_dates: Vec<(usize, &AskDate)> = Vec::new();
    let mut offset = 0usize;
    for raw_line in text.split_inclusive('\n') {
        let line_start = offset;
        let line_end = offset + raw_line.trim_end_matches(['\r', '\n']).len();
        offset += raw_line.len();
        let line = &text[line_start..line_end];
        if !DUE_LINE.is_match(line) {
            continue;
        }
        let line_span = AskSpan {
            start: line_start,
            end: line_end,
        };
        for (idx, date) in &zone_dates {
            if candidates::inside(zone, &line_span, date.zone, &date.span) {
                due_line_dates.push((*idx, *date));
            }
        }
    }
    let pool = if due_line_dates.is_empty() {
        &zone_dates
    } else {
        &due_line_dates
    };
    let (first_idx, first) = pool[0];
    if pool.iter().all(|(_, date)| date.at == first.at) {
        return Some(first_idx);
    }
    None
}

fn pick_attachment_reference(facts: &AskFacts, zone: usize) -> Option<usize> {
    let priority = |kind: &str| match kind {
        "invoice" => 0,
        "account" => 1,
        "policy" => 2,
        "order" => 3,
        _ => 4,
    };
    facts
        .references
        .iter()
        .enumerate()
        .filter(|(_, reference)| reference.zone == zone)
        .min_by_key(|(idx, reference)| (priority(&reference.kind), *idx))
        .map(|(idx, _)| idx)
}

fn line_span_containing(text: &str, pos: usize) -> AskSpan {
    let start = text[..pos].rfind('\n').map_or(0, |idx| idx + 1);
    let end = text[pos..].find('\n').map_or(text.len(), |rel| pos + rel);
    AskSpan { start, end }
}

fn normalize_attachment_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for raw_line in raw.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            if !out.is_empty() && !out.ends_with("\n\n") {
                out.push('\n');
            }
            continue;
        }
        let normalized = if trimmed.starts_with('|') && trimmed.ends_with('|') && trimmed.len() >= 2
        {
            let inner = &trimmed[1..trimmed.len() - 1];
            if inner
                .chars()
                .all(|ch| matches!(ch, '-' | ':' | '|' | ' ' | '\t'))
            {
                continue;
            }
            let cells: Vec<String> = inner
                .split('|')
                .map(|cell| cell.replace("**", "").replace("__", "").trim().to_string())
                .filter(|cell| !cell.is_empty())
                .collect();
            if cells.is_empty() {
                continue;
            }
            if cells.len() == 2 {
                format!("{}: {}", cells[0].trim_end_matches(':'), cells[1])
            } else {
                cells.join(" | ")
            }
        } else {
            trimmed
                .trim_start_matches('#')
                .replace("**", "")
                .replace("__", "")
                .trim()
                .to_string()
        };
        if normalized.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&normalized);
    }
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asks::{assess, items};
    use chrono::{TimeZone, Utc};
    use mxr_core::{AccountId, Address, Envelope, MessageId, ThreadId};

    fn run_with_attachments(
        subject: &str,
        body: &str,
        attachments: &[AttachmentText<'_>],
    ) -> (AskAssessment, Envelope) {
        let account_id = AccountId::new();
        let message_id = MessageId::new();
        let from = Address {
            name: Some("Bergsig Municipality".into()),
            email: "billing@bergsig.example".into(),
        };
        let owner = Address {
            name: Some("Alex".into()),
            email: "alex@example.com".into(),
        };
        let sent = Utc
            .with_ymd_and_hms(2026, 12, 1, 9, 0, 0)
            .single()
            .expect("valid timestamp");
        let is_owner = |email: &str| email.eq_ignore_ascii_case("alex@example.com");
        let input = AskInput {
            message_id: &message_id,
            account_id: &account_id,
            subject,
            body: Some(body),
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
        let mut answer = assess(&input, &Utc, "att-test".into());
        include_attachments(&mut answer, &input, attachments, &Utc);
        let envelope = Envelope {
            id: message_id,
            account_id,
            thread_id: ThreadId::new(),
            provider_id: "p1".into(),
            message_id_header: None,
            in_reply_to: None,
            references: Vec::new(),
            from,
            to: vec![owner],
            cc: Vec::new(),
            bcc: Vec::new(),
            subject: subject.into(),
            date: sent,
            snippet: body.into(),
            flags: mxr_core::types::MessageFlags::empty(),
            size_bytes: 0,
            has_attachments: !attachments.is_empty(),
            label_provider_ids: Vec::new(),
            unsubscribe: mxr_core::types::UnsubscribeMethod::None,
            link_count: 0,
            body_word_count: 0,
            keywords: std::collections::BTreeSet::new(),
        };
        (answer, envelope)
    }

    #[test]
    fn supplements_sparse_invoice_email_with_pdf_amount_due_and_bank_details() {
        let pdf_markdown = "\
# Tax Invoice
| **Invoice No** | INV-4402 |
| **Due Date** | 25 December 2026 |
| **Water** | R 612.40 |
| **Electricity** | R 1 038.15 |
| **Total Due** | R 2 372.15 |

## Banking Details
| **Bank** | First National Bank |
| **Account Name** | Bergsig Municipality |
| **Account Number** | 6200123456 |
| **Branch Code** | 250655 |
| **Payment Reference** | 40018873 |";
        let (answer, envelope) = run_with_attachments(
            "December municipal invoice",
            "Please find your December invoice attached.",
            &[AttachmentText {
                filename: "invoice-4402.pdf",
                text: pdf_markdown,
            }],
        );
        let detections = items::detections(&answer, &envelope);
        assert_eq!(detections.len(), 1, "{detections:#?}");
        let (_, bill) = &detections[0];
        assert_eq!(bill.kind, crate::TodoKind::Bill);
        assert_eq!(
            bill.amount.as_ref().map(|a| (a.minor, a.currency.as_str())),
            Some((237_215, "ZAR"))
        );
        assert!(bill.due.is_some());
        assert_eq!(bill.doc_type.as_deref(), Some("bill_bank"));
        let payment_details = bill
            .fields
            .get("payment_details")
            .expect("payment details field");
        assert_eq!(
            payment_details.source,
            crate::provenance::FieldSource::Attachment
        );
        let evidence = payment_details
            .evidence
            .as_deref()
            .expect("payment details evidence");
        assert!(evidence.contains("First National Bank"), "{evidence}");
        assert!(evidence.contains("6200123456"), "{evidence}");
        assert!(evidence.contains("250655"), "{evidence}");
        assert!(evidence.contains("40018873"), "{evidence}");
        assert_eq!(
            bill.fields.get("amount").expect("amount field").source,
            crate::provenance::FieldSource::Attachment
        );
        assert_eq!(
            bill.fields
                .get("attachment")
                .expect("attachment field")
                .evidence
                .as_deref(),
            Some("invoice-4402.pdf")
        );
    }

    #[test]
    fn creates_bill_from_attachment_only_email() {
        let invoice = "\
Invoice #8841
Total payable: £145.00
Pay by 19 December 2026
Payment details:
Sort code: 20-30-40
Account number: 12345678";
        let (answer, envelope) = run_with_attachments(
            "Monthly account",
            "Hi Alex, please see attached.",
            &[AttachmentText {
                filename: "invoice-8841.pdf",
                text: invoice,
            }],
        );
        let detections = items::detections(&answer, &envelope);
        assert_eq!(detections.len(), 1, "{detections:#?}");
        let (_, bill) = &detections[0];
        assert_eq!(bill.kind, crate::TodoKind::Bill);
        assert_eq!(bill.amount.as_ref().map(|a| a.minor), Some(14_500));
        assert_eq!(bill.doc_type.as_deref(), Some("bill_bank"));
        assert!(bill.fields.get("payment_details").is_some());
    }

    #[test]
    fn paid_receipt_email_with_attached_invoice_does_not_create_bill() {
        let invoice = "Invoice #8841\nTotal due: £145.00\nDue date: 19 December 2026";
        let (answer, envelope) = run_with_attachments(
            "Payment received for invoice #8841",
            "Thank you, your payment has been paid in full. A copy of your invoice is attached.",
            &[AttachmentText {
                filename: "invoice-8841.pdf",
                text: invoice,
            }],
        );
        let detections = items::detections(&answer, &envelope);
        assert!(detections.is_empty(), "{detections:#?}");
    }

    #[test]
    fn zero_balance_or_paid_pdf_attachment_does_not_create_bill() {
        let paid_pdf = "Invoice #9921\nAmount due: £0.00\nDue date: 19 December 2026";
        let (answer, envelope) = run_with_attachments(
            "Your invoice is attached",
            "Please find your invoice attached.",
            &[AttachmentText {
                filename: "invoice-9921.pdf",
                text: paid_pdf,
            }],
        );
        assert!(items::detections(&answer, &envelope).is_empty());
    }
}
