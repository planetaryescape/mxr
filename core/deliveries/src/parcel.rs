//! What the `mail-parcels` crate reads, in the words of this crate.

use crate::arrival::{moments, Moments};
use crate::data::normalize_carrier;
use crate::{DeliveryStatus, DetectInput, ValidatedTracking};
use mail_parcels::{find_parcel, Email, Parcel, Stage};

/// A shorter number is the shop's own, and another shop can use it too.
const COURIER_LENGTH: usize = 8;
/// Courier numbers from this length on have no other use in an email.
const SURE_LENGTH: usize = 16;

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

/// The number that the shop knows the parcel by.
pub(crate) fn order(parcel: &Parcel) -> Option<String> {
    let short = |number: &String| number.len() < COURIER_LENGTH;
    parcel
        .order
        .clone()
        .or_else(|| parcel.tracking.clone().filter(short))
}

/// The parcel's tracking number, with the link of the courier when the number
/// passes the courier's own check. Where the parcel names none, a checked
/// number counts if no order number could pass the check by chance.
pub(crate) fn tracking(parcel: &Parcel, checked: Vec<ValidatedTracking>) -> Vec<ValidatedTracking> {
    let number = parcel.tracking.as_ref();
    let Some(number) = number.filter(|number| number.len() >= COURIER_LENGTH) else {
        return checked
            .into_iter()
            .filter(|checked| {
                let sure = checked.number.len() >= SURE_LENGTH
                    || checked.number.contains(|c: char| c.is_ascii_alphabetic());
                sure && parcel.order.as_ref() != Some(&checked.number)
            })
            .take(1)
            .collect();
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

/// When the parcel arrives, while that is still to come.
pub(crate) fn arrives(parcel: &Parcel, input: &DetectInput) -> Moments {
    match (&parcel.arrival, parcel.stage) {
        (None, _) | (_, Stage::Collect | Stage::Delivered | Stage::Back | Stage::Cancelled) => {
            (None, None)
        }
        (Some(arrival), _) => moments(arrival, input.received_at),
    }
}
