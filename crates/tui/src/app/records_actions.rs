use super::*;
use crate::app::state::{PassMenu, RecordFixPrompt, RECORD_KIND_CHIPS};
use mxr_client::types::{RecordData, RecordEditData, RecordUndoData};
use mxr_client::{ops, Command};

pub(crate) const ARCHIVE_MODE: &str = mxr_client::types::ARCHIVE_GUIDE.mode;

fn copy_to_clipboard(text: &str) {
    #[cfg(all(not(test), target_os = "macos"))]
    {
        use std::io::Write;
        if let Ok(mut child) = std::process::Command::new("pbcopy")
            .stdin(std::process::Stdio::piped())
            .spawn()
        {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(text.as_bytes());
            }
            let _ = child.wait();
        }
    }
    #[cfg(all(not(test), target_os = "linux"))]
    {
        use std::io::Write;
        if let Ok(mut child) = std::process::Command::new("xclip")
            .args(["-selection", "clipboard"])
            .stdin(std::process::Stdio::piped())
            .spawn()
        {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(text.as_bytes());
            }
            let _ = child.wait();
        }
    }
    #[cfg(test)]
    let _ = text;
}

fn plain_amount(minor: i64) -> String {
    let sign = if minor < 0 { "-" } else { "" };
    let minor = minor.unsigned_abs();
    format!("{sign}{}.{:02}", minor / 100, minor % 100)
}

impl App {
    pub(super) fn apply_records_action(&mut self, action: Action) {
        if self.mailbox.records_page.showing_subscriptions()
            && self.apply_subscriptions_action(&action)
        {
            return;
        }
        match action {
            Action::RecordsAsk => {
                let page = &mut self.mailbox.records_page;
                page.asking = true;
                page.card = None;
            }
            Action::RecordsCopyReference => self.copy_record_field(false),
            Action::RecordsCopyAmount => self.copy_record_field(true),
            Action::RecordsOpenDocument => self.open_record_document(),
            Action::RecordsOpenCard => {
                if let Some(record) = self.focused_record() {
                    self.mailbox.records_page.pending_card = Some(record.id.clone());
                }
            }
            Action::RecordsOpenEmail => self.open_record_email(),
            Action::RecordsIssuerPage => self.records_issuer_page(),
            Action::RecordsPrevYear => self.step_records_year(-1),
            Action::RecordsNextYear => self.step_records_year(1),
            Action::RecordsFix => self.open_record_fix_prompt(),
            Action::RecordsMarkChecked => self.mark_record_checked(),
            Action::RecordsDismiss => self.dismiss_record(),
            Action::RecordsExport => {
                self.mailbox.records_page.pending_export = Some(false);
                self.status_message = Some("Checking what the export would hold…".into());
            }
            Action::RecordsNextKind => self.next_record_kind(),
            Action::RecordsMakeTodo => self.make_todo_from_record(),
            Action::RecordsBack => self.records_back(),
            Action::PassToMode => self.open_pass_menu(),
            _ => {}
        }
    }

    pub(super) fn open_archive_records(&mut self) {
        self.enter_mode_view(MailboxView::ArchiveMode);
        self.mailbox.pending_rail_refresh = true;
        let page = &mut self.mailbox.records_page;
        page.card = None;
        page.asking = false;
        page.export_preview = None;
        page.pending_refresh = true;
    }

    pub(crate) fn records_list_focused(&self) -> bool {
        self.screen == Screen::Mailbox
            && self.mailbox.mailbox_view == MailboxView::ArchiveMode
            && self.mailbox.active_pane == ActivePane::MailList
    }

    pub fn selected_record(&self) -> Option<&RecordData> {
        self.mailbox
            .records_page
            .rows()
            .get(self.mailbox.selected_index)
    }

    pub(crate) fn focused_record(&self) -> Option<&RecordData> {
        let page = &self.mailbox.records_page;
        page.card
            .as_ref()
            .or_else(|| page.answer_record())
            .or_else(|| self.selected_record())
    }

