#![cfg_attr(
    test,
    expect(
        clippy::panic,
        reason = "unit tests panic with fixture names when calendar parsing fails"
    )
)]

pub mod arrival;
#[cfg(feature = "receiver-arc")]
pub mod receiver_arc;
#[cfg(feature = "recent-message")]
pub mod recent_message;
pub mod subject;

use chrono::{DateTime, Utc};
use icalendar::parser::{
    read_calendar, unfold, Component as ParsedCalendarComponent, Property as ParsedCalendarProperty,
};
use mail_parser::{Message, MessageParser};
use mxr_core::types::{
    Address, CalendarAttendee, CalendarMetadata, CalendarPerson, MessageMetadata, TextPlainFormat,
    UnsubscribeMethod,
};
use regex::Regex;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::sync::OnceLock;
use url::{Host, Url};

#[derive(Debug, Clone)]
pub struct ParsedHeaders {
    pub from: Option<Address>,
    pub to: Vec<Address>,
    pub cc: Vec<Address>,
    pub bcc: Vec<Address>,
    pub subject: String,
    pub date: DateTime<Utc>,
    pub message_id_header: Option<String>,
    pub in_reply_to: Option<String>,
    pub references: Vec<String>,
    pub unsubscribe: UnsubscribeMethod,
    pub metadata: MessageMetadata,
}

#[derive(Debug, thiserror::Error)]
pub enum ParseError {
    #[error("failed to parse RFC 5322 headers")]
    InvalidMessage,
}

/// Serialize `(name, value)` header pairs into an RFC 5322 header block.
///
/// This is the serialization *choke point*, so it is where we neutralize
/// header injection: a header VALUE that embeds a CR/LF (whether from a hostile
/// sender whose value a provider cloned verbatim, or any other source) would
/// otherwise `format!` straight into a new column-0 line — forging an arbitrary
/// header (`Delivered-To:`, `Bcc:`, anything). Provider APIs return already
/// *unfolded* values, so a legitimate value contains no CR/LF; any embedded
/// CR/LF here is anomalous and is collapsed to a single space. A pair whose
/// NAME is not a valid RFC 5322 field name is dropped entirely (see
/// `is_valid_header_name`). This is general hardening — every consumer of the
/// produced block (the `mail_parser` display path, all provider parse callers,
/// `delivered_to_addresses`) benefits.
pub fn raw_headers_from_pairs(headers: &[(String, String)]) -> String {
    headers
        .iter()
        .filter(|(name, _)| is_valid_header_name(name))
        .map(|(name, value)| format!("{name}: {}\r\n", sanitize_header_value(value)))
        .collect()
}

/// Collapse any CR/LF in a header value to a single space so it can never
/// introduce a new header line or a fake folded continuation. `\r\n` becomes
/// one space; bare `\r` / `\n` each become one space. (Safe because it can
/// never introduce a `:` and thus can't synthesize a header field.)
fn sanitize_header_value(value: &str) -> String {
    value.replace("\r\n", " ").replace(['\r', '\n'], " ")
}

/// A valid RFC 5322 field name: non-empty and every byte a printable ASCII
/// char (0x21–0x7E) other than `:`, which excludes leading/trailing/embedded
/// whitespace, CR/LF, and the field separator.
///
/// We REJECT an invalid name (the caller drops the whole pair) rather than
/// rewrite it: *stripping* CR/LF or `:` from a name could SYNTHESIZE a valid
/// header — `":Delivered-To"` → `"Delivered-To"`, `"\r\nDelivered-To"` →
/// `"Delivered-To"` — which is itself a fresh injection vector.
fn is_valid_header_name(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| matches!(b, 0x21..=0x7E) && b != b':')
}

pub fn parse_headers_from_pairs(
    headers: &[(String, String)],
    fallback_date: Option<DateTime<Utc>>,
) -> Result<ParsedHeaders, ParseError> {
    parse_headers_from_raw(&raw_headers_from_pairs(headers), fallback_date)
}

pub fn parse_headers_from_raw(
    raw_headers: &str,
    fallback_date: Option<DateTime<Utc>>,
) -> Result<ParsedHeaders, ParseError> {
    let mut raw_message = normalize_header_block(raw_headers);
    raw_message.push_str("\r\n");
    let parsed = MessageParser::default()
        .parse(raw_message.as_bytes())
        .ok_or(ParseError::InvalidMessage)?;
    Ok(extract_parsed_headers(
        &parsed,
        Some(normalize_header_block(raw_headers)),
        fallback_date,
    ))
}

pub fn parse_address_list(raw: &str) -> Vec<Address> {
    if raw.trim().is_empty() {
        return Vec::new();
    }

    parse_headers_from_pairs(&[("To".to_string(), raw.to_string())], Some(Utc::now()))
        .map(|parsed| parsed.to)
        .unwrap_or_default()
}

pub fn all_from_addresses(raw_headers: &str) -> Vec<Address> {
    let mut raw_message = normalize_header_block(raw_headers);
    raw_message.push_str("\r\n");
    let Some(parsed) = MessageParser::default().parse(raw_message.as_bytes()) else {
        return Vec::new();
    };
    parsed
        .headers()
        .all_from()
        .flat_map(extract_addrs)
        .collect()
}

pub fn parse_message_metadata_from_raw(raw_message: &[u8]) -> Result<MessageMetadata, ParseError> {
    let parsed = MessageParser::default()
        .parse(raw_message)
        .ok_or(ParseError::InvalidMessage)?;
    let raw_headers = extract_raw_header_block(raw_message);
    Ok(extract_metadata(&parsed, raw_headers))
}

