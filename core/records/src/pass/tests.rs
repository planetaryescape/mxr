use super::*;
use chrono::{Duration, TimeZone};
use mxr_core::id::{AccountId, MessageId, ThreadId};
use mxr_core::types::{
    Address, BackendRef, Envelope, MessageBody, MessageDirection, MessageFlags, MessageMetadata,
    ProviderKind, UnsubscribeMethod,
};
use mxr_core::Account;
use mxr_store::{RecordQuery, TodoState};

fn at(days: i64) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2025, 3, 3, 9, 0, 0)
        .single()
        .expect("time")
        + Duration::days(days)
}

fn cfg() -> PassConfig<Utc> {
    PassConfig::new(at(30), Utc)
}

struct Fx {
    store: Store,
    account: AccountId,
    next: u32,
}

impl Fx {
    async fn new() -> Self {
        let store = Store::in_memory().await.expect("store");
        let account = Account {
            id: AccountId::new(),
            name: "Test".into(),
            email: "me@example.com".into(),
            sync_backend: Some(BackendRef {
                provider_kind: ProviderKind::Fake,
                config_key: "fake".into(),
            }),
            send_backend: None,
            enabled: true,
        };
        store.insert_account(&account).await.expect("account");
        Self {
            store,
            account: account.id,
            next: 0,
        }
    }

    async fn mail(
        &mut self,
        from: (&str, &str),
        subject: &str,
        text: &str,
        html: Option<&str>,
        date: DateTime<Utc>,
    ) -> MessageId {
        self.next += 1;
        let envelope = Envelope {
            id: MessageId::new(),
            account_id: self.account.clone(),
            provider_id: format!("p{}", self.next),
            thread_id: ThreadId::new(),
            message_id_header: None,
            in_reply_to: None,
            references: vec![],
            from: Address {
                name: Some(from.0.to_string()),
                email: from.1.to_string(),
            },
            to: vec![],
            cc: vec![],
            bcc: vec![],
            subject: subject.to_string(),
            date,
            flags: MessageFlags::empty(),
            snippet: text.chars().take(80).collect(),
            has_attachments: false,
            size_bytes: 100,
            unsubscribe: UnsubscribeMethod::None,
            link_count: 0,
            body_word_count: 0,
            label_provider_ids: vec![],
            keywords: std::collections::BTreeSet::new(),
        };
        self.store
            .upsert_envelope_with_direction(&envelope, MessageDirection::Inbound)
            .await
            .expect("envelope");
        self.store
            .insert_body(&MessageBody {
                message_id: envelope.id.clone(),
                text_plain: Some(text.to_string()),
                text_html: html.map(str::to_string),
                attachments: vec![],
                fetched_at: date,
                metadata: MessageMetadata::default(),
            })
            .await
            .expect("body");
        envelope.id
    }

    async fn records(&self) -> Vec<ArchiveRecord> {
        self.store
            .list_archive_records(&RecordQuery::default())
            .await
            .expect("records")
    }
}

const DELL: (&str, &str) = ("Dell", "orders@dell.co.uk");

#[tokio::test]
async fn the_dell_orders_three_emails_are_one_record() {
    let mut fx = Fx::new().await;
    let html = r#"<script type="application/ld+json">{"@type":"Order","merchant":{"name":"Dell"},
        "orderNumber":"402-118","orderDate":"2025-03-03","price":"1249.00","priceCurrency":"GBP",
        "acceptedOffer":{"itemOffered":{"name":"XPS 14 laptop"}}}</script>"#;
    let ids = vec![
        fx.mail(
            DELL,
            "Your Dell order confirmation",
            "Order number: 402-118",
            Some(html),
            at(0),
        )
        .await,
        fx.mail(
            DELL,
            "Your order 402-118 has shipped",
            "Order #402-118 is on its way.",
            None,
            at(2),
        )
        .await,
        fx.mail(
            ("UPS", "pkginfo@ups.com"),
            "Delivered: your parcel",
            "Order 402-118 was delivered today.",
            None,
            at(4),
        )
        .await,
    ];
    let summary = scan_messages(&fx.store, &cfg(), &ids).await.expect("scan");
    assert_eq!(summary.filed, 1);
    assert_eq!(summary.updated, 2);

    let records = fx.records().await;
    assert_eq!(records.len(), 1);
    let dell = &records[0];
    assert_eq!(dell.kind, "order");
    assert_eq!(dell.issuer.as_deref(), Some("Dell"));
    assert_eq!(dell.title.as_deref(), Some("XPS 14 laptop"));
    assert_eq!(dell.amount_minor, Some(124_900));
    assert!(
        dell.delivered_at.is_none(),
        "a rule saw 'delivered' but no tracker date"
    );
    let sources = fx
        .store
        .archive_record_sources(std::slice::from_ref(&dell.id))
        .await
        .expect("sources");
    let stages: Vec<&str> = sources.iter().map(|s| s.stage.as_str()).collect();
    assert_eq!(stages, vec!["confirmation", "shipped", "delivered"]);
    let again = scan_messages(&fx.store, &cfg(), &ids).await.expect("scan");
    assert_eq!((again.filed, again.updated), (0, 0));
}