    pub(crate) fn set_records_ledger(
        &mut self,
        ledger: mxr_client::types::RecordLedgerData,
        guide: Option<mxr_client::types::ModeGuideData>,
    ) {
        let page = &mut self.mailbox.records_page;
        page.ledger = Some(ledger);
        if guide.is_some() {
            page.guide = guide;
        }
        if self.mailbox.mailbox_view == MailboxView::ArchiveMode {
            self.mailbox.selected_index = self
                .mailbox
                .selected_index
                .min(self.mailbox.records_page.row_count().saturating_sub(1));
        }
    }

    pub(crate) fn set_records_answer(&mut self, answer: mxr_client::types::RecordAnswerData) {
        let asked = self.mailbox.records_page.query.trim();
        if !asked.is_empty() && answer.query != asked {
            return;
        }
        let page = &mut self.mailbox.records_page;
        page.card = None;
        let top = answer.list.as_ref().map(|list| {
            list.records
                .iter()
                .position(|record| record.id == list.top_record_id)
                .unwrap_or(0)
        });
        let was_list = page.listed_matches().is_some();
        page.answer = Some(answer);
        if let Some(top) = top {
            self.mailbox.selected_index = top;
            self.mailbox.scroll_offset = 0;
        } else if was_list {
            self.mailbox.selected_index = 0;
            self.mailbox.scroll_offset = 0;
        }
    }

    fn show_all_matches(&mut self) {
        let page = &mut self.mailbox.records_page;
        let Some(answer) = &page.answer else {
            return;
        };
        if answer.list.is_some() || answer.matching < 2 {
            return;
        }
        page.answer_list = true;
        page.pending_answer = Some(answer.query.clone());
        self.status_message = Some(format!("Listing all {} matches…", answer.matching));
    }

    pub(crate) fn set_record_subscriptions(
        &mut self,
        data: mxr_client::types::RecordSubscriptionsData,
    ) {
        self.mailbox.records_page.subscriptions = Some(data);
        if self.mailbox.records_page.showing_subscriptions() {
            self.mailbox.selected_index = self
                .mailbox
                .selected_index
                .min(self.mailbox.records_page.row_count().saturating_sub(1));
        }
    }

    pub(crate) fn selected_subscription(
        &self,
    ) -> Option<&mxr_client::types::RecordSubscriptionData> {
        let page = &self.mailbox.records_page;
        if !page.showing_subscriptions() {
            return None;
        }
        page.subscription_rows().get(self.mailbox.selected_index)
    }

    fn apply_subscriptions_action(&mut self, action: &Action) -> bool {
        match action {
            Action::RecordsOpenDocument | Action::RecordsOpenCard => {
                if self.selected_subscription().is_some() {
                    self.mailbox.records_page.subscription_open = true;
                }
            }
            Action::RecordsOpenEmail => {
                match self
                    .selected_subscription()
                    .and_then(|s| s.message_id.clone())
                {
                    Some(message_id) => {
                        self.mailbox.records_page.pending_open = Some(message_id);
                        self.status_message = Some("Opening the email…".into());
                    }
                    None => self.status_message = Some("No email left for this charge".into()),
                }
            }
            Action::RecordsIssuerPage => {
                let Some(issuer) = self.selected_subscription().map(|s| s.issuer.clone()) else {
                    return true;
                };
                let page = &mut self.mailbox.records_page;
                page.kind_chip = 0;
                page.subscription_open = false;
                page.filter.kinds = RECORD_KIND_CHIPS[0].1.to_vec();
                page.filter.issuer = Some(issuer);
                self.reload_records_ledger();
            }
            Action::RecordsCopyAmount => {
                let Some(amount) = self.selected_subscription().and_then(|s| s.amount.clone())
                else {
                    self.status_message = Some("This subscription has no amount to copy".into());
                    return true;
                };
                let text = plain_amount(amount.minor);
                copy_to_clipboard(&text);
                self.status_message = Some(format!(
                    "{} copied",
                    crate::ui::sanitize::one_line(&amount.display)
                ));
                self.mailbox.records_page.last_copied = Some(text);
            }
            Action::RecordsBack => {
                let page = &mut self.mailbox.records_page;
                if !std::mem::take(&mut page.subscription_open) {
                    page.kind_chip = 0;
                    page.filter.kinds = RECORD_KIND_CHIPS[0].1.to_vec();
                    self.reload_records_ledger();
                }
            }
            Action::RecordsNextKind | Action::RecordsAsk => return false,
            Action::RecordsCopyReference
            | Action::RecordsFix
            | Action::RecordsMarkChecked
            | Action::RecordsDismiss
            | Action::RecordsMakeTodo
            | Action::RecordsPrevYear
            | Action::RecordsNextYear => {
                self.status_message = Some(
                    "That works on a record: g f back to the ledger, or p for the issuer".into(),
                );
            }
            _ => return false,
        }
        true
    }