pub fn is_safe_unsubscribe_url(raw: &str, require_https: bool) -> bool {
    let Ok(parsed) = Url::parse(raw) else {
        return false;
    };
    let scheme_ok = if require_https {
        parsed.scheme() == "https"
    } else {
        matches!(parsed.scheme(), "https" | "http")
    };
    if !scheme_ok {
        return false;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    match parsed.host() {
        Some(Host::Ipv4(v4)) => is_public_ipv4(v4),
        Some(Host::Ipv6(v6)) => is_public_ipv6(v6),
        Some(Host::Domain(domain)) => is_public_domain(domain),
        None => false,
    }
}

fn is_public_ipv4(v4: Ipv4Addr) -> bool {
    let o = v4.octets();
    !(v4.is_loopback()
        || v4.is_private()
        || v4.is_link_local()
        || v4.is_broadcast()
        || v4.is_unspecified()
        || v4.is_multicast()
        || v4.is_documentation()
        || o[0] == 0
        || (o[0] == 100 && (o[1] & 0xC0) == 64)
        || (o[0] == 192 && o[1] == 0 && o[2] == 0)
        || (o[0] == 198 && (o[1] == 18 || o[1] == 19))
        || o[0] >= 240)
}

fn ipv4_from_segments(hi: u16, lo: u16) -> Ipv4Addr {
    Ipv4Addr::new(
        (hi >> 8) as u8,
        (hi & 0xFF) as u8,
        (lo >> 8) as u8,
        (lo & 0xFF) as u8,
    )
}

fn is_public_ipv6(v6: Ipv6Addr) -> bool {
    if v6.is_loopback() || v6.is_unspecified() || v6.is_multicast() {
        return false;
    }
    if let Some(mapped) = v6.to_ipv4_mapped() {
        return is_public_ipv4(mapped);
    }
    let s = v6.segments();
    if (s[0] & 0xFE00) == 0xFC00
        || (s[0] & 0xFFC0) == 0xFE80
        || (s[0] & 0xFFC0) == 0xFEC0
        || (s[0] == 0x2001 && s[1] == 0x0DB8)
    {
        return false;
    }
    if s[0..6] == [0, 0, 0, 0, 0, 0] {
        return is_public_ipv4(ipv4_from_segments(s[6], s[7]));
    }
    if s[0..4] == [0, 0, 0, 0] && s[4] == 0xFFFF && s[5] == 0 {
        return is_public_ipv4(ipv4_from_segments(s[6], s[7]));
    }
    if s[0] == 0x0064 && s[1] == 0xFF9B {
        if s[2] == 0x0001 {
            return false;
        }
        if s[2..6] == [0, 0, 0, 0] {
            return is_public_ipv4(ipv4_from_segments(s[6], s[7]));
        }
    }
    if s[0] == 0x2002 {
        return is_public_ipv4(ipv4_from_segments(s[1], s[2]));
    }
    if s[0] == 0x2001 && s[1] == 0x0000 {
        return is_public_ipv4(ipv4_from_segments(s[2], s[3]))
            && is_public_ipv4(ipv4_from_segments(!s[6], !s[7]));
    }
    true
}

fn is_public_domain(domain: &str) -> bool {
    let trimmed = domain.trim_end_matches('.');
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower == "localhost"
        || lower.ends_with(".localhost")
        || lower.ends_with(".local")
        || lower.ends_with(".internal")
    {
        return false;
    }
    if let Ok(v4) = lower.parse::<Ipv4Addr>() {
        return is_public_ipv4(v4);
    }
    let unbracketed = lower.trim_start_matches('[').trim_end_matches(']');
    if let Ok(v6) = unbracketed.parse::<Ipv6Addr>() {
        return is_public_ipv6(v6);
    }
    lower.contains('.')
}

pub fn body_unsubscribe_from_html(html: &str) -> Option<UnsubscribeMethod> {
    static HREF_RE: OnceLock<Regex> = OnceLock::new();
    let re = HREF_RE.get_or_init(|| {
        regex::RegexBuilder::new(
            r#"(?is)href\s*=\s*["']([^"']*(unsubscribe|opt-out|preferences)[^"']*)["']"#,
        )
        .dfa_size_limit(16 * 1024)
        .build()
        .expect("body unsubscribe regex should compile")
    });
    re.captures_iter(html).find_map(|caps| {
        let url = html_unescape(caps.get(1)?.as_str());
        is_safe_unsubscribe_url(&url, false).then_some(UnsubscribeMethod::BodyLink { url })
    })
}

pub fn decode_format_flowed(text: &str, delsp: bool) -> String {
    let mut out = String::new();
    let mut current = String::new();
    let mut current_quote_depth: Option<usize> = None;

    for line in text.lines() {
        let quote_depth = line.bytes().take_while(|&b| b == b'>').count();
        if quote_depth == 0 && line == "-- " {
            flush_flowed_paragraph(&mut out, &mut current, &mut current_quote_depth);
            out.push_str("-- \n");
            continue;
        }

        let rest = &line[quote_depth..];
        let content = rest.strip_prefix(' ').unwrap_or(rest);

        if current_quote_depth.is_some_and(|depth| depth != quote_depth) {
            flush_flowed_paragraph(&mut out, &mut current, &mut current_quote_depth);
        }

        if content.is_empty() {
            flush_flowed_paragraph(&mut out, &mut current, &mut current_quote_depth);
            for _ in 0..quote_depth {
                out.push('>');
            }
            out.push('\n');
            continue;
        }

        if quote_depth > 0 && content == "-- " {
            flush_flowed_paragraph(&mut out, &mut current, &mut current_quote_depth);
            for _ in 0..quote_depth {
                out.push('>');
            }
            out.push_str(" -- \n");
            continue;
        }

        if current_quote_depth.is_none() {
            current_quote_depth = Some(quote_depth);
        }

        if let Some(stripped) = content.strip_suffix(' ') {
            if delsp {
                current.push_str(stripped);
            } else {
                current.push_str(content);
            }
        } else {
            current.push_str(content);
            flush_flowed_paragraph(&mut out, &mut current, &mut current_quote_depth);
        }
    }

    flush_flowed_paragraph(&mut out, &mut current, &mut current_quote_depth);
    out.trim_end().to_string()
}

pub fn calendar_metadata_from_text(calendar_text: &str) -> Option<CalendarMetadata> {
    parse_calendar_metadata_from_text(calendar_text)
        .or_else(|| legacy_calendar_metadata_from_text(calendar_text))
}

pub fn calendar_metadata_from_bytes(bytes: &[u8]) -> Option<CalendarMetadata> {
    let text = mxr_core::calendar_time::decode_ics_bytes(bytes)?;
    calendar_metadata_from_text(&text)
}

/// Strict viewer-attendee match used by the send path. Errors when no
/// attendee matches an account address, or when multiple match (ambiguous
/// account aliases — send path refuses to guess).
pub fn matching_attendee_strict<'a>(
    calendar: &'a CalendarMetadata,
    account_emails: &[String],
) -> Result<&'a CalendarAttendee, MatchingAttendeeError> {
    let matches = calendar
        .attendees
        .iter()
        .filter(|attendee| {
            account_emails
                .iter()
                .any(|email| attendee.email.eq_ignore_ascii_case(email))
        })
        .collect::<Vec<_>>();
    match matches.as_slice() {
        [attendee] => Ok(*attendee),
        [] => Err(MatchingAttendeeError::NoMatch),
        _ => Err(MatchingAttendeeError::Ambiguous),
    }
}

/// Lenient viewer-attendee match used by read-path body views (`viewer_partstat`
/// derivation). Returns `None` instead of erroring on multi-match so the UI
/// renders the three action buttons rather than failing to load. Only the
/// strict send path errors on ambiguity.
pub fn matching_attendee_lenient<'a>(
    calendar: &'a CalendarMetadata,
    account_emails: &[String],
) -> Option<&'a CalendarAttendee> {
    let mut iter = calendar.attendees.iter().filter(|attendee| {
        account_emails
            .iter()
            .any(|email| attendee.email.eq_ignore_ascii_case(email))
    });
    let first = iter.next()?;
    if iter.next().is_some() {
        return None;
    }
    Some(first)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchingAttendeeError {
    NoMatch,
    Ambiguous,
}

impl std::fmt::Display for MatchingAttendeeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoMatch => write!(f, "No account address is an attendee on this invite"),
            Self::Ambiguous => write!(
                f,
                "Calendar invite has multiple attendees matching account addresses"
            ),
        }
    }
}

impl std::error::Error for MatchingAttendeeError {}

fn parse_calendar_metadata_from_text(calendar_text: &str) -> Option<CalendarMetadata> {
    let unfolded = unfold(calendar_text);
    let calendar = read_calendar(&unfolded).ok()?;
    let method = property_value(&calendar.properties, "METHOD").map(str::to_string);
    let vtimezones = collect_vtimezone_offsets(&calendar.components);
    let events: Vec<&ParsedCalendarComponent<'_>> = calendar
        .components
        .iter()
        .filter(|component| component.name.as_str().eq_ignore_ascii_case("VEVENT"))
        .collect();
    let event = select_primary_vevent(&events)?;
    calendar_metadata_from_vevent(
        event,
        method,
        events.len(),
        &vtimezones,
        Some(calendar_text.to_string()),
    )
}

pub fn parse_ics_vevents(calendar_text: &str) -> Vec<CalendarMetadata> {
    let unfolded = unfold(calendar_text);
    let Ok(calendar) = read_calendar(&unfolded) else {
        return Vec::new();
    };
    let method = property_value(&calendar.properties, "METHOD").map(str::to_string);
    let vtimezones = collect_vtimezone_offsets(&calendar.components);
    let events: Vec<&ParsedCalendarComponent<'_>> = calendar
        .components
        .iter()
        .filter(|component| component.name.as_str().eq_ignore_ascii_case("VEVENT"))
        .collect();
    events
        .iter()
        .filter_map(|event| {
            calendar_metadata_from_vevent(event, method.clone(), events.len(), &vtimezones, None)
        })
        .collect()
}

