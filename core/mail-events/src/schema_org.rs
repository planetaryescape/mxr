use crate::{EventKind, EventStage};
use regex::{Regex, RegexBuilder};
use serde_json::Value;
use std::sync::LazyLock;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaEvent {
    pub schema_type: String,
    pub kind: EventKind,
    pub stage: EventStage,
    pub title: Option<String>,
    pub starts_at_text: Option<String>,
    pub ends_at_text: Option<String>,
    pub location: Option<String>,
    pub organizer: Option<String>,
    pub confirmation_ref: Option<String>,
    pub url: Option<String>,
}

static LD_JSON: LazyLock<Regex> = LazyLock::new(|| {
    RegexBuilder::new(
        r#"(?is)<script[^>]+type\s*=\s*["']application/ld\+json["'][^>]*>(.*?)</script>"#,
    )
    .dfa_size_limit(32 * 1024)
    .build()
    .unwrap_or_else(|_| unreachable!())
});

pub fn extract_schema_events(html: &str) -> Vec<SchemaEvent> {
    let mut out = Vec::new();
    for cap in LD_JSON.captures_iter(html) {
        let Some(raw) = cap.get(1) else {
            continue;
        };
        let Ok(value) = serde_json::from_str::<Value>(raw.as_str().trim()) else {
            continue;
        };
        collect(&value, &mut out);
    }
    out
}

fn collect(value: &Value, out: &mut Vec<SchemaEvent>) {
    match value {
        Value::Object(map) => {
            if let Some(ev) = type_name(value).and_then(|name| parse_entity(&name, value)) {
                out.push(ev);
                return;
            }
            for child in map.values() {
                collect(child, out);
            }
        }
        Value::Array(items) => {
            for child in items {
                collect(child, out);
            }
        }
        _ => {}
    }
}

fn type_name(entity: &Value) -> Option<String> {
    let suffix = |s: &str| s.rsplit('/').next().unwrap_or(s).to_string();
    match entity.get("@type")? {
        Value::String(s) => Some(suffix(s)),
        Value::Array(items) => items.iter().filter_map(Value::as_str).next().map(suffix),
        _ => None,
    }
}

fn enum_suffix(entity: &Value, key: &str) -> Option<String> {
    let raw = match entity.get(key)? {
        Value::String(s) => s.clone(),
        Value::Object(obj) => obj
            .get("@id")
            .or_else(|| obj.get("name"))
            .and_then(Value::as_str)?
            .to_string(),
        _ => return None,
    };
    Some(raw.rsplit('/').next().unwrap_or(&raw).to_string())
}

fn str_field(entity: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| match entity.get(*key)? {
        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    })
}

fn name_field(entity: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| match entity.get(*key)? {
        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Value::Object(obj) => obj
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(str::to_string),
        _ => None,
    })
}

fn location_name(node: &Value) -> Option<String> {
    match node {
        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Value::Object(_) => str_field(node, &["name"]).or_else(|| {
            node.get("address").and_then(|addr| match addr {
                Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
                Value::Object(_) => str_field(addr, &["streetAddress", "addressLocality"]),
                _ => None,
            })
        }),
        _ => None,
    }
}

fn parse_entity(name: &str, entity: &Value) -> Option<SchemaEvent> {
    if name.ends_with("Reservation") {
        let status = enum_suffix(entity, "reservationStatus");
        let stage = match status.as_deref() {
            Some("ReservationCancelled") => EventStage::Cancelled,
            Some("ReservationPending" | "ReservationHold") => EventStage::Proposed,
            _ => EventStage::Confirmed,
        };
        let target = entity.get("reservationFor");
        let kind = if name == "EventReservation" {
            EventKind::TicketOrSocial
        } else {
            EventKind::Reservation
        };
        let confirmation_ref = str_field(entity, &["reservationNumber", "confirmationNumber"]);
        let url = str_field(entity, &["url", "modifyReservationUrl"]);

        let (title, starts, ends, location, organizer) = match name {
            "FlightReservation" => {
                let target = target?;
                let airline = target.get("airline");
                let org = airline
                    .and_then(|a| str_field(a, &["name"]))
                    .or_else(|| name_field(entity, &["provider", "broker"]));
                let from = target
                    .get("departureAirport")
                    .and_then(|a| str_field(a, &["iataCode", "name"]));
                let to = target
                    .get("arrivalAirport")
                    .and_then(|a| str_field(a, &["iataCode", "name"]));
                let num = str_field(target, &["flightNumber"]);
                let title = match (from, to, num) {
                    (Some(f), Some(t), Some(n)) => Some(format!("{f} -> {t} {n}")),
                    (Some(f), Some(t), None) => Some(format!("{f} -> {t}")),
                    (_, _, n) => n,
                };
                (
                    title,
                    str_field(target, &["departureTime"]),
                    str_field(target, &["arrivalTime"]),
                    target.get("departureAirport").and_then(location_name),
                    org,
                )
            }
            "LodgingReservation" => {
                let target = target?;
                (
                    str_field(target, &["name"]),
                    str_field(entity, &["checkinTime", "checkinDate"]),
                    str_field(entity, &["checkoutTime", "checkoutDate"]),
                    location_name(target),
                    str_field(target, &["name"])
                        .or_else(|| name_field(entity, &["provider", "broker"])),
                )
            }
            "EventReservation" => {
                let target = target?;
                (
                    str_field(target, &["name"]),
                    str_field(target, &["startDate"]),
                    str_field(target, &["endDate"]),
                    target.get("location").and_then(location_name),
                    name_field(target, &["organizer"])
                        .or_else(|| name_field(entity, &["provider", "broker"])),
                )
            }
            _ => (
                target.and_then(|t| str_field(t, &["name"])),
                target
                    .and_then(|t| str_field(t, &["startDate", "startTime", "departureTime"]))
                    .or_else(|| str_field(entity, &["startTime", "pickupTime", "checkinTime"])),
                target
                    .and_then(|t| str_field(t, &["endDate", "endTime", "arrivalTime"]))
                    .or_else(|| str_field(entity, &["endTime", "dropoffTime", "checkoutTime"])),
                target.and_then(|t| {
                    t.get("location")
                        .and_then(location_name)
                        .or_else(|| location_name(t))
                }),
                name_field(entity, &["provider", "broker"])
                    .or_else(|| target.and_then(|t| name_field(t, &["provider", "organizer"]))),
            ),
        };

        return Some(SchemaEvent {
            schema_type: name.to_string(),
            kind,
            stage,
            title,
            starts_at_text: starts,
            ends_at_text: ends,
            location,
            organizer,
            confirmation_ref,
            url,
        });
    }

    if name == "Event" || name.ends_with("Event") {
        let starts = str_field(entity, &["startDate"])?;
        let status = enum_suffix(entity, "eventStatus");
        let stage = match status.as_deref() {
            Some("EventCancelled") => EventStage::Cancelled,
            Some("EventRescheduled" | "EventPostponed") => EventStage::Updated,
            _ => EventStage::Confirmed,
        };
        return Some(SchemaEvent {
            schema_type: name.to_string(),
            kind: EventKind::TicketOrSocial,
            stage,
            title: str_field(entity, &["name"]),
            starts_at_text: Some(starts),
            ends_at_text: str_field(entity, &["endDate"]),
            location: entity.get("location").and_then(location_name),
            organizer: name_field(entity, &["organizer"]),
            confirmation_ref: None,
            url: str_field(entity, &["url"]),
        });
    }

    None
}