    pub(crate) fn set_record_card(&mut self, record: RecordData) {
        self.mailbox.records_page.card = Some(record);
    }

    pub(crate) fn refresh_records(&mut self) {
        if self.mailbox.mailbox_view != MailboxView::ArchiveMode {
            return;
        }
        let page = &mut self.mailbox.records_page;
        page.pending_refresh = true;
        if let Some(card) = &page.card {
            page.pending_card = Some(card.id.clone());
        }
        if let Some(query) = page.answer.as_ref().map(|answer| answer.query.clone()) {
            page.pending_answer = Some(query);
        }
    }

    fn copy_record_field(&mut self, amount: bool) {
        let Some(record) = self.focused_record() else {
            return;
        };
        let (label, text) = if amount {
            match &record.amount {
                Some(found) => (found.display.clone(), plain_amount(found.minor)),
                None => {
                    self.status_message = Some("This record has no amount to copy".into());
                    return;
                }
            }
        } else {
            match &record.reference {
                Some(reference) => (reference.clone(), reference.clone()),
                None => {
                    self.status_message = Some("This record has no reference to copy".into());
                    return;
                }
            }
        };
        copy_to_clipboard(&text);
        self.status_message = Some(format!("{} copied", crate::ui::sanitize::one_line(&label)));
        self.mailbox.records_page.last_copied = Some(text);
    }

    fn open_record_document(&mut self) {
        let Some(record) = self.focused_record().cloned() else {
            return;
        };
        match &record.pdf {
            Some(pdf) => {
                let Ok(attachment_id) = pdf.attachment_id.parse() else {
                    self.status_message = Some("That document can't be opened".into());
                    return;
                };
                self.mailbox.pending_attachment_action = Some(PendingAttachmentAction {
                    message_id: pdf.message_id.clone(),
                    attachment_id,
                    filename: pdf.filename.clone(),
                    operation: AttachmentOperation::Open,
                    destination: None,
                    replace_existing: false,
                });
                self.status_message = Some(format!(
                    "Opening {}...",
                    crate::ui::sanitize::one_line(&pdf.filename)
                ));
            }
            None => self.mailbox.records_page.pending_card = Some(record.id),
        }
    }

    fn open_record_email(&mut self) {
        let Some(record) = self.focused_record() else {
            return;
        };
        match record.message_id.clone() {
            Some(message_id) => {
                self.mailbox.records_page.pending_open = Some(message_id);
                self.status_message = Some("Opening the email…".into());
            }
            None => self.status_message = Some("This record has no email left".into()),
        }
    }

    pub(crate) fn open_record_envelope(&mut self, env: mxr_core::types::Envelope) {
        self.open_todo_envelope(env, None);
    }

    fn records_issuer_page(&mut self) {
        let Some(issuer) = self.focused_record().and_then(|r| r.issuer.clone()) else {
            self.status_message = Some("This record has no issuer".into());
            return;
        };
        let page = &mut self.mailbox.records_page;
        page.filter.issuer = Some(issuer);
        self.reload_records_ledger();
    }

