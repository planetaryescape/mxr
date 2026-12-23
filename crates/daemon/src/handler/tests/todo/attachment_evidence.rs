use super::*;
use mxr_core::id::AttachmentId;
use mxr_core::types::{AttachmentDisposition, AttachmentMeta};
use mxr_todo::provenance::{FieldSource, FieldSources};

#[tokio::test]
async fn downloaded_invoice_attachment_invalidates_asks_and_populates_payment_details() {
    let fx = Fixture::new().await;
    let now = Utc.with_ymd_and_hms(2026, 12, 1, 12, 0, 0).unwrap();
    finish_first_run(&fx, now).await;

    let id = put(
        &fx,
        Mail::new(
            ("Bergsig Municipality", "billing@bergsig.example"),
            "December municipal invoice",
            "Please find your December invoice attached.",
            now,
        ),
    )
    .await;

    let att_id = AttachmentId::new();
    let mut body = fx.state.store.get_body(&id).await.unwrap().unwrap();
    body.attachments.push(AttachmentMeta {
        id: att_id.clone(),
        message_id: id.clone(),
        filename: "invoice-4402.txt".into(),
        mime_type: "text/plain".into(),
        disposition: AttachmentDisposition::Attachment,
        content_id: None,
        content_location: None,
        size_bytes: 256,
        local_path: None,
        provider_id: "att-4402".into(),
    });
    fx.state.store.insert_body(&body).await.unwrap();

    scan(&fx, std::slice::from_ref(&id), now).await;
    assert!(fx
        .state
        .store
        .list_todos_in_state(Some(&fx.account), mxr_store::TodoState::Open, 100)
        .await
        .unwrap()
        .is_empty());

    let candidates = fx
        .state
        .store
        .todo_attachments_to_fetch(
            Some(std::slice::from_ref(&id)),
            now - Duration::days(7),
            1024 * 1024,
            4,
        )
        .await
        .unwrap();
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].attachment_id, att_id.as_str());

    let dir = tempfile::tempdir().unwrap();
    let invoice_path = dir.path().join("invoice-4402.txt");
    let invoice_bytes = "\
Invoice No: INV-4402
Due date: 25 December 2026
Water: R 612.40
Electricity: R 1 038.15
Total due: R 2 372.15

Banking details
Bank: First National Bank
Account holder: Bergsig Municipality
Account number: 6200123456
Branch code: 250655
Payment reference: 40018873
";
    std::fs::write(&invoice_path, invoice_bytes).unwrap();
    assert!(fx
        .state
        .store
        .set_attachment_cache(&id, &att_id, &invoice_path, invoice_bytes.len() as u64)
        .await
        .unwrap());

    assert!(
        fx.state
            .store
            .asks_for_messages(&fx.account, std::slice::from_ref(&id))
            .await
            .unwrap()
            .is_empty(),
        "caching an attachment invalidates the old asks generation"
    );

    scan(&fx, std::slice::from_ref(&id), now).await;
    let rows = fx
        .state
        .store
        .list_todos_in_state(Some(&fx.account), mxr_store::TodoState::Open, 100)
        .await
        .unwrap();
    assert_eq!(rows.len(), 1, "{rows:#?}");
    let row = &rows[0];
    assert_eq!(row.kind, "bill");
    assert_eq!(row.amount_minor, Some(237_215));
    assert_eq!(row.currency.as_deref(), Some("ZAR"));
    assert_eq!(row.doc_type.as_deref(), Some("bill_bank"));
    assert!(row.due_at.is_some());

    let fields = FieldSources::from_json(&row.field_sources);
    assert_eq!(
        fields.get("amount").unwrap().source,
        FieldSource::Attachment
    );
    assert_eq!(
        fields.get("due_at").unwrap().source,
        FieldSource::Attachment
    );
    assert_eq!(
        fields.get("attachment").unwrap().evidence.as_deref(),
        Some("invoice-4402.txt")
    );
    let payment = fields.get("payment_details").unwrap();
    assert_eq!(payment.source, FieldSource::Attachment);
    let details = payment.evidence.as_deref().unwrap();
    assert!(details.contains("First National Bank"), "{details}");
    assert!(details.contains("6200123456"), "{details}");
    assert!(details.contains("250655"), "{details}");
    assert!(details.contains("40018873"), "{details}");
}

#[tokio::test]
async fn paid_receipt_with_cached_invoice_attachment_never_creates_bill() {
    let fx = Fixture::new().await;
    let now = Utc.with_ymd_and_hms(2026, 12, 1, 12, 0, 0).unwrap();
    finish_first_run(&fx, now).await;

    let id = put(
        &fx,
        Mail::new(
            ("Bergsig Municipality", "billing@bergsig.example"),
            "Payment received for INV-4402",
            "Thank you. Your payment has been paid in full. Your invoice copy is attached.",
            now,
        ),
    )
    .await;

    let dir = tempfile::tempdir().unwrap();
    let invoice_path = dir.path().join("invoice-4402.txt");
    std::fs::write(
        &invoice_path,
        "Invoice No: INV-4402\nTotal due: R 2 372.15\nDue date: 25 December 2026\n",
    )
    .unwrap();

    let mut body = fx.state.store.get_body(&id).await.unwrap().unwrap();
    body.attachments.push(AttachmentMeta {
        id: AttachmentId::new(),
        message_id: id.clone(),
        filename: "invoice-4402.txt".into(),
        mime_type: "text/plain".into(),
        disposition: AttachmentDisposition::Attachment,
        content_id: None,
        content_location: None,
        size_bytes: 80,
        local_path: Some(invoice_path),
        provider_id: "att-4402".into(),
    });
    fx.state.store.insert_body(&body).await.unwrap();

    scan(&fx, std::slice::from_ref(&id), now).await;
    assert!(fx
        .state
        .store
        .list_todos_in_state(Some(&fx.account), mxr_store::TodoState::Open, 100)
        .await
        .unwrap()
        .is_empty());
}
