use crate::{compute_dedup_key, Decision, DeliverySignal, DeliveryStatus};
use chrono::{DateTime, Duration, Utc};
use mxr_core::id::{AccountId, DeliveryId, MessageId, ThreadId};
use mxr_store::{Delivery, DeliveryItem, Store};
use std::collections::HashSet;

const NUMBERLESS_MATCH_DAYS: i64 = 21;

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
    let stage = signal.stage.unwrap_or(DeliveryStatus::InTransit);
    let at = at.min(now);

    if let Some(mut d) = find_with_context(store, account_id, signal, thread_id, at).await? {
        if d.dismissed_at.is_some() {
            return Ok(ApplyOutcome::Skipped);
        }
        merge_into(&mut d, signal, stage, thread_id, at, now);
        store.update_delivery(&d).await?;
        store
            .link_delivery_message(&d.id, message_id, thread_id, Some(stage.as_str()), now)
            .await?;
        return Ok(ApplyOutcome::Updated(d.id));
    }

    let primary = match resolve_new_dedup_key(store, account_id, signal, thread_id).await? {
        Some(key) => key,
        None => return Ok(ApplyOutcome::Skipped),
    };
    let d = build_new(account_id, primary, signal, stage, thread_id, at, now);
    let id = d.id.clone();
    store.insert_delivery(&d).await?;
    store
        .link_delivery_message(&id, message_id, thread_id, Some(stage.as_str()), now)
        .await?;
    Ok(ApplyOutcome::Created(id))
}

async fn resolve_new_dedup_key(
    store: &Store,
    account_id: &AccountId,
    signal: &DeliverySignal,
    thread_id: Option<&ThreadId>,
) -> anyhow::Result<Option<String>> {
    if let Some(primary) = signal.dedup_key.clone() {
        if store
            .get_delivery_by_dedup(account_id, &primary)
            .await?
            .is_some()
        {
            if let Some(tag) = item_fingerprint(&signal.items) {
                return Ok(Some(format!("{primary}|items:{tag}")));
            }
        }
        return Ok(Some(primary));
    }
    Ok(thread_id.map(|tid| format!("thread:{}", tid.as_str())))
}

pub async fn find(
    store: &Store,
    account_id: &AccountId,
    signal: &DeliverySignal,
) -> anyhow::Result<Option<Delivery>> {
    find_with_context(store, account_id, signal, None, Utc::now()).await
}

pub async fn find_with_context(
    store: &Store,
    account_id: &AccountId,
    signal: &DeliverySignal,
    thread_id: Option<&ThreadId>,
    at: DateTime<Utc>,
) -> anyhow::Result<Option<Delivery>> {
    if let Some(primary) = signal.dedup_key.as_deref() {
        let by_order = signal.order_key();
        if by_order.as_deref() != Some(primary) {
            if let Some(found) = store.get_delivery_by_dedup(account_id, primary).await? {
                if !is_distinct_parcel(&found, signal) {
                    return Ok(Some(found));
                }
            }
        }
        if let (Some(by_order), Some(order_number)) = (by_order, &signal.order_number) {
            let same_shop = |d: &Delivery| {
                one_names_only_the_carrier(d, signal)
                    || compute_dedup_key(
                        None,
                        d.merchant.as_deref().or(d.carrier.as_deref()),
                        d.order_number.as_deref(),
                    )
                    .as_deref()
                        == Some(by_order.as_str())
            };
            let mut candidates: Vec<Delivery> = store
                .deliveries_by_order(account_id, order_number)
                .await?
                .into_iter()
                .filter(|d| same_shop(d) && !is_distinct_parcel(d, signal))
                .collect();
            if let Some(base) = store.get_delivery_by_dedup(account_id, &by_order).await? {
                if !is_distinct_parcel(&base, signal) && !candidates.iter().any(|d| d.id == base.id)
                {
                    candidates.push(base);
                }
            }
            if let Some(best) = pick_order_candidate(candidates, signal) {
                return Ok(Some(best));
            }
        } else if let Some(found) = store.get_delivery_by_dedup(account_id, primary).await? {
            if !is_distinct_parcel(&found, signal) {
                return Ok(Some(found));
            }
        }
        if let Some(tid) = thread_id {
            let thread_key = format!("thread:{}", tid.as_str());
            if let Some(found) = store.get_delivery_by_dedup(account_id, &thread_key).await? {
                if !is_distinct_parcel(&found, signal) && merchants_compatible(&found, signal) {
                    return Ok(Some(found));
                }
            }
        }
        return Ok(None);
    }

    let since = at - Duration::days(NUMBERLESS_MATCH_DAYS);
    let until = at + Duration::days(NUMBERLESS_MATCH_DAYS);
    let active: Vec<Delivery> = store
        .active_deliveries_for_thread_or_shop(
            account_id,
            thread_id,
            signal.merchant.as_deref(),
            signal.carrier.as_deref(),
            since,
            until,
        )
        .await?
        .into_iter()
        .filter(|d| !is_distinct_parcel(d, signal) && merchants_compatible(d, signal))
        .collect();
    if let Some(tid) = thread_id {
        if let Some(found) = active
            .iter()
            .find(|d| d.thread_id.as_ref() == Some(tid))
            .cloned()
        {
            return Ok(Some(found));
        }
        let thread_key = format!("thread:{}", tid.as_str());
        if let Some(found) = store.get_delivery_by_dedup(account_id, &thread_key).await? {
            if !is_distinct_parcel(&found, signal) && merchants_compatible(&found, signal) {
                return Ok(Some(found));
            }
        }
    }
    if active.len() == 1 {
        return Ok(active.into_iter().next());
    }
    if let Some(merchant) = signal.merchant.as_deref().filter(|m| !m.trim().is_empty()) {
        let same_merchant: Vec<Delivery> = active
            .into_iter()
            .filter(|d| {
                d.merchant
                    .as_deref()
                    .is_some_and(|m| m.trim().eq_ignore_ascii_case(merchant.trim()))
            })
            .collect();
        if same_merchant.len() == 1 {
            return Ok(same_merchant.into_iter().next());
        }
    }
    Ok(None)
}