fn calendar_metadata_from_vevent(
    event: &ParsedCalendarComponent<'_>,
    method: Option<String>,
    total_events: usize,
    vtimezones: &std::collections::HashMap<String, chrono::FixedOffset>,
    raw_ics: Option<String>,
) -> Option<CalendarMetadata> {
    let summary = component_property_value(event, "SUMMARY").map(str::to_string);
    let uid = component_property_value(event, "UID").map(str::to_string);
    let sequence = component_property_value(event, "SEQUENCE").and_then(|value| value.parse().ok());
    let organizer = component_property(event, "ORGANIZER").map(calendar_person_from_property);
    let attendees = event
        .properties
        .iter()
        .filter(|property| property.name.as_str().eq_ignore_ascii_case("ATTENDEE"))
        .map(calendar_attendee_from_property)
        .collect::<Vec<_>>();
    let rsvp_requested = attendees.iter().any(|attendee| attendee.rsvp == Some(true));
    let mut warnings = Vec::new();

    if total_events > 1 {
        warnings.push(format!(
            "calendar payload contains {} VEVENT components",
            total_events
        ));
    }
    if uid.is_none() {
        warnings.push("calendar invite is missing UID".to_string());
    }
    if organizer.is_none() {
        warnings.push("calendar invite is missing organizer".to_string());
    }
    if attendees.is_empty() {
        warnings.push("calendar invite has no attendees".to_string());
    }

    let dtstart_prop = component_property(event, "DTSTART");
    let dtend_prop = component_property(event, "DTEND");
    let starts_at = dtstart_prop.map(|p| p.val.as_str().to_string());
    let ends_at = dtend_prop.map(|p| p.val.as_str().to_string());
    let start_tzid = dtstart_prop
        .and_then(|p| property_param(p, "TZID"))
        .map(|s| s.trim_matches('"').to_string());
    let end_tzid = dtend_prop
        .and_then(|p| property_param(p, "TZID"))
        .map(|s| s.trim_matches('"').to_string())
        .or_else(|| start_tzid.clone());
    let start_is_date = dtstart_prop
        .and_then(|p| property_param(p, "VALUE"))
        .is_some_and(|v| v.eq_ignore_ascii_case("DATE"));

    let start_parsed = starts_at.as_deref().and_then(|raw| {
        let fallback = start_tzid
            .as_deref()
            .and_then(|tz| vtimezones.get(&tz.to_ascii_lowercase()).copied());
        mxr_core::calendar_time::parse_ics_datetime(raw, start_tzid.as_deref(), fallback)
    });
    let starts_at_utc = start_parsed.map(|(at, _)| at);
    let all_day = start_is_date || start_parsed.is_some_and(|(_, is_day)| is_day);

    let ends_at_utc = ends_at
        .as_deref()
        .and_then(|raw| {
            let fallback = end_tzid
                .as_deref()
                .and_then(|tz| vtimezones.get(&tz.to_ascii_lowercase()).copied());
            mxr_core::calendar_time::parse_ics_datetime(raw, end_tzid.as_deref(), fallback)
                .map(|(at, _)| at)
        })
        .or_else(|| {
            let start = starts_at_utc?;
            if let Some(dur_raw) = component_property_value(event, "DURATION") {
                let fallback = start_tzid
                    .as_deref()
                    .and_then(|tz| vtimezones.get(&tz.to_ascii_lowercase()).copied());
                return mxr_core::calendar_time::add_ics_duration(
                    starts_at.as_deref().unwrap_or(""),
                    start,
                    start_tzid.as_deref(),
                    fallback,
                    dur_raw,
                );
            }
            if all_day {
                return start.checked_add_signed(chrono::Duration::days(1));
            }
            None
        });

    if method.is_some()
        || summary.is_some()
        || uid.is_some()
        || organizer.is_some()
        || !attendees.is_empty()
        || starts_at.is_some()
    {
        Some(CalendarMetadata {
            method,
            summary,
            component_kind: Some(event.name.as_str().to_string()),
            uid,
            sequence,
            recurrence_id: component_property_value(event, "RECURRENCE-ID").map(str::to_string),
            dtstamp: component_property_value(event, "DTSTAMP").map(str::to_string),
            starts_at,
            ends_at,
            starts_at_utc,
            ends_at_utc,
            tzid: start_tzid,
            all_day,
            description: component_property_value(event, "DESCRIPTION").map(str::to_string),
            location: component_property_value(event, "LOCATION").map(str::to_string),
            status: component_property_value(event, "STATUS").map(str::to_string),
            rrule: component_property_value(event, "RRULE").map(str::to_string),
            organizer,
            attendees,
            rsvp_requested,
            raw_ics,
            warnings,
            viewer_partstat: None,
            viewer_attendee_email: None,
            is_update: false,
        })
    } else {
        None
    }
}

fn select_primary_vevent<'a>(
    events: &[&'a ParsedCalendarComponent<'a>],
) -> Option<&'a ParsedCalendarComponent<'a>> {
    if events.len() == 1 {
        return events.first().copied();
    }
    let overrides: Vec<&ParsedCalendarComponent<'_>> = events
        .iter()
        .copied()
        .filter(|e| component_property_value(e, "RECURRENCE-ID").is_some())
        .collect();
    if overrides.len() == 1 {
        return overrides.first().copied();
    }
    events
        .iter()
        .copied()
        .find(|e| {
            component_property_value(e, "SUMMARY").is_some()
                || component_property_value(e, "DTSTART").is_some()
        })
        .or_else(|| events.first().copied())
}

fn collect_vtimezone_offsets(
    components: &[ParsedCalendarComponent<'_>],
) -> std::collections::HashMap<String, chrono::FixedOffset> {
    let mut map = std::collections::HashMap::new();
    for component in components {
        if !component.name.as_str().eq_ignore_ascii_case("VTIMEZONE") {
            continue;
        }
        let Some(tzid) = component_property_value(component, "TZID") else {
            continue;
        };
        let offset = component
            .components
            .iter()
            .filter(|sub| {
                sub.name.as_str().eq_ignore_ascii_case("STANDARD")
                    || sub.name.as_str().eq_ignore_ascii_case("DAYLIGHT")
            })
            .find_map(|sub| {
                component_property_value(sub, "TZOFFSETTO")
                    .and_then(mxr_core::calendar_time::parse_ics_offset)
            });
        if let Some(offset) = offset {
            map.insert(tzid.trim_matches('"').to_ascii_lowercase(), offset);
        }
    }
    map
}

fn legacy_calendar_metadata_from_text(calendar_text: &str) -> Option<CalendarMetadata> {
    let mut method = None;
    let mut summary = None;

    for line in calendar_text.lines() {
        let line = line.trim();
        if method.is_none() {
            method = line
                .strip_prefix("METHOD:")
                .map(|value| value.trim().to_string());
        }
        if summary.is_none() {
            summary = line
                .strip_prefix("SUMMARY:")
                .map(|value| value.trim().to_string());
        }
        if method.is_some() && summary.is_some() {
            break;
        }
    }

    if method.is_some() || summary.is_some() {
        Some(CalendarMetadata {
            method,
            summary,
            component_kind: None,
            uid: None,
            sequence: None,
            recurrence_id: None,
            dtstamp: None,
            starts_at: None,
            ends_at: None,
            starts_at_utc: None,
            ends_at_utc: None,
            tzid: None,
            all_day: false,
            description: None,
            location: None,
            status: None,
            rrule: None,
            organizer: None,
            attendees: Vec::new(),
            rsvp_requested: false,
            raw_ics: Some(calendar_text.to_string()),
            warnings: vec!["calendar invite could not be parsed as RFC 5545".to_string()],
            viewer_partstat: None,
            viewer_attendee_email: None,
            is_update: false,
        })
    } else {
        None
    }
}

fn component_property<'a>(
    component: &'a ParsedCalendarComponent<'a>,
    name: &str,
) -> Option<&'a ParsedCalendarProperty<'a>> {
    component
        .properties
        .iter()
        .find(|property| property.name.as_str().eq_ignore_ascii_case(name))
}