    fn step_records_year(&mut self, step: i32) {
        let page = &self.mailbox.records_page;
        let years: Vec<i32> = page
            .ledger
            .as_ref()
            .map(|ledger| {
                ledger
                    .facets
                    .years
                    .iter()
                    .filter_map(|year| year.value.parse().ok())
                    .collect()
            })
            .unwrap_or_default();
        let Some(current) = page.current_year() else {
            return;
        };
        let next = if step < 0 {
            years.iter().filter(|year| **year < current).max().copied()
        } else {
            years.iter().filter(|year| **year > current).min().copied()
        };
        match next {
            Some(year) => {
                self.mailbox.records_page.filter.year = Some(year);
                self.reload_records_ledger();
            }
            None if step > 0 && page.filter.year.is_some() => {
                self.mailbox.records_page.filter.year = None;
                self.reload_records_ledger();
            }
            None => {
                self.status_message = Some(if step < 0 {
                    "No older records".into()
                } else {
                    "No newer records".into()
                });
            }
        }
    }

    fn next_record_kind(&mut self) {
        let page = &mut self.mailbox.records_page;
        page.kind_chip = (page.kind_chip + 1) % RECORD_KIND_CHIPS.len();
        page.filter.kinds = RECORD_KIND_CHIPS[page.kind_chip].1.to_vec();
        self.reload_records_ledger();
    }

    fn reload_records_ledger(&mut self) {
        let page = &mut self.mailbox.records_page;
        page.pending_refresh = true;
        page.card = None;
        page.answer = None;
        page.answer_list = false;
        page.subscription_open = false;
        self.mailbox.selected_index = 0;
        self.mailbox.scroll_offset = 0;
    }

    fn records_back(&mut self) {
        let page = &mut self.mailbox.records_page;
        if page.card.take().is_some() {
            return;
        }
        if let Some(answer) = page.answer.take() {
            page.query.clear();
            page.answer_list = false;
            if answer.list.is_some() {
                self.mailbox.selected_index = 0;
                self.mailbox.scroll_offset = 0;
            }
            return;
        }
        if page.filter.issuer.is_some() || page.filter.year.is_some() {
            page.filter.issuer = None;
            page.filter.year = None;
            self.reload_records_ledger();
        }
    }

    fn open_record_fix_prompt(&mut self) {
        let Some(record) = self.focused_record() else {
            return;
        };
        self.mailbox.records_page.prompt = Some(RecordFixPrompt {
            record_id: record.id.clone(),
            input: String::new(),
            previewed: None,
            preview: None,
            error: None,
        });
    }

    fn mark_record_checked(&mut self) {
        let Some(record) = self.focused_record().cloned() else {
            return;
        };
        if record.checked {
            self.status_message = Some("Already checked".into());
            return;
        }
        self.queue_mutation(
            Command::SetRecordField(ops::SetRecordField {
                record_id: record.id,
                edit: RecordEditData::ConfirmAll,
                apply_to_sender: false,
                dry_run: false,
            }),
            MutationEffect::Records(String::new()),
            "Marking checked...".into(),
        );
    }

    fn dismiss_record(&mut self) {
        let Some(record) = self.focused_record().cloned() else {
            return;
        };
        let page = &mut self.mailbox.records_page;
        if let Some(ledger) = page.ledger.as_mut() {
            ledger.records.retain(|row| row.id != record.id);
        }
        page.card = None;
        if page.answer_record().is_some_and(|r| r.id == record.id) {
            page.answer = None;
        }
        self.mailbox.selected_index = self
            .mailbox
            .selected_index
            .min(self.mailbox.records_page.row_count().saturating_sub(1));
        self.queue_mutation(
            Command::DismissRecord(ops::DismissRecord {
                record_ids: vec![record.id],
                restore: false,
                dry_run: false,
            }),
            MutationEffect::Records(String::new()),
            "Taking it out of Records...".into(),
        );
    }

    fn make_todo_from_record(&mut self) {
        let Some(record) = self.focused_record() else {
            return;
        };
        let Some(message_id) = record.message_id.clone() else {
            self.status_message = Some("This record has no email to make a to-do from".into());
            return;
        };
        let what = record
            .title
            .clone()
            .or_else(|| record.issuer.clone())
            .unwrap_or_default();
        let lead = match record.kind {
            mxr_client::types::RecordKindData::Warranty
            | mxr_client::types::RecordKindData::Order => "Claim warranty for",
            _ => "Follow up on",
        };
        self.mailbox.todo_page.prompt = Some(crate::app::TodoPromptState::new(
            crate::app::TodoPromptKind::Create { message_id },
            format!("{lead} {}", crate::ui::sanitize::one_line(&what)),
        ));
    }

