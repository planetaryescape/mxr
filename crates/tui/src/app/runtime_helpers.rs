use super::*;
use crate::async_result::StatusSnapshot;
use mxr_client::{ops, replies, Mxr};

impl App {
    pub async fn load(&mut self, mxr: &Mxr) -> Result<(), MxrError> {
        self.mailbox.labels = crate::client::load_labels(mxr).await?;
        self.mailbox.all_envelopes = mxr
            .call(ops::ListEnvelopes {
                label_id: None,
                account_id: None,
                limit: 5000,
                offset: 0,
                label_role: crate::client::all_mail_role(),
            })
            .await?;
        self.load_initial_mailbox(mxr).await?;
        if self.is_paired_remote_read_only() {
            self.queue_body_window();
            return Ok(());
        }
        self.load_sidebar_and_status(mxr).await;
        Ok(())
    }

    /// Startup for a session that opens on Now. The two mail lists cost about
    /// a second on a large mailbox and Now does not show them, so they load in
    /// the background after the Now request.
    pub async fn load_for_now(&mut self, mxr: &Mxr) -> Result<(), MxrError> {
        self.mailbox.labels = crate::client::load_labels(mxr).await?;
        self.mailbox.startup_inbox_label = self
            .mailbox
            .labels
            .iter()
            .find(|label| label.name == "INBOX")
            .map(|label| label.id.clone());
        self.mailbox.sidebar_selected = 0;
        self.mailbox.startup_mail_lists_deferred = true;
        self.load_sidebar_and_status(mxr).await;
        Ok(())
    }

    async fn load_sidebar_and_status(&mut self, mxr: &Mxr) {
        self.mailbox.pending_commitment_counts_refresh = true;
        self.mailbox.saved_searches = mxr.call(ops::ListSavedSearches).await.unwrap_or_default();
        self.set_subscriptions(
            mxr.call(ops::ListSubscriptions::new().limit(500))
                .await
                .unwrap_or_default(),
        );
        if let Ok(replies::Status {
            uptime_secs,
            daemon_pid,
            accounts,
            total_messages,
            sync_statuses,
            degraded,
            ..
        }) = mxr.call(ops::GetStatus).await
        {
            let freshness = mxr.call(FRESHNESS_REQUEST).await.ok();
            self.apply_status_snapshot(StatusSnapshot {
                uptime_secs,
                daemon_pid,
                accounts,
                total_messages,
                sync_statuses,
                degraded,
                freshness,
            });
        }
        self.queue_body_window();
    }

    pub(super) async fn load_initial_mailbox(&mut self, mxr: &Mxr) -> Result<(), MxrError> {
        let Some(inbox_id) = self
            .mailbox
            .labels
            .iter()
            .find(|label| label.name == "INBOX")
            .map(|label| label.id.clone())
        else {
            self.mailbox.envelopes = self.all_mail_envelopes();
            self.mailbox.active_label = None;
            return Ok(());
        };

        let inbox = mxr
            .call(ops::ListEnvelopes {
                label_id: Some(inbox_id.clone()),
                account_id: None,
                limit: 5000,
                offset: 0,
                label_role: crate::client::unified_role_for(&self.mailbox.labels, &inbox_id),
            })
            .await;
        match inbox {
            Ok(envelopes) => {
                self.mailbox.envelopes = envelopes;
                self.mailbox.active_label = Some(inbox_id);
                self.mailbox.pending_active_label = None;
                self.mailbox.pending_label_fetch = None;
                self.mailbox.sidebar_selected = 0;
            }
            Err(error) => {
                self.mailbox.envelopes = self.all_mail_envelopes();
                self.mailbox.active_label = None;
                self.status_message = Some(format!("Inbox load failed: {error}"));
            }
        }
        Ok(())
    }

    pub(crate) fn apply_status_snapshot(&mut self, snapshot: StatusSnapshot) {
        if let Some(freshness) = snapshot.freshness {
            self.freshness = Some(freshness);
        }
        self.diagnostics.page.uptime_secs = Some(snapshot.uptime_secs);
        self.diagnostics.page.daemon_pid = snapshot.daemon_pid;
        self.diagnostics.page.status_degraded = snapshot.degraded;
        if snapshot.degraded {
            return;
        }
        self.diagnostics.page.accounts = snapshot.accounts;
        self.diagnostics.page.total_messages = Some(snapshot.total_messages);
        self.diagnostics.page.sync_statuses = snapshot.sync_statuses;
        self.last_sync_status = Some(Self::summarize_sync_status(
            &self.diagnostics.page.sync_statuses,
        ));
    }

    pub(crate) fn apply_recovery_status_snapshot(
        &mut self,
        recovery: Option<mxr_core::RecoveryStatusData>,
    ) {
        let Some(recovery) = recovery else {
            self.diagnostics.page.recovery_preview = None;
            return;
        };

        let same_cached_owner = self
            .diagnostics
            .page
            .recovery
            .as_ref()
            .is_some_and(|cached| {
                cached.workspace_id == recovery.workspace_id
                    && cached.recovery_generation == recovery.recovery_generation
            });
        let same_preview_owner =
            self.diagnostics
                .page
                .recovery_preview
                .as_ref()
                .is_some_and(|preview| {
                    let owner = match preview {
                        crate::app::RecoveryPreview::Activation { owner }
                        | crate::app::RecoveryPreview::Draft { owner, .. } => owner,
                    };
                    owner.workspace_id == recovery.workspace_id
                        && owner.recovery_generation == recovery.recovery_generation
                });
        if !same_cached_owner || !same_preview_owner {
            self.diagnostics.page.recovery_preview = None;
        }
        self.diagnostics.page.recovery = Some(recovery);
    }

