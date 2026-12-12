use crate::state::AppState;
use mxr_protocol::{ClientKind, JobData};

#[derive(Debug, Clone)]
pub(super) struct JobActivity {
    pub source: ClientKind,
    pub action: &'static str,
    pub account_id: Option<String>,
    pub query: Option<String>,
}

pub(super) fn record_job_accepted(state: &AppState, activity: &JobActivity, job: &JobData) {
    let mut context = serde_json::json!({
        "count": job.progress.total,
        "job_id": job.job_id,
        "phase": "accepted",
    });
    add_description(&mut context, activity);
    record(state, activity, job, context);
}

pub(super) fn record_job_finished(state: &AppState, activity: &JobActivity, job: &JobData) {
    let mut context = serde_json::json!({
        "job_id": job.job_id,
        "phase": "finished",
        "status": job.status,
        "succeeded": job.progress.succeeded,
        "skipped": job.progress.skipped,
        "failed": job.progress.failed,
    });
    add_description(&mut context, activity);
    record(state, activity, job, context);
}

fn add_description(context: &mut serde_json::Value, activity: &JobActivity) {
    let Some(fields) = context.as_object_mut() else {
        return;
    };
    if let Some(query) = &activity.query {
        fields.insert("query".into(), query.clone().into());
    }
}

fn record(state: &AppState, activity: &JobActivity, job: &JobData, context: serde_json::Value) {
    state.activity.record(crate::activity::OwnedEntry {
        ts: crate::activity::current_unix_ms(),
        account_id: activity.account_id.clone(),
        source: activity.source,
        action: activity.action.into(),
        target_kind: Some("job".into()),
        target_id: Some(job.job_id.clone()),
        tier: crate::activity::tier::tier_for(activity.action),
        context: Some(context),
    });
}
