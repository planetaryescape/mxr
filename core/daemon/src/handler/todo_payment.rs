use super::{HandlerError, HandlerResult};
use crate::state::AppState;
use mxr_core::types::MessageBody;
use mxr_protocol::{
    ResponseData, TodoPaymentDetailsData, TodoPaymentFieldData, TodoPaymentSourceData,
};
use mxr_todo::payment_details::{
    extract, PaymentExtractInput, PaymentSourceDoc, PaymentSourceKind, PaymentSourcePage,
    CONFIRMATION_NOTICE,
};
use std::path::Path;

const MAX_TEXT_ATTACHMENT_BYTES: usize = 1024 * 1024;

pub(super) async fn get_payment_details(state: &AppState, raw_id: &str) -> HandlerResult {
    let id = super::todos::resolve_todo_id(state, raw_id).await?;
    let record = state
        .store
        .get_todo(&id)
        .await?
        .ok_or_else(|| HandlerError::InvalidRequest(format!("No to-do {raw_id}.")))?;

    let Some(msg_id) = record.source_message_id.clone() else {
        return Ok(ResponseData::TodoPaymentDetails {
            details: TodoPaymentDetailsData {
                todo_id: record.id,
                message_id: None,
                sender: None,
                received_at: None,
                confirmation_notice: CONFIRMATION_NOTICE.to_string(),
                fields: Vec::new(),
                warnings: vec![
                    "This to-do is not linked to an email, so there is no email or attachment to inspect."
                        .to_string(),
                ],
                sources_checked: Vec::new(),
                has_conflicts: false,
                auto_collected_notice: false,
            },
        });
    };

    let envelope = state.store.get_envelope(&msg_id).await?;
    let sender_display = envelope.as_ref().map(|env| match &env.from.name {
        Some(name) if !name.trim().is_empty() => format!("{} <{}>", name.trim(), env.from.email),
        _ => env.from.email.clone(),
    });
    let sender_email = envelope.as_ref().map(|env| env.from.email.clone());
    let subject = envelope.as_ref().map(|env| env.subject.clone());
    let received_at = envelope.as_ref().map(|env| env.date);

    let body: Option<MessageBody> = match state.store.get_body(&msg_id).await? {
        Some(cached) => Some(cached),
        None => match super::mailbox::get_body(state, &msg_id).await {
            Ok(ResponseData::Body { body }) => Some(body),
            _ => None,
        },
    };

    let mut sources: Vec<PaymentSourceDoc> = Vec::new();
    if let Some(body) = body {
        let email_text = body_plain_text(&body);
        sources.push(PaymentSourceDoc {
            kind: PaymentSourceKind::EmailBody,
            label: "Email body".to_string(),
            filename: None,
            attachment_index: None,
            pages: vec![PaymentSourcePage {
                page: None,
                text: email_text,
            }],
            unreadable_reason: None,
        });

        for (idx, att) in body.attachments.iter().enumerate() {
            let one_based = u32::try_from(idx + 1).unwrap_or(u32::MAX);
            let mime = att.mime_type.to_ascii_lowercase();
            let fname_lower = att.filename.to_ascii_lowercase();
            let is_pdf = mime.contains("pdf") || fname_lower.ends_with(".pdf");
            let is_text = mime.starts_with("text/plain")
                || mime.starts_with("text/csv")
                || fname_lower.ends_with(".txt")
                || fname_lower.ends_with(".csv");
            let label = if att.filename.trim().is_empty() {
                format!("Attachment {one_based}")
            } else {
                att.filename.trim().to_string()
            };
            if !is_pdf && !is_text {
                if !matches!(
                    att.disposition,
                    mxr_core::types::AttachmentDisposition::Inline
                ) {
                    sources.push(PaymentSourceDoc {
                        kind: PaymentSourceKind::AttachmentUnsupported,
                        label: label.clone(),
                        filename: Some(label),
                        attachment_index: Some(one_based),
                        pages: Vec::new(),
                        unreadable_reason: None,
                    });
                }
                continue;
            }

            let materialized = super::materialize_attachment_file(state, &msg_id, &att.id).await;
            let file = match materialized {
                Ok(file) => file,
                Err(err) => {
                    sources.push(PaymentSourceDoc {
                        kind: if is_pdf {
                            PaymentSourceKind::AttachmentPdf
                        } else {
                            PaymentSourceKind::AttachmentText
                        },
                        label: label.clone(),
                        filename: Some(label),
                        attachment_index: Some(one_based),
                        pages: Vec::new(),
                        unreadable_reason: Some(err.to_string()),
                    });
                    continue;
                }
            };

            if is_pdf {
                let path = file.path.clone();
                let parsed =
                    tokio::task::spawn_blocking(move || extract_pdf_pages(Path::new(&path))).await;
                match parsed {
                    Ok(Ok(pages)) => {
                        sources.push(PaymentSourceDoc {
                            kind: PaymentSourceKind::AttachmentPdf,
                            label: label.clone(),
                            filename: Some(label),
                            attachment_index: Some(one_based),
                            pages,
                            unreadable_reason: None,
                        });
                    }
                    Ok(Err(reason)) => {
                        sources.push(PaymentSourceDoc {
                            kind: PaymentSourceKind::AttachmentPdf,
                            label: label.clone(),
                            filename: Some(label),
                            attachment_index: Some(one_based),
                            pages: Vec::new(),
                            unreadable_reason: Some(reason),
                        });
                    }
                    Err(join_err) => {
                        sources.push(PaymentSourceDoc {
                            kind: PaymentSourceKind::AttachmentPdf,
                            label: label.clone(),
                            filename: Some(label),
                            attachment_index: Some(one_based),
                            pages: Vec::new(),
                            unreadable_reason: Some(join_err.to_string()),
                        });
                    }
                }
            } else {
                match tokio::fs::read(&file.path).await {
                    Ok(bytes) => {
                        let slice = if bytes.len() > MAX_TEXT_ATTACHMENT_BYTES {
                            &bytes[..MAX_TEXT_ATTACHMENT_BYTES]
                        } else {
                            &bytes[..]
                        };
                        let text = String::from_utf8_lossy(slice).into_owned();
                        sources.push(PaymentSourceDoc {
                            kind: PaymentSourceKind::AttachmentText,
                            label: label.clone(),
                            filename: Some(label),
                            attachment_index: Some(one_based),
                            pages: vec![PaymentSourcePage { page: None, text }],
                            unreadable_reason: None,
                        });
                    }
                    Err(err) => {
                        sources.push(PaymentSourceDoc {
                            kind: PaymentSourceKind::AttachmentText,
                            label: label.clone(),
                            filename: Some(label),
                            attachment_index: Some(one_based),
                            pages: Vec::new(),
                            unreadable_reason: Some(err.to_string()),
                        });
                    }
                }
            }
        }
    } else if let Some(env) = envelope.as_ref() {
        sources.push(PaymentSourceDoc {
            kind: PaymentSourceKind::EmailBody,
            label: "Email snippet".to_string(),
            filename: None,
            attachment_index: None,
            pages: vec![PaymentSourcePage {
                page: None,
                text: env.snippet.clone(),
            }],
            unreadable_reason: None,
        });
    }

    let input = PaymentExtractInput {
        sender_display: sender_display.clone(),
        sender_email,
        subject,
        todo_amount_display: None,
        todo_counterparty: record.counterparty.clone(),
        todo_due_label: None,
        sources,
    };

    let extracted = extract(&input);

    let details = TodoPaymentDetailsData {
        todo_id: record.id,
        message_id: Some(msg_id),
        sender: sender_display,
        received_at,
        confirmation_notice: extracted.confirmation_notice,
        fields: extracted
            .fields
            .into_iter()
            .map(|f| TodoPaymentFieldData {
                kind: f.kind.as_str().to_string(),
                label: f.label,
                value: f.value,
                source_kind: f.source_kind,
                source_label: f.source_label,
                attachment_index: f.attachment_index,
                page: f.page,
                quote: f.quote,
                verified: f.verified,
            })
            .collect(),
        warnings: extracted.warnings,
        sources_checked: extracted
            .sources_checked
            .into_iter()
            .map(|s| TodoPaymentSourceData {
                source_kind: s.source_kind,
                label: s.label,
                attachment_index: s.attachment_index,
                pages_checked: s.pages_checked,
                status: s.status,
            })
            .collect(),
        has_conflicts: extracted.has_conflicts,
        auto_collected_notice: extracted.auto_collected_notice,
    };

    Ok(ResponseData::TodoPaymentDetails { details })
}

