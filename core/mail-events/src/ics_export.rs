use chrono::{DateTime, Utc};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IcsExportInput<'a> {
    pub uid: &'a str,
    pub summary: &'a str,
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
    pub all_day: bool,
    pub location: Option<&'a str>,
    pub description: Option<&'a str>,
    pub url: Option<&'a str>,
    pub organizer_email: Option<&'a str>,
    pub organizer_name: Option<&'a str>,
    pub status: Option<&'a str>,
}

pub fn render_event_ics(input: &IcsExportInput<'_>, now: DateTime<Utc>) -> String {
    let mut lines = vec![
        "BEGIN:VCALENDAR".to_string(),
        "VERSION:2.0".to_string(),
        "PRODID:-//mxr//mail-events//EN".to_string(),
        "CALSCALE:GREGORIAN".to_string(),
        "METHOD:PUBLISH".to_string(),
        "BEGIN:VEVENT".to_string(),
        format!("UID:{}", escape_text(input.uid)),
        format!("DTSTAMP:{}", now.format("%Y%m%dT%H%M%SZ")),
    ];

    if input.all_day {
        lines.push(format!(
            "DTSTART;VALUE=DATE:{}",
            input.starts_at.format("%Y%m%d")
        ));
        lines.push(format!(
            "DTEND;VALUE=DATE:{}",
            input.ends_at.format("%Y%m%d")
        ));
    } else {
        lines.push(format!(
            "DTSTART:{}",
            input.starts_at.format("%Y%m%dT%H%M%SZ")
        ));
        lines.push(format!("DTEND:{}", input.ends_at.format("%Y%m%dT%H%M%SZ")));
    }

    lines.push(format!("SUMMARY:{}", escape_text(input.summary)));

    if let Some(location) = input.location.map(str::trim).filter(|s| !s.is_empty()) {
        lines.push(format!("LOCATION:{}", escape_text(location)));
    }
    if let Some(description) = input.description.map(str::trim).filter(|s| !s.is_empty()) {
        lines.push(format!("DESCRIPTION:{}", escape_text(description)));
    }
    if let Some(url) = input.url.map(str::trim).filter(|s| !s.is_empty()) {
        lines.push(format!("URL:{}", url.replace(['\r', '\n'], "")));
    }
    if let Some(email) = input
        .organizer_email
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let clean_email = email.replace(['\r', '\n', ':'], "");
        if let Some(name) = input
            .organizer_name
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let clean_name = name.replace(['\r', '\n', '"', ';', ':'], " ");
            lines.push(format!(
                "ORGANIZER;CN=\"{clean_name}\":mailto:{clean_email}"
            ));
        } else {
            lines.push(format!("ORGANIZER:mailto:{clean_email}"));
        }
    }
    if let Some(status) = input.status.map(str::trim).filter(|s| !s.is_empty()) {
        lines.push(format!("STATUS:{}", status.to_ascii_uppercase()));
    }

    lines.push("END:VEVENT".to_string());
    lines.push("END:VCALENDAR".to_string());

    let mut out = String::new();
    for line in lines {
        fold_line(&mut out, &line);
        out.push_str("\r\n");
    }
    out
}

fn escape_text(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            ';' => out.push_str("\\;"),
            ',' => out.push_str("\\,"),
            '\r' => {}
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out
}

fn fold_line(out: &mut String, line: &str) {
    let mut byte_count = 0usize;
    let mut limit = 75usize;
    for ch in line.chars() {
        let len = ch.len_utf8();
        if byte_count + len > limit && byte_count > 0 {
            out.push_str("\r\n ");
            byte_count = 1;
            limit = 75;
        }
        out.push(ch);
        byte_count += len;
    }
}