#[tokio::test]
async fn never_file_wins_and_always_file_files_what_rules_skip() {
    let mut fx = Fx::new().await;
    let receipt = fx
        .mail(
            ("Apple", "no_reply@apple.com"),
            "Your receipt from Apple",
            "Document No. MSXK21 Total £2.99",
            None,
            at(0),
        )
        .await;
    let lease = fx
        .mail(
            ("Sam Okafor", "sam@landlord.example"),
            "Lease for next year",
            "Signed copy attached.",
            None,
            at(0),
        )
        .await;
    fx.store
        .set_record_sender_verdict(
            &fx.account,
            "no_reply@apple.com",
            Some("never"),
            None,
            at(0),
        )
        .await
        .expect("never");
    fx.store
        .set_record_sender_verdict(
            &fx.account,
            "sam@landlord.example",
            Some("always"),
            Some("contract"),
            at(0),
        )
        .await
        .expect("always");
    scan_messages(&fx.store, &cfg(), &[receipt, lease])
        .await
        .expect("scan");
    let records = fx.records().await;
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].kind, "contract");
    assert_eq!(records[0].origin, "sender");
}

#[tokio::test]
async fn a_ticked_off_council_tax_bill_is_a_record_and_undo_unfiles_it() {
    let mut fx = Fx::new().await;
    let source = fx
        .mail(
            ("Camden Council", "council.tax@camden.gov.uk"),
            "Council tax reminder",
            "Please pay £142.00 by 9 October.",
            None,
            at(0),
        )
        .await;
    let todo = TodoRecord {
        id: "t1".into(),
        account_id: fx.account.clone(),
        thread_id: None,
        source_message_id: Some(source.clone()),
        source_date: Some(at(0)),
        source_filed_at: None,
        source_unread: None,
        source_subject: None,
        kind: "bill".into(),
        verb: "pay".into(),
        doc_type: None,
        title: "Pay council tax".into(),
        counterparty: Some("Camden Council".into()),
        sender_domain: Some("camden.gov.uk".into()),
        amount_minor: Some(14_200),
        currency: Some("GBP".into()),
        due_at: None,
        due_words: None,
        act_by_at: None,
        surface_at: None,
        scheduled_for: None,
        action_url: None,
        action_domain: None,
        relevant_until: None,
        window_source: None,
        state: TodoState::Done,
        expired_at: None,
        expired_at_birth: false,
        catchup: None,
        looks_done_message_id: None,
        looks_done_reason: None,
        origin: "rule".into(),
        reason: String::new(),
        field_sources: r#"{"amount":{"source":"rule","evidence":"£142.00"}}"#.into(),
        user_edited: false,
        commitment_id: None,
        rules_version: 1,
        dedup_key: "k".into(),
        surfaced_at: None,
        created_at: at(0),
        updated_at: at(5),
        done_at: Some(at(5)),
        dismissed_at: None,
    };
    let filed = file_from_todo(&fx.store, &cfg(), &todo)
        .await
        .expect("file");
    assert!(matches!(filed, Some(RecordFiled::Inserted { .. })));
    let records = fx.records().await;
    assert_eq!(records.len(), 1);
    let record = &records[0];
    assert_eq!(record.kind, "invoice");
    assert_eq!(record.title.as_deref(), Some("Council tax"));
    assert_eq!(record.issuer.as_deref(), Some("Camden Council"));
    assert_eq!(record.amount_minor, Some(14_200));
    assert_eq!(
        record.issued_at.map(|d| d.date_naive()),
        Some(at(5).date_naive())
    );
    assert!(
        !record.checked,
        "a rule's amount stays unchecked through the to-do"
    );
    let sources = fx
        .store
        .archive_record_sources(std::slice::from_ref(&record.id))
        .await
        .expect("sources");
    assert_eq!(sources.len(), 1);

    fx.store
        .unfile_todo_record(&fx.account, "t1")
        .await
        .expect("unfile");
    assert!(fx.records().await.is_empty());
    let verify = TodoRecord {
        kind: "verify".into(),
        ..todo
    };
    assert!(file_from_todo(&fx.store, &cfg(), &verify)
        .await
        .expect("file")
        .is_none());
}

