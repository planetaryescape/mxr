//! Item fields are projections of stored tags, never another detector.
use crate::dates::FoundDate;
use crate::detect::{Detection, Origin};
use crate::money::Amount;
use crate::provenance::{FieldProvenance, FieldSource, FieldSources};
use crate::TodoKind;
use mxr_core::asks::*;
use mxr_core::Envelope;

pub fn detections(answer: &AskAssessment, envelope: &Envelope) -> Vec<(usize, Detection)> {
    if answer.pending_body {
        return Vec::new();
    }
    let bills = answer
        .units
        .iter()
        .filter(|unit| {
            unit.answer == AskAnswer::AsksYou
                && unit
                    .tags
                    .as_ref()
                    .is_some_and(|tags| tags.action == ActionKind::Pay)
        })
        .count();
    answer
        .units
        .iter()
        .enumerate()
        .filter_map(|(index, unit)| {
            if !matches!(unit.answer, AskAnswer::AsksYou | AskAnswer::YouPromised) {
                return None;
            }
            let tags = unit.tags.as_ref()?;
            let quote = answer.quote(unit).or_else(|| {
                (answer.facts.zones.get(unit.zone)?.kind == ZoneKind::Calendar).then_some("")
            })?;
            let promised = unit.answer == AskAnswer::YouPromised;
            let kind = if promised {
                TodoKind::Promise
            } else {
                match tags.action {
                    ActionKind::Pay => TodoKind::Bill,
                    ActionKind::FixPayment => TodoKind::PaymentFailed,
                    ActionKind::Sign => TodoKind::Sign,
                    ActionKind::Verify => TodoKind::Verify,
                    ActionKind::RenewOrCancel => TodoKind::Renewal,
                    ActionKind::Attend => TodoKind::Rsvp,
                    ActionKind::Reply if is_rsvp(answer, unit) => TodoKind::Rsvp,
                    _ => TodoKind::Other,
                }
            };
            let verb = match tags.action {
                ActionKind::Pay => "pay",
                ActionKind::FixPayment => "fix",
                ActionKind::Sign => "sign",
                ActionKind::Verify => "verify",
                ActionKind::Reply => "reply",
                ActionKind::Send => "send",
                ActionKind::Provide => "provide",
                ActionKind::Upload => "upload",
                ActionKind::Book => "book",
                ActionKind::Attend => "attend",
                ActionKind::RenewOrCancel => "renew",
                ActionKind::Register => "register",
                ActionKind::Contact => "contact",
                ActionKind::Other => "review",
            };
            let counterparty = if promised {
                mxr_core::first_non_owned_recipient(&envelope.to, &envelope.cc, |email| {
                    answer
                        .facts
                        .owner_addresses
                        .iter()
                        .any(|own| own.eq_ignore_ascii_case(email))
                })
            } else {
                Some(&envelope.from)
            }?;
            let person = crate::detect::counterparty(counterparty.name.as_deref(), None)
                .unwrap_or_else(|| counterparty.email.clone());
            let amount = tags
                .amount
                .and_then(|i| answer.facts.amounts.get(i))
                .map(|a| Amount {
                    minor: a.minor,
                    currency: a.currency.clone(),
                    text: answer.facts.zones[a.zone].text[a.span.start..a.span.end].to_string(),
                    checked: true,
                });
            let due = tags
                .due
                .and_then(|i| answer.facts.dates.get(i))
                .map(|d| FoundDate {
                    at: d.at,
                    words: answer.facts.zones[d.zone].text[d.span.start..d.span.end].to_string(),
                    checked: d.checked,
                });
            let mut fields = FieldSources::default();
            let unit_source = if answer.facts.zones[unit.zone].kind == ZoneKind::Attachment {
                FieldSource::Attachment
            } else {
                FieldSource::Rule
            };
            for key in ["kind", "title", "quote"] {
                fields.set(key, FieldProvenance::with_evidence(unit_source, quote));
            }
            fields.set(
                "requester",
                FieldProvenance::with_evidence(
                    FieldSource::Rule,
                    if promised {
                        format!("you promised {person}")
                    } else {
                        format!("{person} asked")
                    },
                ),
            );
            fields.set(
                "asks_fingerprint",
                FieldProvenance::with_evidence(FieldSource::Rule, &answer.input_fingerprint),
            );
            fields.set(
                "asks_provenance",
                FieldProvenance::with_evidence(
                    FieldSource::Rule,
                    unit_provenance(answer, index, unit),
                ),
            );
            fields.set(
                "counterparty",
                FieldProvenance::with_evidence(FieldSource::Rule, &counterparty.email),
            );
            if let Some(a) = &amount {
                let amount_source = tags
                    .amount
                    .and_then(|i| answer.facts.amounts.get(i))
                    .map_or(FieldSource::Rule, |a| {
                        if answer.html.as_ref().is_some_and(|html| html.zone == a.zone) {
                            FieldSource::Schema
                        } else if answer
                            .facts
                            .zones
                            .get(a.zone)
                            .is_some_and(|z| z.kind == ZoneKind::Attachment)
                        {
                            FieldSource::Attachment
                        } else {
                            FieldSource::Rule
                        }
                    });
                fields.set(
                    "amount",
                    FieldProvenance::with_evidence(amount_source, &a.text),
                );
            }
            if let Some(d) = &due {
                let checked = d.checked;
                let due_source = tags.due.and_then(|i| answer.facts.dates.get(i)).map_or(
                    FieldSource::Rule,
                    |d| {
                        if answer.html.as_ref().is_some_and(|html| html.zone == d.zone) {
                            FieldSource::Schema
                        } else if answer
                            .facts
                            .zones
                            .get(d.zone)
                            .is_some_and(|z| z.kind == ZoneKind::Attachment)
                        {
                            FieldSource::Attachment
                        } else {
                            FieldSource::Rule
                        }
                    },
                );
                let mut provenance = FieldProvenance::with_evidence(due_source, &d.words);
                provenance.checked = checked;
                fields.set("due_at", provenance);
            }
            let object = tags
                .reference
                .and_then(|i| answer.facts.references.get(i))
                .filter(|r| {
                    r.kind != "reference"
                        || matches!(tags.action, ActionKind::Pay | ActionKind::FixPayment)
                })
                .map_or_else(
                    || quote.to_lowercase(),
                    |r| format!("{}:{}", r.kind, r.value.to_lowercase()),
                );
            let action_identity = if matches!(tags.action, ActionKind::Pay | ActionKind::FixPayment)
            {
                format!(
                    "payment|{}",
                    amount.as_ref().map_or("unknown", |a| a.currency.as_str())
                )
            } else {
                format!("{:?}", tags.action)
            };
            let object_key = format!(
                "{}|{action_identity}|{object}",
                counterparty.email.to_lowercase()
            );
            if answer.facts.zones[unit.zone].kind == ZoneKind::Calendar {
                let calendar = answer.calendar.as_ref()?;
                let organizer = calendar
                    .organizer
                    .as_ref()
                    .map(|p| p.name.as_deref().unwrap_or(&p.email));
                let mut detection = crate::detect::from_invite(
                    calendar.summary.as_deref(),
                    organizer,
                    &envelope.from.email,
                    calendar
                        .starts_at
                        .as_deref()
                        .and_then(crate::pass::parse_ics_time),
                );
                detection.object_key = format!(
                    "{}|calendar|{}|{}",
                    envelope.from.email.to_lowercase(),
                    calendar.uid.clone().unwrap_or_else(|| envelope.id.as_str()),
                    calendar.recurrence_id.as_deref().unwrap_or_default()
                );
                if !quote.is_empty() {
                    detection.reason = quote.to_string();
                }
                for key in ["quote", "requester", "asks_fingerprint", "asks_provenance"] {
                    if let Some(value) = fields.0.get(key) {
                        if key == "quote" && quote.is_empty() {
                            continue;
                        }
                        let mut value = value.clone();
                        value.source = FieldSource::Ics;
                        detection.fields.set(key, value);
                    }
                }
                return Some((index, detection));
            }
            let html = answer
                .html
                .as_ref()
                .and_then(|html| answer.facts.zones.get(html.zone))
                .map(|zone| zone.text.as_str());
            let link = crate::action_link::pick_link(
                if kind == TodoKind::Bill && bills > 1 {
                    None
                } else {
                    html
                },
                if kind == TodoKind::Bill && bills > 1 {
                    quote
                } else {
                    &answer.facts.zones[unit.zone].text
                },
                kind,
            );
            let attachment_evidence_zone = [
                (answer.facts.zones[unit.zone].kind == ZoneKind::Attachment).then_some(unit.zone),
                tags.amount
                    .and_then(|i| answer.facts.amounts.get(i))
                    .map(|a| a.zone)
                    .filter(|&z| answer.facts.zones[z].kind == ZoneKind::Attachment),
                tags.due
                    .and_then(|i| answer.facts.dates.get(i))
                    .map(|d| d.zone)
                    .filter(|&z| answer.facts.zones[z].kind == ZoneKind::Attachment),
                tags.reference
                    .and_then(|i| answer.facts.references.get(i))
                    .map(|r| r.zone)
                    .filter(|&z| answer.facts.zones[z].kind == ZoneKind::Attachment),
            ]
            .into_iter()
            .flatten()
            .next();

            let payment_details = if kind == TodoKind::Bill {
                let authored_details = super::payment_details::extract_payment_details(quote)
                    .or_else(|| {
                        (bills == 1 && answer.facts.zones[unit.zone].kind == ZoneKind::Authored)
                            .then(|| {
                                super::payment_details::extract_payment_details(
                                    &answer.facts.zones[unit.zone].text,
                                )
                            })
                            .flatten()
                    })
                    .map(|details| (FieldSource::Rule, None, details));
                authored_details.or_else(|| {
                    let ordered_zones = attachment_evidence_zone.into_iter().chain(
                        answer
                            .attachments
                            .iter()
                            .map(|att| att.zone)
                            .filter(|&z| Some(z) != attachment_evidence_zone),
                    );
                    ordered_zones.into_iter().find_map(|zone| {
                        if bills > 1 && Some(zone) != attachment_evidence_zone {
                            return None;
                        }
                        let text = answer.facts.zones.get(zone)?.text.as_str();
                        let details = super::payment_details::extract_payment_details(text)?;
                        Some((FieldSource::Attachment, Some(zone), details))
                    })
                })
            } else {
                None
            };

            let attachment_zone = attachment_evidence_zone
                .or_else(|| payment_details.as_ref().and_then(|(_, zone, _)| *zone));
            if let Some(zone) = attachment_zone {
                if let Some(att) = answer.attachments.iter().find(|att| att.zone == zone) {
                    fields.set(
                        "attachment",
                        FieldProvenance::with_evidence(FieldSource::Attachment, &att.filename),
                    );
                }
            }

            if let Some((source, _, details)) = &payment_details {
                fields.set(
                    "payment_details",
                    FieldProvenance::with_evidence(*source, details),
                );
            }

            let doc_type = if kind == TodoKind::Bill {
                let bank_evidence = crate::detect::bank_transfer_evidence(link.is_some(), quote)
                    .map(|evidence| (FieldSource::Rule, evidence.to_string()))
                    .or_else(|| {
                        let (source, _, details) = payment_details.as_ref()?;
                        (!link.is_some()).then(|| (*source, details.clone()))
                    })
                    .or_else(|| {
                        let zone = attachment_zone?;
                        let text = answer.facts.zones.get(zone)?.text.as_str();
                        crate::detect::bank_transfer_evidence(link.is_some(), text)
                            .map(|evidence| (FieldSource::Attachment, evidence.to_string()))
                    });
                bank_evidence.map(|(source, evidence)| {
                    fields.set(
                        "payment_method",
                        FieldProvenance::with_evidence(source, evidence),
                    );
                    "bill_bank".to_string()
                })
            } else {
                None
            };
            Some((
                index,
                Detection {
                    kind,
                    verb: verb.into(),
                    doc_type,
                    title: if kind == TodoKind::Rsvp {
                        format!(
                            "RSVP to {}",
                            crate::text::clip(&crate::text::strip_urls(&envelope.subject), 100)
                        )
                    } else {
                        super::titles::title(
                            if promised {
                                ActionKind::Other
                            } else {
                                tags.action
                            },
                            quote,
                            &envelope.subject,
                            &person,
                        )
                    },
                    object_key,
                    counterparty: Some(person),
                    sender_domain: crate::action_link::email_domain(&counterparty.email),
                    amount,
                    due,
                    event_start: None,
                    link,
                    origin: Origin::Rule,
                    reason: quote.to_string(),
                    fields,
                },
            ))
        })
        .collect()
}