/// A carrier's email often has the shop's order number and not the shop.
fn one_names_only_the_carrier(existing: &Delivery, signal: &DeliverySignal) -> bool {
    let named = |value: &Option<String>| {
        value
            .as_deref()
            .map(|name| name.trim().to_ascii_lowercase())
            .filter(|name| !name.is_empty())
    };
    let carrier = named(&existing.carrier);
    carrier.is_some()
        && carrier == named(&signal.carrier)
        && named(&existing.merchant).is_none() != named(&signal.merchant).is_none()
}

fn merchants_compatible(existing: &Delivery, signal: &DeliverySignal) -> bool {
    match (
        existing
            .merchant
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty()),
        signal
            .merchant
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty()),
    ) {
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
        _ => true,
    }
}

fn is_distinct_parcel(existing: &Delivery, signal: &DeliverySignal) -> bool {
    if let (Some(existing_track), Some(signal_track)) = (
        existing.tracking_number.as_deref(),
        signal.primary_tracking_number().as_deref(),
    ) {
        if !existing_track.eq_ignore_ascii_case(signal_track) {
            return true;
        }
    }
    if let (Some(existing_sid), Some(signal_sid)) = (
        existing.shipment_id.as_deref(),
        signal.shipment_id.as_deref(),
    ) {
        if !existing_sid.eq_ignore_ascii_case(signal_sid) {
            return true;
        }
    }
    existing.tracking_number.is_none()
        && signal.primary_tracking_number().is_none()
        && !existing.items.is_empty()
        && !signal.items.is_empty()
        && !items_overlap(&existing.items, &signal.items)
}

fn pick_order_candidate(candidates: Vec<Delivery>, signal: &DeliverySignal) -> Option<Delivery> {
    if candidates.is_empty() {
        return None;
    }
    if let Some(sid) = signal.shipment_id.as_deref() {
        if let Some(found) = candidates
            .iter()
            .find(|d| {
                d.shipment_id
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case(sid))
            })
            .cloned()
        {
            return Some(found);
        }
    }
    if !signal.items.is_empty() {
        if let Some(found) = candidates
            .iter()
            .find(|d| !d.items.is_empty() && items_overlap(&d.items, &signal.items))
            .cloned()
        {
            return Some(found);
        }
    }
    candidates.into_iter().next()
}

fn item_tokens(items: &[DeliveryItem]) -> HashSet<String> {
    items
        .iter()
        .flat_map(|item| {
            item.name
                .split(|c: char| !c.is_alphanumeric())
                .map(str::to_lowercase)
                .filter(|w| w.len() >= 3)
        })
        .collect()
}

