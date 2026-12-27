use mxr_core::id::MessageId;
use mxr_core::types::CalendarPartstat;
use mxr_sdk::types::{CalDavEventData, CalendarEventData, CalendarInviteData};
use ratatui::prelude::*;
use ratatui::widgets::*;
use std::collections::HashSet;

use crate::app::ActivePane;

pub struct CalendarInvitesView<'a> {
    pub entries: &'a [CalendarInviteData],
    pub events: &'a [CalendarEventData],
    pub caldav_events: &'a [CalDavEventData],
    pub caldav_host: Option<&'a str>,
    pub selected_index: usize,
    pub scroll_offset: usize,
    pub active_pane: &'a ActivePane,
    pub account_marks: crate::ui::account_mark::AccountMarks,
}

enum CalendarRow<'a> {
    Invite(&'a CalendarInviteData),
    Event(&'a CalendarEventData),
    CalDav(&'a CalDavEventData),
}

pub fn draw(
    frame: &mut Frame,
    area: Rect,
    view: &CalendarInvitesView<'_>,
    theme: &crate::theme::Theme,
) {
    let invite_ids: HashSet<&MessageId> = view.entries.iter().map(|i| &i.message_id).collect();
    let invite_uids: HashSet<&str> = view
        .entries
        .iter()
        .filter_map(|i| i.metadata.uid.as_deref())
        .filter(|u| !u.is_empty())
        .collect();
    let event_hrefs: HashSet<&str> = view
        .events
        .iter()
        .filter_map(|e| e.caldav_href.as_deref())
        .filter(|h| !h.is_empty())
        .collect();
    let event_uids: HashSet<&str> = view
        .events
        .iter()
        .map(|e| e.uid.as_str())
        .filter(|u| !u.is_empty())
        .collect();
    let mut rows: Vec<CalendarRow<'_>> = view.entries.iter().map(CalendarRow::Invite).collect();
    for event in view.events {
        if !invite_ids.contains(&event.message_id) {
            rows.push(CalendarRow::Event(event));
        }
    }
    for caldav in view.caldav_events {
        let dup_href = event_hrefs.contains(caldav.href.as_str());
        let dup_uid = !caldav.uid.is_empty()
            && (invite_uids.contains(caldav.uid.as_str())
                || event_uids.contains(caldav.uid.as_str()));
        if !dup_href && !dup_uid {
            rows.push(CalendarRow::CalDav(caldav));
        }
    }

    let is_focused = *view.active_pane == ActivePane::MailList;
    let title = match view.caldav_host {
        Some(host) if !host.is_empty() => format!(" Calendar ({host}) · {} ", rows.len()),
        _ => format!(" Calendar & Events ({}) ", rows.len()),
    };
    let block = Block::bordered()
        .title(title)
        .border_type(BorderType::Rounded)
        .border_style(theme.border_style(is_focused));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    if rows.is_empty() {
        let msg = Paragraph::new(vec![
            Line::from(""),
            Line::from(Span::styled(
                "  No calendar events or invites yet.",
                Style::default().fg(theme.text_muted),
            )),
            Line::from(""),
            Line::from(Span::styled(
                "  Connected CalDAV events, invites, and dated bookings in synced mail appear here.",
                Style::default().fg(theme.text_muted),
            )),
        ]);
        frame.render_widget(msg, inner);
        return;
    }

    let footer_height = 1u16;
    let list_height = inner.height.saturating_sub(footer_height) as usize;

    let chip_gap = Span::raw(" ".repeat(view.account_marks.column_width()));
    let mut lines = vec![Line::from(vec![
        chip_gap,
        Span::styled("  When             ", Style::default().fg(theme.text_muted)),
        Span::styled(
            "Event                          ",
            Style::default().fg(theme.text_muted),
        ),
        Span::styled(
            "Organizer            ",
            Style::default().fg(theme.text_muted),
        ),
        Span::styled("Status", Style::default().fg(theme.text_muted)),
    ])];

    let visible_rows = list_height.saturating_sub(1).max(1);
    let start = view.scroll_offset.min(rows.len().saturating_sub(1));
    let end = (start + visible_rows).min(rows.len());

    for (idx, row) in rows.iter().enumerate().take(end).skip(start) {
        let selected = idx == view.selected_index;
        let marker = if selected { "▌ " } else { "  " };
        let (account_id, when, summary, organizer, status, status_color, cancelled) = match row {
            CalendarRow::Invite(invite) => {
                let cancelled = is_cancelled(invite);
                let meta = &invite.metadata;
                let when = meta.starts_at_utc.map_or_else(
                    || format_when(meta.starts_at.as_deref()),
                    |at| {
                        if meta.all_day {
                            at.format("%a %b %-d").to_string()
                        } else {
                            at.with_timezone(&chrono::Local)
                                .format("%a %b %-d %H:%M")
                                .to_string()
                        }
                    },
                );
                let summary = meta
                    .summary
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("(no title)")
                    .to_string();
                let organizer = meta.organizer.as_ref().map_or_else(
                    || "—".to_string(),
                    |p| p.name.clone().unwrap_or_else(|| p.email.clone()),
                );
                let (status, status_color) = rsvp_label(invite, theme);
                (
                    Some(&invite.account_id),
                    when,
                    summary,
                    organizer,
                    status,
                    status_color,
                    cancelled,
                )
            }
            CalendarRow::Event(event) => {
                let cancelled = event.stage == "cancelled";
                let when = format_event_when(event);
                let summary = if event.title.trim().is_empty() {
                    "(no title)".to_string()
                } else {
                    event.title.clone()
                };
                let organizer = event
                    .organizer
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("—")
                    .to_string();
                let (status, status_color) = event_status_label(event, theme);
                (
                    Some(&event.account_id),
                    when,
                    summary,
                    organizer,
                    status,
                    status_color,
                    cancelled,
                )
            }
            CalendarRow::CalDav(caldav) => {
                let cancelled = caldav
                    .status
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case("CANCELLED"));
                let when = format_caldav_when(caldav);
                let summary = if caldav.title.trim().is_empty() {
                    "(no title)".to_string()
                } else {
                    caldav.title.clone()
                };
                let organizer = caldav
                    .organizer
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .or_else(|| caldav.location.as_deref().filter(|s| !s.trim().is_empty()))
                    .unwrap_or("—")
                    .to_string();
                let (status, status_color) = if cancelled {
                    ("Cancelled".to_string(), theme.error)
                } else {
                    ("CalDAV".to_string(), theme.accent)
                };
                (
                    None,
                    when,
                    summary,
                    organizer,
                    status,
                    status_color,
                    cancelled,
                )
            }
        };

        let summary_style = if cancelled {
            Style::default()
                .fg(theme.text_muted)
                .add_modifier(Modifier::CROSSED_OUT)
        } else {
            Style::default().fg(theme.text_primary)
        };
        let mut spans = vec![Span::raw(marker)];
        if let Some(account_id) = account_id {
            spans.extend(
                view.account_marks
                    .row_cell(account_id, theme)
                    .unwrap_or_default(),
            );
        } else if view.account_marks.column_width() > 0 {
            spans.push(Span::raw(" ".repeat(view.account_marks.column_width())));
        }
        spans.extend([
            Span::styled(
                format!("{:<16} ", truncate(&when, 16)),
                Style::default().fg(theme.accent),
            ),
            Span::styled(format!("{:<30} ", truncate(&summary, 30)), summary_style),
            Span::styled(
                format!("{:<20} ", truncate(&organizer, 20)),
                Style::default().fg(theme.text_muted),
            ),
            Span::styled(status, Style::default().fg(status_color)),
        ]);
        if selected {
            for span in &mut spans {
                span.style = span.style.add_modifier(Modifier::REVERSED);
            }
        }
        lines.push(Line::from(spans));
    }

    let footer = Line::from(Span::styled(
        "  i a accept · i m maybe · i d decline · x export .ics · enter open",
        Style::default().fg(theme.text_muted),
    ));

    let body_area = Rect {
        height: inner.height.saturating_sub(footer_height),
        ..inner
    };
    let footer_area = Rect {
        y: inner.y + inner.height.saturating_sub(footer_height),
        height: footer_height,
        ..inner
    };
    frame.render_widget(Paragraph::new(lines), body_area);
    frame.render_widget(Paragraph::new(footer), footer_area);
}

fn is_cancelled(invite: &CalendarInviteData) -> bool {
    let meta = &invite.metadata;
    meta.status
        .as_deref()
        .is_some_and(|s| s.eq_ignore_ascii_case("CANCELLED"))
        || meta
            .method
            .as_deref()
            .is_some_and(|m| m.eq_ignore_ascii_case("CANCEL"))
}

fn rsvp_label(invite: &CalendarInviteData, theme: &crate::theme::Theme) -> (String, Color) {
    if is_cancelled(invite) {
        return ("Cancelled".to_string(), theme.error);
    }
    match invite.metadata.viewer_partstat {
        Some(CalendarPartstat::Accepted) => ("Accepted".to_string(), theme.success),
        Some(CalendarPartstat::Declined) => ("Declined".to_string(), theme.error),
        Some(CalendarPartstat::Tentative) => ("Tentative".to_string(), theme.warning),
        Some(CalendarPartstat::Delegated) => ("Delegated".to_string(), theme.text_muted),
        Some(CalendarPartstat::NeedsAction) => ("Needs action".to_string(), theme.warning),
        None => ("—".to_string(), theme.text_muted),
    }
}

fn format_when(starts_at: Option<&str>) -> String {
    let Some(raw) = starts_at.map(str::trim).filter(|s| !s.is_empty()) else {
        return "—".to_string();
    };
    let cleaned = raw.trim_end_matches('Z');
    // iCal DATE-TIME: YYYYMMDDTHHMMSS
    if let Ok(dt) = chrono::NaiveDateTime::parse_from_str(cleaned, "%Y%m%dT%H%M%S") {
        return dt.format("%a %b %-d %H:%M").to_string();
    }
    // ISO 8601-ish: YYYY-MM-DDTHH:MM:SS
    if let Ok(dt) = chrono::NaiveDateTime::parse_from_str(cleaned, "%Y-%m-%dT%H:%M:%S") {
        return dt.format("%a %b %-d %H:%M").to_string();
    }
    // iCal DATE: YYYYMMDD (all-day)
    if let Ok(date) = chrono::NaiveDate::parse_from_str(cleaned, "%Y%m%d") {
        return date.format("%a %b %-d").to_string();
    }
    truncate(raw, 16)
}

fn format_event_when(event: &CalendarEventData) -> String {
    if let Some(ts) = event.starts_at_utc {
        if let Some(at) = chrono::DateTime::from_timestamp(ts, 0) {
            if event.all_day {
                return at.format("%a %b %-d").to_string();
            }
            return at
                .with_timezone(&chrono::Local)
                .format("%a %b %-d %H:%M")
                .to_string();
        }
    }
    format_when(event.starts_at_text.as_deref())
}

fn format_caldav_when(event: &CalDavEventData) -> String {
    if let Some(ts) = event.starts_at_utc {
        if let Some(at) = chrono::DateTime::from_timestamp(ts, 0) {
            if event.all_day {
                return at.format("%a %b %-d").to_string();
            }
            return at
                .with_timezone(&chrono::Local)
                .format("%a %b %-d %H:%M")
                .to_string();
        }
    }
    format_when(event.starts_at_text.as_deref())
}

fn event_status_label(event: &CalendarEventData, theme: &crate::theme::Theme) -> (String, Color) {
    let kind = match event.event_kind.as_str() {
        "meeting" => "Meeting",
        "appointment" => "Appointment",
        "reservation" => "Reservation",
        "ticket_or_social" => "Event",
        other => other,
    };
    let (stage, color) = match event.stage.as_str() {
        "cancelled" => ("Cancelled", theme.error),
        "updated" => ("Updated", theme.warning),
        "confirmed" => ("Confirmed", theme.success),
        "proposed" => ("Proposed", theme.warning),
        "invited" => ("Invited", theme.warning),
        "reminder" => ("Reminder", theme.accent),
        "rsvp_reply" => ("RSVP", theme.text_muted),
        other => (other, theme.text_muted),
    };
    (format!("{kind} · {stage}"), color)
}

fn truncate(s: &str, max: usize) -> String {
    let count = s.chars().count();
    if count <= max {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
        out.push('\u{2026}');
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mxr_core::id::{AccountId, CalendarInviteId, MessageId};
    use mxr_core::types::{CalendarMetadata, CalendarPerson};
    use mxr_test_support::render_to_string;

    fn invite(
        summary: &str,
        starts_at: Option<&str>,
        partstat: Option<CalendarPartstat>,
    ) -> CalendarInviteData {
        CalendarInviteData {
            id: CalendarInviteId::new(),
            account_id: AccountId::new(),
            message_id: MessageId::new(),
            metadata: CalendarMetadata {
                summary: Some(summary.to_string()),
                starts_at: starts_at.map(str::to_string),
                organizer: Some(CalendarPerson {
                    email: "alice@example.com".into(),
                    name: Some("Alice".into()),
                    uri: None,
                }),
                viewer_partstat: partstat,
                ..Default::default()
            },
            created_at: 0,
            updated_at: 0,
        }
    }

    #[test]
    fn populated_state_renders_summary_and_rsvp() {
        let entries = vec![
            invite(
                "Sprint planning",
                Some("20260526T140000Z"),
                Some(CalendarPartstat::Accepted),
            ),
            invite("1:1 w/ Bob", Some("20260527T093000Z"), None),
        ];
        let rendered = render_to_string(100, 12, |frame| {
            draw(
                frame,
                Rect::new(0, 0, 100, 12),
                &CalendarInvitesView {
                    entries: &entries,
                    events: &[],
                    caldav_events: &[],
                    caldav_host: None,
                    selected_index: 0,
                    scroll_offset: 0,
                    active_pane: &ActivePane::MailList,
                    account_marks: crate::ui::account_mark::AccountMarks::default(),
                },
                &crate::theme::Theme::default(),
            );
        });
        assert!(rendered.contains("Sprint planning"));
        assert!(rendered.contains("1:1 w/ Bob"));
        assert!(rendered.contains("Accepted"));
        assert!(rendered.contains("Alice"));
        assert!(rendered.contains("14:00"));
    }

    #[test]
    fn renders_detected_events_alongside_invites_without_duplicates() {
        let inv = invite(
            "Sprint planning",
            Some("20260526T140000Z"),
            Some(CalendarPartstat::Accepted),
        );
        let duplicate_event = CalendarEventData {
            id: "ev-dup".into(),
            account_id: inv.account_id.clone(),
            message_id: inv.message_id.clone(),
            thread_id: mxr_core::id::ThreadId::new(),
            source_kind: "ics".into(),
            event_kind: "meeting".into(),
            stage: "invited".into(),
            title: "Duplicate should hide".into(),
            starts_at_utc: Some(1_779_804_000),
            ends_at_utc: None,
            starts_at_text: None,
            ends_at_text: None,
            tzid: None,
            all_day: false,
            location_or_url: None,
            organizer: None,
            confirmation_ref: None,
            needs_rsvp: false,
            confidence: 1.0,
            uid: "dup@example.com".into(),
            caldav_href: None,
            caldav_etag: None,
            created_at: 0,
            updated_at: 0,
        };
        let extra_event = CalendarEventData {
            id: "ev-flight".into(),
            account_id: inv.account_id.clone(),
            message_id: MessageId::new(),
            thread_id: mxr_core::id::ThreadId::new(),
            source_kind: "schema_org".into(),
            event_kind: "reservation".into(),
            stage: "confirmed".into(),
            title: "Flight BA287 LHR to LIS".into(),
            starts_at_utc: Some(1_781_222_400),
            ends_at_utc: None,
            starts_at_text: None,
            ends_at_text: None,
            tzid: None,
            all_day: true,
            location_or_url: None,
            organizer: Some("British Airways".into()),
            confirmation_ref: Some("K7QX2M".into()),
            needs_rsvp: false,
            confidence: 0.96,
            uid: "ba287@mxr.local".into(),
            caldav_href: None,
            caldav_etag: None,
            created_at: 0,
            updated_at: 0,
        };
        let rendered = render_to_string(110, 12, |frame| {
            draw(
                frame,
                Rect::new(0, 0, 110, 12),
                &CalendarInvitesView {
                    entries: &[inv],
                    events: &[duplicate_event, extra_event],
                    caldav_events: &[CalDavEventData {
                        uid: "zoho-ev-1".into(),
                        href: "/caldav/bhekani/events/zoho-ev-1.ics".into(),
                        etag: Some("\"e1\"".into()),
                        title: "Dentist checkup".into(),
                        starts_at_utc: Some(1_781_308_800),
                        ends_at_utc: Some(1_781_312_400),
                        starts_at_text: None,
                        ends_at_text: None,
                        tzid: None,
                        all_day: false,
                        location: Some("Clinic".into()),
                        description: None,
                        organizer: Some("Dr. Smith".into()),
                        status: Some("CONFIRMED".into()),
                        recurrence_id: None,
                        rrule: None,
                    }],
                    caldav_host: Some("calendar.zoho.eu"),
                    selected_index: 1,
                    scroll_offset: 0,
                    active_pane: &ActivePane::MailList,
                    account_marks: crate::ui::account_mark::AccountMarks::default(),
                },
                &crate::theme::Theme::default(),
            );
        });
        assert!(rendered.contains("Sprint planning"));
        assert!(rendered.contains("Flight BA287 LHR to LIS"));
        assert!(rendered.contains("Dentist checkup"));
        assert!(rendered.contains("CalDAV"));
        assert!(rendered.contains("calendar.zoho.eu"));
        assert!(rendered.contains("Reservation · Confirmed"));
        assert!(rendered.contains("x export .ics"));
        assert!(!rendered.contains("Duplicate should hide"));
    }
}
