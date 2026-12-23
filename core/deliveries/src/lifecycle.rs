//! Lifecycle: collapse the many emails of one shipment into a single delivery
//! row. Correlates by tracking number, then merchant+order; the latest email
//! decides between stages of the same rank, in whatever order the mail is
//! scanned; resolves on delivered.
//!
//! The DB orchestration is [`apply`]; the merge/build math is pure
//! ([`merge_into`], [`build_new`]) and unit-tested without a database.

use crate::{compute_dedup_key, Decision, DeliverySignal, DeliveryStatus};
use chrono::{DateTime, Utc};
use mxr_core::id::{AccountId, DeliveryId, MessageId, ThreadId};
use mxr_store::{Delivery, Store};

/// What [`apply`] did with a signal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApplyOutcome {
    Created(DeliveryId),
    Updated(DeliveryId),
    Skipped,
}

impl ApplyOutcome {
    pub fn id(&self) -> Option<&DeliveryId> {
        match self {
            Self::Created(id) | Self::Updated(id) => Some(id),
            Self::Skipped => None,
        }
    }
}

/// Apply a Stage-1/2 signal for one message: insert a new delivery or merge
/// into the correlated existing one, then link provenance. `at` is when the
/// message was sent.
pub async fn apply(
    store: &Store,
    account_id: &AccountId,
    message_id: &MessageId,
    thread_id: Option<&ThreadId>,
    signal: &DeliverySignal,
    at: DateTime<Utc>,
    now: DateTime<Utc>,
) -> anyhow::Result<ApplyOutcome> {
    if signal.decision != Decision::Create {
        return Ok(ApplyOutcome::Skipped);
    }
    let Some(primary) = signal.dedup_key.clone() else {
        return Ok(ApplyOutcome::Skipped);
    };
    let stage = signal.stage.unwrap_or(DeliveryStatus::InTransit);
    let at = at.min(now);
    let (id, created) = match find(store, account_id, signal).await? {
        Some(mut d) => {
            merge_into(&mut d, signal, stage, thread_id, at, now);
            store.update_delivery(&d).await?;
            (d.id, false)
        }
        None => {
            let d = build_new(account_id, primary, signal, stage, thread_id, at, now);
            let id = d.id.clone();
            store.insert_delivery(&d).await?;
            (id, true)
        }
    };

    store
        .link_delivery_message(&id, message_id, thread_id, Some(stage.as_str()), now)
        .await?;
    Ok(if created {
        ApplyOutcome::Created(id)
    } else {
        ApplyOutcome::Updated(id)
    })
}

/// The delivery that a signal belongs to. An email that names only the order
/// belongs to the order's latest delivery, whose key is its tracking number
/// once an email has named one.
pub async fn find(
    store: &Store,
    account_id: &AccountId,
    signal: &DeliverySignal,
) -> anyhow::Result<Option<Delivery>> {
    let Some(primary) = signal.dedup_key.as_deref() else {
        return Ok(None);
    };
    if let Some(found) = store.get_delivery_by_dedup(account_id, primary).await? {
        return Ok(Some(found));
    }
    let (Some(by_order), Some(order_number)) = (signal.order_key(), &signal.order_number) else {
        return Ok(None);
    };
    if by_order != primary {
        return Ok(store.get_delivery_by_dedup(account_id, &by_order).await?);
    }
    let same_shop = |d: &Delivery| {
        compute_dedup_key(
            None,
            d.merchant.as_deref().or(d.carrier.as_deref()),
            d.order_number.as_deref(),
        )
        .as_deref()
            == Some(primary)
    };
    Ok(store
        .deliveries_by_order(account_id, order_number)
        .await?
        .into_iter()
        .find(same_shop))
}