fn component_property_value<'a>(
    component: &'a ParsedCalendarComponent<'a>,
    name: &str,
) -> Option<&'a str> {
    component_property(component, name).map(|property| property.val.as_str())
}

fn property_value<'a>(properties: &'a [ParsedCalendarProperty<'a>], name: &str) -> Option<&'a str> {
    properties
        .iter()
        .find(|property| property.name.as_str().eq_ignore_ascii_case(name))
        .map(|property| property.val.as_str())
}

fn calendar_person_from_property(property: &ParsedCalendarProperty<'_>) -> CalendarPerson {
    let uri = property.val.as_str().to_string();
    CalendarPerson {
        email: calendar_email_from_uri(&uri),
        name: property_param(property, "CN").map(str::to_string),
        uri: Some(uri),
    }
}

fn calendar_attendee_from_property(property: &ParsedCalendarProperty<'_>) -> CalendarAttendee {
    let uri = property.val.as_str().to_string();
    CalendarAttendee {
        email: calendar_email_from_uri(&uri),
        name: property_param(property, "CN").map(str::to_string),
        uri: Some(uri),
        partstat: property_param(property, "PARTSTAT").map(str::to_string),
        role: property_param(property, "ROLE").map(str::to_string),
        rsvp: property_param(property, "RSVP").map(|value| value.eq_ignore_ascii_case("TRUE")),
    }
}

fn property_param<'a>(property: &'a ParsedCalendarProperty<'a>, name: &str) -> Option<&'a str> {
    property
        .params
        .iter()
        .find(|param| param.key.as_str().eq_ignore_ascii_case(name))
        .and_then(|param| {
            param
                .val
                .as_ref()
                .map(icalendar::parser::ParseString::as_str)
        })
}

fn calendar_email_from_uri(uri: &str) -> String {
    uri.strip_prefix("mailto:")
        .or_else(|| uri.strip_prefix("MAILTO:"))
        .unwrap_or(uri)
        .to_string()
}

pub fn extract_parsed_headers(
    message: &Message<'_>,
    raw_headers: Option<String>,
    fallback_date: Option<DateTime<Utc>>,
) -> ParsedHeaders {
    ParsedHeaders {
        from: message
            .headers()
            .all_from()
            .next()
            .and_then(extract_first_addr),
        to: message.to().map(extract_addrs).unwrap_or_default(),
        cc: message.cc().map(extract_addrs).unwrap_or_default(),
        bcc: message.bcc().map(extract_addrs).unwrap_or_default(),
        subject: message
            .subject()
            .map(std::string::ToString::to_string)
            .unwrap_or_default(),
        date: message
            .date()
            .and_then(|date| DateTime::from_timestamp(date.to_timestamp(), 0))
            .or(fallback_date)
            .unwrap_or_else(Utc::now),
        message_id_header: message.message_id().map(|id| format!("<{id}>")),
        in_reply_to: message
            .in_reply_to()
            .and_then(|ids| ids.first().map(|id| format!("<{id}>"))),
        references: message
            .references()
            .map(|ids| ids.iter().map(|id| format!("<{id}>")).collect())
            .unwrap_or_default(),
        unsubscribe: parse_unsubscribe(message),
        metadata: extract_metadata(message, raw_headers),
    }
}

fn extract_metadata(message: &Message<'_>, raw_headers: Option<String>) -> MessageMetadata {
    let content_language = message
        .headers()
        .all("Content-Language")
        .filter_map(|header| header.value().as_text_list())
        .flat_map(|languages| languages.iter())
        .map(|language| language.trim().to_string())
        .filter(|language| !language.is_empty())
        .collect();

    let auth_results = message
        .headers()
        .all("Authentication-Results")
        .map(|header| header.value())
        .filter_map(|value| value.as_text().map(std::string::ToString::to_string))
        .collect();

    let list_id = message
        .list_id()
        .and_then(extract_first_addr)
        .and_then(|address| mxr_core::mail_evidence::normalize_list_id(&address.email));
    let text_plain_format = message.content_type().and_then(parse_text_plain_format);

    let reply_to = message.reply_to().map(extract_addrs).unwrap_or_default();

    MessageMetadata {
        list_id,
        auth_results,
        content_language,
        text_plain_format,
        text_plain_source: None,
        text_html_source: None,
        calendar: None,
        raw_headers,
        reply_to,
    }
}

fn parse_text_plain_format(content_type: mail_parser::ContentType<'_>) -> Option<TextPlainFormat> {
    if !content_type.ctype().eq_ignore_ascii_case("text")
        || !content_type
            .subtype()
            .unwrap_or_default()
            .eq_ignore_ascii_case("plain")
    {
        return None;
    }

    let format = content_type.attribute("format");
    let delsp = content_type
        .attribute("delsp")
        .is_some_and(|value| value.eq_ignore_ascii_case("yes"));

    match format {
        Some(value) if value.eq_ignore_ascii_case("flowed") => {
            Some(TextPlainFormat::Flowed { delsp })
        }
        _ => Some(TextPlainFormat::Fixed),
    }
}

/// Bridge between the public `list-unsubscribe` crate's enum and mxr's
/// 5-variant `UnsubscribeMethod`. The `BodyLink` variant is produced
/// elsewhere by HTML body scraping; this path only converts the four
/// header-derived variants.
fn convert_unsubscribe(method: list_unsubscribe::UnsubscribeMethod) -> UnsubscribeMethod {
    match method {
        list_unsubscribe::UnsubscribeMethod::OneClick { url } => {
            UnsubscribeMethod::OneClick { url: url.into() }
        }
        list_unsubscribe::UnsubscribeMethod::HttpLink { url } => {
            UnsubscribeMethod::HttpLink { url: url.into() }
        }
        list_unsubscribe::UnsubscribeMethod::Mailto { address, subject } => {
            UnsubscribeMethod::Mailto { address, subject }
        }
        list_unsubscribe::UnsubscribeMethod::None => UnsubscribeMethod::None,
    }
}

fn extract_first_addr(addresses: mail_parser::AddressList<'_>) -> Option<Address> {
    addresses.first().map(to_address)
}

fn extract_addrs(addresses: mail_parser::AddressList<'_>) -> Vec<Address> {
    addresses.mailboxes().map(to_address).collect()
}

fn sanitize_address_field(value: &str) -> String {
    value
        .chars()
        .filter(|&c| !mxr_core::text::is_bidi_control(c) && !matches!(c, '\0' | '\r' | '\n'))
        .collect()
}

fn to_address(addr: mail_parser::Mailbox<'_>) -> Address {
    let name = addr.name().and_then(|raw| {
        let cleaned = sanitize_address_field(raw);
        let trimmed = cleaned.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_string())
    });
    let email = addr
        .address()
        .map_or_else(String::new, sanitize_address_field);
    Address { name, email }
}

fn is_valid_mailto_address(address: &str) -> bool {
    !address.is_empty()
        && address.contains('@')
        && !address
            .chars()
            .any(|c| matches!(c, '\r' | '\n' | '\0' | ',') || c.is_whitespace())
}

fn has_header_injection_char(value: &str) -> bool {
    value.chars().any(|c| matches!(c, '\r' | '\n' | '\0'))
}

