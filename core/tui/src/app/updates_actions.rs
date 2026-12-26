use super::*;
use crate::app::state::{LetGoLine, UpdatesRow, UpdatesTuneMenu};
use mxr_sdk::types::{
    UpdateLineData, UpdateSignalData, UpdateSourceSettingData, UpdatesDigestData,
};
use mxr_sdk::{ops, Command};

pub(crate) const UPDATES_MODE: &str = mxr_sdk::types::UPDATES_GUIDE.mode;

pub(crate) const TUNE_CHOICES: [(UpdateSourceSettingData, &str); 4] = [
    (UpdateSourceSettingData::EveryDigest, "every digest"),
    (UpdateSourceSettingData::ChangesOnly, "changes only"),
    (UpdateSourceSettingData::Muted, "mute"),
    (
        UpdateSourceSettingData::Breakthrough,
        "breakthrough to Todos",
    ),
];

const LET_GO_ASKS_ABOVE: usize = 20;

impl LetGoLine {
    pub(crate) fn request(
        line: Option<Self>,
        cut: Option<chrono::DateTime<chrono::Utc>>,
        selection_token: Option<String>,
    ) -> ops::LetGoDigest {
        let (account_id, source_key, line_id) = line.map_or((None, None, None), |line| {
            (
                Some(line.account_id),
                Some(line.source_key),
                Some(line.line_id),
            )
        });
        ops::LetGoDigest {
            account_id,
            cut,
            source_key,
            line_id,
            dry_run: selection_token.is_none(),
            selection_token,
        }
    }
}

pub(crate) fn is_tracker_line(line: &UpdateLineData) -> bool {
    line.tracker.as_ref().is_some_and(|t| t.kind == "parcel")
}

fn named(name: &str, email: &str) -> String {
    let name = crate::ui::sanitize::one_line(name);
    match email
        .rsplit_once('@')
        .map(|(_, host)| host.to_ascii_lowercase())
    {
        Some(host) if !host.is_empty() && !name.eq_ignore_ascii_case(&host) => {
            format!("{name} ({})", crate::ui::sanitize::one_line(&host))
        }
        _ => name,
    }
}

fn copy_code_to_clipboard(text: &str) -> Result<(), String> {
    #[cfg(test)]
    {
        let _ = text;
        Ok(())
    }
    #[cfg(not(test))]
    {
        crate::export_output::copy_to_clipboard(text)
    }
}

impl App {
    pub(super) fn apply_updates_action(&mut self, action: Action) {
        match action {
            Action::OpenUpdates => self.open_updates(),
            Action::UpdatesOpen => self.updates_open(false),
            Action::UpdatesOpenEmail => self.updates_open(true),
            Action::UpdatesLetGoAll => self.updates_let_go_all(),
            Action::UpdatesLetGoSource => self.updates_let_go_source(),
            Action::UpdatesNeedsMe => self.updates_needs_me(),
            Action::UpdatesTune => self.updates_tune(),
            Action::UpdatesSweep => self.updates_sweep(),
            Action::TogglePin => self.updates_toggle_pin(),
            Action::UpdatesTuneChoice(choice) => self.updates_tune_choice(choice),
            Action::UpdatesOpenLink => self.updates_open_link(),
            Action::UpdatesCopyCode => self.updates_copy_code(),
            Action::UpdatesPeek => self.updates_toggle_peek(),
            Action::UpdatesClose => self.updates_close(),
            _ => {}
        }
    }

    fn open_updates(&mut self) {
        self.enter_mode_view(MailboxView::Updates);
        let page = &mut self.mailbox.updates_page;
        page.let_go_preview = None;
        page.tune = None;
        page.pending_refresh = true;
        self.mailbox.pending_rail_refresh = true;
    }

    pub(crate) fn updates_list_focused(&self) -> bool {
        self.screen == Screen::Mailbox
            && self.mailbox.mailbox_view == MailboxView::Updates
            && self.mailbox.active_pane == ActivePane::MailList
    }

