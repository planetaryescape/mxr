use crate::types::CalendarMetadata;
use chrono::{DateTime, Duration, FixedOffset, NaiveDate, NaiveDateTime, TimeZone, Utc};
use chrono_tz::Tz;

pub fn resolve_iana_tz(raw: &str) -> Option<Tz> {
    let trimmed = raw.trim().trim_matches('"').trim_start_matches('/').trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(tz) = trimmed.parse::<Tz>() {
        return Some(tz);
    }
    if let Some(mapped) = windows_tz_to_iana(trimmed) {
        if let Ok(tz) = mapped.parse::<Tz>() {
            return Some(tz);
        }
    }
    if let Some(pos) = trimmed.rfind('/') {
        if let Some(prev) = trimmed[..pos].rfind('/') {
            if let Ok(tz) = trimmed[prev + 1..].parse::<Tz>() {
                return Some(tz);
            }
        }
    }
    None
}

fn windows_tz_to_iana(name: &str) -> Option<&'static str> {
    match name.to_ascii_lowercase().as_str() {
        "utc" | "gmt" | "z" | "coordinated universal time" | "greenwich standard time" => {
            Some("Etc/UTC")
        }
        "gmt standard time" => Some("Europe/London"),
        "w. europe standard time" => Some("Europe/Berlin"),
        "central europe standard time" => Some("Europe/Budapest"),
        "central european standard time" => Some("Europe/Warsaw"),
        "romance standard time" => Some("Europe/Paris"),
        "fle standard time" => Some("Europe/Kyiv"),
        "gtb standard time" => Some("Europe/Bucharest"),
        "e. europe standard time" => Some("Europe/Chisinau"),
        "south africa standard time" => Some("Africa/Johannesburg"),
        "w. central africa standard time" => Some("Africa/Lagos"),
        "e. africa standard time" => Some("Africa/Nairobi"),
        "egypt standard time" => Some("Africa/Cairo"),
        "eastern standard time" | "us eastern standard time" | "est" | "edt" => {
            Some("America/New_York")
        }
        "central standard time" | "cst" | "cdt" => Some("America/Chicago"),
        "mountain standard time" | "mst" | "mdt" => Some("America/Denver"),
        "us mountain standard time" => Some("America/Phoenix"),
        "pacific standard time" | "pst" | "pdt" => Some("America/Los_Angeles"),
        "alaskan standard time" => Some("America/Anchorage"),
        "hawaiian standard time" => Some("Pacific/Honolulu"),
        "atlantic standard time" => Some("America/Halifax"),
        "e. south america standard time" => Some("America/Sao_Paulo"),
        "argentina standard time" => Some("America/Buenos_Aires"),
        "india standard time" | "ist" => Some("Asia/Kolkata"),
        "arabian standard time" => Some("Asia/Dubai"),
        "israel standard time" => Some("Asia/Jerusalem"),
        "singapore standard time" => Some("Asia/Singapore"),
        "china standard time" => Some("Asia/Shanghai"),
        "tokyo standard time" | "jst" => Some("Asia/Tokyo"),
        "korea standard time" => Some("Asia/Seoul"),
        "aus eastern standard time" => Some("Australia/Sydney"),
        "e. australia standard time" => Some("Australia/Brisbane"),
        "cen. australia standard time" => Some("Australia/Adelaide"),
        "w. australia standard time" => Some("Australia/Perth"),
        "new zealand standard time" => Some("Pacific/Auckland"),
        _ => None,
    }
}

