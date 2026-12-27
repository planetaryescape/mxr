use crate::caldav::{normalize_collection_url, CalDavClient, CalDavError};
use crate::handler::calendar_events::export_message_ics;
use crate::handler::{HandlerError, HandlerResult};
use crate::state::AppState;
use chrono::{DateTime, Duration, Utc};
use mxr_core::id::MessageId;
use mxr_protocol::{
    CalDavConnectionData, CalDavEventData, CalDavStatusData, CalDavWriteData, ResponseData,
};
use mxr_store::CalendarEventRecord;

const SECRET_SERVICE: &str = "mxr/caldav";
const SECRET_ACCOUNT: &str = "password";

fn secrets() -> mxr_config::SecretStore {
    mxr_config::SecretStore::at_default_path()
}

fn secret_service() -> String {
    mxr_config::scoped_credential_service(SECRET_SERVICE)
}

fn saved_password() -> Option<String> {
    match secrets().get(&secret_service(), SECRET_ACCOUNT) {
        Ok(pw) => pw.filter(|pw| !pw.trim().is_empty()),
        Err(error) => {
            tracing::warn!(%error, "could not read the CalDAV password");
            None
        }
    }
}

fn save_password(password: &str) -> Result<(), HandlerError> {
    secrets()
        .set(&secret_service(), SECRET_ACCOUNT, password)
        .map_err(|error| HandlerError::from(format!("could not save the CalDAV password: {error}")))
}

fn remove_password() -> Result<(), HandlerError> {
    secrets()
        .remove(&secret_service(), SECRET_ACCOUNT)
        .map_err(|error| {
            HandlerError::from(format!("could not remove the CalDAV password: {error}"))
        })
}

fn connected_client(state: &AppState) -> Option<CalDavClient> {
    let cfg = state.config_snapshot().calendar;
    let url = cfg.caldav_url?;
    let username = cfg.caldav_username?;
    let password = saved_password()?;
    match CalDavClient::new(&url, &username, &password) {
        Ok(client) => Some(client),
        Err(error) => {
            tracing::warn!(%error, "the saved CalDAV connection is not usable");
            None
        }
    }
}

fn require_connected(state: &AppState) -> Result<CalDavClient, HandlerError> {
    connected_client(state).ok_or_else(|| {
        HandlerError::InvalidRequest(
            "CalDAV is not connected: run `mxr invites caldav connect <URL> --username <USER>` first"
                .into(),
        )
    })
}

fn map_error(error: CalDavError) -> HandlerError {
    match error {
        CalDavError::InvalidUrl(_)
        | CalDavError::Unauthorized
        | CalDavError::TooLarge
        | CalDavError::NotCalDav(_)
        | CalDavError::Redirected(_) => HandlerError::InvalidRequest(error.to_string()),
        CalDavError::NotFound(_) => HandlerError::NotFound(error.to_string()),
        CalDavError::Conflict => {
            HandlerError::Core(mxr_core::MxrError::Conflict(error.to_string()))
        }
        CalDavError::Http { .. } | CalDavError::Server { .. } => {
            HandlerError::Message(error.to_string())
        }
    }
}

pub(in crate::handler) async fn status(state: &AppState) -> HandlerResult {
    let cfg = state.config_snapshot().calendar;
    let url = cfg.caldav_url;
    let username = cfg.caldav_username;
    let connected = url.is_some() && username.is_some() && saved_password().is_some();
    let host = url
        .as_deref()
        .and_then(|raw| normalize_collection_url(raw).ok())
        .and_then(|u| u.host_str().map(str::to_string));
    let synced_events = state.store.count_caldav_synced_events().await?;
    Ok(ResponseData::CalDavStatus {
        status: CalDavStatusData {
            connected,
            url,
            host,
            username,
            synced_events,
        },
    })
}

