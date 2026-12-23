use super::desk::{request, Fixture, ME};
use super::*;
use crate::handler::deliveries::rescan_put_off;
use chrono::Duration;
use mxr_core::id::{AttachmentId, MessageId, ThreadId};
use mxr_core::types::{AttachmentDisposition, AttachmentMeta, MessageDirection};
use mxr_protocol::{DaemonEvent, DeliveryData, DeliveryScanSummary};

const SHOP: &str = "orders@northsidelamps.example";

async fn mail(
    fx: &Fixture,
    thread: &ThreadId,
    from: &str,
    subject: &str,
    text: &str,
    age: i64,
) -> MessageId {
    let to = if from == ME { SHOP } else { ME };
    let mut envelope = fx
        .message(thread, from, to, Duration::hours(age), None)
        .await;
    envelope.subject = subject.into();
    let direction = if from == ME {
        MessageDirection::Outbound
    } else {
        MessageDirection::Inbound
    };
    fx.store_envelope(&envelope, direction).await;
    fx.state
        .store
        .insert_body(&mxr_core::MessageBody {
            message_id: envelope.id.clone(),
            text_plain: Some(text.into()),
            text_html: None,
            attachments: vec![],
            fetched_at: chrono::Utc::now(),
            metadata: mxr_core::MessageMetadata::default(),
        })
        .await
        .unwrap();
    envelope.id
}

async fn scan(fx: &Fixture) -> DeliveryScanSummary {
    let scan = Request::ScanDeliveries {
        account_id: None,
        since_days: Some(30),
        dry_run: false,
    };
    let ResponseData::DeliveryScan { summary } = request(fx, scan).await else {
        panic!("a scan summary");
    };
    summary
}

async fn deliveries(fx: &Fixture) -> Vec<DeliveryData> {
    let list = Request::ListDeliveries {
        account_id: None,
        filter: Some("all".into()),
    };
    let ResponseData::Deliveries { deliveries } = request(fx, list).await else {
        panic!("deliveries");
    };
    deliveries
}

#[tokio::test]
async fn one_order_is_one_delivery_and_the_readers_reply_is_none() {
    let fx = Fixture::new().await;
    let thread = ThreadId::new();
    let posted = "Good news, we posted your lamp today.\nOrder number: 48210";
    let tracked = format!("{posted}\nTracking number: AB123456789GB");
    let quoted = format!("When does it arrive?\n\nOn Monday, Northside Lamps wrote:\n> {posted}");
    let delivered = "Your parcel was delivered today.\nOrder number: 48210";
    mail(&fx, &thread, SHOP, "Your order is on its way", &tracked, 72).await;
    mail(
        &fx,
        &thread,
        ME,
        "Re: Your order is on its way",
        &quoted,
        48,
    )
    .await;
    mail(
        &fx,
        &thread,
        SHOP,
        "Your order has been delivered",
        delivered,
        24,
    )
    .await;

    for _ in 0..2 {
        assert_eq!(scan(&fx).await.scanned, 3);
        let [found] = deliveries(&fx).await.try_into().expect("one delivery");
        assert_eq!(found.status, "delivered");
        assert_eq!(found.tracking_number.as_deref(), Some("AB123456789GB"));
        let age = chrono::Utc::now() - found.delivered_at.expect("a time of delivery");
        assert_eq!(age.num_hours(), 24);
        assert_eq!(found.message_ids.len(), 2);
    }
}

#[tokio::test]
async fn a_parcel_written_by_a_deferred_rescan_reaches_the_open_clients() {
    let fx = Fixture::new().await;
    let thread = ThreadId::new();
    let id = mail(
        &fx,
        &thread,
        SHOP,
        "Your order is on its way",
        "Order number: 48210\nTracking number: AB123456789GB",
        3,
    )
    .await;
    let mut events = fx.state.event_tx.subscribe();

    let summary = rescan_put_off(&fx.state, &[id]).await;
    assert_eq!(summary.created, 1);

    let mut changed = false;
    while let Ok(message) = events.try_recv() {
        changed |= matches!(
            message.payload,
            IpcPayload::Event(DaemonEvent::ModesChanged { .. })
        );
    }
    assert!(changed, "clients refresh the parcel without a reload");
}

