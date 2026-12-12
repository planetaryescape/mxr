use crate::state::AppState;
use mxr_core::types::ExportFormat;
use mxr_export::{ExportAttachment, ExportMessage, ExportThread};
use mxr_protocol::{Response, ResponseData};
use mxr_reader::ReaderConfig;

async fn build_export_thread(
    state: &AppState,
    thread_id: &mxr_core::ThreadId,
) -> Result<ExportThread, String> {
    let thread = state
        .store
        .get_thread(thread_id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("Thread not found: {thread_id}"))?;

    let envelopes = state
        .store
        .get_thread_envelopes(thread_id)
        .await
        .map_err(|e| e.to_string())?;

    let mut messages = Vec::with_capacity(envelopes.len());
    for env in &envelopes {
        let body = state
            .store
            .get_body(&env.id)
            .await
            .map_err(|e| e.to_string())?;

        messages.push(ExportMessage {
            id: env.id.to_string(),
            from_name: env.from.name.clone(),
            from_email: env.from.email.clone(),
            to: env.to.iter().map(|a| a.email.clone()).collect(),
            date: env.date,
            subject: env.subject.clone(),
            body_text: body.as_ref().and_then(|b| b.text_plain.clone()),
            body_html: body.as_ref().and_then(|b| b.text_html.clone()),
            headers_raw: body.as_ref().and_then(|b| b.metadata.raw_headers.clone()),
            attachments: body
                .as_ref()
                .map(|b| {
                    b.attachments
                        .iter()
                        .map(|a| ExportAttachment {
                            filename: a.filename.clone(),
                            size_bytes: a.size_bytes,
                            local_path: a.local_path.as_ref().map(|p| p.display().to_string()),
                        })
                        .collect()
                })
                .unwrap_or_default(),
        });
    }

    Ok(ExportThread {
        thread_id: thread_id.to_string(),
        subject: thread.subject,
        messages,
    })
}

pub(super) async fn handle_export_thread(
    state: &AppState,
    thread_id: &mxr_core::ThreadId,
    format: &ExportFormat,
) -> Response {
    match build_export_thread(state, thread_id).await {
        Ok(export_thread) => {
            let reader_config = ReaderConfig::default();
            let content = mxr_export::export(&export_thread, format, &reader_config);
            Response::Ok {
                data: ResponseData::ExportResult { content },
            }
        }
        Err(e) => Response::error(e),
    }
}

pub(super) async fn handle_export_search(
    state: &AppState,
    query: &str,
    account_id: Option<&mxr_core::AccountId>,
    format: &ExportFormat,
) -> Response {
    let selection = match super::diagnostics_impl::search_resolve::resolve_search_selection(
        state, query, account_id,
    )
    .await
    {
        Ok(selection) => selection,
        Err(error) => return error.into_response(),
    };
    let reader_config = ReaderConfig::default();
    let json = matches!(format, ExportFormat::Json);
    let array = json && selection.thread_ids.len() != 1;
    let mut content = String::new();
    if array {
        content.push('[');
    }
    for (index, tid) in selection.thread_ids.iter().enumerate() {
        let thread = match build_export_thread(state, tid).await {
            Ok(thread) => thread,
            Err(error) => return Response::error(error),
        };
        if array && index != 0 {
            content.push(',');
        }
        content.push_str(&mxr_export::export(&thread, format, &reader_config));
        if !json {
            content.push('\n');
        }
    }
    if array {
        content.push(']');
    }
    Response::Ok {
        data: ResponseData::ExportResult { content },
    }
}