pub fn parse_ics_offset(raw: &str) -> Option<FixedOffset> {
    let s = raw.trim();
    let sign = match s.as_bytes().first()? {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let digits = &s[1..];
    if digits.len() != 4 && digits.len() != 6 {
        return None;
    }
    let hours: i32 = digits.get(0..2)?.parse().ok()?;
    let mins: i32 = digits.get(2..4)?.parse().ok()?;
    let secs: i32 = if digits.len() == 6 {
        digits.get(4..6)?.parse().ok()?
    } else {
        0
    };
    if hours > 23 || mins > 59 || secs > 59 {
        return None;
    }
    let total = sign * (hours * 3600 + mins * 60 + secs);
    FixedOffset::east_opt(total)
}

pub fn parse_ics_duration(raw: &str) -> Option<Duration> {
    let trimmed = raw.trim();
    let (neg, rest) = if let Some(s) = trimmed.strip_prefix('-') {
        (true, s)
    } else if let Some(s) = trimmed.strip_prefix('+') {
        (false, s)
    } else {
        (false, trimmed)
    };
    let rest = rest.strip_prefix('P').or_else(|| rest.strip_prefix('p'))?;
    if rest.is_empty() {
        return None;
    }
    let mut weeks: i64 = 0;
    let mut days: i64 = 0;
    let mut hours: i64 = 0;
    let mut minutes: i64 = 0;
    let mut seconds: i64 = 0;
    let mut in_time = false;
    let mut num_buf = String::new();
    let mut saw_component = false;

    for ch in rest.chars() {
        if ch == 'T' || ch == 't' {
            if !num_buf.is_empty() {
                return None;
            }
            in_time = true;
            continue;
        }
        if ch.is_ascii_digit() {
            num_buf.push(ch);
            continue;
        }
        let val: i64 = num_buf.parse().ok()?;
        num_buf.clear();
        match ch.to_ascii_uppercase() {
            'W' if !in_time => weeks = weeks.checked_add(val)?,
            'D' if !in_time => days = days.checked_add(val)?,
            'H' if in_time => hours = hours.checked_add(val)?,
            'M' if in_time => minutes = minutes.checked_add(val)?,
            'S' if in_time => seconds = seconds.checked_add(val)?,
            _ => return None,
        }
        saw_component = true;
    }
    if !saw_component || !num_buf.is_empty() {
        return None;
    }
    let total_secs = weeks
        .checked_mul(7 * 86_400)?
        .checked_add(days.checked_mul(86_400)?)?
        .checked_add(hours.checked_mul(3_600)?)?
        .checked_add(minutes.checked_mul(60)?)?
        .checked_add(seconds)?;
    let signed = if neg {
        total_secs.checked_neg()?
    } else {
        total_secs
    };
    Some(Duration::seconds(signed))
}

pub fn parse_ics_datetime(
    raw: &str,
    tzid: Option<&str>,
    vtimezone_offset: Option<FixedOffset>,
) -> Option<(DateTime<Utc>, bool)> {
    let value = raw.trim();
    if value.is_empty() {
        return None;
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(value) {
        return Some((dt.with_timezone(&Utc), false));
    }
    if let Some(utc_body) = value.strip_suffix('Z').or_else(|| value.strip_suffix('z')) {
        if let Ok(naive) = NaiveDateTime::parse_from_str(utc_body, "%Y%m%dT%H%M%S") {
            return Some((Utc.from_utc_datetime(&naive), false));
        }
        if let Ok(naive) = NaiveDateTime::parse_from_str(utc_body, "%Y-%m-%dT%H:%M:%S") {
            return Some((Utc.from_utc_datetime(&naive), false));
        }
    }
    if value.len() == 8 && value.bytes().all(|b| b.is_ascii_digit()) {
        if let Ok(date) = NaiveDate::parse_from_str(value, "%Y%m%d") {
            let naive = date.and_hms_opt(0, 0, 0)?;
            return Some((localize_naive(naive, tzid, vtimezone_offset), true));
        }
    }
    if value.len() == 10 {
        if let Ok(date) = NaiveDate::parse_from_str(value, "%Y-%m-%d") {
            let naive = date.and_hms_opt(0, 0, 0)?;
            return Some((localize_naive(naive, tzid, vtimezone_offset), true));
        }
    }
    if let Ok(naive) = NaiveDateTime::parse_from_str(value, "%Y%m%dT%H%M%S")
        .or_else(|_| NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S"))
    {
        return Some((localize_naive(naive, tzid, vtimezone_offset), false));
    }
    None
}

fn localize_naive(
    naive: NaiveDateTime,
    tzid: Option<&str>,
    vtimezone_offset: Option<FixedOffset>,
) -> DateTime<Utc> {
    if let Some(tz) = tzid.and_then(resolve_iana_tz) {
        if let Some(dt) = tz.from_local_datetime(&naive).earliest() {
            return dt.with_timezone(&Utc);
        }
    }
    if let Some(offset) = vtimezone_offset {
        if let Some(dt) = offset.from_local_datetime(&naive).earliest() {
            return dt.with_timezone(&Utc);
        }
    }
    Utc.from_utc_datetime(&naive)
}

pub fn calendar_start_utc(calendar: &CalendarMetadata) -> Option<DateTime<Utc>> {
    if let Some(at) = calendar.starts_at_utc {
        return Some(at);
    }
    let raw = calendar.starts_at.as_deref()?;
    parse_ics_datetime(raw, calendar.tzid.as_deref(), None).map(|(at, _)| at)
}

pub fn calendar_end_utc(calendar: &CalendarMetadata) -> Option<DateTime<Utc>> {
    if let Some(at) = calendar.ends_at_utc {
        return Some(at);
    }
    if let Some(raw) = calendar.ends_at.as_deref() {
        if let Some((at, _)) = parse_ics_datetime(raw, calendar.tzid.as_deref(), None) {
            return Some(at);
        }
    }
    let start = calendar_start_utc(calendar)?;
    let all_day = calendar.all_day
        || calendar
            .starts_at
            .as_deref()
            .and_then(|raw| parse_ics_datetime(raw, calendar.tzid.as_deref(), None))
            .is_some_and(|(_, is_all_day)| is_all_day);
    if all_day {
        Some(start + Duration::days(1))
    } else {
        Some(start + Duration::hours(1))
    }
}

pub fn decode_ics_bytes(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() {
        return None;
    }
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return Some(String::from_utf8_lossy(rest).into_owned());
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        let (chunks, rem) = rest.as_chunks::<2>();
        if rem.is_empty() {
            let units: Vec<u16> = chunks
                .iter()
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            return Some(String::from_utf16_lossy(&units));
        }
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let (chunks, rem) = rest.as_chunks::<2>();
        if rem.is_empty() {
            let units: Vec<u16> = chunks
                .iter()
                .map(|c| u16::from_be_bytes([c[0], c[1]]))
                .collect();
            return Some(String::from_utf16_lossy(&units));
        }
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => Some(text.to_string()),
        Err(_) => Some(bytes.iter().map(|&b| char::from(b)).collect()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_iana_and_windows_tzid_to_utc() {
        let (london, all_day) =
            parse_ics_datetime("20260520T160000", Some("Europe/London"), None).unwrap();
        assert!(!all_day);
        assert_eq!(london.to_rfc3339(), "2026-05-20T15:00:00+00:00");

        let (eastern, _) =
            parse_ics_datetime("20260115T090000", Some("Eastern Standard Time"), None).unwrap();
        assert_eq!(eastern.to_rfc3339(), "2026-01-15T14:00:00+00:00");

        let (utc_val, _) = parse_ics_datetime("20260520T150000Z", None, None).unwrap();
        assert_eq!(utc_val.to_rfc3339(), "2026-05-20T15:00:00+00:00");

        let (day_val, is_all_day) = parse_ics_datetime("20260520", None, None).unwrap();
        assert!(is_all_day);
        assert_eq!(day_val.to_rfc3339(), "2026-05-20T00:00:00+00:00");
    }

    #[test]
    fn parses_vtimezone_fallback_offset_and_duration() {
        let offset = parse_ics_offset("+0200").unwrap();
        let (at, _) =
            parse_ics_datetime("20260520T110000", Some("Custom/Zone"), Some(offset)).unwrap();
        assert_eq!(at.to_rfc3339(), "2026-05-20T09:00:00+00:00");

        assert_eq!(parse_ics_duration("PT45M"), Some(Duration::minutes(45)));
        assert_eq!(
            parse_ics_duration("P1DT2H30M"),
            Some(Duration::seconds(86_400 + 7_200 + 1_800))
        );
        assert_eq!(parse_ics_duration("P1W"), Some(Duration::weeks(1)));
    }

    #[test]
    fn decodes_utf8_bom_and_utf16le_ics_bytes() {
        let mut bom = vec![0xEF, 0xBB, 0xBF];
        bom.extend_from_slice(b"BEGIN:VCALENDAR");
        assert_eq!(decode_ics_bytes(&bom).as_deref(), Some("BEGIN:VCALENDAR"));

        let mut utf16 = vec![0xFF, 0xFE];
        for unit in "BEGIN:VCALENDAR".encode_utf16() {
            utf16.extend_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(decode_ics_bytes(&utf16).as_deref(), Some("BEGIN:VCALENDAR"));
    }
}