#[tokio::test]
async fn dismissing_a_false_delivery_suppresses_repeat_templates_and_reopen_restores_it() {
    let fx = Fixture::new().await;
    let thread_a = ThreadId::new();
    let msg_a = mail(
        &fx,
        &thread_a,
        SHOP,
        "Your order #48210 is confirmed",
        "Thank you for your order.\nOrder number: 48210",
        24,
    )
    .await;
    assert_eq!(scan(&fx).await.created, 1);
    let [created] = deliveries(&fx).await.try_into().expect("one delivery");

    let dismissed = request(
        &fx,
        Request::DismissDelivery {
            delivery_id: created.id.clone(),
        },
    )
    .await;
    assert!(matches!(dismissed, ResponseData::Ack));

    let place = fx
        .state
        .store
        .place_message(&msg_a)
        .await
        .unwrap()
        .expect("message present");
    assert!(
        !place.is_delivery,
        "dismissed delivery must clear is_delivery so mode routing can reclassify"
    );

    let thread_b = ThreadId::new();
    let _msg_b = mail(
        &fx,
        &thread_b,
        SHOP,
        "Your order #99104 is confirmed",
        "Thank you for your order.\nOrder number: 99104",
        12,
    )
    .await;
    assert_eq!(
        scan(&fx).await.created,
        0,
        "matching non-tracked template from dismissed sender stays suppressed"
    );

    let thread_c = ThreadId::new();
    let _msg_c = mail(
        &fx,
        &thread_c,
        SHOP,
        "Your order #99104 is confirmed",
        "Good news, we posted your parcel.\nOrder number: 99104\nTracking number: 1Z5R89390357567127",
        6,
    )
    .await;
    assert_eq!(
        scan(&fx).await.created,
        1,
        "a genuine tracked shipment from the same sender is not suppressed"
    );

    let reopened = request(
        &fx,
        Request::ReopenDelivery {
            delivery_id: created.id.clone(),
        },
    )
    .await;
    assert!(matches!(reopened, ResponseData::Delivery { .. }));
    let dismissals = fx
        .state
        .store
        .list_delivery_dismissals_for_sender(&fx.account, SHOP)
        .await
        .unwrap();
    assert!(dismissals.is_empty());
}

#[tokio::test]
async fn downloaded_dispatch_attachment_creates_tracked_delivery_from_terse_email() {
    let fx = Fixture::new().await;
    let thread = ThreadId::new();
    let msg_id = mail(
        &fx,
        &thread,
        SHOP,
        "Dispatch note attached",
        "Please find your dispatch note attached.",
        4,
    )
    .await;

    let att_id = AttachmentId::new();
    let mut body = fx.state.store.get_body(&msg_id).await.unwrap().unwrap();
    body.attachments.push(AttachmentMeta {
        id: att_id.clone(),
        message_id: msg_id.clone(),
        filename: "dispatch-note-48210.txt".into(),
        mime_type: "text/plain".into(),
        disposition: AttachmentDisposition::Attachment,
        content_id: None,
        content_location: None,
        size_bytes: 256,
        local_path: None,
        provider_id: "att-dispatch-48210".into(),
    });
    fx.state.store.insert_body(&body).await.unwrap();

    assert_eq!(scan(&fx).await.created, 0);

    let candidates = fx
        .state
        .store
        .delivery_attachments_to_fetch(
            Some(std::slice::from_ref(&msg_id)),
            chrono::Utc::now() - Duration::days(7),
            1024 * 1024,
            4,
        )
        .await
        .unwrap();
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].attachment_id, att_id.as_str());

    let dir = tempfile::tempdir().unwrap();
    let note_path = dir.path().join("dispatch-note-48210.txt");
    let note_text = "\
# Dispatch Note
Your order has shipped via UPS.
| Order Number | 48210 |
| --- | --- |
| Tracking Number | 1Z5R89390357567127 |
Expected delivery: tomorrow
";
    std::fs::write(&note_path, note_text).unwrap();
    assert!(fx
        .state
        .store
        .set_attachment_cache(&msg_id, &att_id, &note_path, note_text.len() as u64)
        .await
        .unwrap());

    assert_eq!(scan(&fx).await.created, 1);
    let [found] = deliveries(&fx).await.try_into().expect("one delivery");
    assert_eq!(found.tracking_number.as_deref(), Some("1Z5R89390357567127"));
    assert_eq!(found.order_number.as_deref(), Some("48210"));
    assert_eq!(found.status, "in_transit");

    let dismissed = request(
        &fx,
        Request::DismissDelivery {
            delivery_id: found.id.clone(),
        },
    )
    .await;
    assert!(matches!(dismissed, ResponseData::Ack));
    let profiles = fx
        .state
        .store
        .list_delivery_dismissals_for_sender(&fx.account, SHOP)
        .await
        .unwrap();
    assert_eq!(profiles.len(), 1);
    assert_ne!(
        profiles[0].shape_bits & mxr_deliveries::dismissal::BIT_TRACKING,
        0
    );
    assert_ne!(
        profiles[0].shape_bits & mxr_deliveries::dismissal::BIT_ORDER,
        0
    );
}