fn parse_unsubscribe(message: &Message<'_>) -> UnsubscribeMethod {
    let headers = message.headers();
    let raw_value = headers
        .get("List-Unsubscribe")
        .map(|header| String::from_utf8_lossy(header.raw_value()));
    let Some(raw_value) = raw_value.as_deref() else {
        return UnsubscribeMethod::None;
    };
    let post = headers
        .get("List-Unsubscribe-Post")
        .map(|header| String::from_utf8_lossy(header.raw_value()));
    let one_click_requested = post.as_deref().is_some_and(|v| {
        v.to_ascii_lowercase()
            .contains("list-unsubscribe=one-click")
    });

    let mut safe_entries = Vec::new();
    for raw_entry in raw_value.split(',') {
        let trimmed = raw_entry.trim();
        if trimmed.is_empty() {
            continue;
        }
        let inner = trimmed
            .strip_prefix('<')
            .and_then(|s| s.strip_suffix('>'))
            .unwrap_or(trimmed)
            .trim();
        if inner.is_empty() {
            continue;
        }
        if inner
            .get(..7)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("mailto:"))
        {
            let rest = &inner[7..];
            let address = rest.split_once('?').map_or(rest, |(addr, _)| addr);
            if is_valid_mailto_address(address) {
                safe_entries.push(format!("<{inner}>"));
            }
        } else if inner
            .get(..8)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("https://"))
        {
            if is_safe_unsubscribe_url(inner, true) {
                safe_entries.push(format!("<{inner}>"));
            }
        } else if inner
            .get(..7)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("http://"))
            && !one_click_requested
            && is_safe_unsubscribe_url(inner, false)
        {
            safe_entries.push(format!("<{inner}>"));
        }
    }

    if safe_entries.is_empty() {
        return UnsubscribeMethod::None;
    }

    let filtered = safe_entries.join(", ");
    let candidate = convert_unsubscribe(list_unsubscribe::parse_with_post(
        &filtered,
        post.as_deref(),
    ));
    match candidate {
        UnsubscribeMethod::OneClick { ref url } if is_safe_unsubscribe_url(url, true) => candidate,
        UnsubscribeMethod::HttpLink { ref url } if is_safe_unsubscribe_url(url, false) => candidate,
        UnsubscribeMethod::Mailto {
            ref address,
            ref subject,
        } if is_valid_mailto_address(address)
            && !subject.as_deref().is_some_and(has_header_injection_char) =>
        {
            candidate
        }
        _ => UnsubscribeMethod::None,
    }
}

fn is_loopback_https_unsubscribe_url(raw: &str) -> bool {
    if has_header_injection_char(raw) {
        return false;
    }
    let Ok(parsed) = Url::parse(raw) else {
        return false;
    };
    if parsed.scheme() != "https" {
        return false;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    match parsed.host() {
        Some(Host::Ipv4(v4)) => v4.is_loopback(),
        Some(Host::Ipv6(v6)) => v6.is_loopback(),
        Some(Host::Domain(domain)) => domain
            .trim_end_matches('.')
            .eq_ignore_ascii_case("localhost"),
        None => false,
    }
}

pub fn parse_loopback_one_click_unsubscribe_from_raw_headers(raw_headers: &str) -> Option<String> {
    let normalized = normalize_header_block(raw_headers);
    let header_block = normalized
        .split_once("\r\n\r\n")
        .map_or(normalized.as_str(), |(head, _)| head);
    let mut raw_message = header_block.to_string();
    if !raw_message.ends_with("\r\n") {
        raw_message.push_str("\r\n");
    }
    raw_message.push_str("\r\n");

    let parsed = MessageParser::default().parse(raw_message.as_bytes())?;
    let headers = parsed.headers();
    let one_click_requested = headers.all("List-Unsubscribe-Post").any(|header| {
        String::from_utf8_lossy(header.raw_value())
            .to_ascii_lowercase()
            .contains("list-unsubscribe=one-click")
    });
    if !one_click_requested {
        return None;
    }

    for header in headers.all("List-Unsubscribe") {
        let raw_value = String::from_utf8_lossy(header.raw_value());
        for raw_entry in raw_value.split(',') {
            let trimmed = raw_entry.trim();
            let Some(inner) = trimmed
                .strip_prefix('<')
                .and_then(|s| s.strip_suffix('>'))
                .map(str::trim)
            else {
                continue;
            };
            if inner.is_empty() {
                continue;
            }
            if is_loopback_https_unsubscribe_url(inner) {
                return Some(inner.to_string());
            }
        }
    }
    None
}

/// Normalize every line ending — CRLF, bare CR, and LF — to CRLF so downstream
/// RFC 5322 parsing sees consistent line boundaries whatever the source used.
/// `str::lines()` does not treat a bare `\r` as a break, which is exactly the
/// gap a header-injection attack exploits, so we walk the bytes ourselves.
pub(crate) fn normalize_header_block(raw_headers: &str) -> String {
    let mut out = String::with_capacity(raw_headers.len() + 8);
    let mut chars = raw_headers.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push_str("\r\n");
            }
            '\n' => out.push_str("\r\n"),
            other => out.push(other),
        }
    }
    out
}

/// Ordered `Delivered-To:` addresses from a raw header block, topmost first.
///
/// Uses the RFC-aware parser after normalizing line endings, so header/body
/// splitting, folding, and every line-ending form (CRLF, LF, bare CR) are
/// handled by battle-tested code rather than ad-hoc line scanning. Each
/// header's value is reduced to its *first* address, so content a sender
/// smuggles after the real address (e.g. via injected `\r`) can never be the
/// one returned. Callers pick the topmost owned address, so a genuine
/// MTA-stamped `Delivered-To:` — always above any attacker-added one — wins.
pub fn delivered_to_addresses(raw_headers: &str) -> Vec<String> {
    // permissive parser strips leading CRLF/WSP and recovers from a missing
    // header/body separator, which is exactly what lets a sender-controlled
    // body line get promoted — so we do the delimiting ourselves and bail to
    let normalized = normalize_header_block(raw_headers);

    let header_block = normalized
        .split_once("\r\n\r\n")
        .map_or(normalized.as_str(), |(head, _body)| head);

    header_block
        .split("\r\n")
        .filter_map(|line| {
            // A line starting with whitespace is a folded continuation of the
            // previous field's value, never a new header.
            if line.starts_with([' ', '\t']) {
                return None;
            }
            let (name, value) = line.split_once(':')?;
            if !name.trim_end().eq_ignore_ascii_case("delivered-to") {
                return None;
            }
            let value = value.trim();
            if value.is_empty() {
                return None;
            }
            parse_address_list(value)
                .into_iter()
                .next()
                .map(|address| address.email)
        })
        .filter(|email| !email.is_empty())
        .collect()
}

pub fn extract_raw_header_block(raw_message: &[u8]) -> Option<String> {
    let normalized = normalize_header_block(&String::from_utf8_lossy(raw_message));
    let header_block = normalized.split("\r\n\r\n").next()?;
    Some(header_block.to_string())
}

fn flush_flowed_paragraph(
    out: &mut String,
    current: &mut String,
    current_quote_depth: &mut Option<usize>,
) {
    if let Some(depth) = current_quote_depth.take() {
        for _ in 0..depth {
            out.push('>');
        }
        if depth > 0 && !current.is_empty() {
            out.push(' ');
        }
        out.push_str(current);
        out.push('\n');
        current.clear();
    }
}