fn items_overlap(a: &[DeliveryItem], b: &[DeliveryItem]) -> bool {
    let ta = item_tokens(a);
    let tb = item_tokens(b);
    if ta.is_empty() || tb.is_empty() {
        return true;
    }
    ta.intersection(&tb).next().is_some()
}

fn item_fingerprint(items: &[DeliveryItem]) -> Option<String> {
    let mut tokens: Vec<String> = item_tokens(items).into_iter().collect();
    if tokens.is_empty() {
        return None;
    }
    tokens.sort_unstable();
    let hash = tokens
        .join(" ")
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |acc, byte| {
            (acc ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
    Some(format!("{hash:016x}"))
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
    let says_when = signal.eta_from.is_some() || signal.eta_until.is_some();
    Delivery {
        id: DeliveryId::new(),
        account_id: account_id.clone(),
        dedup_key,
        merchant: signal.merchant.clone(),
        carrier: signal.carrier.clone(),
        tracking_number: signal.primary_tracking_number(),
        tracking_url: signal.tracking_url.clone(),
        order_number: signal.order_number.clone(),
        shipment_id: signal.shipment_id.clone(),
        status: stage.as_str().to_string(),
        eta_from: signal.eta_from,
        eta_until: signal.eta_until,
        delivered_at: delivered.then_some(at),
        items: signal.items.clone(),
        confidence: signal.confidence as f64,
        source: signal.source.as_str().to_string(),
        thread_id: thread_id.cloned(),
        last_event_at: at,
        stage_event_at: Some(at),
        eta_event_at: says_when.then_some(at),
        created_at: now,
        updated_at: now,
        resolved_at: resolved.then_some(now),
        dismissed_at: None,
    }
}

pub fn merge_into(
    d: &mut Delivery,
    signal: &DeliverySignal,
    stage: DeliveryStatus,
    thread_id: Option<&ThreadId>,
    at: DateTime<Utc>,
    now: DateTime<Utc>,
) {
    let stage_ref = d.stage_event_at.unwrap_or(d.last_event_at);
    let newer_stage = at >= stage_ref;
    if DeliveryStatus::parse(&d.status).is_none_or(|current| follows(stage, current, newer_stage)) {
        d.status = stage.as_str().to_string();
        d.stage_event_at = Some(at);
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
        let is_tracking_upgrade = signal.primary_tracking_number().is_some()
            && d.tracking_number.is_none()
            && signal.order_key().as_ref() != Some(&key);
        let is_thread_upgrade = d.dedup_key.starts_with("thread:");
        if is_tracking_upgrade || is_thread_upgrade {
            d.dedup_key = key;
        }
    }
    fill(&mut d.carrier, &signal.carrier);
    if d.tracking_number.is_none() {
        d.tracking_number = signal.primary_tracking_number();
    }
    fill(&mut d.tracking_url, &signal.tracking_url);
    fill(&mut d.order_number, &signal.order_number);
    fill(&mut d.shipment_id, &signal.shipment_id);
    fill(&mut d.merchant, &signal.merchant);

    let says_when = signal.eta_from.is_some() || signal.eta_until.is_some();
    let has_stored_eta = d.eta_from.is_some() || d.eta_until.is_some();
    let eta_anchor = d
        .eta_event_at
        .or_else(|| has_stored_eta.then_some(d.last_event_at));
    let newer_eta = eta_anchor.is_none_or(|eta_at| at >= eta_at);
    if says_when && (newer_eta || !has_stored_eta) {
        d.eta_from = signal.eta_from;
        d.eta_until = signal.eta_until;
        d.eta_event_at = Some(at);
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

fn follows(stage: DeliveryStatus, current: DeliveryStatus, newer_stage: bool) -> bool {
    if !newer_stage {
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
            shipment_id: None,
            merchant: merchant.map(str::to_string),
            eta_from: None,
            eta_until: None,
            items: vec![],
            dedup_key: compute_dedup_key(tracking, merchant, order),
            post_delivery_noise: false,
            stage_uncertain: false,
            needs_item_enrichment: false,
            matched_signals: vec![],
        }
    }

    fn message(account_id: &AccountId, thread_id: ThreadId, day: usize) -> Envelope {
        Envelope {
            id: MessageId::new(),
            account_id: account_id.clone(),
            provider_id: format!("m-{day}"),
            thread_id,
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
        for (idx, (day, signal)) in emails.iter().enumerate() {
            let tid = ThreadId::new();
            let message = message(&account.id, tid.clone(), idx);
            store.upsert_envelope(&message).await.expect("a message");
            let at = now() + Duration::days(i64::try_from(*day).expect("a day"));
            let scan = now() + Duration::days(30);
            apply(
                &store,
                &account.id,
                &message.id,
                Some(&tid),
                signal,
                at,
                scan,
            )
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
    async fn one_order_in_two_parcels_without_tracking_stays_separate_by_items() {
        use DeliveryStatus::{Delivered, InTransit};
        let parcel_a = DeliverySignal {
            items: vec![DeliveryItem {
                name: "Desk Lamp".into(),
                quantity: Some(1),
            }],
            ..signal(InTransit, None, Some("Amazon"), Some("202-111-222"))
        };
        let parcel_b_sent = DeliverySignal {
            items: vec![DeliveryItem {
                name: "Coffee Grinder".into(),
                quantity: Some(1),
            }],
            ..signal(InTransit, None, Some("Amazon"), Some("202-111-222"))
        };
        let parcel_b_delivered = DeliverySignal {
            items: vec![DeliveryItem {
                name: "Coffee Grinder".into(),
                quantity: Some(1),
            }],
            ..signal(Delivered, None, Some("Amazon"), Some("202-111-222"))
        };
        let found = stored(&[(0, parcel_a), (1, parcel_b_sent), (2, parcel_b_delivered)]).await;
        assert_eq!(found.len(), 2);
        let active = found
            .iter()
            .find(|d| d.status == "in_transit")
            .expect("lamp still in transit");
        assert_eq!(active.items[0].name, "Desk Lamp");
        let done = found
            .iter()
            .find(|d| d.status == "delivered")
            .expect("grinder delivered");
        assert_eq!(done.items[0].name, "Coffee Grinder");
    }

    #[tokio::test]
    async fn out_of_order_equal_rank_scan_keeps_later_stage_event() {
        use DeliveryStatus::{AttemptFail, InTransit, OutForDelivery};
        let found = stored(&[
            (1, signal(OutForDelivery, Some("1Z9"), None, None)),
            (3, signal(InTransit, Some("1Z9"), None, None)),
            (2, signal(AttemptFail, Some("1Z9"), None, None)),
        ])
        .await;
        let [delivery] = found.try_into().expect("one delivery");
        assert_eq!(delivery.status, "attempt_fail");
    }

    #[tokio::test]
    async fn numberless_parcel_attaches_to_open_shop_delivery_or_creates_thread_row() {
        use DeliveryStatus::{InTransit, OutForDelivery};
        let opened = signal(InTransit, None, Some("Northside"), Some("48210"));
        let update_no_num = signal(OutForDelivery, None, Some("Northside"), None);
        let found = stored(&[(0, opened), (1, update_no_num)]).await;
        let [delivery] = found.try_into().expect("attached to open shop delivery");
        assert_eq!(delivery.status, "out_for_delivery");

        let standalone = signal(OutForDelivery, None, Some("Tiny Shop"), None);
        let created = stored(&[(0, standalone)]).await;
        assert_eq!(created.len(), 1);
        assert!(created[0].dedup_key.starts_with("thread:"));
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
    async fn both_ends_of_the_arrival_change_together_in_any_scan_order() {
        let window = |from: Option<i64>, until: Option<i64>| DeliverySignal {
            eta_from: from.map(|day| now() + Duration::days(day)),
            eta_until: until.map(|day| now() + Duration::days(day)),
            ..signal(DeliveryStatus::InTransit, Some("1Z9"), None, None)
        };
        for emails in [
            vec![
                (0, window(Some(5), Some(7))),
                (1, window(None, Some(3))),
                (2, window(None, None)),
            ],
            vec![
                (0, window(Some(5), Some(7))),
                (2, window(None, None)),
                (1, window(None, Some(3))),
            ],
        ] {
            let [found] = stored(&emails).await.try_into().expect("one delivery");
            assert_eq!(found.eta_from, None);
            assert_eq!(found.eta_until, Some(now() + Duration::days(3)));
        }
    }

    #[tokio::test]
    async fn multi_parcel_tracking_upgrade_and_thread_and_merchant_guards_behave_cleanly() {
        use DeliveryStatus::{Delivered, InTransit, OutForDelivery};

        let mut lamp = signal(InTransit, None, Some("Amazon"), Some("202-1000-2000"));
        lamp.items = vec![DeliveryItem {
            name: "Desk Lamp".into(),
            quantity: Some(1),
        }];
        let mut grinder = signal(InTransit, None, Some("Amazon"), Some("202-1000-2000"));
        grinder.items = vec![DeliveryItem {
            name: "Coffee Grinder".into(),
            quantity: Some(1),
        }];
        let mut grinder_tracked = signal(
            OutForDelivery,
            Some("1Z5R89390357567127"),
            Some("Amazon"),
            Some("202-1000-2000"),
        );
        grinder_tracked.items = vec![DeliveryItem {
            name: "Coffee Grinder".into(),
            quantity: Some(1),
        }];
        let two = stored(&[(0, lamp), (1, grinder), (2, grinder_tracked)]).await;
        assert_eq!(two.len(), 2);
        let lamp_row = two
            .iter()
            .find(|d| d.items.iter().any(|i| i.name == "Desk Lamp"))
            .expect("lamp row");
        let grinder_row = two
            .iter()
            .find(|d| d.items.iter().any(|i| i.name == "Coffee Grinder"))
            .expect("grinder row");
        assert_eq!(lamp_row.status, "in_transit");
        assert_eq!(lamp_row.tracking_number, None);
        assert_eq!(grinder_row.status, "out_for_delivery");
        assert_eq!(
            grinder_row.tracking_number.as_deref(),
            Some("1Z5R89390357567127")
        );

        let store = Store::in_memory().await.expect("in-memory store");
        let account = Account {
            id: AccountId::new(),
            name: "Test".into(),
            email: "reader@example.com".into(),
            sync_backend: None,
            send_backend: None,
            enabled: true,
        };
        store
            .insert_account(&account)
            .await
            .expect("insert account");
        let thread = ThreadId::new();
        let numberless = signal(InTransit, None, Some("Tiny Shop"), None);
        let keyed = signal(
            OutForDelivery,
            Some("1Z5R89390357567127"),
            Some("Tiny Shop"),
            Some("TS-99"),
        );
        let msg1 = message(&account.id, thread.clone(), 1);
        let msg2 = message(&account.id, thread.clone(), 2);
        store.upsert_envelope(&msg1).await.expect("upsert msg1");
        store.upsert_envelope(&msg2).await.expect("upsert msg2");
        apply(
            &store,
            &account.id,
            &msg1.id,
            Some(&thread),
            &numberless,
            now(),
            now(),
        )
        .await
        .expect("apply numberless");
        apply(
            &store,
            &account.id,
            &msg2.id,
            Some(&thread),
            &keyed,
            now() + Duration::days(1),
            now() + Duration::days(1),
        )
        .await
        .expect("apply keyed");
        let upgraded = store
            .list_deliveries(DeliveryListFilter::All)
            .await
            .expect("list deliveries");
        assert_eq!(upgraded.len(), 1);
        assert_eq!(
            upgraded[0].tracking_number.as_deref(),
            Some("1Z5R89390357567127")
        );

        for shop_first in [true, false] {
            let mut shop = signal(InTransit, None, Some("Dell"), Some("402-118"));
            shop.carrier = Some("DPD".into());
            let mut carrier = signal(Delivered, None, None, Some("402-118"));
            carrier.carrier = Some("dpd".into());
            carrier.dedup_key = carrier.order_key();
            let emails = if shop_first {
                [(0, shop), (1, carrier)]
            } else {
                [(1, carrier), (0, shop)]
            };
            let rows = stored(&emails).await;
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].merchant.as_deref(), Some("Dell"));
            assert_eq!(rows[0].status, "delivered");
        }

        let mut ups_a = signal(InTransit, Some("1Z111"), Some("Shop Alpha"), Some("A-1"));
        ups_a.carrier = Some("ups".into());
        let mut ups_b = signal(Delivered, None, Some("Shop Beta"), None);
        ups_b.carrier = Some("ups".into());
        let rows = stored(&[(0, ups_a), (1, ups_b)]).await;
        assert_eq!(rows.len(), 2);
        let alpha = rows
            .iter()
            .find(|d| d.merchant.as_deref() == Some("Shop Alpha"))
            .expect("shop alpha");
        assert_eq!(alpha.status, "in_transit");
    }
}
