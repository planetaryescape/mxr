use crate::Store;

async fn free_some_pages(store: &Store) {
    sqlx::raw_sql(
        "CREATE TABLE compaction_scratch(body BLOB);
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 400)
         INSERT INTO compaction_scratch SELECT zeroblob(4096) FROM n;
         DROP TABLE compaction_scratch;",
    )
    .execute(store.writer())
    .await
    .unwrap();
}

#[tokio::test]
async fn compaction_returns_free_pages_and_later_frees_release_in_steps() {
    let store = Store::in_memory().await.unwrap();
    free_some_pages(&store).await;
    let before = store.space().await.unwrap();
    assert!(before.free_pages > 100, "{before:?}");
    assert!(!before.incremental_vacuum);
    assert_eq!(store.release_free_pages(10).await.unwrap(), 0);

    store.compact().await.unwrap();
    let compacted = store.space().await.unwrap();
    assert_eq!(compacted.free_pages, 0);
    assert!(compacted.incremental_vacuum);
    assert!(compacted.database_bytes() < before.database_bytes());

    free_some_pages(&store).await;
    let freed = store.space().await.unwrap().free_pages;
    assert!(freed > 10);
    assert_eq!(store.release_free_pages(0).await.unwrap(), 0);
    assert_eq!(store.release_free_pages(10).await.unwrap(), 10);
    assert_eq!(store.space().await.unwrap().free_pages, freed - 10);
}