#[tokio::test]
async fn delivery_attachments_to_fetch_selects_dispatch_pdfs_and_skips_unrelated_or_inline() {
    let fx = Fixture::new().await;
    let t1 = ThreadId::new();
    let dispatch_msg = mail(
        &fx,
        &t1,
        SHOP,
        "Your parcel has shipped",
        "Dispatch note attached.",
        2,
    )
    .await;
    let dispatch_att = AttachmentId::new();
    let inline_att = AttachmentId::new();
    let mut b1 = fx
        .state
        .store
        .get_body(&dispatch_msg)
        .await
        .unwrap()
        .unwrap();
    b1.attachments.push(AttachmentMeta {
        id: dispatch_att.clone(),
        message_id: dispatch_msg.clone(),
        filename: "packing-slip.pdf".into(),
        mime_type: "application/pdf".into(),
        disposition: AttachmentDisposition::Attachment,
        content_id: None,
        content_location: None,
        size_bytes: 4096,
        local_path: None,
        provider_id: "att-pdf".into(),
    });
    b1.attachments.push(AttachmentMeta {
        id: inline_att,
        message_id: dispatch_msg.clone(),
        filename: "logo.png".into(),
        mime_type: "image/png".into(),
        disposition: AttachmentDisposition::Inline,
        content_id: Some("logo".into()),
        content_location: None,
        size_bytes: 1024,
        local_path: None,
        provider_id: "att-logo".into(),
    });
    fx.state.store.insert_body(&b1).await.unwrap();

    let t2 = ThreadId::new();
    let unrelated_msg = mail(
        &fx,
        &t2,
        "alice@company.example",
        "Quarterly planning notes",
        "Notes from Tuesday.",
        2,
    )
    .await;
    let mut b2 = fx
        .state
        .store
        .get_body(&unrelated_msg)
        .await
        .unwrap()
        .unwrap();
    b2.attachments.push(AttachmentMeta {
        id: AttachmentId::new(),
        message_id: unrelated_msg.clone(),
        filename: "q4-notes.pdf".into(),
        mime_type: "application/pdf".into(),
        disposition: AttachmentDisposition::Attachment,
        content_id: None,
        content_location: None,
        size_bytes: 2048,
        local_path: None,
        provider_id: "att-notes".into(),
    });
    fx.state.store.insert_body(&b2).await.unwrap();

    let wanted = fx
        .state
        .store
        .delivery_attachments_to_fetch(
            None,
            chrono::Utc::now() - Duration::days(7),
            1024 * 1024,
            10,
        )
        .await
        .unwrap();
    assert_eq!(wanted.len(), 1);
    assert_eq!(wanted[0].message_id, dispatch_msg);
    assert_eq!(wanted[0].attachment_id, dispatch_att.as_str());
}

#[tokio::test]
async fn extraction_filters_non_extractable_files_first_and_retains_large_text_prefix() {
    let fx = Fixture::new().await;
    let thread = ThreadId::new();
    let msg_id = mail(
        &fx,
        &thread,
        SHOP,
        "Dispatch documents attached",
        "Please find your dispatch documents attached.",
        3,
    )
    .await;

    let dir = tempfile::tempdir().unwrap();
    let mut body = fx.state.store.get_body(&msg_id).await.unwrap().unwrap();
    for idx in 0..5 {
        let img_path = dir.path().join(format!("photo-{idx}.png"));
        std::fs::write(&img_path, b"not-a-text-doc").unwrap();
        body.attachments.push(AttachmentMeta {
            id: AttachmentId::new(),
            message_id: msg_id.clone(),
            filename: format!("photo-{idx}.png"),
            mime_type: "image/png".into(),
            disposition: AttachmentDisposition::Attachment,
            content_id: None,
            content_location: None,
            size_bytes: 14,
            local_path: Some(img_path),
            provider_id: format!("att-img-{idx}"),
        });
    }

    let big_note_path = dir.path().join("dispatch-large.txt");
    let mut big_note = String::from(
        "Your parcel has shipped via UPS.\nOrder number: 77421\nTracking number: 1Z5R89390357567127\n",
    );
    while big_note.len() < 40 * 1024 {
        big_note.push_str("Item line detail with UTF-8 café notes.\n");
    }
    std::fs::write(&big_note_path, &big_note).unwrap();
    body.attachments.push(AttachmentMeta {
        id: AttachmentId::new(),
        message_id: msg_id.clone(),
        filename: "dispatch-large.txt".into(),
        mime_type: "text/plain".into(),
        disposition: AttachmentDisposition::Attachment,
        content_id: None,
        content_location: None,
        size_bytes: big_note.len() as u64,
        local_path: Some(big_note_path),
        provider_id: "att-big-note".into(),
    });
    fx.state.store.insert_body(&body).await.unwrap();

    assert_eq!(scan(&fx).await.created, 1);
    let [found] = deliveries(&fx).await.try_into().expect("one delivery");
    assert_eq!(found.tracking_number.as_deref(), Some("1Z5R89390357567127"));
    assert_eq!(found.order_number.as_deref(), Some("77421"));
}