pub(in crate::handler) async fn set_connection(
    state: &AppState,
    connection: Option<&CalDavConnectionData>,
) -> HandlerResult {
    match connection {
        Some(conn) => {
            let url = normalize_collection_url(&conn.url).map_err(map_error)?;
            let username = conn.username.trim().to_string();
            let password = conn.password.trim().to_string();
            let client =
                CalDavClient::new(url.as_str(), &username, &password).map_err(map_error)?;
            client.verify().await.map_err(map_error)?;
            let prev = state.config_snapshot().calendar;
            let _ = remove_password();
            let saved_url = url.to_string();
            state
                .mutate_config(|config| {
                    config.calendar.caldav_url = Some(saved_url);
                    config.calendar.caldav_username = Some(username);
                })
                .await
                .map_err(HandlerError::from)?;
            if let Err(err) = save_password(&password) {
                let _ = state
                    .mutate_config(|config| {
                        config.calendar.caldav_url = prev.caldav_url;
                        config.calendar.caldav_username = prev.caldav_username;
                    })
                    .await;
                return Err(err);
            }
            tracing::info!(host = %client.host(), "CalDAV calendar connected");
        }
        None => {
            remove_password()?;
            state
                .mutate_config(|config| {
                    config.calendar.caldav_url = None;
                    config.calendar.caldav_username = None;
                })
                .await
                .map_err(HandlerError::from)?;
            tracing::info!("CalDAV calendar disconnected");
        }
    }
    status(state).await
}

pub(in crate::handler) async fn list_events(
    state: &AppState,
    start_utc: Option<i64>,
    end_utc: Option<i64>,
    limit: u32,
) -> HandlerResult {
    let Some(client) = connected_client(state) else {
        return Ok(ResponseData::CalDavEvents {
            events: Vec::new(),
            connected: false,
            host: None,
        });
    };

    let now = Utc::now();
    let start = start_utc
        .and_then(|ts| DateTime::from_timestamp(ts, 0))
        .unwrap_or_else(|| now - Duration::days(60));
    let end = end_utc
        .and_then(|ts| DateTime::from_timestamp(ts, 0))
        .unwrap_or_else(|| now + Duration::days(180));
    let (start, end) = if end <= start {
        (start, start + Duration::days(180))
    } else {
        (start, end)
    };
    let cap = if limit == 0 {
        200usize
    } else {
        (limit as usize).clamp(1, 500)
    };

    let raw_resources = client
        .list_events(start, end, cap)
        .await
        .map_err(map_error)?;
    let mut events = Vec::new();
    for resource in raw_resources {
        events.extend(expand_caldav_resource(&resource, start, end));
    }

    events.sort_by_key(|ev| {
        (
            ev.starts_at_utc.is_none(),
            ev.starts_at_utc.unwrap_or(i64::MAX),
        )
    });
    events.truncate(cap);

    Ok(ResponseData::CalDavEvents {
        events,
        connected: true,
        host: Some(client.host()),
    })
}

fn expand_caldav_resource(
    resource: &crate::caldav::CalDavRawResource,
    window_start: DateTime<Utc>,
    window_end: DateTime<Utc>,
) -> Vec<CalDavEventData> {
    let parsed = mxr_mail_parse::parse_ics_vevents(&resource.calendar_data);
    let mut raw_events = Vec::with_capacity(parsed.len());
    for meta in parsed {
        let uid = meta
            .uid
            .filter(|u| !u.trim().is_empty())
            .unwrap_or_else(|| resource.href.clone());
        let title = meta
            .summary
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "(Untitled event)".to_string());
        let organizer = meta.organizer.map(|org| {
            org.name
                .filter(|n| !n.trim().is_empty())
                .unwrap_or(org.email)
        });
        let description = meta.description.map(|desc| {
            let trimmed = desc.trim();
            if trimmed.chars().count() > 2000 {
                let mut short: String = trimmed.chars().take(2000).collect();
                short.push('…');
                short
            } else {
                trimmed.to_string()
            }
        });
        raw_events.push(CalDavEventData {
            uid,
            href: resource.href.clone(),
            etag: resource.etag.clone(),
            title,
            starts_at_utc: meta.starts_at_utc.map(|dt| dt.timestamp()),
            ends_at_utc: meta.ends_at_utc.map(|dt| dt.timestamp()),
            starts_at_text: meta.starts_at,
            ends_at_text: meta.ends_at,
            tzid: meta.tzid,
            all_day: meta.all_day,
            location: meta.location.filter(|s| !s.trim().is_empty()),
            description: description.filter(|s| !s.is_empty()),
            organizer: organizer.filter(|s| !s.trim().is_empty()),
            status: meta.status.filter(|s| !s.trim().is_empty()),
            recurrence_id: meta.recurrence_id.filter(|s| !s.trim().is_empty()),
            rrule: meta.rrule.filter(|s| !s.trim().is_empty()),
        });
    }

    let mut override_timestamps: std::collections::HashSet<(String, i64)> =
        std::collections::HashSet::new();
    for ev in &raw_events {
        if let Some(rec_id) = ev.recurrence_id.as_deref() {
            if let Some(ts) = parse_ical_timestamp(rec_id, ev.tzid.as_deref()) {
                override_timestamps.insert((ev.uid.clone(), ts));
            }
        }
    }

    let mut expanded = Vec::new();
    for ev in raw_events {
        if ev.recurrence_id.is_some() {
            expanded.push(ev);
            continue;
        }
        if let Some(rrule) = ev.rrule.as_deref() {
            if let Some(occurrences) =
                expand_rrule_event(&ev, rrule, window_start, window_end, &override_timestamps)
            {
                expanded.extend(occurrences);
                continue;
            }
        }
        expanded.push(ev);
    }
    expanded
}

