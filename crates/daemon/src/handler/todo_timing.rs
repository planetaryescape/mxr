use super::time::resolve_in_zone;
use super::HandlerError;
use crate::state::AppState;
use chrono::{DateTime, Local, Utc};
use mxr_store::TodoRecord;
use mxr_todo::pass::PassConfig;
use mxr_todo::provenance::{FieldProvenance, FieldSource, FieldSources};
use mxr_todo::timing::{lead_time, window, TimingInput};
use mxr_todo::TodoKind;

const CATCHUP_MAX: u32 = 25;

pub(crate) fn pass_config(state: &AppState, now: DateTime<Utc>) -> PassConfig<Local> {
    let cfg = state.config_snapshot();
    PassConfig {
        now,
        tz: Local,
        morning_hour: state.snooze_time_prefs().morning_hour,
        catchup_days: cfg.todo.catchup_days,
        catchup_max: CATCHUP_MAX,
    }
}

pub(super) fn retime_record(record: &mut TodoRecord, fields: &mut FieldSources, morning_hour: u8) {
    let kind = TodoKind::parse(&record.kind).unwrap_or(TodoKind::Other);
    let input = TimingInput {
        kind,
        doc_type: record.doc_type.as_deref(),
        arrived: record.source_date.unwrap_or(record.created_at),
        due: record.due_at,
        event_start: None,
    };
    let timing = lead_time(&input, &Local, morning_hour);
    let window = window(&input);
    record.act_by_at = timing.act_by;
    record.surface_at = timing.surface_at;
    record.relevant_until = window.until;
    for (field, value, rule) in [
        ("act_by_at", timing.act_by.is_some(), timing.act_by_rule),
        (
            "surface_at",
            timing.surface_at.is_some(),
            timing.surface_rule,
        ),
        ("relevant_until", window.until.is_some(), window.rule),
    ] {
        if value {
            fields.set(
                field,
                FieldProvenance::with_evidence(FieldSource::Table, rule),
            );
        } else {
            fields.0.remove(field);
        }
    }
}

pub(super) fn resolve_phrase(
    state: &AppState,
    phrase: &str,
    now: DateTime<Utc>,
    time_zone: Option<&str>,
) -> Result<DateTime<Utc>, HandlerError> {
    match resolve_in_zone(state, phrase, Some(now), time_zone)? {
        Ok(resolution) => Ok(resolution.at),
        Err(error) => Err(HandlerError::InvalidRequest(error.message)),
    }
}
