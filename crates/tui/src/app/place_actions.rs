use super::*;
use mxr_client::types::SenderKindData;
use mxr_client::{ops, Command};

impl App {
    pub(super) fn apply_sender_kind_action(&mut self, action: Action) {
        match action {
            Action::OpenSenderKindMenu => self.open_sender_kind_menu(),
            Action::SetSenderKind(kind) => self.set_sender_kind_from_menu(kind),
            _ => {}
        }
    }

    pub(crate) fn refresh_places(&mut self) {
        if self.mailbox.mailbox_view == MailboxView::Reading {
            self.refresh_reading();
        }
        self.mailbox.pending_desk_refresh = true;
    }

    fn open_sender_kind_menu(&mut self) {
        if !self.reading_lens_focused() {
            return;
        }
        let Some(row) = self.selected_reading_row() else {
            return;
        };
        let issue = row.issue();
        self.mailbox.sender_kind_menu = Some(SenderKindMenu {
            account_id: issue.account_id.clone(),
            sender_email: issue.sender_email.clone(),
            display: issue.source.clone(),
            current: mxr_client::types::MailKindData {
                kind: SenderKindData::Reading,
                rule: mxr_client::types::KindRuleData::ListUnsubscribe,
                reason: issue.why.clone(),
                corrected: false,
            },
            selected: 0,
        });
    }

    fn set_sender_kind_from_menu(&mut self, kind: Option<SenderKindData>) {
        let Some(menu) = self.mailbox.sender_kind_menu.take() else {
            return;
        };
        let destination = match kind {
            Some(SenderKindData::People) => "people",
            Some(SenderKindData::Reading) => "Newsletters",
            Some(SenderKindData::PaperTrail) => "Notices",
            Some(SenderKindData::ScreenedOut) => "screened out",
            None => "automatic sorting",
        };
        self.queue_mutation(
            Command::SetSenderKind(ops::SetSenderKind {
                account_id: menu.account_id,
                sender_email: menu.sender_email,
                kind,
            }),
            MutationEffect::SenderMoved(format!(
                "Moved {} to {destination}",
                crate::ui::sanitize::strip_control_chars(&menu.display)
            )),
            "Moving sender...".into(),
        );
    }

    pub(crate) fn show_sweep_preview(&mut self, confirm: PendingSweepConfirm) {
        self.status_message = None;
        if confirm.preview.count == 0 {
            self.push_toast(Toast::success("Nothing to sweep: pinned mail stays"));
            return;
        }
        self.mailbox.sweep_confirm = Some(confirm);
    }

    pub(crate) fn confirm_sweep(&mut self) {
        if self
            .mailbox
            .sweep_confirm
            .as_ref()
            .is_some_and(|confirm| !confirm.sweep_focused)
        {
            self.mailbox.sweep_confirm = None;
            self.status_message = Some("Sweep cancelled".into());
            return;
        }
        if let Some(confirm) = self.mailbox.sweep_confirm.take() {
            self.status_message = Some(format!("Sweeping {}…", confirm.preview.count));
            self.sweep_change = Some(self.mutation_id_generator.next_id());
            self.mailbox.pending_sweep = Some(confirm);
        }
    }

    pub(crate) fn finish_sweep(&mut self, archived: u32, undo_ids: Vec<String>) {
        self.status_message = None;
        if undo_ids.is_empty() {
            self.push_toast(Toast::success(format!("Swept {archived}")));
        } else {
            let change = self
                .sweep_change
                .take()
                .unwrap_or_else(|| self.mutation_id_generator.next_id());
            self.capture_undo(
                change,
                PendingUndo {
                    action: UndoAction::Mutations(undo_ids),
                    verb_past: "Swept".into(),
                    count: archived,
                    applied_at: std::time::Instant::now(),
                },
            );
        }
        self.refresh_places();
        self.mailbox.updates_page.pending_refresh = true;
        self.mailbox.pending_subscriptions_refresh = true;
    }
}