fn body_plain_text(body: &MessageBody) -> String {
    if let Some(plain) = body.text_plain.as_deref() {
        if !plain.trim().is_empty() {
            return plain.to_string();
        }
    }
    if let Some(html) = body.text_html.as_deref() {
        if !html.trim().is_empty() {
            let config = mxr_reader::ReaderConfig::default();
            return mxr_reader::clean(None, Some(html), &config).content;
        }
    }
    String::new()
}

pub(crate) fn extract_pdf_pages(path: &Path) -> Result<Vec<PaymentSourcePage>, String> {
    let options = unpdf::ParseOptions::new().lenient().text_only();
    let doc = unpdf::parse_file_with_options(path, options).map_err(|err| err.to_string())?;
    let mut pages = Vec::with_capacity(doc.pages.len());
    for page in doc.pages {
        pages.push(PaymentSourcePage {
            page: Some(page.number),
            text: page.plain_text(),
        });
    }
    Ok(pages)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mxr_todo::payment_details::PaymentFieldKind;

    fn build_minimal_pdf(lines: &[&str]) -> Vec<u8> {
        let mut stream = String::from("BT\n/F1 11 Tf\n50 760 Td\n16 TL\n");
        for (i, line) in lines.iter().enumerate() {
            let escaped = line
                .replace('\\', "\\\\")
                .replace('(', "\\(")
                .replace(')', "\\)");
            if i == 0 {
                stream.push_str(&format!("({escaped}) Tj\n"));
            } else {
                stream.push_str(&format!("T* ({escaped}) Tj\n"));
            }
        }
        stream.push_str("ET\n");

        let mut pdf = Vec::new();
        pdf.extend_from_slice(b"%PDF-1.4\n");
        let mut offsets = vec![0usize];
        let objects = vec![
            "1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n".to_string(),
            "2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n".to_string(),
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>\nendobj\n".to_string(),
            format!("4 0 obj\n<< /Length {} >>\nstream\n{}endstream\nendobj\n", stream.len(), stream),
            "5 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n".to_string(),
        ];
        for obj in &objects {
            offsets.push(pdf.len());
            pdf.extend_from_slice(obj.as_bytes());
        }
        let xref_offset = pdf.len();
        pdf.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len()).as_bytes(),
        );
        for off in &offsets[1..] {
            pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
                offsets.len()
            )
            .as_bytes(),
        );
        pdf
    }

    fn build_multipage_pdf(pages_lines: &[&[&str]]) -> Vec<u8> {
        let mut pdf = Vec::new();
        pdf.extend_from_slice(b"%PDF-1.4\n");
        let mut offsets = vec![0usize];
        let font_obj_id = 3 + pages_lines.len() * 2;
        let kids: Vec<String> = (0..pages_lines.len())
            .map(|i| format!("{} 0 R", 3 + i * 2))
            .collect();
        let mut objects = vec![
            "1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n".to_string(),
            format!(
                "2 0 obj\n<< /Type /Pages /Kids [{}] /Count {} >>\nendobj\n",
                kids.join(" "),
                pages_lines.len()
            ),
        ];
        for (i, lines) in pages_lines.iter().enumerate() {
            let page_id = 3 + i * 2;
            let content_id = page_id + 1;
            let mut stream = String::new();
            if !lines.is_empty() {
                stream.push_str("BT\n/F1 11 Tf\n50 760 Td\n16 TL\n");
                for (li, line) in lines.iter().enumerate() {
                    let escaped = line
                        .replace('\\', "\\\\")
                        .replace('(', "\\(")
                        .replace(')', "\\)");
                    if li == 0 {
                        stream.push_str(&format!("({escaped}) Tj\n"));
                    } else {
                        stream.push_str(&format!("T* ({escaped}) Tj\n"));
                    }
                }
                stream.push_str("ET\n");
            }
            objects.push(format!(
                "{page_id} 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents {content_id} 0 R /Resources << /Font << /F1 {font_obj_id} 0 R >> >> >>\nendobj\n"
            ));
            objects.push(format!(
                "{content_id} 0 obj\n<< /Length {} >>\nstream\n{}endstream\nendobj\n",
                stream.len(),
                stream
            ));
        }
        objects.push(format!(
            "{font_obj_id} 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n"
        ));
        for obj in &objects {
            offsets.push(pdf.len());
            pdf.extend_from_slice(obj.as_bytes());
        }
        let xref_offset = pdf.len();
        pdf.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len()).as_bytes(),
        );
        for off in &offsets[1..] {
            pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
                offsets.len()
            )
            .as_bytes(),
        );
        pdf
    }

    #[test]
    fn unpdf_extracts_multipage_pdf_page2_provenance() {
        let dir = tempfile::tempdir().unwrap();
        let pdf_path = dir.path().join("MultiPage_Bill.pdf");
        let pdf_bytes = build_multipage_pdf(&[
            &["Page 1: Summary of consulting services for Q4 2026."],
            &[
                "REMITTANCE ADVICE",
                "Payee: Harbour Legal LLP",
                "Sort Code: 40-05-30",
                "Account Number: 55443322",
                "Payment Reference: HL-2026-77",
                "Total Amount Due: £950.00",
            ],
        ]);
        std::fs::write(&pdf_path, pdf_bytes).unwrap();
        let pages = extract_pdf_pages(&pdf_path).unwrap();
        assert_eq!(pages.len(), 2);

        let result = extract(&PaymentExtractInput {
            sender_email: Some("billing@harbourlegal.co.uk".to_string()),
            sources: vec![PaymentSourceDoc {
                kind: PaymentSourceKind::AttachmentPdf,
                label: "MultiPage_Bill.pdf".to_string(),
                filename: Some("MultiPage_Bill.pdf".to_string()),
                attachment_index: Some(1),
                pages,
                unreadable_reason: None,
            }],
            ..Default::default()
        });

        let acct = result
            .fields
            .iter()
            .find(|f| f.kind == PaymentFieldKind::AccountNumber)
            .unwrap();
        assert_eq!(acct.value, "55443322");
        assert_eq!(acct.page, Some(2));
        assert_eq!(acct.source_label, "MultiPage_Bill.pdf · page 2");
        let pref = result
            .fields
            .iter()
            .find(|f| f.kind == PaymentFieldKind::Reference)
            .unwrap();
        assert_eq!(pref.value, "HL-2026-77");
        assert_eq!(pref.page, Some(2));
    }

    #[test]
    fn unpdf_handles_corrupt_and_blank_scanned_pdfs_gracefully() {
        let dir = tempfile::tempdir().unwrap();
        let corrupt_path = dir.path().join("Corrupt.pdf");
        std::fs::write(&corrupt_path, b"not a real pdf").unwrap();
        assert!(extract_pdf_pages(&corrupt_path).is_err());

        let blank_path = dir.path().join("Scanned.pdf");
        let blank_bytes = build_multipage_pdf(&[&[]]);
        std::fs::write(&blank_path, blank_bytes).unwrap();
        let pages = extract_pdf_pages(&blank_path).unwrap();
        let result = extract(&PaymentExtractInput {
            sources: vec![PaymentSourceDoc {
                kind: PaymentSourceKind::AttachmentPdf,
                label: "Scanned.pdf".to_string(),
                filename: Some("Scanned.pdf".to_string()),
                attachment_index: Some(1),
                pages,
                unreadable_reason: None,
            }],
            ..Default::default()
        });
        assert_eq!(result.sources_checked[0].status, "scanned_or_empty");
        assert!(result
            .warnings
            .iter()
            .any(|w| w.contains("scanned or image-only")));
    }

    #[test]
    fn unpdf_extracts_real_pdf_payment_details_with_page_provenance() {
        let dir = tempfile::tempdir().unwrap();
        let pdf_path = dir.path().join("Levy_Invoice.pdf");
        let pdf_bytes = build_minimal_pdf(&[
            "Account Holder: Pretor Group Trust",
            "Bank: First National Bank",
            "Branch Code: 250655",
            "Account Number: 62019488112",
            "Payment Reference: PR-88412",
            "Total Amount Due: ZAR 1,201.61",
            "Due Date: 01/01/2027",
        ]);
        std::fs::write(&pdf_path, pdf_bytes).unwrap();

        let pages = extract_pdf_pages(&pdf_path).unwrap();
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].page, Some(1));

        let result = extract(&PaymentExtractInput {
            sender_email: Some("pretorgroup@pretor.co.za".to_string()),
            sources: vec![PaymentSourceDoc {
                kind: PaymentSourceKind::AttachmentPdf,
                label: "Levy_Invoice.pdf".to_string(),
                filename: Some("Levy_Invoice.pdf".to_string()),
                attachment_index: Some(1),
                pages,
                unreadable_reason: None,
            }],
            ..Default::default()
        });

        let by_kind = |k: PaymentFieldKind| {
            result
                .fields
                .iter()
                .find(|f| f.kind == k)
                .map(|f| (f.value.as_str(), f.source_label.as_str(), f.page))
        };
        assert_eq!(
            by_kind(PaymentFieldKind::Payee),
            Some(("Pretor Group Trust", "Levy_Invoice.pdf · page 1", Some(1)))
        );
        assert_eq!(
            by_kind(PaymentFieldKind::BankName),
            Some(("First National Bank", "Levy_Invoice.pdf · page 1", Some(1)))
        );
        assert_eq!(
            by_kind(PaymentFieldKind::BranchCode),
            Some(("250655", "Levy_Invoice.pdf · page 1", Some(1)))
        );
        assert_eq!(
            by_kind(PaymentFieldKind::AccountNumber),
            Some(("62019488112", "Levy_Invoice.pdf · page 1", Some(1)))
        );
        assert_eq!(
            by_kind(PaymentFieldKind::Reference),
            Some(("PR-88412", "Levy_Invoice.pdf · page 1", Some(1)))
        );
        assert_eq!(
            by_kind(PaymentFieldKind::Amount),
            Some(("ZAR 1,201.61", "Levy_Invoice.pdf · page 1", Some(1)))
        );
    }
}
