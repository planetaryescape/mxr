use super::input::plain_or_shift;
use super::*;
use crate::app::state::{
    ArrivalsListFetch, ArrivalsListState, MoveMenu, MoveOption, NowRow, SenderAsk, UpdatesRow,
};
use mxr_sdk::types::{
    ArrivalBucketData, ArrivalItemData, ArrivalListData, ArrivalsData, ModeKindData,
    MoveOutcomeData, SenderKindData,
};
use mxr_sdk::{ops, Command};

pub(crate) const fn new_sender_key(kind: SenderKindData) -> char {
    match kind {
        SenderKindData::People => 'M',
        SenderKindData::PaperTrail => 'U',
        SenderKindData::Reading => 'R',
        SenderKindData::ScreenedOut => 'D',
    }
}

pub(crate) const MOVE_CHOICES: [(char, ModeKindData); 5] = [
    ('m', ModeKindData::Messages),
    ('x', ModeKindData::Todo),
    ('u', ModeKindData::Updates),
    ('r', ModeKindData::Reading),
    ('e', ModeKindData::Archive),
];

pub(crate) const fn sender_mode(mode: ModeKindData) -> bool {
    matches!(
        mode,
        ModeKindData::Messages | ModeKindData::Updates | ModeKindData::Reading
    )
}

pub(crate) fn move_status(outcome: &MoveOutcomeData, not_sure: bool) -> String {
    let copy = crate::ui::sanitize::one_line(&outcome.copy);
    if not_sure && !outcome.sender && sender_mode(outcome.to) {
        return format!("{copy}  Always for this sender? y/n");
    }
    match &outcome.ask_sender {
        Some(ask) => format!("{copy}  {}", crate::ui::sanitize::one_line(ask)),
        None => copy,
    }
}

pub(crate) fn chip_label(item: &ArrivalItemData) -> &'static str {
    match item.bucket.mode() {
        Some(mode) => mode.name(),
        None => match item.bucket {
            ArrivalBucketData::Spam => "Spam",
            ArrivalBucketData::Trash => "Trash",
            ArrivalBucketData::ScreenedOut => "Screened out",
            _ => "Sorting",
        },
    }
}

impl App {
    pub(super) fn apply_move_action(&mut self, action: Action) {
        match action {
            Action::OpenMoveMenu => self.open_move_menu(false),
            Action::OpenSenderMoveMenu => self.open_sender_move_menu(),
            Action::MoveEmailTo { mode, sender } => self.move_from_menu(mode, sender),
            Action::AnswerNewSender(kind) => self.answer_new_sender_from_menu(kind),
            Action::AnswerAlwaysForSender(yes) => self.answer_always_for_sender(yes),
            Action::OpenArrivals => self.open_arrivals_list(None),
            Action::ArrivalsNextBucket => {
                let next = self
                    .mailbox
                    .trust
                    .arrivals_list
                    .as_ref()
                    .map(ArrivalsListState::next_bucket);
                if let Some(next) = next {
                    self.open_arrivals_list(next);
                }
            }
            Action::CloseArrivals => self.mailbox.trust.arrivals_list = None,
            _ => {}
        }
    }

