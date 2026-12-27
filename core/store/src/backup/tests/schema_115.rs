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
async fn a_backup_from_before_the_star_removal_repair_is_inspectable() {
    inspect_released_backup(137).await;
}

#[tokio::test]
async fn a_backup_from_before_delivery_dismissals_is_inspectable() {
    inspect_released_backup(135).await;
}

#[tokio::test]
async fn delivery_dismissals_round_trip_through_backup_and_restore() {
    let source = tempfile::tempdir().unwrap();
    let stage = tempfile::tempdir().unwrap();
    let restored = tempfile::tempdir().unwrap();
    let store = Store::fresh_backup(&source.path().join("mxr.db"))
        .await
        .unwrap();
    let account = crate::test_fixtures::test_account();
    store.insert_account(&account).await.unwrap();
    let now = chrono::Utc::now();
    let delivery = crate::Delivery {
        id: mxr_core::id::DeliveryId::new(),
        account_id: account.id.clone(),
        dedup_key: "order:shop:101".into(),
        status: "ordered".into(),
        carrier: None,
        tracking_number: None,
        tracking_url: None,
        order_number: Some("101".into()),
        shipment_id: None,
        merchant: Some("Shop".into()),
        items: vec![],
        eta_from: None,
        eta_until: None,
        delivered_at: None,
        resolved_at: None,
        dismissed_at: Some(now),
        thread_id: None,
        confidence: 0.85,
        source: "heuristic".into(),
        created_at: now,
        last_event_at: now,
        stage_event_at: Some(now),
        eta_event_at: None,
        updated_at: now,
    };
    store.insert_delivery(&delivery).await.unwrap();
    let profile = crate::DeliveryDismissalProfile {
        id: format!("{}:m1", delivery.id.as_str()),
        account_id: account.id.clone(),
        delivery_id: Some(delivery.id.clone()),
        sender_email: "orders@shop.example".into(),
        sender_domain: "shop.example".into(),
        subject_template: "your order # is confirmed".into(),
        shape_bits: 2,
        created_at: now,
    };
    store
        .dismiss_delivery_with_profiles(&delivery.id, now, std::slice::from_ref(&profile))
        .await
        .unwrap();
    store.writer().close().await;

    let manifest = write_manifest(
        stage.path(),
        populate(source.path(), stage.path()).await.unwrap(),
    );
    assert_eq!(manifest.schema_version, 139);
    inspect(stage.path()).await.unwrap();
    std::fs::copy(stage.path().join("mxr.db"), restored.path().join("mxr.db")).unwrap();
    retire_restored(&restored.path().join("mxr.db"))
        .await
        .unwrap();
    let restored_store = Store::new(&restored.path().join("mxr.db")).await.unwrap();
    let loaded = restored_store
        .list_delivery_dismissals_for_sender(&account.id, "orders@shop.example")
        .await
        .unwrap();
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].id, profile.id);
    assert_eq!(loaded[0].subject_template, profile.subject_template);
    assert_eq!(loaded[0].shape_bits, profile.shape_bits);
    assert_eq!(loaded[0].delivery_id, profile.delivery_id);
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
