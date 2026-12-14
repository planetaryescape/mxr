use super::desk::{request, Fixture, ME};
use super::*;
use crate::handler::deliveries::rescan_put_off;
use chrono::Duration;
use mxr_core::id::{MessageId, ThreadId};
use mxr_core::types::MessageDirection;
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