    fn move_target(&self) -> Option<(MessageId, String)> {
        let name = |name: Option<&String>, email: &str| {
            name.filter(|name| !name.trim().is_empty())
                .cloned()
                .unwrap_or_else(|| email.to_string())
        };
        if let Some(item) = self
            .mailbox
            .trust
            .arrivals_list
            .as_ref()
            .and_then(ArrivalsListState::selected_item)
        {
            return Some((
                item.message_id.clone(),
                name(item.sender_name.as_ref(), &item.sender_email),
            ));
        }
        if self.now_list_focused() {
            return match self.selected_now_row()? {
                NowRow::NotSure(question) => Some((
                    question.message_id.clone(),
                    name(question.sender_name.as_ref(), &question.sender_email),
                )),
                NowRow::Breakthrough(item) => Some((
                    item.message_id.clone(),
                    name(item.sender_name.as_ref(), &item.sender_email),
                )),
                NowRow::Person(person) => Some((
                    person.row.message_id.clone(),
                    name(
                        person.row.counterparty_name.as_ref(),
                        &person.row.counterparty_email,
                    ),
                )),
                NowRow::Reading(pick) => Some((
                    pick.message_id.clone(),
                    name(pick.sender_name.as_ref(), &pick.sender_email),
                )),
                NowRow::Todo(todo) => todo.todo.source_message_id.clone().map(|id| {
                    (
                        id,
                        todo.todo
                            .counterparty
                            .clone()
                            .unwrap_or_else(|| "this email".into()),
                    )
                }),
                NowRow::Arrivals(_) | NowRow::Updates(_) => None,
            };
        }
        if self.updates_list_focused() {
            let UpdatesRow::Line(line) = self.selected_updates_row()? else {
                return None;
            };
            let message_id = line
                .latest_message_id
                .clone()
                .or_else(|| line.fact_message_id.clone())?;
            return Some((message_id, line.source_name.clone()));
        }
        if self.reading_lens_focused() {
            let item = self.selected_reading_row()?.issue();
            return Some((
                item.message_id.clone(),
                if item.source.trim().is_empty() {
                    item.sender_email.clone()
                } else {
                    item.source.clone()
                },
            ));
        }
        if self.messages_list_focused() {
            return self
                .selected_messages_topic()
                .map(|topic| (topic.reply_to, topic.who));
        }
        self.context_envelope().map(|envelope| {
            (
                envelope.id.clone(),
                name(envelope.from.name.as_ref(), &envelope.from.email),
            )
        })
    }

    fn move_here(&self) -> Option<ModeKindData> {
        if self.now_list_focused() {
            return match self.selected_now_row()? {
                NowRow::Person(_) => Some(ModeKindData::Messages),
                NowRow::Todo(_) => Some(ModeKindData::Todo),
                NowRow::Reading(_) => Some(ModeKindData::Reading),
                NowRow::NotSure(question) => Some(question.mode),
                NowRow::Breakthrough(item) => Some(match item.home.as_str() {
                    "messages" => ModeKindData::Messages,
                    "todos" | "todo" => ModeKindData::Todo,
                    "reading" => ModeKindData::Reading,
                    "archive" => ModeKindData::Archive,
                    _ => ModeKindData::Updates,
                }),
                NowRow::Arrivals(_) | NowRow::Updates(_) => None,
            };
        }
        if self.messages_list_focused() {
            Some(ModeKindData::Messages)
        } else if self.updates_list_focused() {
            Some(ModeKindData::Updates)
        } else if self.reading_lens_focused() {
            Some(ModeKindData::Reading)
        } else {
            None
        }
    }

    fn open_move_menu(&mut self, sender_only: bool) {
        let Some((message_id, display)) = self.move_target() else {
            self.status_message = Some(
                if self.now_list_focused() {
                    "This row has no single email to move"
                } else {
                    "Select an email to move"
                }
                .into(),
            );
            return;
        };
        let row = self
            .now_list_focused()
            .then(|| self.selected_now_row())
            .flatten();
        let not_sure = match row {
            Some(NowRow::NotSure(question)) => Some(question.mode),
            _ => self
                .mailbox
                .now_page
                .arrivals
                .as_ref()
                .and_then(|arrivals| {
                    arrivals
                        .not_sure
                        .iter()
                        .find(|question| question.message_id == message_id)
                        .map(|question| question.mode)
                }),
        };
        let new_sender = match row {
            Some(NowRow::Person(person)) => person.new_sender.clone(),
            _ => None,
        };
        let mut menu = MoveMenu {
            message_id,
            display,
            sender_only,
            not_sure: not_sure.is_some(),
            current: not_sure.or_else(|| self.move_here()),
            new_sender,
            selected: 0,
        };
        if let Some(current) = not_sure {
            menu.selected = menu
                .options()
                .iter()
                .position(|option| *option == MoveOption::Email(current))
                .unwrap_or(0);
        }
        self.mailbox.trust.move_menu = Some(menu);
    }

    fn open_sender_move_menu(&mut self) {
        if let Some(ask) = self.mailbox.trust.sender_ask.take() {
            self.queue_move(ask.message_id, ask.mode, true, false);
            return;
        }
        self.open_move_menu(true);
    }