    pub fn selected_updates_row(&self) -> Option<UpdatesRow<'_>> {
        self.mailbox
            .updates_page
            .rows()
            .get(self.mailbox.selected_index)
            .copied()
    }

    fn selected_updates_line(&self) -> Option<UpdateLineData> {
        match self.selected_updates_row() {
            Some(UpdatesRow::Line(line)) => Some(line.clone()),
            _ => None,
        }
    }

    pub(crate) fn set_updates_digest(
        &mut self,
        digest: UpdatesDigestData,
        guide: Option<mxr_sdk::types::ModeGuideData>,
    ) {
        let page = &mut self.mailbox.updates_page;
        page.digest = Some(digest);
        if guide.is_some() {
            page.guide = guide;
        }
        if self.mailbox.mailbox_view == MailboxView::Updates {
            self.mailbox.selected_index = self
                .mailbox
                .selected_index
                .min(self.mailbox.updates_page.row_count().saturating_sub(1));
        }
    }

    pub(crate) fn refresh_updates(&mut self) {
        if self.mailbox.mailbox_view == MailboxView::Updates
            || self.mailbox.updates_page.digest.is_some()
        {
            self.mailbox.updates_page.pending_refresh = true;
        }
    }

    fn clamp_updates_selection(&mut self) {
        self.mailbox.selected_index = self
            .mailbox
            .selected_index
            .min(self.mailbox.updates_page.row_count().saturating_sub(1));
    }

    fn updates_open(&mut self, email_only: bool) {
        if let Some(line) = self
            .selected_updates_line()
            .filter(|line| line.latest_message_id.is_some())
        {
            self.mark_update_row_seen(&line);
        }
        match self.selected_updates_row() {
            Some(UpdatesRow::MoreRoutine(_)) if !email_only => {
                self.mailbox.updates_page.routine_open = true;
            }
            Some(UpdatesRow::Line(line)) => match line.latest_message_id.clone() {
                Some(message_id) => {
                    self.mailbox.pending_invite_open = Some(message_id);
                    self.status_message = Some("Opening the email…".into());
                }
                None => {
                    self.status_message =
                        Some("A tracker has no single email; see Deliveries".into());
                }
            },
            _ => {}
        }
    }

    fn updates_let_go_all(&mut self) {
        let page = &mut self.mailbox.updates_page;
        if let Some(preview) = page.let_go_preview.take() {
            let line = page.let_go_line.take();
            if preview.message_ids.is_empty() {
                return;
            }
            match &line {
                Some(line) => page.remove_line(&line.line_id),
                None => page.clear_digest(),
            }
            self.clamp_updates_selection();
            self.queue_mutation(
                Command::LetGoDigest(LetGoLine::request(
                    line,
                    Some(preview.cut_at),
                    Some(preview.selection_token),
                )),
                MutationEffect::ModeDone(String::new()),
                "Letting go...".into(),
            );
            return;
        }
        let has_lines = page
            .digest
            .as_ref()
            .is_some_and(|digest| digest.let_go_line.is_some());
        if !has_lines {
            self.status_message = Some("Nothing in this digest to let go of".into());
            return;
        }
        page.let_go_line = None;
        page.pending_let_go_preview = true;
        self.status_message = Some("Checking what letting go would change…".into());
    }

    pub(crate) fn show_updates_let_go_preview(
        &mut self,
        line: Option<LetGoLine>,
        preview: mxr_sdk::types::UpdatesLetGoData,
    ) {
        self.status_message = None;
        if preview.message_ids.is_empty() {
            self.push_toast(Toast::success("Nothing left to let go of"));
            return;
        }
        let page = &mut self.mailbox.updates_page;
        page.let_go_line = line;
        let small_line =
            page.let_go_line.is_some() && preview.message_ids.len() <= LET_GO_ASKS_ABOVE;
        page.let_go_preview = Some(preview);
        if small_line {
            self.updates_let_go_all();
        }
    }

    fn updates_let_go_source(&mut self) {
        let Some(line) = self.selected_updates_line() else {
            return;
        };
        if is_tracker_line(&line) {
            self.status_message = Some("Trackers leave Notices on their own when they end".into());
            return;
        }
        let page = &mut self.mailbox.updates_page;
        page.let_go_line = Some(LetGoLine {
            account_id: line.account_id.clone(),
            source_key: line.source_key.clone(),
            line_id: line.id.clone(),
        });
        page.pending_let_go_preview = true;
        self.status_message = Some(format!(
            "Checking what letting go of {} would change…",
            crate::ui::sanitize::one_line(&line.source_name)
        ));
    }

    fn updates_needs_me(&mut self) {
        let Some(line) = self.selected_updates_line() else {
            return;
        };
        if line.todo_id.is_some() {
            self.status_message = Some("Already in Todos".into());
            return;
        }
        let Some(message_id) = line
            .fact_message_id
            .clone()
            .or_else(|| line.latest_message_id.clone())
        else {
            self.status_message = Some("A tracker has no email to make a to-do from".into());
            return;
        };
        let title = crate::ui::sanitize::one_line(&line.todo_title);
        self.queue_mutation(
            Command::CreateTodo(ops::CreateTodo {
                message_id,
                title: line.todo_title.clone(),
                kind: None,
                due: None,
                time_zone: None,
                dry_run: false,
            }),
            MutationEffect::ModeDone(format!("Added to Todos: {title}. g x")),
            "Adding to Todos...".into(),
        );
    }

    fn updates_tune(&mut self) {
        let Some(line) = self.selected_updates_line() else {
            return;
        };
        if is_tracker_line(&line) {
            self.status_message = Some("Trackers can't be tuned; they end on their own".into());
            return;
        }
        self.mailbox.updates_page.tune = Some(UpdatesTuneMenu {
            account_id: line.account_id.clone(),
            source_key: line.source_key.clone(),
            source_name: line.source_name.clone(),
            current: line.setting,
        });
    }

    fn updates_toggle_pin(&mut self) {
        let Some(line) = self.selected_updates_line() else {
            return;
        };
        let Some(message_id) = line.latest_message_id else {
            self.status_message = Some("This notice has no email to pin".into());
            return;
        };
        let pinned = !line.latest_message_pinned;
        self.mailbox
            .updates_page
            .set_message_pinned(&message_id, pinned);
        self.queue_mutation(
            Command::PinMessages(ops::PinMessages {
                message_ids: vec![message_id.clone()],
                pinned,
            }),
            MutationEffect::UpdatesPin {
                message_id,
                prior_pinned: line.latest_message_pinned,
                status: if pinned {
                    "Pinned latest email"
                } else {
                    "Unpinned latest email"
                }
                .into(),
            },
            if pinned { "Pinning..." } else { "Unpinning..." }.into(),
        );
    }

    fn updates_sweep(&mut self) {
        let Some(line) = self.selected_updates_line() else {
            return;
        };
        if line.sender_email.is_empty() || is_tracker_line(&line) {
            self.status_message = Some("This notice has no sender to sweep".into());
            return;
        }
        self.mailbox.pending_sweep_preview = Some(SweepTarget {
            account_id: line.account_id,
            sender_email: line.sender_email,
        });
    }

    fn updates_tune_choice(&mut self, choice: usize) {
        let Some(menu) = self.mailbox.updates_page.tune.take() else {
            return;
        };
        let Some((setting, _)) = choice.checked_sub(1).and_then(|i| TUNE_CHOICES.get(i)) else {
            return;
        };
        if *setting == menu.current {
            self.status_message = Some("Already set that way".into());
            return;
        }
        self.queue_mutation(
            Command::SetUpdateSource(ops::SetUpdateSource {
                account_id: Some(menu.account_id),
                source: menu.source_key,
                setting: *setting,
                dry_run: false,
            }),
            MutationEffect::ModeDone(String::new()),
            "Tuning...".into(),
        );
    }

    /// `L`: open the line's link, never on a line that needs a look (those
    /// open the email, so a pay or verify link is never one key away).
    fn updates_open_link(&mut self) {
        let Some(line) = self.selected_updates_line() else {
            return;
        };
        let needs = matches!(line.signal, UpdateSignalData::NeedsYou);
        match line.link.as_ref().filter(|_| !needs) {
            Some(link) => {
                crate::ui::url_modal::open_url(&link.url);
                self.status_message = Some(format!(
                    "Opening {}",
                    crate::ui::sanitize::one_line(&link.domain)
                ));
            }
            None => self.status_message = Some("No link here; o opens the email".into()),
        }
    }

    fn updates_copy_code(&mut self) {
        let line_code = self.selected_updates_line().and_then(|line| {
            line.code
                .clone()
                .map(|code| (code, named(&line.source_name, &line.sender_email)))
        });
        match line_code {
            Some((code, from)) => self.copy_code(code, &from),
            None => {
                self.mailbox.updates_page.pending_latest_code = true;
                self.status_message = Some("Finding your latest one-time code…".into());
            }
        }
    }

    pub(crate) fn copy_latest_code(&mut self, codes: &[mxr_sdk::types::OneTimeCodeData]) {
        match codes.iter().find(|code| code.current) {
            Some(code) => {
                let from = named(&code.sender_name, &code.sender_email);
                self.copy_code(code.code.clone(), &from);
            }
            None => self.status_message = Some("No current one-time code in your mail".into()),
        }
    }

    fn copy_code(&mut self, code: String, from: &str) {
        let shown = crate::ui::sanitize::one_line(&code);
        self.status_message = Some(match copy_code_to_clipboard(&code) {
            Ok(()) => {
                self.mailbox.updates_page.last_copied = Some(code);
                format!("Code {shown} from {from} copied")
            }
            Err(error) => format!("Couldn't copy the code {shown}: {error}"),
        });
    }

    fn updates_close(&mut self) {
        let page = &mut self.mailbox.updates_page;
        if page.tune.take().is_some() {
            return;
        }
        if page.let_go_preview.take().is_some() {
            page.let_go_line = None;
            self.status_message = Some("Kept the digest".into());
            return;
        }
        if page.peek.take().is_some() {
            return;
        }
        self.dismiss_active_hint();
    }

    fn updates_toggle_peek(&mut self) {
        let Some(line) = self.selected_updates_line() else {
            return;
        };
        let page = &mut self.mailbox.updates_page;
        if page.peek.as_deref() == Some(line.id.as_str()) {
            page.peek = None;
            return;
        }
        page.peek = Some(line.id.clone());
        self.mark_update_row_seen(&line);
        if let Some(message_id) = line.latest_message_id {
            self.queue_priority_body_fetch(message_id);
        }
    }

    fn mark_update_row_seen(&mut self, line: &UpdateLineData) {
        if line.unread != Some(true) {
            return;
        }
        if let Some(revision) = &line.seen_revision {
            self.queue_mutation(
                Command::SetModeRowSeen(ops::SetModeRowSeen {
                    account_id: line.account_id.clone(),
                    mode: mxr_sdk::types::ModeKindData::Updates,
                    row_id: line.id.clone(),
                    revision: revision.clone(),
                    dry_run: false,
                }),
                MutationEffect::ModeDone(String::new()),
                String::new(),
            );
        }
    }

    pub(super) fn updates_peek_body(&self) -> Option<&str> {
        let page = &self.mailbox.updates_page;
        let peek = page.peek.as_deref()?;
        let digest = page.digest.as_ref()?;
        let line = digest
            .needs_a_look
            .iter()
            .chain(&digest.changed)
            .chain(&digest.routine)
            .find(|line| line.id == peek)?;
        let body = self
            .mailbox
            .body_cache
            .get(line.latest_message_id.as_ref()?)?;
        body.text_plain.as_deref()
    }

    pub(super) fn updates_lens_key(&mut self, key: crossterm::event::KeyEvent) -> Option<Action> {
        let page = &self.mailbox.updates_page;
        if page.let_go_preview.is_some() {
            return match key.code {
                KeyCode::Enter | KeyCode::Char('y') => Some(Action::UpdatesLetGoAll),
                KeyCode::Esc | KeyCode::Char('n' | 'q') => Some(Action::UpdatesClose),
                _ => None,
            };
        }
        if page.tune.is_some() {
            return match key.code {
                KeyCode::Char(digit @ '1'..='4') => {
                    Some(Action::UpdatesTuneChoice(digit as usize - '0' as usize))
                }
                KeyCode::Esc | KeyCode::Char('q') => Some(Action::UpdatesClose),
                _ => None,
            };
        }
        let defined = self.defined_key("updates", key);
        self.run_defined_key(defined)
    }
}
