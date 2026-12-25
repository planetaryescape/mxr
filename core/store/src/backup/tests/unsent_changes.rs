use super::*;
use crate::{
    DeskDismissal, MailChange, MessageChange, ModeDoneMark, ProviderPush, UndoEntry,
    UndoableMutationKind,
};
use mxr_core::types::{EventSource, Label, LabelKind};

#[tokio::test]
async fn a_restore_takes_back_changes_the_mail_server_never_got() {
    let stage = tempfile::tempdir().unwrap();
    let db = stage.path().join("mxr.db");
    let store = Store::fresh_backup(&db).await.unwrap();
    let account = test_account();
    store.insert_account(&account).await.unwrap();
    let inbox = Label {
        id: LabelId::from_scoped_provider_id(&account.id, "fake", "INBOX"),
        account_id: account.id.clone(),
        name: "Inbox".into(),
        kind: LabelKind::System,
        color: None,
        provider_id: "INBOX".into(),
        unread_count: 0,
        total_count: 0,
        role: None,
    };
    store.upsert_label(&inbox).await.unwrap();
    let envelope = TestEnvelopeBuilder::new()
        .account_id(account.id.clone())
        .build();
    store.upsert_envelope(&envelope).await.unwrap();
    store
        .set_message_labels(
            &envelope.id,
            std::slice::from_ref(&inbox.id),
            EventSource::Sync,
        )
        .await
        .unwrap();
    store
        .set_read(&envelope.id, false, EventSource::Sync)
        .await
        .unwrap();
    store
        .apply_mail_change(&MailChange {
            messages: vec![MessageChange {
                message_id: envelope.id.clone(),
                account_id: account.id.clone(),
                read: Some(true),
                starred: None,
                add: Vec::new(),
                remove: vec![inbox.id.clone()],
                log: None,
                push: Some(ProviderPush {
                    message_id: envelope.id.clone(),
                    account_id: account.id.clone(),
                    read: Some(true),
                    add: Vec::new(),
                    remove: vec!["INBOX".into()],
                    back_to: None,
                }),
            }],
            marks: vec![ModeDoneMark {
                account_id: account.id.clone(),
                thread_id: envelope.thread_id.clone(),
                mode: "messages".into(),
                through: DeskDismissal {
                    through_date: 1,
                    through_id: *envelope.id.as_uuid(),
                    through_count: 1,
                    covered: None,
                },
            }],
            undo: Some(UndoEntry {
                mutation_id: "let-go".into(),
                kind: UndoableMutationKind::ModeDone,
                snapshots: Vec::new(),
                desk: None,
                applied_at: 0,
                expires_at: i64::MAX,
            }),
            ..Default::default()
        })
        .await
        .unwrap();
    store.writer().close().await;

    retire_restored(&db).await.unwrap();

    let restored = Store::new(&db).await.unwrap();
    assert!(restored
        .queued_pushes(&account.id, 10)
        .await
        .unwrap()
        .is_empty());
    let now = restored.get_envelope(&envelope.id).await.unwrap().unwrap();
    assert_eq!(now.label_provider_ids, ["INBOX"]);
    assert!(!now.flags.contains(MessageFlags::READ));
    assert!(restored
        .mode_done_marks(&account.id, "messages")
        .await
        .unwrap()
        .is_empty());
    let labels = restored.list_labels_by_account(&account.id).await.unwrap();
    assert_eq!((labels[0].total_count, labels[0].unread_count), (1, 1));
}