    pub(super) fn undo_records(&mut self, undo: RecordUndoData, status: String) {
        match undo.kind.as_str() {
            "restore" | "dismiss" => {
                self.queue_mutation(
                    Command::DismissRecord(ops::DismissRecord {
                        record_ids: undo.record_ids,
                        restore: undo.kind == "restore",
                        dry_run: false,
                    }),
                    MutationEffect::Records(String::new()),
                    status,
                );
            }
            "clear_fields" => {
                for record_id in &undo.record_ids {
                    for field in &undo.fields {
                        self.queue_mutation(
                            Command::SetRecordField(ops::SetRecordField {
                                record_id: record_id.clone(),
                                edit: RecordEditData::Clear {
                                    field: field.clone(),
                                },
                                apply_to_sender: false,
                                dry_run: false,
                            }),
                            MutationEffect::Records(String::new()),
                            status.clone(),
                        );
                    }
                }
            }
            _ => self.status_message = Some("That change can't be undone here".into()),
        }
    }

    fn open_pass_menu(&mut self) {
        let Some(message_id) = self.context_envelope().map(|envelope| envelope.id.clone()) else {
            self.status_message = Some("Open or select an email to pass it to a mode".into());
            return;
        };
        self.mailbox.records_page.pass_menu = Some(PassMenu {
            message_id,
            preview: None,
        });
    }

    pub(super) fn pass_menu_key(&mut self, code: KeyCode) {
        let Some(menu) = self.mailbox.records_page.pass_menu.as_mut() else {
            return;
        };
        match code {
            KeyCode::Esc | KeyCode::Char('q') => self.mailbox.records_page.pass_menu = None,
            KeyCode::Enter if menu.preview.is_some() => {
                let message_id = menu.message_id.clone();
                self.mailbox.records_page.pass_menu = None;
                self.queue_mutation(
                    Command::FileRecord(ops::FileRecord {
                        message_id,
                        kind: None,
                        dry_run: false,
                    }),
                    MutationEffect::Records(String::new()),
                    "Filing in Records...".into(),
                );
            }
            KeyCode::Enter | KeyCode::Char('a') if menu.preview.is_none() => {
                self.mailbox.records_page.pending_file_preview = Some(menu.message_id.clone());
                self.status_message = Some("Reading the email…".into());
            }
            _ => {}
        }
    }

    pub(crate) fn show_file_preview(&mut self, preview: mxr_client::types::RecordChangeData) {
        self.status_message = None;
        if let Some(menu) = self.mailbox.records_page.pass_menu.as_mut() {
            menu.preview = Some(preview);
        }
    }

    pub(super) fn records_prompt_key(&mut self, code: KeyCode, modifiers: KeyModifiers) {
        let Some(prompt) = self.mailbox.records_page.prompt.as_mut() else {
            return;
        };
        match code {
            KeyCode::Esc => self.mailbox.records_page.prompt = None,
            KeyCode::Enter if prompt.input.trim().is_empty() => {
                self.mailbox.records_page.prompt = None;
                self.mark_record_checked();
            }
            KeyCode::Enter => {
                let Some((field, value)) = prompt
                    .input
                    .split_once('=')
                    .filter(|(field, _)| !field.trim().is_empty())
                else {
                    prompt.error = Some(
                        "Type field=value: amount, date, reference, issuer, title, kind, return_by or warranty_until"
                            .into(),
                    );
                    return;
                };
                let edit = RecordEditData::Set {
                    field: field.trim().to_string(),
                    value: value.trim().to_string(),
                };
                if prompt.preview.is_some() && prompt.previewed.as_ref() == Some(&edit) {
                    let record_id = prompt.record_id.clone();
                    self.mailbox.records_page.prompt = None;
                    self.queue_mutation(
                        Command::SetRecordField(ops::SetRecordField {
                            record_id,
                            edit,
                            apply_to_sender: false,
                            dry_run: false,
                        }),
                        MutationEffect::Records(String::new()),
                        "Saving...".into(),
                    );
                } else {
                    prompt.previewed = Some(edit.clone());
                    prompt.preview = None;
                    prompt.error = None;
                    self.mailbox.records_page.pending_fix_preview =
                        Some((prompt.record_id.clone(), edit));
                }
            }
            KeyCode::Backspace => {
                prompt.input.pop();
                prompt.preview = None;
                prompt.error = None;
            }
            KeyCode::Char(c)
                if !modifiers.contains(KeyModifiers::CONTROL)
                    && !modifiers.contains(KeyModifiers::ALT) =>
            {
                prompt.input.push(c);
                prompt.preview = None;
                prompt.error = None;
            }
            _ => {}
        }
    }

