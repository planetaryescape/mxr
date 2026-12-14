//! What the `mail-parcels` crate reads, in the words of this crate.

use crate::data::normalize_carrier;
use crate::{DeliveryStatus, DetectInput, ValidatedTracking};
use chrono::{DateTime, Local, Utc};
use mail_parcels::{find_parcel, Arrival, Email, Parcel, Stage};
use mxr_core::natural_time::due_words;

pub(crate) fn find(input: &DetectInput) -> Option<Parcel> {
    let body = [input.body_text];
    find_parcel(&Email {
        sender: &format!("{} {}", input.from_name, input.from_domain),
        subject: input.subject,
        texts: if input.texts.is_empty() {
            &body
        } else {
            input.texts
        },
    })
}

pub(crate) fn status(stage: Stage) -> DeliveryStatus {
    match stage {
        Stage::Ordered => DeliveryStatus::Ordered,
        Stage::Preparing => DeliveryStatus::InfoReceived,
        Stage::Today => DeliveryStatus::OutForDelivery,
        Stage::Missed => DeliveryStatus::AttemptFail,
        Stage::Collect => DeliveryStatus::AvailableForPickup,
        Stage::Delivered => DeliveryStatus::Delivered,
        Stage::Problem => DeliveryStatus::Exception,
        Stage::Back => DeliveryStatus::Returned,
        Stage::Cancelled => DeliveryStatus::Cancelled,
        _ => DeliveryStatus::InTransit,
    }
}

/// The parcel's tracking number, with the link of the courier when the number
/// passes the courier's own check.
pub(crate) fn tracking(parcel: &Parcel, checked: Vec<ValidatedTracking>) -> Vec<ValidatedTracking> {
    let Some(number) = &parcel.tracking else {
        return Vec::new();
    };
    let known = checked
        .into_iter()
        .find(|checked| checked.number.eq_ignore_ascii_case(number));
    vec![known.unwrap_or_else(|| ValidatedTracking {
        number: number.clone(),
        carrier: parcel.courier.map(normalize_carrier).unwrap_or_default(),
        tracking_url: None,
    })]
}

/// The first and the last moment that the email's own words give for the
/// arrival.
pub(crate) fn arrives(
    arrival: &Arrival,
    input: &DetectInput,
) -> (Option<DateTime<Utc>>, Option<DateTime<Utc>>) {
    let sent = input.received_at.with_timezone(&Local);
    let moment = |day: &str, time: Option<&String>| {
        let words = time.map_or_else(|| day.to_owned(), |time| format!("{day} {time}"));
        let found = due_words(&words, &words, &sent, &input.time_prefs)?;
        found.resolution.map(|resolution| resolution.at)
    };
    let from = (arrival.last_day.is_some() || arrival.from.is_some())
        .then(|| moment(&arrival.day, arrival.from.as_ref()))
        .flatten();
    let last = arrival.last_day.as_ref().unwrap_or(&arrival.day);
    let until =
        moment(last, arrival.until.as_ref()).filter(|until| from.is_none_or(|from| *until >= from));
    (from, until)
}
