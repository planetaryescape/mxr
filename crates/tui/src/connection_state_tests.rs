#![expect(clippy::unwrap_used, reason = "owned fixtures assert directly")]
use crate::app::{App, ConnectionState, MailboxView};
use mxr_client::types::ArchiveWorkspaceData;
use mxr_core::{AccountId, Draft, DraftContent, DraftId, DraftIntent};

#[test]
fn a_reconnect_closes_the_error_and_refreshes_views_but_keeps_private_work() {
    let owner = ArchiveWorkspaceData {
        workspace_id: "original".into(),
        recovery_generation: "original-generation".into(),
    };
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("private-reply.md");
    std::fs::write(&path, "Original private text\n").unwrap();
    let mut app = App::new();
    app.compose.workspace_owner = Some(owner.clone());
    app.mailbox.mailbox_view = MailboxView::Reading;
    let now = chrono::Utc::now();
    app.pending_draft_edit_request = Some(Draft {
        revision: Some(7),
        id: DraftId::new(),
        account_id: AccountId::new(),
        from: None,
        reply_headers: None,
        intent: DraftIntent::New,
        to: vec![],
        cc: vec![],
        bcc: vec![],
        subject: "retained".into(),
        content: DraftContent::markdown("Original private text\n"),
        managed_attachments: None,
        attachments: vec![path.clone()],
        inline_assets: vec![],
        inline_calendar_reply: None,
        created_at: now,
        updated_at: now,
    });
    let private = serde_json::to_value(&app.pending_draft_edit_request).unwrap();
    app.set_connection_state(ConnectionState::Reconnecting {
        since: std::time::Instant::now(),
        reason: "request timed out; reconnecting without replay".into(),
    });
    app.tick_connection_state(std::time::Instant::now() + std::time::Duration::from_secs(6));
    assert!(app.modals.error.is_some());
    app.mailbox.pending_labels_refresh = false;
    app.mailbox.pending_all_envelopes_refresh = false;
    app.mailbox.pending_subscriptions_refresh = false;
    app.mailbox.pending_desk_refresh = false;
    app.mailbox.reading_page.pending_refresh = false;
    app.diagnostics.pending_status_refresh = false;
    app.status_message = Some(crate::daemon_events::SERVER_STOPPING.into());
    app.set_connection_state(ConnectionState::Connected);
    assert!(app.status_message.is_none());
    assert!(matches!(app.connection_state, ConnectionState::Connected));
    app.tick_connection_state(std::time::Instant::now() + std::time::Duration::from_secs(20));
    assert!(app.modals.error.is_none());
    assert!(
        app.mailbox.pending_labels_refresh
            && app.mailbox.pending_all_envelopes_refresh
            && app.mailbox.pending_subscriptions_refresh
            && app.mailbox.pending_desk_refresh
            && app.diagnostics.pending_status_refresh
    );
    assert!(app.mailbox.reading_page.pending_refresh);
    assert_eq!(
        serde_json::to_value(&app.pending_draft_edit_request).unwrap(),
        private
    );
    assert_eq!(app.compose.workspace_owner, Some(owner));
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        "Original private text\n"
    );
}

#[test]
fn a_changed_connection_shows_why_and_cannot_be_retried() {
    let mut app = App::new();
    app.set_connection_state(ConnectionState::SelectionChanged);
    app.set_connection_state(ConnectionState::Connected);
    assert!(matches!(
        app.connection_state,
        ConnectionState::SelectionChanged
    ));
    assert!(app
        .modals
        .error
        .as_ref()
        .is_some_and(|modal| modal.detail.contains("Saved connection changed")));
    app.request_connection_retry();
    assert!(!app.pending_connection_retry);
}