#[tokio::test]
async fn duplicate_deliveries_sharing_latest_message_settle_after_one_pass() {
    let mut fx = Fx::new().await;
    let delivered_msg = fx
        .mail(
            ("Amazon.co.uk", "order-update@amazon.co.uk"),
            "Delivered: Aqara Camera",
            "Your Amazon order 202-1216701-1349100 was delivered.",
            None,
            at(1),
        )
        .await;

    let first_at = at(2);
    let second_at = at(3);
    let first = mxr_store::Delivery {
        id: mxr_core::id::DeliveryId::new(),
        account_id: fx.account.clone(),
        dedup_key: "order|amazon|202-1216701-1349100|a".to_string(),
        merchant: Some("Amazon.co.uk".to_string()),
        carrier: None,
        tracking_number: None,
        tracking_url: None,
        order_number: Some("202-1216701-1349100".to_string()),
        shipment_id: None,
        status: "delivered".to_string(),
        eta_from: None,
        eta_until: None,
        delivered_at: Some(first_at),
        items: vec![mxr_store::DeliveryItem {
            name: "Aqara Camera".to_string(),
            quantity: Some(1),
        }],
        confidence: 0.9,
        source: "llm".to_string(),
        thread_id: None,
        last_event_at: first_at,
        stage_event_at: Some(first_at),
        eta_event_at: None,
        created_at: first_at,
        updated_at: first_at,
        resolved_at: Some(first_at),
        dismissed_at: None,
    };
    let second = mxr_store::Delivery {
        id: mxr_core::id::DeliveryId::new(),
        dedup_key: "order|amazon|202-1216701-1349100|b".to_string(),
        delivered_at: Some(second_at),
        last_event_at: second_at,
        created_at: second_at,
        updated_at: second_at,
        resolved_at: Some(second_at),
        ..first.clone()
    };

    fx.store
        .insert_delivery(&first)
        .await
        .expect("insert first");
    fx.store
        .insert_delivery(&second)
        .await
        .expect("insert second");
    fx.store
        .link_delivery_message(&first.id, &delivered_msg, None, Some("delivered"), first_at)
        .await
        .expect("link first");
    fx.store
        .link_delivery_message(
            &second.id,
            &delivered_msg,
            None,
            Some("delivered"),
            second_at,
        )
        .await
        .expect("link second");

    let changed = file_delivered(&fx.store, &cfg(), &fx.account)
        .await
        .expect("first pass");
    assert_eq!(changed, 2);
    assert!(fx
        .store
        .delivered_deliveries_to_file(&fx.account)
        .await
        .expect("pending after first pass")
        .is_empty());

    let seq_before = fx.store.change_feed().seq();
    let second_pass = file_delivered(&fx.store, &cfg(), &fx.account)
        .await
        .expect("second pass");
    assert_eq!(second_pass, 0);
    assert_eq!(fx.store.change_feed().seq(), seq_before);

    let same_ts_other_order = mxr_store::Delivery {
        id: mxr_core::id::DeliveryId::new(),
        dedup_key: "order|amazon|202-9999999-0000001".to_string(),
        order_number: Some("202-9999999-0000001".to_string()),
        delivered_at: Some(first_at),
        last_event_at: first_at,
        created_at: first_at,
        updated_at: first_at,
        resolved_at: Some(first_at),
        ..first.clone()
    };
    fx.store
        .insert_delivery(&same_ts_other_order)
        .await
        .expect("insert same ts other order");
    fx.store
        .link_delivery_message(
            &same_ts_other_order.id,
            &delivered_msg,
            None,
            Some("delivered"),
            first_at,
        )
        .await
        .expect("link same ts other order");
    let third_pass = file_delivered(&fx.store, &cfg(), &fx.account)
        .await
        .expect("third pass");
    assert_eq!(third_pass, 1);
    assert_eq!(fx.records().await.len(), 2);

    let shipped_msg = fx
        .mail(
            ("Amazon.co.uk", "order-update@amazon.co.uk"),
            "Dispatched: USB Hub",
            "Your order 202-5555555-0000002 has shipped.",
            None,
            at(10),
        )
        .await;
    let manual_a = mxr_store::Delivery {
        id: mxr_core::id::DeliveryId::new(),
        dedup_key: "order|amazon|202-5555555-0000002|a".to_string(),
        order_number: Some("202-5555555-0000002".to_string()),
        status: "out_for_delivery".to_string(),
        delivered_at: None,
        resolved_at: None,
        last_event_at: at(10),
        created_at: at(10),
        updated_at: at(10),
        ..first.clone()
    };
    let manual_b = mxr_store::Delivery {
        id: mxr_core::id::DeliveryId::new(),
        dedup_key: "order|amazon|202-5555555-0000002|b".to_string(),
        ..manual_a.clone()
    };
    fx.store
        .insert_delivery(&manual_a)
        .await
        .expect("insert manual a");
    fx.store
        .insert_delivery(&manual_b)
        .await
        .expect("insert manual b");
    fx.store
        .link_delivery_message(
            &manual_a.id,
            &shipped_msg,
            None,
            Some("out_for_delivery"),
            at(10),
        )
        .await
        .expect("link manual a");
    fx.store
        .link_delivery_message(
            &manual_b.id,
            &shipped_msg,
            None,
            Some("out_for_delivery"),
            at(10),
        )
        .await
        .expect("link manual b");
    fx.store
        .resolve_delivery(&manual_a.id, at(11))
        .await
        .expect("resolve manual a");
    fx.store
        .resolve_delivery(&manual_b.id, at(12))
        .await
        .expect("resolve manual b");
    assert_eq!(
        file_delivered(&fx.store, &cfg(), &fx.account)
            .await
            .expect("file manual pair"),
        2
    );

    let manual_record_id = fx
        .records()
        .await
        .into_iter()
        .find(|r| r.reference.as_deref() == Some("202-5555555-0000002"))
        .expect("manual record")
        .id;

    assert!(fx
        .store
        .reopen_delivery(&manual_a.id, at(14))
        .await
        .expect("reopen manual a"));
    let remaining_record = fx
        .records()
        .await
        .into_iter()
        .find(|r| r.id == manual_record_id)
        .expect("record survives reopening one of two deliveries");
    assert_eq!(remaining_record.delivered_at, Some(at(12)));
}

