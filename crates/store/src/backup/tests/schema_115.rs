//! Backups taken at schema 115, the last before the assessment scope and the
//! delivery's earlier status.

use super::*;
use crate::pool::tests::store_at_version;

#[tokio::test]
async fn a_backup_from_schema_115_is_inspectable() {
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
    let at_115 = store_at_version(&released.path().join("mxr.db"), 115).await;
    sqlx::query("ATTACH DATABASE ? AS staged")
        .bind(stage.path().join("mxr.db").to_string_lossy().as_ref())
        .execute(at_115.writer())
        .await
        .unwrap();
    sqlx::query("DELETE FROM main.archive_workspace")
        .execute(at_115.writer())
        .await
        .unwrap();
    sqlx::query("INSERT INTO main.archive_workspace SELECT * FROM staged.archive_workspace")
        .execute(at_115.writer())
        .await
        .unwrap();
    at_115.writer().close().await;
    std::fs::copy(released.path().join("mxr.db"), stage.path().join("mxr.db")).unwrap();

    manifest.schema_version = 115;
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
