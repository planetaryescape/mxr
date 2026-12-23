use crate::{
    decode_id, decode_json, decode_optional_timestamp, decode_timestamp, encode_json, trace_lookup,
    trace_query,
};
use chrono::{DateTime, Utc};
use mxr_core::id::{AccountId, DeliveryId, MessageId, ThreadId};
use serde::{Deserialize, Serialize};
use sqlx::{sqlite::SqliteRow, Row};
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeliveryItem {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quantity: Option<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Delivery {
    pub id: DeliveryId,
    pub account_id: AccountId,
    pub dedup_key: String,
    pub merchant: Option<String>,
    pub carrier: Option<String>,
    pub tracking_number: Option<String>,
    pub tracking_url: Option<String>,
    pub order_number: Option<String>,
    pub shipment_id: Option<String>,
    pub status: String,
    pub eta_from: Option<DateTime<Utc>>,
    pub eta_until: Option<DateTime<Utc>>,
    pub delivered_at: Option<DateTime<Utc>>,
    pub items: Vec<DeliveryItem>,
    pub confidence: f64,
    pub source: String,
    pub thread_id: Option<ThreadId>,
    pub last_event_at: DateTime<Utc>,
    pub stage_event_at: Option<DateTime<Utc>>,
    pub eta_event_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub resolved_at: Option<DateTime<Utc>>,
    pub dismissed_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeliveryDismissalProfile {
    pub id: String,
    pub account_id: AccountId,
    pub delivery_id: Option<DeliveryId>,
    pub sender_email: String,
    pub sender_domain: String,
    pub subject_template: String,
    pub shape_bits: u64,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryListFilter {
    Active,
    Delivered,
    All,
    Dismissed,
}

macro_rules! delivery_select {
    ($tail:literal) => {
        concat!(
            "SELECT id, account_id, dedup_key, merchant, carrier, \
             tracking_number, tracking_url, order_number, shipment_id, status, \
             eta_from, eta_until, delivered_at, items_json, confidence, \
             source, thread_id, last_event_at, stage_event_at, eta_event_at, \
             created_at, updated_at, resolved_at, dismissed_at \
             FROM deliveries ",
            $tail
        )
    };
}

fn decode_delivery(r: &SqliteRow) -> Result<Delivery, sqlx::Error> {
    let id: String = r.try_get("id")?;
    let account_id: String = r.try_get("account_id")?;
    let items_json: String = r.try_get("items_json")?;
    let thread_id: Option<String> = r.try_get("thread_id")?;
    Ok(Delivery {
        id: decode_id(&id)?,
        account_id: decode_id(&account_id)?,
        dedup_key: r.try_get("dedup_key")?,
        merchant: r.try_get("merchant")?,
        carrier: r.try_get("carrier")?,
        tracking_number: r.try_get("tracking_number")?,
        tracking_url: r.try_get("tracking_url")?,
        order_number: r.try_get("order_number")?,
        shipment_id: r.try_get("shipment_id")?,
        status: r.try_get("status")?,
        eta_from: decode_optional_timestamp(r.try_get("eta_from")?)?,
        eta_until: decode_optional_timestamp(r.try_get("eta_until")?)?,
        delivered_at: decode_optional_timestamp(r.try_get("delivered_at")?)?,
        items: decode_json(&items_json)?,
        confidence: r.try_get("confidence")?,
        source: r.try_get("source")?,
        thread_id: match thread_id {
            Some(s) => Some(decode_id(&s)?),
            None => None,
        },
        last_event_at: decode_timestamp(r.try_get("last_event_at")?)?,
        stage_event_at: decode_optional_timestamp(r.try_get("stage_event_at")?)?,
        eta_event_at: decode_optional_timestamp(r.try_get("eta_event_at")?)?,
        created_at: decode_timestamp(r.try_get("created_at")?)?,
        updated_at: decode_timestamp(r.try_get("updated_at")?)?,
        resolved_at: decode_optional_timestamp(r.try_get("resolved_at")?)?,
        dismissed_at: decode_optional_timestamp(r.try_get("dismissed_at")?)?,
    })
}

impl super::Store {
    pub async fn insert_delivery(&self, d: &Delivery) -> Result<(), sqlx::Error> {
        let items_json = encode_json(&d.items)?;
        let thread_id = d.thread_id.as_ref().map(mxr_core::ThreadId::as_str);
        sqlx::query(
            "INSERT INTO deliveries
                 (id, account_id, dedup_key, merchant, carrier,
                  tracking_number, tracking_url, order_number, shipment_id, status,
                  eta_from, eta_until, delivered_at, items_json, confidence,
                  source, thread_id, last_event_at, stage_event_at, eta_event_at,
                  created_at, updated_at, resolved_at, dismissed_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24)",
        )
        .bind(d.id.as_str())
        .bind(d.account_id.as_str())
        .bind(&d.dedup_key)
        .bind(&d.merchant)
        .bind(&d.carrier)
        .bind(&d.tracking_number)
        .bind(&d.tracking_url)
        .bind(&d.order_number)
        .bind(&d.shipment_id)
        .bind(&d.status)
        .bind(d.eta_from.map(|x| x.timestamp()))
        .bind(d.eta_until.map(|x| x.timestamp()))
        .bind(d.delivered_at.map(|x| x.timestamp()))
        .bind(items_json)
        .bind(d.confidence)
        .bind(&d.source)
        .bind(thread_id)
        .bind(d.last_event_at.timestamp())
        .bind(d.stage_event_at.map(|x| x.timestamp()))
        .bind(d.eta_event_at.map(|x| x.timestamp()))
        .bind(d.created_at.timestamp())
        .bind(d.updated_at.timestamp())
        .bind(d.resolved_at.map(|x| x.timestamp()))
        .bind(d.dismissed_at.map(|x| x.timestamp()))
        .execute(self.writer())
        .await?;
        Ok(())
    }

    pub async fn update_delivery(&self, d: &Delivery) -> Result<(), sqlx::Error> {
        let items_json = encode_json(&d.items)?;
        let thread_id = d.thread_id.as_ref().map(mxr_core::ThreadId::as_str);
        sqlx::query(
            "UPDATE deliveries SET
                 dedup_key = ?1, merchant = ?2, carrier = ?3,
                 tracking_number = ?4, tracking_url = ?5, order_number = ?6,
                 shipment_id = ?7, status = ?8, eta_from = ?9, eta_until = ?10,
                 delivered_at = ?11, items_json = ?12, confidence = ?13,
                 source = ?14, thread_id = ?15, last_event_at = ?16,
                 stage_event_at = ?17, eta_event_at = ?18,
                 updated_at = ?19, resolved_at = ?20, dismissed_at = ?21
             WHERE id = ?22",
        )
        .bind(&d.dedup_key)
        .bind(&d.merchant)
        .bind(&d.carrier)
        .bind(&d.tracking_number)
        .bind(&d.tracking_url)
        .bind(&d.order_number)
        .bind(&d.shipment_id)
        .bind(&d.status)
        .bind(d.eta_from.map(|x| x.timestamp()))
        .bind(d.eta_until.map(|x| x.timestamp()))
        .bind(d.delivered_at.map(|x| x.timestamp()))
        .bind(items_json)
        .bind(d.confidence)
        .bind(&d.source)
        .bind(thread_id)
        .bind(d.last_event_at.timestamp())
        .bind(d.stage_event_at.map(|x| x.timestamp()))
        .bind(d.eta_event_at.map(|x| x.timestamp()))
        .bind(d.updated_at.timestamp())
        .bind(d.resolved_at.map(|x| x.timestamp()))
        .bind(d.dismissed_at.map(|x| x.timestamp()))
        .bind(d.id.as_str())
        .execute(self.writer())
        .await?;
        Ok(())
    }

    pub async fn get_delivery(&self, id: &DeliveryId) -> Result<Option<Delivery>, sqlx::Error> {
        let started_at = std::time::Instant::now();
        let row = sqlx::query(delivery_select!("WHERE id = ?1"))
            .bind(id.as_str())
            .fetch_optional(self.reader())
            .await?;
        trace_lookup("deliveries.get", started_at, row.is_some());
        row.as_ref().map(decode_delivery).transpose()
    }

    pub async fn get_delivery_by_dedup(
        &self,
        account_id: &AccountId,
        dedup_key: &str,
    ) -> Result<Option<Delivery>, sqlx::Error> {
        let started_at = std::time::Instant::now();
        let row = sqlx::query(delivery_select!("WHERE account_id = ?1 AND dedup_key = ?2"))
            .bind(account_id.as_str())
            .bind(dedup_key)
            .fetch_optional(self.reader())
            .await?;
        trace_lookup("deliveries.get_by_dedup", started_at, row.is_some());
        row.as_ref().map(decode_delivery).transpose()
    }

    pub async fn deliveries_by_order(
        &self,
        account_id: &AccountId,
        order_number: &str,
    ) -> Result<Vec<Delivery>, sqlx::Error> {
        let order_number = order_number.trim();
        let started_at = std::time::Instant::now();
        let rows = sqlx::query(delivery_select!(
            "WHERE account_id = ?1 AND trim(order_number) = ?2 COLLATE NOCASE \
             ORDER BY last_event_at DESC"
        ))
        .bind(account_id.as_str())
        .bind(order_number)
        .fetch_all(self.reader())
        .await?;
        trace_lookup("deliveries.by_order", started_at, !rows.is_empty());
        rows.iter().map(decode_delivery).collect()
    }

    pub async fn active_deliveries_for_thread_or_shop(
        &self,
        account_id: &AccountId,
        thread_id: Option<&ThreadId>,
        merchant: Option<&str>,
        carrier: Option<&str>,
        since: DateTime<Utc>,
        until: DateTime<Utc>,
    ) -> Result<Vec<Delivery>, sqlx::Error> {
        let started_at = std::time::Instant::now();
        let rows = sqlx::query(delivery_select!(
            "WHERE account_id = ?1 \
               AND dismissed_at IS NULL \
               AND resolved_at IS NULL \
               AND delivered_at IS NULL \
               AND ( \
                   (?3 IS NOT NULL AND thread_id = ?3) \
                   OR ( \
                       last_event_at >= ?2 AND last_event_at <= ?6 \
                       AND ( \
                           (?4 IS NOT NULL AND lower(trim(merchant)) = lower(trim(?4))) \
                           OR (?5 IS NOT NULL AND lower(trim(carrier)) = lower(trim(?5))) \
                       ) \
                   ) \
               ) \
             ORDER BY (CASE WHEN ?3 IS NOT NULL AND thread_id = ?3 THEN 0 ELSE 1 END), last_event_at DESC \
             LIMIT 10"
        ))
        .bind(account_id.as_str())
        .bind(since.timestamp())
        .bind(thread_id.map(ThreadId::as_str))
        .bind(merchant.filter(|s| !s.trim().is_empty()))
        .bind(carrier.filter(|s| !s.trim().is_empty()))
        .bind(until.timestamp())
        .fetch_all(self.reader())
        .await?;
        trace_query(
            "deliveries.active_for_thread_or_shop",
            started_at,
            rows.len(),
        );
        rows.iter().map(decode_delivery).collect()
    }

    pub async fn list_deliveries(
        &self,
        filter: DeliveryListFilter,
    ) -> Result<Vec<Delivery>, sqlx::Error> {
        let started_at = std::time::Instant::now();
        let sql = match filter {
            DeliveryListFilter::Active => delivery_select!(
                "WHERE dismissed_at IS NULL AND delivered_at IS NULL ORDER BY last_event_at DESC"
            ),
            DeliveryListFilter::Delivered => delivery_select!(
                "WHERE dismissed_at IS NULL AND delivered_at IS NOT NULL ORDER BY delivered_at DESC"
            ),
            DeliveryListFilter::All => {
                delivery_select!("WHERE dismissed_at IS NULL ORDER BY last_event_at DESC")
            }
            DeliveryListFilter::Dismissed => {
                delivery_select!("WHERE dismissed_at IS NOT NULL ORDER BY dismissed_at DESC")
            }
        };
        let rows = sqlx::query(sql).fetch_all(self.reader()).await?;
        let out: Vec<Delivery> = rows
            .iter()
            .map(decode_delivery)
            .collect::<Result<Vec<_>, _>>()?;
        trace_query("deliveries.list", started_at, out.len());
        Ok(out)
    }

    pub async fn resolve_delivery(
        &self,
        id: &DeliveryId,
        now: DateTime<Utc>,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "UPDATE deliveries SET
                 closed_from_status =
                     CASE WHEN delivered_at IS NULL THEN status ELSE closed_from_status END,
                 status = 'delivered',
                 delivered_at = COALESCE(delivered_at, ?1),
                 resolved_at = COALESCE(resolved_at, ?1),
                 updated_at = ?1
             WHERE id = ?2",
        )
        .bind(now.timestamp())
        .bind(id.as_str())
        .execute(self.writer())
        .await?;
        Ok(())
    }

    pub async fn dismiss_delivery(
        &self,
        id: &DeliveryId,
        now: DateTime<Utc>,
    ) -> Result<(), sqlx::Error> {
        self.dismiss_delivery_with_profiles(id, now, &[]).await
    }

    pub async fn dismiss_delivery_with_profiles(
        &self,
        id: &DeliveryId,
        now: DateTime<Utc>,
        profiles: &[DeliveryDismissalProfile],
    ) -> Result<(), sqlx::Error> {
        let ts = now.timestamp();
        let mut tx = self.writer().begin_with("BEGIN IMMEDIATE").await?;
        let updated =
            sqlx::query("UPDATE deliveries SET dismissed_at = ?1, updated_at = ?2 WHERE id = ?3")
                .bind(ts)
                .bind(ts)
                .bind(id.as_str())
                .execute(&mut *tx)
                .await?
                .rows_affected();
        if updated > 0 {
            for profile in profiles {
                sqlx::query(
                    "INSERT OR REPLACE INTO delivery_dismissals
                         (id, account_id, delivery_id, sender_email, sender_domain,
                          subject_template, shape_bits, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                )
                .bind(&profile.id)
                .bind(profile.account_id.as_str())
                .bind(profile.delivery_id.as_ref().map(DeliveryId::as_str))
                .bind(&profile.sender_email)
                .bind(&profile.sender_domain)
                .bind(&profile.subject_template)
                .bind(i64::try_from(profile.shape_bits).unwrap_or(i64::MAX))
                .bind(profile.created_at.timestamp())
                .execute(&mut *tx)
                .await?;
            }
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn insert_delivery_dismissal(
        &self,
        profile: &DeliveryDismissalProfile,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "INSERT OR REPLACE INTO delivery_dismissals
                 (id, account_id, delivery_id, sender_email, sender_domain,
                  subject_template, shape_bits, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        )
        .bind(&profile.id)
        .bind(profile.account_id.as_str())
        .bind(profile.delivery_id.as_ref().map(DeliveryId::as_str))
        .bind(&profile.sender_email)
        .bind(&profile.sender_domain)
        .bind(&profile.subject_template)
        .bind(i64::try_from(profile.shape_bits).unwrap_or(i64::MAX))
        .bind(profile.created_at.timestamp())
        .execute(self.writer())
        .await?;
        Ok(())
    }

    pub async fn list_delivery_dismissals_for_sender(
        &self,
        account_id: &AccountId,
        sender_email: &str,
    ) -> Result<Vec<DeliveryDismissalProfile>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT id, account_id, delivery_id, sender_email, sender_domain,
                    subject_template, shape_bits, created_at
             FROM delivery_dismissals
             WHERE account_id = ?1 AND lower(sender_email) = lower(?2)
             ORDER BY created_at DESC
             LIMIT 32",
        )
        .bind(account_id.as_str())
        .bind(sender_email)
        .fetch_all(self.reader())
        .await?;
        rows.iter()
            .map(|r| {
                let acc: String = r.try_get("account_id")?;
                let did: Option<String> = r.try_get("delivery_id")?;
                let bits: i64 = r.try_get("shape_bits")?;
                Ok(DeliveryDismissalProfile {
                    id: r.try_get("id")?,
                    account_id: decode_id(&acc)?,
                    delivery_id: match did {
                        Some(s) => Some(decode_id(&s)?),
                        None => None,
                    },
                    sender_email: r.try_get("sender_email")?,
                    sender_domain: r.try_get("sender_domain")?,
                    subject_template: r.try_get("subject_template")?,
                    shape_bits: u64::try_from(bits.max(0)).unwrap_or(0),
                    created_at: decode_timestamp(r.try_get("created_at")?)?,
                })
            })
            .collect()
    }

    pub async fn reopen_delivery(
        &self,
        id: &DeliveryId,
        now: DateTime<Utc>,
    ) -> Result<bool, sqlx::Error> {
        let mut tx = self.writer().begin_with("BEGIN IMMEDIATE").await?;
        let shown_again = sqlx::query(
            "UPDATE deliveries SET dismissed_at = NULL, updated_at = ?1
             WHERE id = ?2 AND dismissed_at IS NOT NULL",
        )
        .bind(now.timestamp())
        .bind(id.as_str())
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if shown_again > 0 {
            sqlx::query("DELETE FROM delivery_dismissals WHERE delivery_id = ?1")
                .bind(id.as_str())
                .execute(&mut *tx)
                .await?;
        }
        let reopened = shown_again == 0
            && sqlx::query(
                "UPDATE deliveries SET status = closed_from_status, closed_from_status = NULL,
                     delivered_at = NULL, resolved_at = NULL, updated_at = ?1
                 WHERE id = ?2 AND closed_from_status IS NOT NULL
                   AND NOT EXISTS (SELECT 1 FROM delivery_messages
                                   WHERE delivery_id = ?2 AND email_kind = 'delivered')",
            )
            .bind(now.timestamp())
            .bind(id.as_str())
            .execute(&mut *tx)
            .await?
            .rows_affected()
                > 0;
        if reopened {
            crate::records::unfile_delivery_in_tx(&mut tx, id).await?;
        }
        tx.commit().await?;
        Ok(shown_again > 0 || reopened)
    }

    pub async fn link_delivery_message(
        &self,
        delivery_id: &DeliveryId,
        message_id: &MessageId,
        thread_id: Option<&ThreadId>,
        email_kind: Option<&str>,
        detected_at: DateTime<Utc>,
    ) -> Result<(), sqlx::Error> {
        let did = delivery_id.as_str();
        let mid = message_id.as_str();
        let tid = thread_id.map(mxr_core::ThreadId::as_str);
        let ts = detected_at.timestamp();
        sqlx::query!(
            r#"INSERT INTO delivery_messages
                   (delivery_id, message_id, thread_id, email_kind, detected_at)
               VALUES (?, ?, ?, ?, ?)
               ON CONFLICT(delivery_id, message_id) DO UPDATE SET
                   thread_id = excluded.thread_id,
                   email_kind = excluded.email_kind,
                   detected_at = excluded.detected_at"#,
            did,
            mid,
            tid,
            email_kind,
            ts,
        )
        .execute(self.writer())
        .await?;
        Ok(())
    }

    pub async fn all_delivery_message_ids(
        &self,
    ) -> Result<HashMap<DeliveryId, Vec<MessageId>>, sqlx::Error> {
        let rows = sqlx::query!(
            r#"SELECT delivery_id as "delivery_id!", message_id as "message_id!"
               FROM delivery_messages
               ORDER BY detected_at ASC"#,
        )
        .fetch_all(self.reader())
        .await?;
        let mut linked: HashMap<DeliveryId, Vec<MessageId>> = HashMap::new();
        for row in rows {
            linked
                .entry(decode_id(&row.delivery_id)?)
                .or_default()
                .push(decode_id(&row.message_id)?);
        }
        Ok(linked)
    }

    pub async fn delivery_message_ids(
        &self,
        delivery_id: &DeliveryId,
    ) -> Result<Vec<MessageId>, sqlx::Error> {
        let did = delivery_id.as_str();
        let rows = sqlx::query!(
            r#"SELECT message_id as "message_id!"
               FROM delivery_messages
               WHERE delivery_id = ?
               ORDER BY detected_at ASC"#,
            did,
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter().map(|r| decode_id(&r.message_id)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_fixtures::*;
    use super::super::Store;
    use super::{Delivery, DeliveryDismissalProfile, DeliveryItem, DeliveryListFilter};
    use chrono::{Duration, TimeZone, Utc};
    use mxr_core::id::{AccountId, DeliveryId, MessageId, ThreadId};
    use mxr_core::types::Envelope;

    fn anchor() -> chrono::DateTime<chrono::Utc> {
        Utc.with_ymd_and_hms(2024, 5, 7, 14, 0, 0).unwrap()
    }

    async fn seed(store: &Store) -> (AccountId, Envelope) {
        let account = test_account();
        store.insert_account(&account).await.unwrap();
        let mut env = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .build();
        env.id = MessageId::new();
        env.provider_id = "fake-1".into();
        store.upsert_envelope(&env).await.unwrap();
        (account.id, env)
    }

    fn sample(account_id: &AccountId, dedup_key: &str, status: &str) -> Delivery {
        Delivery {
            id: DeliveryId::new(),
            account_id: account_id.clone(),
            dedup_key: dedup_key.to_string(),
            merchant: Some("Acme".into()),
            carrier: Some("ups".into()),
            tracking_number: Some("1Z999".into()),
            tracking_url: Some("https://example.test/track".into()),
            order_number: Some("A-100".into()),
            shipment_id: None,
            status: status.to_string(),
            eta_from: None,
            eta_until: Some(anchor() + Duration::days(2)),
            delivered_at: None,
            items: vec![DeliveryItem {
                name: "Widget".into(),
                quantity: Some(2),
            }],
            confidence: 0.9,
            source: "heuristic".into(),
            thread_id: None,
            last_event_at: anchor(),
            stage_event_at: Some(anchor()),
            eta_event_at: Some(anchor()),
            created_at: anchor(),
            updated_at: anchor(),
            resolved_at: None,
            dismissed_at: None,
        }
    }

    #[tokio::test]
    async fn an_order_number_finds_its_deliveries_newest_first() {
        let store = Store::in_memory().await.unwrap();
        let (account_id, _) = seed(&store).await;
        let older = sample(&account_id, "k1", "ordered");
        let newer = Delivery {
            last_event_at: anchor() + Duration::days(1),
            ..sample(&account_id, "k2", "in_transit")
        };
        let other = Delivery {
            order_number: Some("B-200".into()),
            ..sample(&account_id, "k3", "ordered")
        };
        for d in [&older, &newer, &other] {
            store.insert_delivery(d).await.unwrap();
        }
        let found = store
            .deliveries_by_order(&account_id, " a-100 ")
            .await
            .unwrap();
        let ids: Vec<_> = found.into_iter().map(|d| d.id).collect();
        assert_eq!(ids, [newer.id, older.id]);
    }

    #[tokio::test]
    async fn resolve_marks_delivered_and_leaves_active() {
        let store = Store::in_memory().await.unwrap();
        let (account_id, _) = seed(&store).await;
        let d = sample(&account_id, "k1", "out_for_delivery");
        store.insert_delivery(&d).await.unwrap();

        store.resolve_delivery(&d.id, anchor()).await.unwrap();
        let got = store.get_delivery(&d.id).await.unwrap().unwrap();
        assert_eq!(got.status, "delivered");
        assert_eq!(got.delivered_at, Some(anchor()));
        assert_eq!(got.resolved_at, Some(anchor()));
        assert!(store
            .list_deliveries(DeliveryListFilter::Active)
            .await
            .unwrap()
            .is_empty());
    }

    #[tokio::test]
    async fn reopen_takes_back_the_dismiss_and_clears_dismissal_profile() {
        let store = Store::in_memory().await.unwrap();
        let (account_id, _) = seed(&store).await;
        let d = sample(&account_id, "k1", "out_for_delivery");
        store.insert_delivery(&d).await.unwrap();
        store.resolve_delivery(&d.id, anchor()).await.unwrap();
        store.resolve_delivery(&d.id, anchor()).await.unwrap();
        store.dismiss_delivery(&d.id, anchor()).await.unwrap();
        store
            .insert_delivery_dismissal(&DeliveryDismissalProfile {
                id: "dp-1".into(),
                account_id: account_id.clone(),
                delivery_id: Some(d.id.clone()),
                sender_email: "promo@shop.example".into(),
                sender_domain: "shop.example".into(),
                subject_template: "your order".into(),
                shape_bits: 3,
                created_at: anchor(),
            })
            .await
            .unwrap();
        assert_eq!(
            store
                .list_delivery_dismissals_for_sender(&account_id, "promo@shop.example")
                .await
                .unwrap()
                .len(),
            1
        );

        assert!(store.reopen_delivery(&d.id, anchor()).await.unwrap());
        let got = store.get_delivery(&d.id).await.unwrap().unwrap();
        assert_eq!((got.status.as_str(), got.dismissed_at), ("delivered", None));
        assert!(store
            .list_delivery_dismissals_for_sender(&account_id, "promo@shop.example")
            .await
            .unwrap()
            .is_empty());

        assert!(store.reopen_delivery(&d.id, anchor()).await.unwrap());
        let got = store.get_delivery(&d.id).await.unwrap().unwrap();
        assert_eq!(got.status, "out_for_delivery");
        assert_eq!((got.delivered_at, got.resolved_at), (None, None));
        assert_eq!(
            store
                .list_deliveries(DeliveryListFilter::Active)
                .await
                .unwrap()
                .len(),
            1
        );

        assert!(!store.reopen_delivery(&d.id, anchor()).await.unwrap());
    }

    #[tokio::test]
    async fn a_parcel_the_mail_says_arrived_is_not_reopened() {
        let store = Store::in_memory().await.unwrap();
        let (account_id, message) = seed(&store).await;
        let mut d = sample(&account_id, "k1", "delivered");
        d.delivered_at = Some(anchor());
        store.insert_delivery(&d).await.unwrap();
        store.resolve_delivery(&d.id, anchor()).await.unwrap();

        let later = sample(&account_id, "k2", "in_transit");
        store.insert_delivery(&later).await.unwrap();
        store.resolve_delivery(&later.id, anchor()).await.unwrap();
        store
            .link_delivery_message(&later.id, &message.id, None, Some("delivered"), anchor())
            .await
            .unwrap();
        assert!(!store.reopen_delivery(&later.id, anchor()).await.unwrap());

        assert!(!store.reopen_delivery(&d.id, anchor()).await.unwrap());
        let got = store.get_delivery(&d.id).await.unwrap().unwrap();
        assert_eq!(got.status, "delivered");
    }

    #[tokio::test]
    async fn provenance_links_are_idempotent_and_ordered() {
        let store = Store::in_memory().await.unwrap();
        let account = test_account();
        store.insert_account(&account).await.unwrap();
        let mut envs = Vec::new();
        for i in 0..3 {
            let mut env = TestEnvelopeBuilder::new()
                .account_id(account.id.clone())
                .build();
            env.id = MessageId::new();
            env.provider_id = format!("m-{i}");
            store.upsert_envelope(&env).await.unwrap();
            envs.push(env);
        }
        let d = sample(&account.id, "k1", "ordered");
        store.insert_delivery(&d).await.unwrap();

        let tid = ThreadId::new();
        for (i, env) in envs.iter().enumerate() {
            store
                .link_delivery_message(
                    &d.id,
                    &env.id,
                    Some(&tid),
                    Some("shipped"),
                    anchor() + Duration::minutes(i as i64),
                )
                .await
                .unwrap();
        }
        store
            .link_delivery_message(&d.id, &envs[0].id, Some(&tid), Some("delivered"), anchor())
            .await
            .unwrap();

        let linked = store.delivery_message_ids(&d.id).await.unwrap();
        assert_eq!(linked.len(), 3);
        assert!(linked.contains(&envs[0].id));
    }
}
