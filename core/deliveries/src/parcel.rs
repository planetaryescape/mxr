use crate::arrival::{moments, Moments};
use crate::data::normalize_carrier;
use crate::{DeliveryStatus, DetectInput, ValidatedTracking};
use mail_parcels::{assess_parcel, Assessment, Email, Stage};

const COURIER_LENGTH: usize = 8;
const SURE_LENGTH: usize = 16;

pub(crate) fn assess(input: &DetectInput) -> Assessment {
    let body = [input.body_text];
    assess_parcel(&Email {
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

pub(crate) fn order(assessment: &Assessment) -> Option<String> {
    let short = |number: &String| number.len() < COURIER_LENGTH;
    assessment
        .order
        .clone()
        .or_else(|| assessment.tracking.clone().filter(short))
}

pub(crate) fn tracking(
    assessment: &Assessment,
    checked: Vec<ValidatedTracking>,
) -> Vec<ValidatedTracking> {
    let mut out: Vec<ValidatedTracking> = Vec::new();
    let carrier_code = assessment
        .courier
        .map(normalize_carrier)
        .unwrap_or_default();

    for number in &assessment.tracking_numbers {
        if number.len() < COURIER_LENGTH {
            continue;
        }
        if assessment
            .order
            .as_ref()
            .is_some_and(|ord| ord.eq_ignore_ascii_case(number))
            && assessment.tracking_numbers.len() > 1
        {
            continue;
        }
        if out
            .iter()
            .any(|existing| existing.number.eq_ignore_ascii_case(number))
        {
            continue;
        }
        let known = checked
            .iter()
            .find(|c| c.number.eq_ignore_ascii_case(number))
            .cloned();
        out.push(known.unwrap_or_else(|| ValidatedTracking {
            number: number.clone(),
            carrier: carrier_code.clone(),
            tracking_url: None,
        }));
    }

    if out.is_empty() {
        for candidate in checked {
            let sure = candidate.number.len() >= SURE_LENGTH
                || candidate.number.contains(|c: char| c.is_ascii_alphabetic())
                || (!carrier_code.is_empty() && candidate.carrier == carrier_code);
            let is_order = assessment
                .order
                .as_ref()
                .is_some_and(|ord| ord.eq_ignore_ascii_case(&candidate.number));
            if sure && !is_order {
                out.push(candidate);
                break;
            }
        }
    }

    out
}

pub(crate) fn arrives(assessment: &Assessment, input: &DetectInput) -> Moments {
    match (&assessment.arrival, assessment.stage) {
        (None, _) | (_, Stage::Collect | Stage::Delivered | Stage::Back | Stage::Cancelled) => {
            (None, None)
        }
        (Some(arrival), _) => moments(arrival, input.received_at),
    }
}