    fn move_from_menu(&mut self, mode: ModeKindData, sender: bool) {
        let Some(menu) = self.mailbox.trust.move_menu.take() else {
            return;
        };
        let sender = sender || menu.sender_only;
        if sender && !sender_mode(mode) {
            self.status_message =
                Some("A sender's mail can go to Messages, Notices or Newsletters".into());
            return;
        }
        if menu.not_sure {
            self.mailbox.now_page.remove_not_sure(&menu.message_id);
            self.clamp_now_selection();
            if self.mailbox.mailbox_view == MailboxView::Now
                && self.mailbox.active_pane == ActivePane::MessageView
                && self
                    .mailbox
                    .viewing_envelope
                    .as_ref()
                    .is_some_and(|env| env.id == menu.message_id)
            {
                self.mailbox.layout_mode = LayoutMode::TwoPane;
                self.mailbox.active_pane = ActivePane::MailList;
                self.clear_message_view_state();
            }
            if !sender && sender_mode(mode) {
                self.ask_always_for_sender(menu.message_id.clone(), mode);
            }
        } else if menu.current != Some(mode) {
            if let Some(items) = self
                .mailbox
                .trust
                .arrivals_list
                .as_mut()
                .and_then(|state| state.list.as_mut())
                .map(|list| &mut list.items)
            {
                for item in items {
                    if item.message_id == menu.message_id {
                        item.bucket = ArrivalBucketData::from_mode(mode);
                        item.chip =
                            format!("\u{2192} {} \u{00b7} you moved this email", mode.name());
                    }
                }
            }
            match self.mailbox.mailbox_view {
                MailboxView::Now => {
                    self.mailbox.now_page.remove_message(&menu.message_id);
                    self.clamp_now_selection();
                }
                MailboxView::Updates => {
                    self.mailbox.updates_page.remove_message(&menu.message_id);
                    self.mailbox.selected_index = self
                        .mailbox
                        .selected_index
                        .min(self.mailbox.updates_page.row_count().saturating_sub(1));
                }
                MailboxView::Reading => {
                    self.mailbox.reading_page.remove_message(&menu.message_id);
                    self.mailbox.selected_index = self
                        .mailbox
                        .selected_index
                        .min(self.mailbox.reading_page.row_count().saturating_sub(1));
                }
                MailboxView::People => {
                    if let Some(topic) = self.selected_messages_topic() {
                        if topic.latest == menu.message_id || topic.reply_to == menu.message_id {
                            self.mailbox.messages_page.mark_done_here(&topic.thread_id);
                        }
                    }
                }
                _ => {}
            }
        }
        self.queue_move(menu.message_id, mode, sender, menu.not_sure);
    }

    fn answer_new_sender_from_menu(&mut self, kind: SenderKindData) {
        let Some(menu) = self.mailbox.trust.move_menu.take() else {
            return;
        };
        let Some(question) = menu.new_sender else {
            return;
        };
        let Some(answer) = question.choices.iter().find(|choice| choice.kind == kind) else {
            return;
        };
        let status = format!(
            "{} goes to {} from now on",
            crate::ui::sanitize::one_line(&question.sender_email),
            answer.label
        );
        self.queue_mutation(
            Command::SetSenderKind(ops::SetSenderKind {
                account_id: question.account_id.clone(),
                sender_email: question.sender_email.clone(),
                kind: Some(kind),
            }),
            MutationEffect::ModeDone(status),
            "Saving...".into(),
        );
    }

    fn ask_always_for_sender(&mut self, message_id: MessageId, mode: ModeKindData) {
        self.mailbox.trust.sender_ask = Some(SenderAsk {
            message_id,
            mode,
            yes_no: true,
        });
    }

    fn answer_always_for_sender(&mut self, yes: bool) {
        let Some(ask) = self.mailbox.trust.sender_ask.take() else {
            return;
        };
        if yes {
            self.queue_move(ask.message_id, ask.mode, true, false);
        } else {
            self.status_message = Some("Just this one".into());
        }
    }

    fn queue_move(
        &mut self,
        message_id: MessageId,
        mode: ModeKindData,
        sender: bool,
        not_sure: bool,
    ) {
        let status = if sender {
            format!("Moving the sender to {}...", mode.name())
        } else {
            format!("Moving to {}...", mode.name())
        };
        self.queue_mutation(
            Command::MoveMessage(ops::MoveMessage {
                message_id,
                mode,
                sender,
                dry_run: false,
                source: not_sure.then(|| "not_sure".to_string()),
            }),
            MutationEffect::ModeDone(String::new()),
            status,
        );
    }

    fn clamp_now_selection(&mut self) {
        if self.mailbox.mailbox_view == MailboxView::Now {
            self.mailbox.selected_index = self
                .mailbox
                .selected_index
                .min(self.mailbox.now_page.row_count().saturating_sub(1));
        }
    }

