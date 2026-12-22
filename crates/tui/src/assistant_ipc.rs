use crate::app::App;
use crate::async_result::AsyncResult;
use crate::ipc::ipc_call;
use crate::runtime::{submit_task, AsyncResultTask};
use mxr_client::Mxr;
use tokio::sync::mpsc;

pub(crate) fn spawn_assistant_requests(
    app: &mut App,
    bg: &Mxr,
    queue: &mpsc::UnboundedSender<AsyncResultTask>,
) {
    for outbound in app.assistant.take_outbound() {
        let bg = bg.clone();
        let _ = submit_task(queue, async move {
            let result = ipc_call(&bg, outbound.request).await;
            AsyncResult::Assistant {
                call: outbound.call,
                result: Box::new(result),
            }
        });
    }
}
