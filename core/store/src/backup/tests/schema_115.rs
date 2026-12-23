//! Backups taken at schema 115, the last before the assessment scope and the
//! delivery's earlier status.

use super::*;
use crate::pool::tests::store_at_version;

#[tokio::test]
async fn a_backup_from_schema_115_is_inspectable() {
    inspect_released_backup(115).await;
}

#[tokio::test]
async fn a_backup_from_before_the_embedding_index_change_is_inspectable() {
    inspect_released_backup(122).await;
}

#[tokio::test]
async fn a_backup_from_before_the_sender_revision_index_is_inspectable() {
    inspect_released_backup(123).await;
}

#[tokio::test]
async fn a_backup_from_before_the_unread_index_is_inspectable() {
    inspect_released_backup(124).await;
}

#[tokio::test]
async fn a_backup_from_before_the_second_home_index_is_inspectable() {
    inspect_released_backup(125).await;
}

#[tokio::test]
async fn a_backup_from_before_the_sender_facts_is_inspectable() {
    inspect_released_backup(126).await;
}

#[tokio::test]
async fn a_backup_from_before_learned_corrections_is_inspectable() {
    inspect_released_backup(127).await;
}

#[tokio::test]
async fn a_backup_from_before_alerts_had_a_date_is_inspectable() {
    inspect_released_backup(133).await;
}

#[tokio::test]
async fn a_backup_from_before_delivery_dismissals_is_inspectable() {
    inspect_released_backup(134).await;
}

async fn inspect_released_backup(version: u32) {
    let source = tempfile::tempdir().unwrap();
    let stage = tempfile::tempdir().unwrap();
    let store = Store::fresh_backup(&source.path().join("mxr.db"))
        .await
        .unwrap();
    store.writer().close().await;
    let mut manifest = write_manifest(
        stage.path(),
        populate(source.path(), stage.path()).await.unwrap(),
    );

    let released = tempfile::tempdir().unwrap();
    let old_store = store_at_version(&released.path().join("mxr.db"), version).await;
    sqlx::query("ATTACH DATABASE ? AS staged")
        .bind(stage.path().join("mxr.db").to_string_lossy().as_ref())
        .execute(old_store.writer())
        .await
        .unwrap();
    sqlx::query("DELETE FROM main.archive_workspace")
        .execute(old_store.writer())
        .await
        .unwrap();
    sqlx::query("INSERT INTO main.archive_workspace SELECT * FROM staged.archive_workspace")
        .execute(old_store.writer())
        .await
        .unwrap();
    old_store.writer().close().await;
    std::fs::copy(released.path().join("mxr.db"), stage.path().join("mxr.db")).unwrap();

    manifest.schema_version = i64::from(version);
    *manifest
        .files
        .iter_mut()
        .find(|file| file.path == "mxr.db")
        .unwrap() = file_metadata(stage.path(), "mxr.db").unwrap();
    std::fs::write(
        stage.path().join("manifest.json"),
        serde_json::to_vec(&manifest).unwrap(),
    )
    .unwrap();
    inspect(stage.path()).await.unwrap();
}