    pub fn input_pending(&self) -> bool {
        self.input.is_pending()
    }

    pub fn next_background_timeout(&self, fallback: Duration) -> Duration {
        self.next_background_timeout_at(fallback, Instant::now())
    }

    fn next_background_timeout_at(&self, fallback: Duration, now: Instant) -> Duration {
        let mut timeout = fallback;
        if let Some(pending) = self.mailbox.pending_preview_read.as_ref() {
            timeout = timeout.min(pending.due_at.saturating_duration_since(now));
        }
        if let Some(pending) = self.search.pending_debounce.as_ref() {
            timeout = timeout.min(pending.due_at.saturating_duration_since(now));
        }
        if self.search_is_pending() {
            timeout = timeout.min(SEARCH_SPINNER_TICK);
        }
        if let (Some(waited), Some(left)) =
            (self.input.prefix_waited(now), self.input.prefix_left(now))
        {
            let wake = crate::input::PREFIX_GUIDE_DELAY
                .checked_sub(waited)
                .filter(|wait| !wait.is_zero())
                .map_or(left, |wait| wait.min(left));
            timeout = timeout.min(wake + Duration::from_millis(1));
        }
        if self.assistant.open && self.assistant.running() {
            timeout = timeout.min(Duration::from_secs(1));
        }

        if let Some(due) = self.outage_report_due() {
            timeout = timeout.min(due.saturating_duration_since(now));
        }
        if let Some(expires_in) = self.toasts.next_expiry(now) {
            timeout = timeout.min(expires_in);
        }
        for toast in self.toasts.visible(now) {
            if toast.action_hint.is_some() {
                timeout = timeout.min(next_countdown_tick(toast.created_at, now));
            }
        }
        if let Some(undo) = &self.pending_undo {
            let expires_at = undo.applied_at + super::UNDO_HINT_TTL;
            timeout = timeout.min(expires_at.saturating_duration_since(now));
            if undo.applied_at <= now {
                timeout = timeout.min(next_countdown_tick(undo.applied_at, now));
            }
        }
        if let Some(prompt) = self.promise_prompts.front() {
            let expires_at = prompt.shown_at + super::promises::PROMISE_PROMPT_TTL;
            timeout = timeout.min(expires_at.saturating_duration_since(now));
            if prompt.shown_at <= now {
                timeout = timeout.min(next_countdown_tick(prompt.shown_at, now));
            }
        }
        timeout
    }

    pub fn expire_pending_preview_read_for_tests(&mut self) {
        if let Some(pending) = self.mailbox.pending_preview_read.as_mut() {
            pending.due_at = Instant::now();
        }
    }

    pub fn set_terminal_image_support(&mut self, support: TerminalImageSupport) {
        self.html_image_support = Some(support);
    }
}

fn next_countdown_tick(started_at: Instant, now: Instant) -> Duration {
    let elapsed = now.saturating_duration_since(started_at);
    Duration::from_secs(1).saturating_sub(Duration::from_nanos(u64::from(elapsed.subsec_nanos())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_idle_app_wakes_for_the_outage_dialog_even_while_retries_report() {
        let mut app = App::new();
        let since = Instant::now();
        let minute = Duration::from_secs(60);
        for second in [0, 2, 4] {
            app.set_connection_state(crate::app::ConnectionState::Reconnecting {
                since,
                reason: "connection refused".into(),
            });
            assert_eq!(
                app.next_background_timeout_at(minute, since + Duration::from_secs(second)),
                Duration::from_secs(5 - second)
            );
        }
        let due = since + Duration::from_secs(5);
        app.tick_connection_state(due);
        assert!(app.modals.error.is_some());

        app.modals.error = None;
        app.tick_connection_state(due + Duration::from_secs(1));
        assert!(
            app.modals.error.is_none(),
            "a dismissed dialog stays closed"
        );
        assert_eq!(app.next_background_timeout_at(minute, due), minute);
    }

    #[test]
    fn background_timeout_refreshes_undo_countdown_and_clears_expired_undo() {
        let mut app = App::new();
        let started_at = Instant::now();
        app.pending_undo = Some(crate::app::PendingUndo {
            action: crate::app::UndoAction::Mutations(Vec::new()),
            verb_past: "Archived".into(),
            count: 1,
            applied_at: started_at,
        });

        assert_eq!(
            app.next_background_timeout_at(Duration::from_secs(60), started_at),
            Duration::from_secs(1)
        );
        assert_eq!(
            app.next_background_timeout_at(
                Duration::from_secs(60),
                started_at + Duration::from_millis(1_400)
            ),
            Duration::from_millis(600)
        );
        let expiry = started_at + super::UNDO_HINT_TTL;
        assert_eq!(
            app.next_background_timeout_at(Duration::from_secs(60), expiry),
            Duration::ZERO
        );
        app.tick_pending_undo(expiry);
        assert_eq!(
            app.next_background_timeout_at(Duration::from_secs(60), expiry),
            Duration::from_secs(60)
        );
    }
}