    pub(crate) fn after_move(&mut self, outcome: &MoveOutcomeData, not_sure: bool) {
        if outcome.ask_sender.is_some() && !not_sure {
            self.mailbox.trust.sender_ask = Some(SenderAsk {
                message_id: outcome.message_id.clone(),
                mode: outcome.to,
                yes_no: false,
            });
        }
        if let Some(hint) = &outcome.hint {
            if !self.mailbox.trust.move_hint_shown {
                self.mailbox.trust.move_hint_shown = true;
                self.push_toast(Toast::info(crate::ui::sanitize::one_line(hint)));
            }
        }
        self.mailbox.trust.clear_chips();
        self.refetch_arrivals_list();
    }

    pub(crate) fn set_arrivals(&mut self, arrivals: ArrivalsData) {
        let before = self.mailbox.now_page.arrivals_rows().len();
        let first_question = !arrivals.not_sure.is_empty();
        let hint = arrivals.not_sure_hint.clone();
        self.mailbox.now_page.arrivals = Some(arrivals);
        let after = self.mailbox.now_page.arrivals_rows().len();
        if self.mailbox.mailbox_view == MailboxView::Now && self.mailbox.selected_index >= before {
            self.mailbox.selected_index =
                (self.mailbox.selected_index + after).saturating_sub(before);
        }
        self.clamp_now_selection();
        if first_question && !self.mailbox.trust.not_sure_hint_shown {
            if let Some(hint) = hint {
                self.mailbox.trust.not_sure_hint_shown = true;
                self.status_message = Some(crate::ui::sanitize::one_line(&hint));
            }
        }
    }

    fn refetch_arrivals_list(&mut self) {
        let bucket = self
            .mailbox
            .trust
            .arrivals_list
            .as_ref()
            .map(|list| list.bucket);
        if let Some(bucket) = bucket {
            self.open_arrivals_list(bucket);
        }
    }

    fn open_arrivals_list(&mut self, bucket: Option<ArrivalBucketData>) {
        let Some(arrivals) = self.mailbox.now_page.arrivals.as_ref() else {
            return;
        };
        let (since, until) = match &self.mailbox.trust.arrivals_list {
            Some(list) => (list.since, list.until),
            None => (arrivals.since, arrivals.until),
        };
        let buckets = arrivals
            .counts
            .iter()
            .chain(&arrivals.also)
            .map(|count| count.bucket)
            .collect();
        self.mailbox.trust.arrivals_list = Some(ArrivalsListState {
            since,
            until,
            buckets,
            bucket,
            list: None,
            selected: 0,
        });
        self.mailbox.trust.pending_list = Some(ArrivalsListFetch {
            since,
            until,
            bucket,
        });
    }

    pub(crate) fn set_arrivals_list(&mut self, fetch: &ArrivalsListFetch, list: ArrivalListData) {
        let Some(state) = self.mailbox.trust.arrivals_list.as_mut() else {
            return;
        };
        if state.bucket != fetch.bucket {
            return;
        }
        state.selected = state.selected.min(list.items.len().saturating_sub(1));
        state.list = Some(list);
    }

    pub(crate) fn request_visible_chips(&mut self) {
        if self.screen != Screen::Mailbox
            || self.search.active
            || self.mailbox.mailbox_view != MailboxView::Messages
        {
            return;
        }
        let window = (
            self.mailbox.envelopes.len(),
            self.mailbox.scroll_offset,
            self.mailbox.mail_list_mode == MailListMode::Threads,
        );
        if self.mailbox.trust.chip_window == Some(window) {
            return;
        }
        let rows = self.mail_list_rows();
        let ids: Vec<MessageId> = rows
            .iter()
            .skip(self.mailbox.scroll_offset)
            .take(super::state::CHIP_BATCH)
            .map(|row| row.representative.id.clone())
            .collect();
        self.mailbox.trust.want_chips(ids.iter());
        if self.mailbox.trust.pending_chips.is_some()
            || ids
                .iter()
                .all(|id| self.mailbox.trust.chips_requested.contains(id))
        {
            self.mailbox.trust.chip_window = Some(window);
        }
    }

    pub(crate) fn selected_mode_chip(&self) -> Option<&str> {
        if self.mailbox.mailbox_view != MailboxView::Messages {
            return None;
        }
        let row = self.selected_mail_row()?;
        self.mailbox
            .trust
            .chips
            .get(&row.representative.id)
            .map(|item| item.chip.as_str())
    }