pub fn build_new(
    account_id: &AccountId,
    dedup_key: String,
    signal: &DeliverySignal,
    stage: DeliveryStatus,
    thread_id: Option<&ThreadId>,
    at: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Delivery {
    let delivered = stage == DeliveryStatus::Delivered;
    let resolved = stage.is_terminal() && stage != DeliveryStatus::Returned;
    Delivery {
        id: DeliveryId::new(),
        account_id: account_id.clone(),
        dedup_key,
        merchant: signal.merchant.clone(),
        carrier: signal.carrier.clone(),
        tracking_number: signal.primary_tracking_number(),
        tracking_url: signal.tracking_url.clone(),
        order_number: signal.order_number.clone(),
        status: stage.as_str().to_string(),
        eta_from: signal.eta_from,
        eta_until: signal.eta_until,
        delivered_at: delivered.then_some(at),
        items: signal.items.clone(),
        confidence: signal.confidence as f64,
        source: signal.source.as_str().to_string(),
        thread_id: thread_id.cloned(),
        last_event_at: at,
        created_at: now,
        updated_at: now,
        resolved_at: resolved.then_some(now),
        dismissed_at: None,
    }
}

/// Merge a signal into an existing row: status, gap-fill fields, dedup-key
/// migration, ETA refresh.
pub fn merge_into(
    d: &mut Delivery,
    signal: &DeliverySignal,
    stage: DeliveryStatus,
    thread_id: Option<&ThreadId>,
    at: DateTime<Utc>,
    now: DateTime<Utc>,
) {
    let latest = at >= d.last_event_at;
    if DeliveryStatus::parse(&d.status).is_none_or(|current| follows(stage, current, latest)) {
        d.status = stage.as_str().to_string();
        if stage == DeliveryStatus::Delivered {
            d.delivered_at.get_or_insert(at);
            d.resolved_at.get_or_insert(now);
        } else if stage.is_terminal() && stage != DeliveryStatus::Returned {
            d.resolved_at.get_or_insert(now);
        } else {
            d.resolved_at = None;
        }
    }

    if let Some(key) = signal.dedup_key.clone() {
        if signal.order_key().as_ref() != Some(&key) {
            d.dedup_key = key;
        }
    }
    fill(&mut d.carrier, &signal.carrier);
    if d.tracking_number.is_none() {
        d.tracking_number = signal.primary_tracking_number();
    }
    fill(&mut d.tracking_url, &signal.tracking_url);
    fill(&mut d.order_number, &signal.order_number);
    fill(&mut d.merchant, &signal.merchant);
    let says_when = signal.eta_from.is_some() || signal.eta_until.is_some();
    if says_when && (latest || d.eta_from.is_none() && d.eta_until.is_none()) {
        d.eta_from = signal.eta_from;
        d.eta_until = signal.eta_until;
    }
    if d.items.is_empty() && !signal.items.is_empty() {
        d.items = signal.items.clone();
    }
    if let Some(t) = thread_id {
        d.thread_id = Some(t.clone());
    }
    let conf = signal.confidence as f64;
    if conf > d.confidence {
        d.confidence = conf;
    }
    d.last_event_at = d.last_event_at.max(at);
    d.updated_at = now;
}

/// Whether a delivery at `current` moves to `stage`. A parcel that a later
/// email shows on its way was not cancelled after all, in whatever order the
/// two are scanned.
fn follows(stage: DeliveryStatus, current: DeliveryStatus, latest: bool) -> bool {
    if !latest {
        if stage == DeliveryStatus::Cancelled {
            return current.rank() < DeliveryStatus::InTransit.rank();
        }
        return stage.rank() > current.rank();
    }
    let current = match current {
        DeliveryStatus::Cancelled => DeliveryStatus::InTransit,
        current => current,
    };
    stage.rank() >= current.rank()
}

fn fill(slot: &mut Option<String>, value: &Option<String>) {
    if slot.is_none() {
        if let Some(v) = value {
            if !v.trim().is_empty() {
                *slot = Some(v.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DetectionSource, ValidatedTracking};
    use chrono::{Duration, TimeZone};
    use mxr_core::types::{Address, Envelope, MessageFlags, UnsubscribeMethod};
    use mxr_core::Account;
    use mxr_store::DeliveryListFilter;

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2024, 5, 7, 12, 0, 0).unwrap()
    }

    fn signal(
        stage: DeliveryStatus,
        tracking: Option<&str>,
        merchant: Option<&str>,
        order: Option<&str>,
    ) -> DeliverySignal {
        let tracking_numbers = tracking
            .map(|t| {
                vec![ValidatedTracking {
                    number: t.to_string(),
                    carrier: "ups".into(),
                    tracking_url: None,
                }]
            })
            .unwrap_or_default();
        DeliverySignal {
            decision: Decision::Create,
            confidence: 0.9,
            source: DetectionSource::Heuristic,
            stage: Some(stage),
            carrier: Some("ups".into()),
            tracking_numbers,
            tracking_url: None,
            order_number: order.map(str::to_string),
            merchant: merchant.map(str::to_string),
            eta_from: None,
            eta_until: None,
            items: vec![],
            dedup_key: compute_dedup_key(tracking, merchant, order),
            post_delivery_noise: false,
            matched_signals: vec![],
        }
    }

    fn message(account_id: &AccountId, day: usize) -> Envelope {
        Envelope {
            id: MessageId::new(),
            account_id: account_id.clone(),
            provider_id: format!("m-{day}"),
            thread_id: ThreadId::new(),
            message_id_header: None,
            in_reply_to: None,
            references: vec![],
            from: Address {
                name: None,
                email: "orders@shop.example".into(),
            },
            to: vec![],
            cc: vec![],
            bcc: vec![],
            subject: String::new(),
            date: now(),
            flags: MessageFlags::empty(),
            snippet: String::new(),
            has_attachments: false,
            size_bytes: 0,
            unsubscribe: UnsubscribeMethod::None,
            link_count: 0,
            body_word_count: 0,
            label_provider_ids: vec![],
            keywords: std::collections::BTreeSet::new(),
        }
    }

    /// Scans emails, each with the day it was sent on, and returns what is
    /// stored.
    async fn stored(emails: &[(usize, DeliverySignal)]) -> Vec<Delivery> {
        let store = Store::in_memory().await.expect("a store");
        let account = Account {
            id: AccountId::new(),
            name: "Test".into(),
            email: "reader@example.com".into(),
            sync_backend: None,
            send_backend: None,
            enabled: true,
        };
        store.insert_account(&account).await.expect("an account");
        for (day, signal) in emails {
            let message = message(&account.id, *day);
            store.upsert_envelope(&message).await.expect("a message");
            let at = now() + Duration::days(i64::try_from(*day).expect("a day"));
            let scan = now() + Duration::days(30);
            apply(&store, &account.id, &message.id, None, signal, at, scan)
                .await
                .expect("applied");
        }
        store
            .list_deliveries(DeliveryListFilter::All)
            .await
            .expect("deliveries")
    }

    #[tokio::test]
    async fn the_emails_of_one_order_are_one_delivery_in_any_scan_order() {
        use DeliveryStatus::{Delivered, InTransit, Ordered};
        let shop = Some("Northside");
        let order = Some("48210");
        let mut emails = vec![
            (0, signal(Ordered, None, shop, order)),
            (1, signal(InTransit, Some("1Z9"), shop, order)),
            (2, signal(Delivered, None, shop, order)),
        ];
        for _ in 0..2 {
            let [found] = stored(&emails).await.try_into().expect("one delivery");
            assert_eq!(found.status, "delivered");
            assert_eq!(found.dedup_key, "1Z9");
            assert_eq!(found.tracking_number.as_deref(), Some("1Z9"));
            assert_eq!(found.delivered_at, Some(now() + Duration::days(2)));
            assert_eq!(found.last_event_at, now() + Duration::days(2));
            emails.reverse();
        }
    }

    #[tokio::test]
    async fn two_parcels_of_an_order_and_the_same_number_of_two_shops_stay_apart() {
        use DeliveryStatus::{InTransit, Ordered};
        let order = Some("48210");
        let found = stored(&[
            (0, signal(InTransit, Some("1Z1"), Some("Northside"), order)),
            (1, signal(InTransit, Some("1Z2"), Some("Northside"), order)),
            (2, signal(Ordered, None, Some("Southside"), order)),
        ])
        .await;
        assert_eq!(found.len(), 3);
    }

    #[tokio::test]
    async fn the_latest_email_decides_at_the_door_and_after_a_cancellation() {
        use DeliveryStatus::{
            AttemptFail, AvailableForPickup, Cancelled, Delivered, Exception, InTransit, Ordered,
            OutForDelivery, Returned,
        };
        for (stages, wanted) in [
            (vec![OutForDelivery, AttemptFail], AttemptFail),
            (
                vec![OutForDelivery, AttemptFail, OutForDelivery],
                OutForDelivery,
            ),
            (vec![OutForDelivery, AvailableForPickup], AvailableForPickup),
            (vec![OutForDelivery, Exception], Exception),
            (vec![OutForDelivery, InTransit], OutForDelivery),
            (vec![Cancelled, Delivered], Delivered),
            (vec![Returned, Delivered], Delivered),
            (vec![Cancelled, InTransit], InTransit),
            (vec![Cancelled, Ordered], Cancelled),
            (vec![Returned, InTransit], Returned),
            (vec![Delivered, Cancelled], Delivered),
        ] {
            let mut emails: Vec<_> = stages
                .iter()
                .map(|stage| signal(*stage, Some("1Z9"), None, None))
                .enumerate()
                .collect();
            let [found] = stored(&emails).await.try_into().expect("one delivery");
            assert_eq!(found.status, wanted.as_str(), "{stages:?}");
            if stages.len() == 2 {
                emails.reverse();
                let [found] = stored(&emails).await.try_into().expect("one delivery");
                assert_eq!(found.status, wanted.as_str(), "{stages:?}, newest first");
            }
        }
    }

    #[tokio::test]
    async fn both_ends_of_the_arrival_change_together() {
        let window = |from: Option<i64>, until: Option<i64>| DeliverySignal {
            eta_from: from.map(|day| now() + Duration::days(day)),
            eta_until: until.map(|day| now() + Duration::days(day)),
            ..signal(DeliveryStatus::InTransit, Some("1Z9"), None, None)
        };
        let mut emails = vec![
            (0, window(Some(5), Some(7))),
            (1, window(None, Some(3))),
            (2, window(None, None)),
        ];
        for _ in 0..2 {
            let [found] = stored(&emails).await.try_into().expect("one delivery");
            assert_eq!(found.eta_from, None);
            assert_eq!(found.eta_until, Some(now() + Duration::days(3)));
            emails.reverse();
        }
    }
}
