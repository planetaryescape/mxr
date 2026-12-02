use super::*;

async fn compact(state: &Arc<AppState>, dry_run: bool) -> mxr_protocol::StoreCompactionReport {
    let msg = IpcMessage {
        expected_workspace: None,
        id: 1,
        source: ::mxr_protocol::ClientKind::default(),
        payload: IpcPayload::Request(Request::CompactStore { dry_run }),
    };
    match handle_request(state, &msg).await.payload {
        IpcPayload::Response(Response::Ok {
            data: ResponseData::StoreCompaction { report },
        }) => report,
        other => panic!("expected a compaction report, got {other:?}"),
    }
}

#[tokio::test]
async fn compaction_previews_before_it_rewrites_and_then_reclaims_free_space() {
    let state = Arc::new(AppState::in_memory().await.unwrap());
    sqlx::raw_sql(
        "CREATE TABLE compaction_scratch(body BLOB);
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 400)
         INSERT INTO compaction_scratch SELECT zeroblob(4096) FROM n;
         DROP TABLE compaction_scratch;",
    )
    .execute(state.store.writer())
    .await
    .unwrap();

    let preview = compact(&state, true).await;
    assert!(!preview.compacted);
    assert!(preview.reclaimable_bytes > 0);
    assert!(preview.available_disk_bytes > 0);
    assert_eq!(
        state.store.space().await.unwrap().database_bytes(),
        preview.database_bytes
    );

    let done = compact(&state, false).await;
    assert!(done.compacted);
    assert!(done.incremental_vacuum);
    assert!(done.database_bytes_after.unwrap() < preview.database_bytes);
    assert_eq!(compact(&state, true).await.reclaimable_bytes, 0);
}