    pub(crate) fn modes_changed(&mut self) {
        self.mailbox.trust.clear_chips();
        self.refresh_now();
        match self.mailbox.mailbox_view {
            MailboxView::People => self.refresh_messages(),
            MailboxView::Desk => self.refresh_places(),
            MailboxView::Todo => self.refresh_todo(),
            MailboxView::Updates => self.refresh_updates(),
            MailboxView::Reading => self.refresh_reading(),
            _ => {}
        }
        self.refetch_arrivals_list();
    }

    pub(super) fn move_menu_key(&mut self, key: crossterm::event::KeyEvent) -> Option<Action> {
        let menu = self.mailbox.trust.move_menu.as_mut()?;
        let options = menu.options();
        let chosen = match key.code {
            KeyCode::Esc | KeyCode::Char('q') if key.modifiers == KeyModifiers::NONE => {
                self.mailbox.trust.move_menu = None;
                return None;
            }
            KeyCode::Down | KeyCode::Char('j') if key.modifiers == KeyModifiers::NONE => {
                menu.selected = (menu.selected + 1) % options.len().max(1);
                return None;
            }
            KeyCode::Up | KeyCode::Char('k') if key.modifiers == KeyModifiers::NONE => {
                menu.selected = menu
                    .selected
                    .checked_sub(1)
                    .unwrap_or_else(|| options.len().saturating_sub(1));
                return None;
            }
            KeyCode::Enter => *options.get(menu.selected)?,
            KeyCode::Char(c) if plain_or_shift(key.modifiers) => {
                let c = if menu.sender_only {
                    c.to_ascii_uppercase()
                } else {
                    c
                };
                *options.iter().find(|option| option.key() == c)?
            }
            _ => return None,
        };
        Some(match chosen {
            MoveOption::Email(mode) => Action::MoveEmailTo {
                mode,
                sender: false,
            },
            MoveOption::Sender(mode) => Action::MoveEmailTo { mode, sender: true },
            MoveOption::NewSender(kind) => Action::AnswerNewSender(kind),
        })
    }

    pub(super) fn arrivals_list_key(&mut self, key: crossterm::event::KeyEvent) -> Option<Action> {
        let plain = key.modifiers == KeyModifiers::NONE;
        let shifted = plain_or_shift(key.modifiers);
        let list = self.mailbox.trust.arrivals_list.as_mut()?;
        let count = list.list.as_ref().map_or(0, |list| list.items.len());
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => Some(Action::CloseArrivals),
            KeyCode::Tab => Some(Action::ArrivalsNextBucket),
            KeyCode::Char('j') | KeyCode::Down => {
                list.selected = (list.selected + 1).min(count.saturating_sub(1));
                None
            }
            KeyCode::Char('k') | KeyCode::Up => {
                list.selected = list.selected.saturating_sub(1);
                None
            }
            KeyCode::Char('X') if shifted => Some(Action::OpenMoveMenu),
            KeyCode::Char('P') if shifted => Some(Action::OpenSenderMoveMenu),
            KeyCode::Char('u' | 'z') if plain => Some(Action::UndoLastMutation),
            KeyCode::Enter | KeyCode::Char('o') => {
                let message_id = list.selected_item()?.message_id.clone();
                self.mailbox.trust.arrivals_list = None;
                self.mailbox.pending_invite_open = Some(message_id);
                self.status_message = Some("Opening the email…".into());
                None
            }
            _ => None,
        }
    }

    pub(super) fn sender_ask_key(&mut self, key: crossterm::event::KeyEvent) -> Option<Action> {
        let asking = self
            .mailbox
            .trust
            .sender_ask
            .as_ref()
            .is_some_and(|ask| ask.yes_no);
        if !asking {
            return None;
        }
        match (key.code, key.modifiers) {
            (KeyCode::Char('y'), KeyModifiers::NONE) | (KeyCode::Enter, _) => {
                Some(Action::AnswerAlwaysForSender(true))
            }
            (KeyCode::Char('n'), KeyModifiers::NONE) | (KeyCode::Esc, _) => {
                Some(Action::AnswerAlwaysForSender(false))
            }
            _ => {
                self.mailbox.trust.sender_ask = None;
                None
            }
        }
    }
}