    pub(crate) fn show_fix_preview(&mut self, preview: mxr_client::types::RecordChangeData) {
        if let Some(prompt) = self.mailbox.records_page.prompt.as_mut() {
            prompt.preview = Some(preview);
        }
    }

    pub(crate) fn show_fix_error(&mut self, error: String) {
        if let Some(prompt) = self.mailbox.records_page.prompt.as_mut() {
            prompt.previewed = None;
            prompt.error = Some(error);
        }
    }

    pub(crate) fn show_export(&mut self, export: mxr_client::types::RecordExportData) {
        self.status_message = None;
        if export.dry_run {
            self.mailbox.records_page.export_preview = Some(export);
            return;
        }
        let Some(csv) = export.csv.as_deref() else {
            self.status_message = Some("The export came back empty".into());
            return;
        };
        let dir = dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(std::env::temp_dir);
        let path = dir.join(format!(
            "mxr-records-{}.csv",
            chrono::Local::now().format("%Y-%m-%d")
        ));
        match std::fs::write(&path, csv) {
            Ok(()) => self.push_toast(Toast::success(format!(
                "Exported {} to {}",
                crate::ui::sanitize::one_line(&export.summary),
                path.display()
            ))),
            Err(error) => {
                self.status_message = Some(format!("Couldn't write {}: {error}", path.display()));
            }
        }
    }

    fn records_ask_key(&mut self, key: crossterm::event::KeyEvent) -> Option<Action> {
        let page = &mut self.mailbox.records_page;
        match key.code {
            KeyCode::Esc => page.asking = false,
            KeyCode::Enter => {
                page.asking = false;
                let query = page.query.trim().to_string();
                page.answer_list = false;
                if query.is_empty() {
                    page.answer = None;
                } else {
                    page.pending_answer = Some(query);
                    self.status_message = Some("Asking Records…".into());
                }
            }
            KeyCode::Backspace => {
                page.query.pop();
            }
            KeyCode::Char(c)
                if !key.modifiers.contains(KeyModifiers::CONTROL)
                    && !key.modifiers.contains(KeyModifiers::ALT) =>
            {
                page.query.push(c);
            }
            _ => {}
        }
        None
    }

    pub(super) fn records_lens_key(&mut self, key: crossterm::event::KeyEvent) -> Option<Action> {
        if self.mailbox.records_page.asking {
            return self.records_ask_key(key);
        }
        if self.mailbox.records_page.export_preview.is_some() {
            return match key.code {
                KeyCode::Enter | KeyCode::Char('y') => {
                    let page = &mut self.mailbox.records_page;
                    page.export_preview = None;
                    page.pending_export = Some(true);
                    self.status_message = Some("Exporting…".into());
                    None
                }
                KeyCode::Esc | KeyCode::Char('n' | 'q') => {
                    self.mailbox.records_page.export_preview = None;
                    None
                }
                _ => None,
            };
        }
        let plain = key.modifiers == KeyModifiers::NONE;
        if key.code == KeyCode::Char('a') && plain && self.mailbox.records_page.answer.is_some() {
            self.show_all_matches();
            return None;
        }
        if key.code == KeyCode::Esc && self.active_hint().is_some() {
            return Some(Action::DismissHint);
        }
        let defined = self.defined_key("archive", key);
        self.run_defined_key(defined)
    }
}
