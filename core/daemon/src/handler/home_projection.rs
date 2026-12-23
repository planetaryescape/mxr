use super::{update_schedule, updates_digest, HandlerError};
use crate::state::AppState;
use chrono::{DateTime, Local, TimeZone, Utc};
use mxr_core::{AccountId, CalendarMetadata, MessageId};
use mxr_store::DeliveryListFilter;
use std::collections::HashSet;

fn all_day_local_end_utc(meta: &CalendarMetadata) -> Option<DateTime<Utc>> {
    let end_utc = mxr_core::calendar_time::calendar_end_utc(meta)?;
    let local_midnight = end_utc.date_naive().and_hms_opt(0, 0, 0)?;
    Local
        .from_local_datetime(&local_midnight)
        .earliest()
        .or_else(|| Local.from_local_datetime(&local_midnight).latest())
        .map(|dt| dt.with_timezone(&Utc))
}

pub(super) async fn released_specialists(
    state: &AppState,
    account: &AccountId,
    invites: &[MessageId],
    now: DateTime<Utc>,
) -> Result<HashSet<MessageId>, HandlerError> {
    let mut released = HashSet::new();
    let previous = update_schedule::cuts(state).window(now, &Local).previous;
    for delivery in state.store.list_deliveries(DeliveryListFilter::All).await? {
        if &delivery.account_id != account {
            continue;
        }
        if delivery.dismissed_at.is_some()
            || updates_digest::parcel_line(&delivery, previous, &[], now, &Local).is_none()
        {
            released.extend(state.store.delivery_message_ids(&delivery.id).await?);
        }
    }
    for message in invites {
        let Some(invite) = state.store.get_calendar_invite_for_message(message).await? else {
            continue;
        };
        let end = if invite.metadata.all_day && invite.metadata.tzid.is_none() {
            all_day_local_end_utc(&invite.metadata)
                .or_else(|| mxr_core::calendar_time::calendar_end_utc(&invite.metadata))
        } else {
            mxr_core::calendar_time::calendar_end_utc(&invite.metadata)
        };
        if end.is_some_and(|at| at < now) {
            released.insert(message.clone());
        }
    }
    Ok(released)
}
