use super::row_seen::todo_revision;
use super::todo_view::to_data;
use super::HandlerError;
use crate::state::AppState;
use chrono::{DateTime, Utc};
use mxr_core::{AccountId, MessageId};
use mxr_store::{TodoRecord, TodoState};
use mxr_todo::provenance::FieldSources;
use std::collections::HashMap;

pub(super) async fn refresh(
    state: &AppState,
    account: &AccountId,
    now: DateTime<Utc>,
) -> Result<u64, HandlerError> {
    let rows: Vec<TodoRecord> = state
        .store
        .list_runway_todos(Some(account), now)
        .await?
        .into_iter()
        .filter(|row| {
            row.state == TodoState::Open
                && row.kind != "payment_failed"
                && !row.user_touched()
                && row.has_stored_asks()
        })
        .collect();
    let mut sources: Vec<MessageId> = rows
        .iter()
        .filter_map(|row| row.source_message_id.clone())
        .collect();
    sources.sort_unstable_by(|a, b| a.as_str().cmp(b.as_str()));
    sources.dedup();
    let answers = state.store.asks_for_messages(account, &sources).await?;
    let detections: HashMap<_, _> = state
        .store
        .list_envelopes_by_ids(&sources)
        .await?
        .into_iter()
        .filter_map(|envelope| {
            let answer = answers.get(&envelope.id)?;
            let found = mxr_todo::asks::items::detections(answer, &envelope);
            Some((envelope.id, found))
        })
        .collect();

    let mut retitled = 0;
    for row in &rows {
        let fields = FieldSources::from_json(&row.field_sources);
        let Some(title) = row
            .source_message_id
            .as_ref()
            .and_then(|id| detections.get(id))
            .and_then(|found| {
                found
                    .iter()
                    .map(|(_, detection)| detection)
                    .find(|detection| {
                        ["asks_fingerprint", "asks_provenance"]
                            .iter()
                            .all(|key| detection.fields.0.get(*key) == fields.0.get(*key))
                    })
            })
            .map(mxr_todo::pass::stored_title)
            .filter(|title| *title != row.title)
        else {
            continue;
        };
        let resolution = state
            .store
            .latest_todo_resolution(&row.id, account)
            .await?
            .map(|suggestion| super::todo_resolution::resolution_data(&suggestion));
        let mut shown = to_data(row, now);
        shown.resolution = resolution;
        let old_revision = todo_revision(&shown)?;
        shown.title.clone_from(&title);
        let new_revision = todo_revision(&shown)?;
        if state
            .store
            .retitle_detected_todo(row, &title, (&old_revision, &new_revision))
            .await?
        {
            retitled += 1;
        }
    }
    Ok(retitled)
}