#[tokio::test]
async fn sparse_invoice_email_files_record_from_downloaded_attachment_text() {
    let mut fx = Fx::new().await;
    let id = fx
        .mail(
            ("Northside Utilities", "billing@northside.example"),
            "Your November Invoice",
            "Please find your invoice attached.",
            None,
            at(10),
        )
        .await;
    let mut body = fx
        .store
        .get_body(&id)
        .await
        .expect("body")
        .expect("present");
    body.attachments.push(mxr_core::types::AttachmentMeta {
        id: mxr_core::id::AttachmentId::new(),
        message_id: id.clone(),
        filename: "invoice-9904.pdf".into(),
        mime_type: "application/pdf".into(),
        disposition: mxr_core::types::AttachmentDisposition::Attachment,
        content_id: None,
        content_location: None,
        size_bytes: 120,
        local_path: Some(std::path::PathBuf::from("/virtual/invoice-9904.pdf")),
        provider_id: "att-9904".into(),
    });
    fx.store.insert_body(&body).await.expect("insert body");

    let mut pass_cfg = cfg();
    pass_cfg.attachment_text = Some(|_| {
        Some(
            "| **Invoice Number** | INV-9904 |\n| **Total Due** | £184.50 |\n| **Invoice Date** | 12 March 2025 |"
                .to_string(),
        )
    });

    let summary = scan_messages(&fx.store, &pass_cfg, std::slice::from_ref(&id))
        .await
        .expect("scan");
    assert_eq!(summary.filed, 1);
    let records = fx.records().await;
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].reference.as_deref(), Some("INV-9904"));
    assert_eq!(records[0].amount_minor, Some(18_450));
    assert_eq!(records[0].currency.as_deref(), Some("GBP"));
}

#[test]
fn a_record_from_a_todo_is_named_after_the_thing_and_never_starts_mid_sentence() {
    for (title, named) in [
        ("Pay council tax", "Council tax"),
        ("Sign and send back Lease renewal", "Lease renewal"),
        ("Sign and return it", "Sign and return it"),
        (
            "Sign Lease renewal and send the original to the office",
            "Sign Lease renewal and send the original to the office",
        ),
        ("Send Sam and Priya the plan", "Sam and Priya the plan"),
        ("Pay", "Pay"),
        ("Book the dentist", "Book the dentist"),
    ] {
        assert_eq!(strip_verb(title), named);
    }
}