/// The retained RSVP product category asks for a response, not an attendance promise.
pub fn is_rsvp(answer: &AskAssessment, unit: &AskUnit) -> bool {
    unit.tags
        .as_ref()
        .is_some_and(|t| t.action == ActionKind::Reply)
        && (answer.facts.zones[unit.zone].kind == ZoneKind::Calendar
            || unit.votes.iter().any(|v| v.rule == "authored_rsvp"))
}

pub fn unit_provenance(answer: &AskAssessment, index: usize, unit: &AskUnit) -> String {
    format!(
        "{}:{}:unit:{index}:zone:{}:{}..{}",
        answer.policy_version, answer.message_id, unit.zone, unit.span.start, unit.span.end
    )
}

/// Only current authored/subject text can turn remediation into an alert.
pub fn has_payment_failure_notice(answer: &mxr_core::asks::AskAssessment) -> bool {
    answer
        .facts
        .zones
        .iter()
        .filter(|z| {
            matches!(
                z.kind,
                mxr_core::asks::ZoneKind::Subject | mxr_core::asks::ZoneKind::Authored
            )
        })
        .any(|z| has_failure_status(&z.text))
}

/// For an already identified payment-remediation request, distinguish a
/// reported failure from an ordinary request to change payment details.
pub fn has_failure_status(text: &str) -> bool {
    static STATUS: once_cell::sync::Lazy<regex::Regex> = once_cell::sync::Lazy::new(|| {
        crate::bounded_regex(
            r"(?i)\b(failed|declined|unsuccessful|expired|unpaid|returned|bounced|cancelled|unable|couldn['’]?t|could not|problem|trouble|didn['’]?t go through)\b",
        )
    });
    STATUS.is_match(text)
}