fn html_unescape(value: &str) -> String {
    value
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "tests unwrap fixture setup for direct failures"
    )]

    use super::*;

    /// Exhaustive over line-ending forms so a fourth variant can't reopen the
    /// header-injection seam: {CRLF, LF, bare CR} × {header vs body
    /// Delivered-To} × {separator present vs absent}.
    #[test]
    fn delivered_to_addresses_is_robust_across_all_line_endings() {
        for eol in ["\r\n", "\n", "\r"] {
            let label = format!("eol={eol:?}");

            let raw = format!(
                "Received: from mx{eol}Delivered-To: real@primary.example{eol}Subject: hi{eol}"
            );
            assert_eq!(
                delivered_to_addresses(&raw),
                vec!["real@primary.example"],
                "headers-only positive, {label}"
            );

            let raw = format!(
                "Delivered-To: real@primary.example{eol}Subject: hi{eol}{eol}\
                 Delivered-To: alias@evil.example{eol}reply from my alias{eol}"
            );
            assert_eq!(
                delivered_to_addresses(&raw),
                vec!["real@primary.example"],
                "full-message body excluded, {label}"
            );
        }
    }

    #[test]
    fn raw_headers_from_pairs_neutralizes_value_injected_headers() {
        for injected in ["\r\n", "\r", "\n"] {
            let value = format!("legit{injected}Delivered-To: attacker@evil.example");
            let block = raw_headers_from_pairs(&[("Subject".to_string(), value.clone())]);
            assert!(
                !block.contains("\r\nDelivered-To:"),
                "no forged header line, injected={injected:?}: {block:?}"
            );
            assert_eq!(
                block.matches("\r\n").count(),
                1,
                "exactly one header line, injected={injected:?}: {block:?}"
            );
            assert!(
                delivered_to_addresses(&block).is_empty(),
                "injected={injected:?}: {block:?}"
            );
            let parsed =
                parse_headers_from_pairs(&[("Subject".to_string(), value)], Some(Utc::now()))
                    .unwrap();
            assert!(
                parsed.subject.contains("legit"),
                "subject retains its flattened value: {:?}",
                parsed.subject
            );
        }
    }

    use mxr_test_support::{fixture_stem, standards_fixture_bytes, standards_fixture_names};
    use serde_json::json;

    #[test]
    fn parses_address_list_with_comments_and_quotes() {
        let addresses =
            parse_address_list("\"Last, First\" <first@example.com>, second@example.com");
        assert_eq!(addresses.len(), 2);
        assert_eq!(addresses[0].name.as_deref(), Some("Last, First"));
        assert_eq!(addresses[1].email, "second@example.com");
    }

    #[test]
    fn preserves_header_lists_and_one_click_unsubscribe() {
        let parsed = parse_headers_from_raw(
            concat!(
                "From: Empty:;, Team: Alice <alice@example.com>, Bob <bob@example.com>;\r\n",
                "To: Team: Alice <alice@example.com>, Bob <bob@example.com>;\r\n",
                "Content-Language: en, fr\r\n",
                "Content-Language: de\r\n",
                "In-Reply-To: <parent@example.com>\r\n",
                "References: <root@example.com> <parent@example.com>\r\n",
                "List-Unsubscribe: <mailto:list@example.com>,\r\n",
                " <https://example.com/unsubscribe>\r\n",
                "List-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n",
            ),
            None,
        )
        .unwrap();
        assert_eq!(parsed.from.unwrap().email, "alice@example.com");
        assert_eq!(
            parsed
                .to
                .iter()
                .map(|address| address.email.as_str())
                .collect::<Vec<_>>(),
            ["alice@example.com", "bob@example.com"]
        );
        assert_eq!(parsed.metadata.content_language, ["en", "fr", "de"]);
        assert_eq!(parsed.in_reply_to.as_deref(), Some("<parent@example.com>"));
        assert_eq!(
            parsed.references,
            ["<root@example.com>", "<parent@example.com>"]
        );
        assert_eq!(
            parsed.unsubscribe,
            UnsubscribeMethod::OneClick {
                url: "https://example.com/unsubscribe".into(),
            }
        );
    }

    #[test]
    fn parses_unsubscribe_mailto_subject() {
        let parsed = parse_headers_from_pairs(
            &[(
                "List-Unsubscribe".to_string(),
                "<mailto:list@example.com?subject=unsubscribe>".to_string(),
            )],
            Some(Utc::now()),
        )
        .unwrap();
        assert!(
            matches!(
                &parsed.unsubscribe,
                UnsubscribeMethod::Mailto {
                    address,
                    subject: Some(subject)
                } if address == "list@example.com" && subject == "unsubscribe"
            ),
            "{:?}",
            parsed.unsubscribe
        );
    }

    #[test]
    fn decodes_format_flowed() {
        let text = "Hello there \r\nworld\r\n\r\nNext paragraph\r\n";
        assert_eq!(
            decode_format_flowed(text, false),
            "Hello there world\n\nNext paragraph"
        );
    }

    #[test]
    fn decodes_format_flowed_delsp_signature_space_stuffing_and_quotes() {
        let flowed_delsp = concat!(
            "This paragraph is soft-wrapped across  \r\n",
            "multiple lines using RFC 3676 flowed  \r\n",
            "formatting.\r\n",
            "\r\n",
            "-- \r\n",
            "Flowed Signature\r\n",
        );
        assert_eq!(
            decode_format_flowed(flowed_delsp, true),
            "This paragraph is soft-wrapped across multiple lines using RFC 3676 flowed formatting.\n\n-- \nFlowed Signature"
        );

        let stuffed = " From Alice\r\n > not quoted\r\n  indented\r\n";
        assert_eq!(
            decode_format_flowed(stuffed, false),
            "From Alice\n> not quoted\n indented"
        );

        let quoted = "> First quoted \r\n> line\r\n>> Nested \r\n>> quote\r\nReply line\r\n";
        assert_eq!(
            decode_format_flowed(quoted, false),
            "> First quoted line\n>> Nested quote\nReply line"
        );
    }

    #[test]
    fn strips_bidi_and_control_chars_from_addresses() {
        let raw = "From: Finance \u{202E}moc.ynapmoc@oec <spoof@evil.example>\r\nTo: user@example.com\r\nSubject: Test\r\n\r\n";
        let parsed = parse_headers_from_raw(raw, Some(Utc::now())).unwrap();
        let from = parsed.from.unwrap();
        assert_eq!(from.email, "spoof@evil.example");
        assert!(!from
            .name
            .as_deref()
            .unwrap_or_default()
            .contains('\u{202E}'));
        assert_eq!(from.name.as_deref(), Some("Finance moc.ynapmoc@oec"));
    }

    #[test]
    fn duplicate_from_uses_first_and_all_from_addresses_returns_all() {
        let raw = concat!(
            "From: Attacker <attacker@evil.example>\r\n",
            "From: CEO <ceo@company.com>\r\n",
            "To: user@example.com\r\n",
            "Subject: Dup From\r\n",
        );
        let parsed = parse_headers_from_raw(raw, Some(Utc::now())).unwrap();
        assert_eq!(parsed.from.unwrap().email, "attacker@evil.example");
        let all = all_from_addresses(raw);
        assert_eq!(
            all.iter().map(|a| a.email.as_str()).collect::<Vec<_>>(),
            vec!["attacker@evil.example", "ceo@company.com"]
        );
    }

    #[test]
    fn blocks_ssrf_http_downgrade_and_unsafe_mailto_in_unsubscribe() {
        let ssrf = parse_headers_from_raw(
            concat!(
                "From: a@example.com\r\n",
                "List-Unsubscribe: <http://127.0.0.1:8080/admin>, <http://169.254.169.254/latest/meta-data/>, <javascript:alert(1)>, <http://example.com/downgrade>\r\n",
                "List-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n",
            ),
            Some(Utc::now()),
        )
        .unwrap();
        assert_eq!(ssrf.unsubscribe, UnsubscribeMethod::None);

        let mixed = parse_headers_from_raw(
            concat!(
                "From: a@example.com\r\n",
                "List-Unsubscribe: <javascript:alert(1)>, <https://news.example/unsub?id=99>, <mailto:unsub@news.example>\r\n",
                "List-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n",
            ),
            Some(Utc::now()),
        )
        .unwrap();
        assert_eq!(
            mixed.unsubscribe,
            UnsubscribeMethod::OneClick {
                url: "https://news.example/unsub?id=99".into(),
            }
        );

        let bad_mailto = parse_headers_from_raw(
            concat!(
                "From: a@example.com\r\n",
                "List-Unsubscribe: <mailto:unsub@news.example?subject=bye%0d%0abcc:evil@example.com>\r\n",
            ),
            Some(Utc::now()),
        )
        .unwrap();
        assert_eq!(bad_mailto.unsubscribe, UnsubscribeMethod::None);

        assert!(!is_safe_unsubscribe_url(
            "https://user:pass@example.com/u",
            true
        ));
        assert!(!is_safe_unsubscribe_url("https://localhost/u", true));
        assert!(!is_safe_unsubscribe_url("https://foo.local/u", true));
        assert!(!is_safe_unsubscribe_url("https://foo.internal/u", true));
        assert!(!is_safe_unsubscribe_url("https://metadata/u", true));
        assert!(!is_safe_unsubscribe_url(
            "https://[::ffff:127.0.0.1]/u",
            true
        ));
        assert!(!is_safe_unsubscribe_url("https://100.64.0.1/u", true));
        assert!(is_safe_unsubscribe_url("https://example.com/u", true));
        assert!(!is_safe_unsubscribe_url("http://example.com/u", true));
        assert!(is_safe_unsubscribe_url("http://example.com/u", false));
    }

    #[test]
    fn loopback_one_click_unsubscribe_accepts_only_loopback_https_one_click() {
        let valid_ip = concat!(
            "From: list@example.test\r\n",
            "List-Unsubscribe: <mailto:unsub@example.test>, <https://127.0.0.1:8443/unsub?token=abc>\r\n",
            "List-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n",
        );
        assert_eq!(
            parse_loopback_one_click_unsubscribe_from_raw_headers(valid_ip).as_deref(),
            Some("https://127.0.0.1:8443/unsub?token=abc")
        );
        assert_eq!(
            parse_headers_from_raw(valid_ip, Some(Utc::now()))
                .unwrap()
                .unsubscribe,
            UnsubscribeMethod::Mailto {
                address: "unsub@example.test".into(),
                subject: None,
            }
        );

        let valid_localhost = concat!(
            "List-Unsubscribe: <https://localhost.:8443/unsub>\r\n",
            "List-Unsubscribe-Post: list-unsubscribe=one-click\r\n",
        );
        assert_eq!(
            parse_loopback_one_click_unsubscribe_from_raw_headers(valid_localhost).as_deref(),
            Some("https://localhost.:8443/unsub")
        );

        let valid_ipv6 = concat!(
            "List-Unsubscribe: <https://[::1]:8443/unsub>\r\n",
            "List-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n",
        );
        assert_eq!(
            parse_loopback_one_click_unsubscribe_from_raw_headers(valid_ipv6).as_deref(),
            Some("https://[::1]:8443/unsub")
        );

        for rejected in [
            concat!(
                "List-Unsubscribe: <http://127.0.0.1:8443/unsub>\r\n",
                "List-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n",
            ),
            concat!(
                "List-Unsubscribe: <https://169.254.169.254/latest>\r\n",
                "List-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n",
            ),
            concat!(
                "List-Unsubscribe: <https://10.0.0.1/unsub>\r\n",
                "List-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n",
            ),
            concat!(
                "List-Unsubscribe: <https://user:pass@127.0.0.1/unsub>\r\n",
                "List-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n",
            ),
            "List-Unsubscribe: <https://127.0.0.1:8443/unsub>\r\n",
            concat!(
                "List-Unsubscribe: <https://service.local/unsub>, <https://meta.internal/unsub>, <javascript:alert(1)>\r\n",
                "List-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n",
            ),
        ] {
            assert_eq!(
                parse_loopback_one_click_unsubscribe_from_raw_headers(rejected),
                None,
                "expected rejection for {rejected:?}"
            );
        }
    }

    #[test]
    fn body_unsubscribe_skips_unsafe_hrefs() {
        let html = concat!(
            r#"<a href="javascript:unsubscribe()">bad1</a>"#,
            r#"<a href="http://127.0.0.1:8080/unsubscribe">bad2</a>"#,
            r#"<a href="https://example.com/unsubscribe?id=7">good</a>"#,
        );
        assert_eq!(
            body_unsubscribe_from_html(html),
            Some(UnsubscribeMethod::BodyLink {
                url: "https://example.com/unsubscribe?id=7".into(),
            })
        );
    }

    #[test]
    fn extracts_body_unsubscribe_link() {
        let html = r#"<a href="https://example.com/unsubscribe?id=1">unsubscribe</a>"#;
        assert!(matches!(
            body_unsubscribe_from_html(html),
            Some(UnsubscribeMethod::BodyLink { url }) if url.contains("unsubscribe")
        ));
    }

    #[test]
    fn parses_actionable_calendar_invite_metadata() {
        let calendar = concat!(
            "BEGIN:VCALENDAR\r\n",
            "VERSION:2.0\r\n",
            "PRODID:-//mxr test//calendar email//EN\r\n",
            "METHOD:REQUEST\r\n",
            "BEGIN:VEVENT\r\n",
            "UID:planning-123@example.com\r\n",
            "SEQUENCE:2\r\n",
            "DTSTAMP:20240515T120000Z\r\n",
            "DTSTART:20240520T090000Z\r\n",
            "DTEND:20240520T093000Z\r\n",
            "SUMMARY:Planning meeting\r\n",
            "LOCATION:Room 4\r\n",
            "ORGANIZER;CN=Alice Smith:mailto:alice@example.com\r\n",
            "ATTENDEE;CN=Bob Example;PARTSTAT=NEEDS-ACTION;RSVP=TRUE:mailto:bob@example.com\r\n",
            "END:VEVENT\r\n",
            "END:VCALENDAR\r\n",
        );

        let parsed = calendar_metadata_from_text(calendar).expect("calendar metadata");

        assert_eq!(parsed.method.as_deref(), Some("REQUEST"));
        assert_eq!(parsed.component_kind.as_deref(), Some("VEVENT"));
        assert_eq!(parsed.summary.as_deref(), Some("Planning meeting"));
        assert_eq!(parsed.uid.as_deref(), Some("planning-123@example.com"));
        assert_eq!(parsed.sequence, Some(2));
        assert_eq!(parsed.location.as_deref(), Some("Room 4"));
        assert_eq!(
            parsed
                .organizer
                .as_ref()
                .map(|person| person.email.as_str()),
            Some("alice@example.com")
        );
        assert_eq!(parsed.attendees.len(), 1);
        assert_eq!(parsed.attendees[0].email, "bob@example.com");
        assert_eq!(
            parsed.attendees[0].partstat.as_deref(),
            Some("NEEDS-ACTION")
        );
        assert_eq!(parsed.attendees[0].rsvp, Some(true));
        assert_eq!(parsed.raw_ics.as_deref(), Some(calendar));
    }

    #[test]
    fn matching_attendee_strict_errors_on_zero_or_multiple_matches() {
        let calendar = CalendarMetadata {
            attendees: vec![
                CalendarAttendee {
                    email: "alice@example.com".into(),
                    name: None,
                    uri: None,
                    partstat: None,
                    role: None,
                    rsvp: None,
                },
                CalendarAttendee {
                    email: "bob@example.com".into(),
                    name: None,
                    uri: None,
                    partstat: None,
                    role: None,
                    rsvp: None,
                },
            ],
            ..CalendarMetadata::default()
        };

        let no_match = matching_attendee_strict(&calendar, &["zzz@example.com".into()]);
        assert!(matches!(no_match, Err(MatchingAttendeeError::NoMatch)));

        let single = matching_attendee_strict(&calendar, &["bob@example.com".into()]);
        assert_eq!(single.unwrap().email, "bob@example.com");

        let ambiguous = matching_attendee_strict(
            &calendar,
            &["alice@example.com".into(), "bob@example.com".into()],
        );
        assert!(matches!(ambiguous, Err(MatchingAttendeeError::Ambiguous)));
    }

    #[test]
    fn reply_to_header_is_captured_into_metadata() {
        let raw = concat!(
            "From: No Reply <no-reply@list.example.com>\r\n",
            "Reply-To: List Discussion <discuss@list.example.com>\r\n",
            "To: me@example.com\r\n",
            "Subject: Weekly digest\r\n",
            "Message-ID: <digest-1@list.example.com>\r\n",
            "\r\n",
            "Body.\r\n",
        );
        let metadata = parse_message_metadata_from_raw(raw.as_bytes()).unwrap();
        assert_eq!(metadata.reply_to.len(), 1);
        assert_eq!(metadata.reply_to[0].email, "discuss@list.example.com");
        assert_eq!(
            metadata.reply_to[0].name.as_deref(),
            Some("List Discussion")
        );
    }

    #[test]
    fn parses_real_world_calendar_methods_and_recurrence_identity() {
        let cases = [
            (
                "outlook update",
                concat!(
                    "BEGIN:VCALENDAR\r\n",
                    "PRODID:-//Microsoft Corporation//Outlook 16.0 MIMEDIR//EN\r\n",
                    "VERSION:2.0\r\n",
                    "METHOD:REQUEST\r\n",
                    "BEGIN:VEVENT\r\n",
                    "UID:outlook-series@example.com\r\n",
                    "SEQUENCE:7\r\n",
                    "RECURRENCE-ID;TZID=Europe/London:20260520T150000\r\n",
                    "DTSTART;TZID=Europe/London:20260520T160000\r\n",
                    "DTEND;TZID=Europe/London:20260520T163000\r\n",
                    "RRULE:FREQ=WEEKLY;COUNT=4\r\n",
                    "SUMMARY:Updated planning\r\n",
                    "ORGANIZER;CN=Alice:mailto:alice@example.com\r\n",
                    "ATTENDEE;CN=User;PARTSTAT=NEEDS-ACTION;ROLE=REQ-PARTICIPANT;RSVP=TRUE:mailto:user@example.com\r\n",
                    "END:VEVENT\r\n",
                    "END:VCALENDAR\r\n",
                ),
                "REQUEST",
                Some("FREQ=WEEKLY;COUNT=4"),
                Some("20260520T150000"),
            ),
            (
                "apple cancel",
                concat!(
                    "BEGIN:VCALENDAR\r\n",
                    "PRODID:-//Apple Inc.//macOS Calendar//EN\r\n",
                    "VERSION:2.0\r\n",
                    "METHOD:CANCEL\r\n",
                    "BEGIN:VEVENT\r\n",
                    "UID:apple-cancel@example.com\r\n",
                    "SEQUENCE:3\r\n",
                    "STATUS:CANCELLED\r\n",
                    "DTSTART:20260521T090000Z\r\n",
                    "DTEND:20260521T093000Z\r\n",
                    "SUMMARY:Cancelled review\r\n",
                    "ORGANIZER;CN=Alice:mailto:alice@example.com\r\n",
                    "ATTENDEE;CN=User;PARTSTAT=ACCEPTED:mailto:user@example.com\r\n",
                    "END:VEVENT\r\n",
                    "END:VCALENDAR\r\n",
                ),
                "CANCEL",
                None,
                None,
            ),
            (
                "thunderbird reply",
                concat!(
                    "BEGIN:VCALENDAR\r\n",
                    "PRODID:-//Mozilla.org/NONSGML Mozilla Calendar V1.1//EN\r\n",
                    "VERSION:2.0\r\n",
                    "METHOD:REPLY\r\n",
                    "BEGIN:VEVENT\r\n",
                    "UID:thunderbird-reply@example.com\r\n",
                    "SEQUENCE:1\r\n",
                    "SUMMARY:Planning\r\n",
                    "ORGANIZER:mailto:alice@example.com\r\n",
                    "ATTENDEE;PARTSTAT=DECLINED:mailto:user@example.com\r\n",
                    "END:VEVENT\r\n",
                    "END:VCALENDAR\r\n",
                ),
                "REPLY",
                None,
                None,
            ),
        ];

        for (name, calendar, method, rrule, recurrence_id) in cases {
            let parsed = calendar_metadata_from_text(calendar)
                .unwrap_or_else(|| panic!("expected {name} calendar fixture to parse"));

            assert_eq!(parsed.method.as_deref(), Some(method), "{name}");
            assert_eq!(parsed.component_kind.as_deref(), Some("VEVENT"), "{name}");
            assert_eq!(parsed.rrule.as_deref(), rrule, "{name}");
            assert_eq!(parsed.recurrence_id.as_deref(), recurrence_id, "{name}");
            assert!(parsed.uid.is_some(), "{name}");
            assert!(parsed.organizer.is_some(), "{name}");
            assert!(!parsed.attendees.is_empty(), "{name}");
        }

        let london = calendar_metadata_from_text(cases[0].1).unwrap();
        assert_eq!(london.tzid.as_deref(), Some("Europe/London"));
        assert_eq!(
            london.starts_at_utc.map(|t| t.to_rfc3339()).as_deref(),
            Some("2026-05-20T15:00:00+00:00")
        );
        assert_eq!(
            london.ends_at_utc.map(|t| t.to_rfc3339()).as_deref(),
            Some("2026-05-20T15:30:00+00:00")
        );
        assert!(!london.all_day);

        let with_duration = concat!(
            "BEGIN:VCALENDAR\r\n",
            "VERSION:2.0\r\n",
            "METHOD:REQUEST\r\n",
            "BEGIN:VTIMEZONE\r\n",
            "TZID:Custom/Zone\r\n",
            "BEGIN:STANDARD\r\n",
            "TZOFFSETFROM:+0200\r\n",
            "TZOFFSETTO:+0200\r\n",
            "END:STANDARD\r\n",
            "END:VTIMEZONE\r\n",
            "BEGIN:VEVENT\r\n",
            "UID:dur-1@example.com\r\n",
            "DTSTART;TZID=Custom/Zone:20260520T110000\r\n",
            "DURATION:PT45M\r\n",
            "SUMMARY:Duration check\r\n",
            "END:VEVENT\r\n",
            "END:VCALENDAR\r\n",
        );
        let parsed_dur = calendar_metadata_from_bytes(with_duration.as_bytes()).unwrap();
        assert_eq!(
            parsed_dur.starts_at_utc.map(|t| t.to_rfc3339()).as_deref(),
            Some("2026-05-20T09:00:00+00:00")
        );
        assert_eq!(
            parsed_dur.ends_at_utc.map(|t| t.to_rfc3339()).as_deref(),
            Some("2026-05-20T09:45:00+00:00")
        );
    }

    #[test]
    fn standards_fixture_header_matrix_snapshots() {
        for fixture in standards_fixture_names() {
            let raw = standards_fixture_bytes(fixture);
            let headers = extract_raw_header_block(&raw).unwrap_or_default();
            let parsed = parse_headers_from_raw(&headers, Some(Utc::now())).unwrap();
            let metadata = parse_message_metadata_from_raw(&raw).unwrap();

            insta::assert_yaml_snapshot!(
                format!("fixture_headers__{}", fixture_stem(fixture)),
                json!({
                    "from": parsed.from.as_ref().map(|addr| json!({"name": addr.name.clone(), "email": addr.email.clone()})),
                    "to": parsed.to.iter().map(|addr| json!({"name": addr.name.clone(), "email": addr.email.clone()})).collect::<Vec<_>>(),
                    "cc": parsed.cc.iter().map(|addr| json!({"name": addr.name.clone(), "email": addr.email.clone()})).collect::<Vec<_>>(),
                    "bcc": parsed.bcc.iter().map(|addr| json!({"name": addr.name.clone(), "email": addr.email.clone()})).collect::<Vec<_>>(),
                    "subject": parsed.subject,
                    "message_id": parsed.message_id_header,
                    "in_reply_to": parsed.in_reply_to,
                    "references": parsed.references,
                    "unsubscribe": format!("{:?}", parsed.unsubscribe),
                    "list_id": metadata.list_id,
                    "auth_results": metadata.auth_results,
                    "content_language": metadata.content_language,
                    "text_plain_format": format!("{:?}", metadata.text_plain_format),
                    "raw_headers_present": metadata.raw_headers.is_some(),
                })
            );
        }
    }
}