fn parse_ical_timestamp(raw: &str, tzid: Option<&str>) -> Option<i64> {
    mxr_core::calendar_time::parse_ics_datetime(raw, tzid, None).map(|(dt, _)| dt.timestamp())
}

fn parse_weekday_code(code: &str) -> Option<chrono::Weekday> {
    let trimmed = code.trim();
    let suffix = if trimmed.len() >= 2 {
        &trimmed[trimmed.len() - 2..]
    } else {
        trimmed
    };
    match suffix {
        "MO" => Some(chrono::Weekday::Mon),
        "TU" => Some(chrono::Weekday::Tue),
        "WE" => Some(chrono::Weekday::Wed),
        "TH" => Some(chrono::Weekday::Thu),
        "FR" => Some(chrono::Weekday::Fri),
        "SA" => Some(chrono::Weekday::Sat),
        "SU" => Some(chrono::Weekday::Sun),
        _ => None,
    }
}

fn add_months_clamped(dt: DateTime<Utc>, months: u32) -> Option<DateTime<Utc>> {
    use chrono::{Datelike, NaiveDate, Timelike};
    let total_months = (dt.year() * 12 + (dt.month0() as i32)) + months as i32;
    let target_year = total_months.div_euclid(12);
    let target_month = (total_months.rem_euclid(12) + 1) as u32;
    let mut day = dt.day();
    let date = loop {
        if let Some(d) = NaiveDate::from_ymd_opt(target_year, target_month, day) {
            break d;
        }
        if day <= 1 {
            return None;
        }
        day -= 1;
    };
    let naive = date.and_hms_opt(dt.hour(), dt.minute(), dt.second())?;
    Some(DateTime::from_naive_utc_and_offset(naive, Utc))
}

fn expand_rrule_event(
    master: &CalDavEventData,
    rrule: &str,
    window_start: DateTime<Utc>,
    window_end: DateTime<Utc>,
    overrides: &std::collections::HashSet<(String, i64)>,
) -> Option<Vec<CalDavEventData>> {
    use chrono::Datelike;

    let start_ts = master.starts_at_utc?;
    let start_dt = DateTime::from_timestamp(start_ts, 0)?;
    let duration = master
        .ends_at_utc
        .map(|end_ts| Duration::seconds((end_ts - start_ts).max(0)));

    let mut freq: Option<&str> = None;
    let mut interval: u32 = 1;
    let mut count: Option<usize> = None;
    let mut until: Option<DateTime<Utc>> = None;
    let mut byday: Vec<chrono::Weekday> = Vec::new();

    for part in rrule.split(';') {
        let Some((k, v)) = part.split_once('=') else {
            continue;
        };
        match k.trim().to_ascii_uppercase().as_str() {
            "FREQ" => freq = Some(v.trim()),
            "INTERVAL" => {
                if let Ok(n) = v.trim().parse::<u32>() {
                    interval = n.max(1);
                }
            }
            "COUNT" => {
                if let Ok(n) = v.trim().parse::<usize>() {
                    count = Some(n);
                }
            }
            "UNTIL" => {
                until = mxr_core::calendar_time::parse_ics_datetime(v.trim(), None, None)
                    .map(|(dt, _)| dt);
            }
            "BYDAY" => {
                for code in v.split(',') {
                    if let Some(wd) = parse_weekday_code(code) {
                        if !byday.contains(&wd) {
                            byday.push(wd);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    let freq = freq?.to_ascii_uppercase();
    if !matches!(freq.as_str(), "DAILY" | "WEEKLY" | "MONTHLY" | "YEARLY") {
        return None;
    }

    let effective_end = match until {
        Some(u) if u < window_end => u,
        _ => window_end,
    };

    let mut out = Vec::new();
    let mut generated = 0usize;
    let max_iterations = 2000usize;
    let mut step = 0u32;

    while step < max_iterations as u32 {
        let candidates: Vec<DateTime<Utc>> = match freq.as_str() {
            "DAILY" => vec![start_dt + Duration::days(i64::from(step) * i64::from(interval))],
            "WEEKLY" => {
                if byday.is_empty() {
                    vec![start_dt + Duration::weeks(i64::from(step) * i64::from(interval))]
                } else {
                    let week_start =
                        start_dt + Duration::weeks(i64::from(step) * i64::from(interval));
                    let start_wd = week_start.weekday().num_days_from_monday() as i64;
                    let monday = week_start - Duration::days(start_wd);
                    let mut days = Vec::new();
                    for offset in 0..7i64 {
                        let candidate = monday + Duration::days(offset);
                        if candidate >= start_dt && byday.contains(&candidate.weekday()) {
                            days.push(candidate);
                        }
                    }
                    days
                }
            }
            "MONTHLY" => match add_months_clamped(start_dt, step.saturating_mul(interval)) {
                Some(dt) => vec![dt],
                None => break,
            },
            "YEARLY" => match add_months_clamped(start_dt, step.saturating_mul(interval * 12)) {
                Some(dt) => vec![dt],
                None => break,
            },
            _ => break,
        };

        if candidates.is_empty() {
            step += 1;
            continue;
        }
        let earliest = candidates[0];
        if earliest > effective_end {
            break;
        }

        for occ_start in candidates {
            if occ_start > effective_end {
                break;
            }
            if let Some(max_count) = count {
                if generated >= max_count {
                    return Some(out);
                }
            }
            generated += 1;

            let occ_ts = occ_start.timestamp();
            let occ_end_dt = duration.map(|d| occ_start + d);
            let occ_end_ts = occ_end_dt.map(|d| d.timestamp());
            let overlaps =
                occ_start <= window_end && occ_end_dt.unwrap_or(occ_start) >= window_start;

            if overlaps && !overrides.contains(&(master.uid.clone(), occ_ts)) {
                let mut instance = master.clone();
                instance.starts_at_utc = Some(occ_ts);
                instance.ends_at_utc = occ_end_ts;
                instance.starts_at_text = Some(occ_start.to_rfc3339());
                instance.ends_at_text = occ_end_dt.map(|d| d.to_rfc3339());
                instance.recurrence_id = Some(occ_start.format("%Y%m%dT%H%M%SZ").to_string());
                out.push(instance);
                if out.len() >= 500 {
                    return Some(out);
                }
            }
        }
        step += 1;
    }

    Some(out)
}

async fn load_or_build_calendar_event(
    state: &AppState,
    message_id: &MessageId,
) -> Result<(CalendarEventRecord, bool), HandlerError> {
    if let Some(existing) = state
        .store
        .get_calendar_event_for_message(message_id)
        .await?
    {
        return Ok((existing, false));
    }
    let Some(invite) = state
        .store
        .get_calendar_invite_for_message(message_id)
        .await?
    else {
        return Err(HandlerError::NotFound(format!(
            "Calendar event not found for message {message_id}"
        )));
    };
    let envelope = state.store.get_envelope(message_id).await?;
    let thread_id = envelope.as_ref().map_or_else(
        || mxr_core::id::ThreadId::from_provider_id("caldav", &message_id.as_str()),
        |e| e.thread_id.clone(),
    );
    let meta = &invite.metadata;
    let stage = match meta
        .method
        .as_deref()
        .map(str::to_ascii_uppercase)
        .as_deref()
    {
        Some("CANCEL") => "cancelled",
        Some("REPLY") => "rsvp_reply",
        Some("COUNTER") => "proposed",
        Some("PUBLISH") => "confirmed",
        _ => "invited",
    };
    let uid = meta
        .uid
        .clone()
        .filter(|u| !u.trim().is_empty())
        .unwrap_or_else(|| format!("mxr-event-{message_id}@mxr.local"));
    let title = meta
        .summary
        .clone()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| envelope.as_ref().map(|e| e.subject.clone()))
        .unwrap_or_else(|| "Calendar event".to_string());
    let now = Utc::now().timestamp();
    let record = CalendarEventRecord {
        id: format!("cal-ev:{message_id}"),
        account_id: invite.account_id.clone(),
        message_id: message_id.clone(),
        thread_id,
        source_kind: "ics".to_string(),
        event_kind: "meeting".to_string(),
        stage: stage.to_string(),
        title,
        starts_at_utc: mxr_core::calendar_time::calendar_start_utc(meta),
        ends_at_utc: mxr_core::calendar_time::calendar_end_utc(meta),
        starts_at_text: meta.starts_at.clone(),
        ends_at_text: meta.ends_at.clone(),
        tzid: meta.tzid.clone(),
        all_day: meta.all_day,
        location_or_url: meta.location.clone(),
        organizer: meta.organizer.as_ref().map(|o| o.email.clone()),
        confirmation_ref: None,
        needs_rsvp: meta.rsvp_requested,
        confidence: 1.0,
        uid,
        input_fingerprint: String::new(),
        model: None,
        caldav_href: None,
        caldav_etag: None,
        created_at: now,
        updated_at: now,
    };
    Ok((record, true))
}

fn push_warnings(record: &CalendarEventRecord) -> Vec<String> {
    let mut warnings = Vec::new();
    if record.source_kind == "classified" {
        warnings.push(
            "Detected from email wording rather than an .ics invite; check date and time before pushing."
                .into(),
        );
    }
    if matches!(record.stage.as_str(), "proposed" | "invited") {
        warnings.push("Event is not yet confirmed or accepted.".into());
    }
    if record.stage == "cancelled" {
        warnings.push(
            "Event is marked cancelled; consider removing it from your CalDAV calendar instead."
                .into(),
        );
    }
    warnings
}

pub(in crate::handler) async fn push_event(
    state: &AppState,
    message_id: &MessageId,
    dry_run: bool,
    force: bool,
) -> HandlerResult {
    let client = require_connected(state)?;
    let (mut record, is_new) = load_or_build_calendar_event(state, message_id).await?;
    let (ics, _filename) = export_message_ics(state, message_id).await?;
    let target = client
        .target_url(&record.uid, record.caldav_href.as_deref())
        .map_err(map_error)?;
    let action = if record.caldav_href.is_some() {
        "update"
    } else {
        "create"
    };
    let warnings = push_warnings(&record);
    let ics_bytes = u64::try_from(ics.len()).unwrap_or(u64::MAX);

    if dry_run {
        return Ok(ResponseData::CalDavWrite {
            result: CalDavWriteData {
                message_id: message_id.clone(),
                action: action.to_string(),
                dry_run: true,
                uid: record.uid,
                title: record.title,
                stage: record.stage,
                source_kind: record.source_kind,
                target_url: target.to_string(),
                href: record.caldav_href,
                etag: record.caldav_etag,
                created: false,
                ics_bytes,
                warnings,
            },
        });
    }

    let put = client
        .put_event(
            &ics,
            &record.uid,
            record.caldav_href.as_deref(),
            record.caldav_etag.as_deref(),
            force,
        )
        .await
        .map_err(map_error)?;
    if is_new {
        record.caldav_href = Some(put.href.clone());
        record.caldav_etag = put.etag.clone();
        state.store.upsert_calendar_event(&record).await?;
    } else {
        state
            .store
            .update_calendar_event_caldav(
                &record.account_id,
                message_id,
                Some(&put.href),
                put.etag.as_deref(),
            )
            .await?;
    }

    Ok(ResponseData::CalDavWrite {
        result: CalDavWriteData {
            message_id: message_id.clone(),
            action: action.to_string(),
            dry_run: false,
            uid: record.uid,
            title: record.title,
            stage: record.stage,
            source_kind: record.source_kind,
            target_url: target.to_string(),
            href: Some(put.href),
            etag: put.etag,
            created: put.created,
            ics_bytes,
            warnings,
        },
    })
}

pub(in crate::handler) async fn delete_event(
    state: &AppState,
    message_id: &MessageId,
    dry_run: bool,
    force: bool,
) -> HandlerResult {
    let client = require_connected(state)?;
    let record = state
        .store
        .get_calendar_event_for_message(message_id)
        .await?
        .ok_or_else(|| {
            HandlerError::NotFound(format!("Calendar event not found for message {message_id}"))
        })?;
    let Some(href) = record
        .caldav_href
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    else {
        return Err(HandlerError::InvalidRequest(
            "This calendar event has not been pushed to CalDAV yet".into(),
        ));
    };
    let target = client
        .target_url(&record.uid, Some(href))
        .map_err(map_error)?;
    if dry_run {
        return Ok(ResponseData::CalDavWrite {
            result: CalDavWriteData {
                message_id: message_id.clone(),
                action: "delete".to_string(),
                dry_run: true,
                uid: record.uid,
                title: record.title,
                stage: record.stage,
                source_kind: record.source_kind,
                target_url: target.to_string(),
                href: Some(href.to_string()),
                etag: record.caldav_etag,
                created: false,
                ics_bytes: 0,
                warnings: Vec::new(),
            },
        });
    }

    client
        .delete_event(href, record.caldav_etag.as_deref(), force)
        .await
        .map_err(map_error)?;
    state
        .store
        .update_calendar_event_caldav(&record.account_id, message_id, None, None)
        .await?;

    Ok(ResponseData::CalDavWrite {
        result: CalDavWriteData {
            message_id: message_id.clone(),
            action: "delete".to_string(),
            dry_run: false,
            uid: record.uid,
            title: record.title,
            stage: record.stage,
            source_kind: record.source_kind,
            target_url: target.to_string(),
            href: None,
            etag: None,
            created: false,
            ics_bytes: 0,
            warnings: Vec::new(),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mxr_core::id::{AccountId, ThreadId};

    fn sample_event(source_kind: &str, stage: &str) -> CalendarEventRecord {
        CalendarEventRecord {
            id: "cal-ev:msg-1".into(),
            account_id: AccountId::new(),
            message_id: MessageId::new(),
            thread_id: ThreadId::new(),
            source_kind: source_kind.into(),
            event_kind: "meeting".into(),
            stage: stage.into(),
            title: "Design review".into(),
            starts_at_utc: None,
            ends_at_utc: None,
            starts_at_text: None,
            ends_at_text: None,
            tzid: None,
            all_day: false,
            location_or_url: None,
            organizer: None,
            confirmation_ref: None,
            needs_rsvp: false,
            confidence: 0.9,
            uid: "uid-1@example.com".into(),
            input_fingerprint: String::new(),
            model: None,
            caldav_href: None,
            caldav_etag: None,
            created_at: 0,
            updated_at: 0,
        }
    }

    #[test]
    fn confirmed_ics_event_has_no_push_warnings() {
        let warnings = push_warnings(&sample_event("ics", "confirmed"));
        assert!(warnings.is_empty());
    }

    #[test]
    fn classified_proposed_event_warns_about_source_and_stage() {
        let warnings = push_warnings(&sample_event("classified", "proposed"));
        assert_eq!(warnings.len(), 2);
        assert!(warnings[0].contains("email wording"));
        assert!(warnings[1].contains("not yet confirmed"));
    }

    #[test]
    fn cancelled_event_warns_to_remove_instead() {
        let warnings = push_warnings(&sample_event("ics", "cancelled"));
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("cancelled"));
    }

    #[test]
    fn conflict_maps_to_conflict_error_code() {
        let response = map_error(CalDavError::Conflict).into_response();
        assert!(matches!(
            response,
            mxr_protocol::Response::Error { code, .. } if code == "conflict"
        ));
    }

    #[test]
    fn caldav_connect_preview_push_conflict_delete_and_disconnect() {
        use base64::Engine as _;
        use wiremock::matchers::{header, method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        const PASSWORD: &str = "caldav-test-secret-xyz";
        let dir = tempfile::tempdir().expect("temp dir");
        let config_dir = dir.path().join("config");
        std::fs::create_dir_all(&config_dir).expect("config dir");
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("runtime");

        temp_env::with_vars(
            [
                ("MXR_CONFIG_DIR", Some(config_dir.as_os_str())),
                ("MXR_DATA_DIR", Some(dir.path().join("data").as_os_str())),
                (
                    "MXR_SOCKET_PATH",
                    Some(dir.path().join("mxr.sock").as_os_str()),
                ),
                (
                    "MXR_SECRETS_PATH",
                    Some(config_dir.join("secrets.toml").as_os_str()),
                ),
                ("MXR_INSTANCE", Some("mxr".as_ref())),
                ("MXR_KEYCHAIN", Some("off".as_ref())),
            ],
            || {
                runtime.block_on(async {
                    let (state, _) = AppState::in_memory_with_fake().await.expect("state");
                    let account_id = state.default_account_id();
                    let msg_id = MessageId::new();
                    let thread_id = ThreadId::new();
                    state
                        .store
                        .upsert_envelope(&mxr_core::types::Envelope {
                            id: msg_id.clone(),
                            account_id: account_id.clone(),
                            provider_id: "caldav-e2e-1".into(),
                            thread_id: thread_id.clone(),
                            message_id_header: None,
                            in_reply_to: None,
                            references: Vec::new(),
                            from: mxr_core::types::Address {
                                name: Some("Alice".into()),
                                email: "alice@example.com".into(),
                            },
                            to: vec![mxr_core::types::Address {
                                name: None,
                                email: "bk@example.com".into(),
                            }],
                            cc: Vec::new(),
                            bcc: Vec::new(),
                            subject: "Design review".into(),
                            date: Utc::now(),
                            flags: mxr_core::types::MessageFlags::empty(),
                            snippet: String::new(),
                            has_attachments: false,
                            size_bytes: 100,
                            unsubscribe: mxr_core::types::UnsubscribeMethod::None,
                            link_count: 0,
                            body_word_count: 10,
                            label_provider_ids: Vec::new(),
                            keywords: std::collections::BTreeSet::new(),
                        })
                        .await
                        .expect("upsert envelope");
                    let mut event = sample_event("classified", "proposed");
                    event.account_id = account_id;
                    event.message_id = msg_id.clone();
                    event.thread_id = thread_id;
                    event.starts_at_utc =
                        Some(chrono::DateTime::from_timestamp(1_800_000_000, 0).expect("ts"));
                    event.ends_at_utc =
                        Some(chrono::DateTime::from_timestamp(1_800_003_600, 0).expect("ts"));
                    event.uid = "e2e-uid@mxr.local".into();
                    state
                        .store
                        .upsert_calendar_event(&event)
                        .await
                        .expect("upsert event");

                    let err = push_event(&state, &msg_id, true, false)
                        .await
                        .expect_err("must require connection");
                    assert!(err.to_string().contains("not connected"), "{err}");

                    let server = MockServer::start().await;
                    let valid_auth = format!(
                        "Basic {}",
                        base64::engine::general_purpose::STANDARD
                            .encode(format!("bk@example.com:{PASSWORD}"))
                    );
                    Mock::given(method("OPTIONS"))
                        .and(path("/dav/work/"))
                        .and(header("authorization", valid_auth.as_str()))
                        .respond_with(
                            ResponseTemplate::new(200)
                                .insert_header("DAV", "1, 2, calendar-access"),
                        )
                        .with_priority(1)
                        .mount(&server)
                        .await;
                    Mock::given(method("OPTIONS"))
                        .and(path("/dav/work/"))
                        .respond_with(ResponseTemplate::new(401))
                        .with_priority(2)
                        .mount(&server)
                        .await;

                    let bad = set_connection(
                        &state,
                        Some(&CalDavConnectionData {
                            url: format!("{}/dav/work", server.uri()),
                            username: "bk@example.com".into(),
                            password: "wrong".into(),
                        }),
                    )
                    .await
                    .expect_err("bad password rejected");
                    assert!(bad.to_string().contains("rejected credentials"), "{bad}");
                    assert!(state.config_snapshot().calendar.caldav_url.is_none());

                    let ResponseData::CalDavStatus { status: connected } = set_connection(
                        &state,
                        Some(&CalDavConnectionData {
                            url: format!("{}/dav/work", server.uri()),
                            username: "bk@example.com".into(),
                            password: PASSWORD.into(),
                        }),
                    )
                    .await
                    .expect("connect") else {
                        panic!("expected CalDavStatus");
                    };
                    assert!(connected.connected);
                    assert_eq!(connected.synced_events, 0);
                    let config_text =
                        std::fs::read_to_string(mxr_config::config_file_path()).unwrap_or_default();
                    assert!(!config_text.contains(PASSWORD));

                    let ResponseData::CalDavWrite { result: preview } =
                        push_event(&state, &msg_id, true, false)
                            .await
                            .expect("dry run push")
                    else {
                        panic!("expected CalDavWrite");
                    };
                    assert!(preview.dry_run);
                    assert_eq!(preview.action, "create");
                    assert_eq!(preview.warnings.len(), 2);

                    let expected_path = "/dav/work/e2e-uid@mxr.local.ics";
                    Mock::given(method("PUT"))
                        .and(path(expected_path))
                        .and(header("authorization", valid_auth.as_str()))
                        .and(header("if-none-match", "*"))
                        .respond_with(ResponseTemplate::new(201).insert_header("ETag", "\"v1\""))
                        .expect(1)
                        .mount(&server)
                        .await;

                    let ResponseData::CalDavWrite { result: created } =
                        push_event(&state, &msg_id, false, false)
                            .await
                            .expect("create push")
                    else {
                        panic!("expected CalDavWrite");
                    };
                    assert!(!created.dry_run);
                    assert!(created.created);
                    assert_eq!(created.etag.as_deref(), Some("\"v1\""));

                    let ResponseData::CalDavStatus { status: after_push } =
                        super::status(&state).await.expect("status after push")
                    else {
                        panic!("expected CalDavStatus");
                    };
                    assert_eq!(after_push.synced_events, 1);

                    Mock::given(method("PUT"))
                        .and(path(expected_path))
                        .and(header("if-match", "\"v1\""))
                        .respond_with(ResponseTemplate::new(412))
                        .expect(1)
                        .mount(&server)
                        .await;

                    let conflict = push_event(&state, &msg_id, false, false)
                        .await
                        .expect_err("etag conflict");
                    assert!(matches!(
                        conflict.into_response(),
                        mxr_protocol::Response::Error { code, .. } if code == "conflict"
                    ));

                    Mock::given(method("DELETE"))
                        .and(path(expected_path))
                        .and(header("if-match", "\"v1\""))
                        .respond_with(ResponseTemplate::new(204))
                        .expect(1)
                        .mount(&server)
                        .await;

                    let ResponseData::CalDavWrite { result: deleted } =
                        delete_event(&state, &msg_id, false, false)
                            .await
                            .expect("delete event")
                    else {
                        panic!("expected CalDavWrite");
                    };
                    assert_eq!(deleted.action, "delete");
                    assert!(deleted.href.is_none());

                    let ResponseData::CalDavStatus { status } =
                        set_connection(&state, None).await.expect("disconnect")
                    else {
                        panic!("expected CalDavStatus");
                    };
                    assert!(!status.connected);
                    assert_eq!(status.synced_events, 0);
                });
            },
        );
        let secrets = std::fs::read_to_string(config_dir.join("secrets.toml")).unwrap_or_default();
        assert!(!secrets.contains(PASSWORD));
    }

    #[test]
    fn expands_recurring_caldav_series_and_respects_overrides() {
        let resource = crate::caldav::CalDavRawResource {
            href: "/calendars/me/weekly.ics".to_string(),
            etag: Some("\"r1\"".to_string()),
            calendar_data: concat!(
                "BEGIN:VCALENDAR\r\n",
                "VERSION:2.0\r\n",
                "BEGIN:VEVENT\r\n",
                "UID:weekly-standup@example.com\r\n",
                "SUMMARY:Weekly Standup\r\n",
                "DTSTART:20260105T090000Z\r\n",
                "DTEND:20260105T093000Z\r\n",
                "RRULE:FREQ=WEEKLY\r\n",
                "END:VEVENT\r\n",
                "BEGIN:VEVENT\r\n",
                "UID:weekly-standup@example.com\r\n",
                "RECURRENCE-ID:20261214T090000Z\r\n",
                "SUMMARY:Weekly Standup (Moved)\r\n",
                "DTSTART:20261215T110000Z\r\n",
                "DTEND:20261215T113000Z\r\n",
                "END:VEVENT\r\n",
                "END:VCALENDAR\r\n"
            )
            .to_string(),
        };
        let window_start = DateTime::parse_from_rfc3339("2026-12-01T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let window_end = DateTime::parse_from_rfc3339("2026-12-31T23:59:59Z")
            .unwrap()
            .with_timezone(&Utc);

        let expanded = expand_caldav_resource(&resource, window_start, window_end);
        assert_eq!(expanded.len(), 4);
        assert!(expanded
            .iter()
            .any(|ev| ev.title == "Weekly Standup (Moved)"));
        let normal_count = expanded
            .iter()
            .filter(|ev| ev.title == "Weekly Standup")
            .count();
        assert_eq!(normal_count, 3);
    }
}
