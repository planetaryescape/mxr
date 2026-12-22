use super::key_dispatch::DefinedKey;
use super::*;
use crate::app::list_advance::next_after_removal;
use crate::app::state::{
    row_key, AckCountdown, DoneNote, MessagesFilterPicker, MessagesFocus, MessagesItem,
    MessagesRowKey,
};
use crate::ui::messages_lens::topic_label;
use chrono::Offset as _;
use mxr_client::types::{AckPlanData, MessagesData, MessagesRowData, ModeKindData, PersonPageData};
use mxr_client::{ops, Command};
use mxr_core::id::ThreadId;

pub(crate) const MESSAGES_MODE: &str = mxr_client::types::MESSAGES_GUIDE.mode;

pub(crate) struct MessagesTopic {
    pub account_id: mxr_core::AccountId,
    pub thread_id: ThreadId,
    pub reply_to: MessageId,
    pub latest: MessageId,
    pub who: String,
}

impl App {
    pub(super) fn apply_messages_action(&mut self, action: Action) {
        match action {
            Action::MessagesOpen => self.messages_open(),
            Action::MessagesAck => self.messages_ack(),
            Action::MessagesCancelAck => self.cancel_messages_ack(),
            Action::MessagesDone => self.messages_done(),
            Action::MessagesPin => self.messages_pin(),
            Action::MessagesNewTopic => self.messages_new_topic(),
            Action::MessagesPrevTopic => self.step_topic(false),
            Action::MessagesNextTopic => self.step_topic(true),
            Action::MessagesPersonPage => {
                if self.selected_messages_row().is_some() {
                    self.mailbox.messages_page.focus = MessagesFocus::Person;
                }
            }
            Action::MessagesAsSent => self.messages_as_sent(),
            Action::MessagesFilter => {
                self.modals.messages_filter = Some(MessagesFilterPicker::default());
                self.guard_messages_ack();
            }
            Action::MessagesCycleFilter => {
                self.cancel_messages_ack();
                let next = match self.mailbox.messages_page.filter.turn {
                    None => 1,
                    Some(mxr_client::types::MessagesTurnData::All) => 2,
                    Some(mxr_client::types::MessagesTurnData::Mine) => 3,
                    Some(mxr_client::types::MessagesTurnData::Theirs) => 0,
                };
                self.apply_messages_filter_choice(next);
            }
            Action::MessagesBack => self.messages_back(),
            _ => {}
        }
    }

    pub(super) fn open_messages(&mut self) {
        self.enter_mode_view(MailboxView::People);
        let page = &mut self.mailbox.messages_page;
        page.focus = MessagesFocus::List;
        if page.filter != mxr_client::types::MessagesFilterData::default() {
            page.messages = None;
            page.page = None;
            page.page_for = None;
            page.pending_person = None;
            page.person_target = None;
        }
        page.filter = mxr_client::types::MessagesFilterData::default();
        page.pending_refresh = true;
        self.mailbox.pending_rail_refresh = true;
    }

    pub(crate) fn messages_view(&self) -> crate::ui::messages_lens::MessagesView<'_> {
        let now = chrono::Utc::now();
        let ack_seconds_left = self.mailbox.messages_page.ack.as_ref().map(|ack| {
            ack.send_at
                .saturating_duration_since(std::time::Instant::now())
                .as_secs()
                + 1
        });
        crate::ui::messages_lens::MessagesView {
            page: &self.mailbox.messages_page,
            selected_index: self.mailbox.selected_index,
            active_pane: &self.mailbox.active_pane,
            now,
            offset: now.with_timezone(&chrono::Local).offset().fix(),
            ack_seconds_left,
            account_marks: self.account_marks(),
        }
    }

    pub(crate) fn messages_list_focused(&self) -> bool {
        self.screen == Screen::Mailbox
            && self.mailbox.mailbox_view == MailboxView::People
            && self.mailbox.active_pane == ActivePane::MailList
    }

    pub fn selected_messages_row(&self) -> Option<&MessagesRowData> {
        self.mailbox
            .messages_page
            .row_at(self.mailbox.selected_index)
    }

    pub(crate) fn refresh_messages(&mut self) {
        if self.mailbox.mailbox_view != MailboxView::People {
            return;
        }
        let page = &mut self.mailbox.messages_page;
        page.pending_refresh = true;
        if let Some((row, topic)) = page.person_target.clone() {
            page.ask_person(row, topic);
        } else if let Some(row) = page.page_for.clone() {
            let topic = page
                .page
                .as_ref()
                .and_then(|p| p.conversation.as_ref())
                .map(|c| c.thread_id.clone());
            page.ask_person(row, topic);
        }
    }

    pub(crate) fn set_messages(
        &mut self,
        messages: MessagesData,
        guide: Option<mxr_client::types::ModeGuideData>,
    ) {
        let page = &mut self.mailbox.messages_page;
        if messages.filter != page.filter {
            return;
        }
        let before = page.row_keys();
        let selected = page.row_at(self.mailbox.selected_index).map(row_key);
        page.messages = Some(messages);
        if guide.is_some() {
            page.guide = guide;
        }
        if self.mailbox.mailbox_view == MailboxView::People {
            self.reselect_messages_row(&before, selected.as_ref());
            self.select_requested_messages_row();
        }
        self.sync_messages_page();
        self.guard_messages_ack();
    }

    pub(crate) fn open_messages_person(&mut self, row_id: String) {
        self.open_messages();
        self.mailbox.messages_page.select_row = Some(row_id);
        self.select_requested_messages_row();
    }

    pub(crate) fn open_messages_thread(&mut self, thread_id: ThreadId) {
        self.open_messages();
        self.mailbox.messages_page.select_row = None;
        self.mailbox.messages_page.select_thread = Some(thread_id);
        self.select_requested_messages_row();
    }

    fn select_requested_messages_row(&mut self) {
        if self.mailbox.messages_page.select_thread.is_some() {
            self.select_requested_messages_thread();
            return;
        }
        let page = &mut self.mailbox.messages_page;
        let Some(row_id) = page.select_row.clone() else {
            return;
        };
        let Some(messages) = &page.messages else {
            return;
        };
        if page.pending_refresh {
            return;
        }
        page.select_row = None;
        let row = messages
            .your_turn
            .iter()
            .chain(&messages.pinned)
            .chain(&messages.recent)
            .chain(&messages.quiet)
            .find(|row| row.id == row_id);
        let Some(key) = row.map(row_key) else {
            self.status_message = Some("They aren't in Messages right now".into());
            return;
        };
        if page.in_quiet(&key) {
            page.quiet_open = true;
        }
        if let Some(index) = page.index_of(&key) {
            self.mailbox.selected_index = index;
        }
        self.sync_messages_page();
    }

    fn select_requested_messages_thread(&mut self) {
        let page = &mut self.mailbox.messages_page;
        let (Some(thread_id), Some(messages)) = (page.select_thread.clone(), &page.messages) else {
            return;
        };
        if page.pending_refresh {
            return;
        }
        page.select_thread = None;
        let row = messages
            .your_turn
            .iter()
            .chain(&messages.pinned)
            .chain(&messages.recent)
            .chain(&messages.quiet)
            .find(|row| row.topics.iter().any(|topic| topic.thread_id == thread_id));
        let Some(row) = row else {
            self.status_message = Some("They aren't in Messages right now".into());
            return;
        };
        let (key, id) = (row_key(row), row.id.clone());
        if page.in_quiet(&key) {
            page.quiet_open = true;
        }
        if let Some(index) = page.index_of(&key) {
            self.mailbox.selected_index = index;
        }
        let page = &mut self.mailbox.messages_page;
        page.focus = MessagesFocus::Person;
        page.expanded.clear();
        page.ask_person(id, Some(thread_id));
    }

    fn reselect_messages_row(
        &mut self,
        before: &[MessagesRowKey],
        selected: Option<&MessagesRowKey>,
    ) {
        let page = &mut self.mailbox.messages_page;
        if let Some(id) = selected {
            if page.in_quiet(id) && !page.quiet_open && page.index_of(id).is_none() {
                page.quiet_open = true;
            }
        }
        let shown = page.row_keys();
        let target = selected.and_then(|key| {
            page.index_of(key).or_else(|| {
                next_after_removal(before, key, |other| shown.contains(other))
                    .and_then(|next| page.index_of(next))
            })
        });
        self.mailbox.selected_index = target.unwrap_or_else(|| {
            self.mailbox
                .selected_index
                .min(page.item_count().saturating_sub(1))
        });
    }

    pub(crate) fn set_person_page(
        &mut self,
        row_id: String,
        topic: Option<ThreadId>,
        page: PersonPageData,
    ) {
        let state = &mut self.mailbox.messages_page;
        if state
            .person_target
            .as_ref()
            .is_some_and(|target| *target != (row_id.clone(), topic))
        {
            return;
        }
        state.page_for = Some(row_id);
        state.page = Some(page);
        self.guard_messages_ack();
    }

    pub(crate) fn sync_messages_page(&mut self) {
        if self.mailbox.mailbox_view != MailboxView::People {
            return;
        }
        let Some(id) = self.selected_messages_row().map(|row| row.id.clone()) else {
            return;
        };
        let page = &mut self.mailbox.messages_page;
        let shown = page.page_for.as_deref() == Some(id.as_str());
        let asked = page
            .pending_person
            .as_ref()
            .is_some_and(|(pending, _)| *pending == id);
        if !shown && !asked {
            page.ask_person(id, None);
            page.expanded.clear();
        }
    }

    pub(crate) fn selected_messages_topic(&self) -> Option<MessagesTopic> {
        let row = self.selected_messages_row()?;
        let who = row.person.as_ref().map_or_else(
            || row.title.clone(),
            mxr_client::types::PersonRefData::first_name,
        );
        let page = self.mailbox.messages_page.page_for_row(row);
        if let Some(conversation) = page.and_then(|page| page.conversation.as_ref()) {
            return Some(MessagesTopic {
                account_id: conversation.account_id.clone(),
                thread_id: conversation.thread_id.clone(),
                reply_to: conversation.composer.reply_to_message_id.clone(),
                latest: conversation.messages.last().map_or_else(
                    || conversation.composer.reply_to_message_id.clone(),
                    |m| m.message_id.clone(),
                ),
                who,
            });
        }
        let topic = row.topics.first()?;
        Some(MessagesTopic {
            account_id: topic.account_id.clone(),
            thread_id: topic.thread_id.clone(),
            reply_to: topic.reply_to_message_id.clone(),
            latest: topic
                .message_ids
                .last()
                .cloned()
                .unwrap_or_else(|| topic.reply_to_message_id.clone()),
            who,
        })
    }

    fn messages_open(&mut self) {
        let index = self.mailbox.selected_index;
        let page = &mut self.mailbox.messages_page;
        match page.items().get(index) {
            Some(MessagesItem::QuietToggle(_)) => page.quiet_open = !page.quiet_open,
            Some(MessagesItem::Row(_)) if page.focus == MessagesFocus::Person => {
                let ids: Vec<MessageId> = page
                    .page
                    .as_ref()
                    .and_then(|p| p.conversation.as_ref())
                    .map(|c| {
                        c.messages
                            .iter()
                            .filter(|m| m.layout == mxr_client::types::MessageLayoutData::Letter)
                            .map(|m| m.message_id.clone())
                            .collect()
                    })
                    .unwrap_or_default();
                if ids.iter().all(|id| page.expanded.contains(id)) {
                    page.expanded.clear();
                } else {
                    page.expanded.extend(ids);
                }
            }
            Some(MessagesItem::Row(_)) => page.focus = MessagesFocus::Person,
            None => {}
        }
    }

    fn messages_ack(&mut self) {
        let Some(topic) = self.selected_messages_topic() else {
            self.status_message = Some("No conversation selected".into());
            return;
        };
        let page = &mut self.mailbox.messages_page;
        page.ack = None;
        page.ack_requested = Some(topic.thread_id.clone());
        page.pending_ack_preview = Some(topic.thread_id);
        self.status_message = Some("Preparing got it…".into());
    }

    pub(crate) fn show_messages_ack(&mut self, plan: AckPlanData, now: std::time::Instant) {
        let asked = self.mailbox.messages_page.ack_requested.take();
        if asked.as_ref() != Some(&plan.thread_id)
            || !self.messages_ack_still_wanted(&plan.thread_id)
        {
            return;
        }
        self.status_message = None;
        let to = plan
            .to
            .first()
            .map(|address| mxr_client::types::first_name(address.name.as_deref(), &address.email))
            .unwrap_or_default();
        let send_at = now + std::time::Duration::from_secs(u64::from(plan.countdown_seconds));
        self.mailbox.messages_page.ack = Some(AckCountdown { plan, to, send_at });
    }

    pub fn tick_messages_ack(&mut self, now: std::time::Instant) {
        let due = self
            .mailbox
            .messages_page
            .ack
            .as_ref()
            .is_some_and(|ack| now >= ack.send_at);
        if !due {
            return;
        }
        let Some(ack) = self.mailbox.messages_page.ack.take() else {
            return;
        };
        if !self.messages_ack_still_wanted(&ack.plan.thread_id) {
            return;
        }
        self.mailbox.messages_page.mark_done(&ack.plan.thread_id);
        self.queue_mutation(
            Command::AckMessage(ops::AckMessage {
                thread_id: ack.plan.thread_id.clone(),
                dry_run: false,
                expect_text: Some(ack.plan.text.clone()),
                preview_token: ack.plan.preview_token.clone(),
            }),
            MutationEffect::Messages(format!(
                "Sent got it to {}",
                crate::ui::sanitize::one_line(&ack.to)
            )),
            "Sending got it…".into(),
        );
    }

    fn cancel_messages_ack(&mut self) {
        let page = &mut self.mailbox.messages_page;
        let waiting = page.ack_requested.take().is_some();
        if page.ack.take().is_some() || waiting {
            self.push_toast(Toast::info("Got it not sent"));
        }
    }

    fn messages_ack_still_wanted(&self, thread_id: &ThreadId) -> bool {
        if self.should_quit
            || !self.messages_list_focused()
            || self.modals.messages_filter.is_some()
        {
            return false;
        }
        let page = &self.mailbox.messages_page;
        let Some(row) = self.selected_messages_row() else {
            return false;
        };
        if let Some((row_id, topic)) = &page.pending_person {
            if *row_id != row.id || topic.as_ref().is_some_and(|t| t != thread_id) {
                return false;
            }
        }
        self.selected_messages_topic()
            .is_some_and(|topic| &topic.thread_id == thread_id)
    }

    pub(crate) fn guard_messages_ack(&mut self) {
        let page = &self.mailbox.messages_page;
        let thread = page
            .ack
            .as_ref()
            .map(|ack| ack.plan.thread_id.clone())
            .or_else(|| page.ack_requested.clone());
        if let Some(thread) = thread {
            if !self.messages_ack_still_wanted(&thread) {
                self.cancel_messages_ack();
            }
        }
    }

    fn messages_done(&mut self) {
        let Some(topic) = self.selected_messages_topic() else {
            return;
        };
        let page = &self.mailbox.messages_page;
        if page.is_done_here(&topic.thread_id) || !page.target_shown() {
            return;
        }
        let Some(row) = self.selected_messages_row() else {
            return;
        };
        let row_id = row.id.clone();
        let key = row_key(row);
        let title = row.title.clone();
        let page = &self.mailbox.messages_page;
        let shown = page.page_for_row(row);
        let topics = shown.map_or(row.topics.as_slice(), |p| p.topics.as_slice());
        let subject = shown
            .and_then(|p| p.conversation.as_ref())
            .map(|c| c.subject.clone())
            .or_else(|| {
                topics
                    .iter()
                    .find(|t| t.thread_id == topic.thread_id)
                    .map(|t| t.subject.clone())
            })
            .unwrap_or_default();
        let open: std::collections::HashSet<&ThreadId> = row
            .topics
            .iter()
            .filter(|t| t.state != mxr_client::types::TopicStateData::Done)
            .map(|t| &t.thread_id)
            .collect();
        let still_open = |id: &ThreadId| *id != topic.thread_id && open.contains(&id);
        let ids: Vec<ThreadId> = topics.iter().map(|t| t.thread_id.clone()).collect();
        let next_topic = next_after_removal(&ids, &topic.thread_id, still_open)
            .or_else(|| ids.iter().find(|id| still_open(id)))
            .and_then(|id| topics.iter().find(|t| &t.thread_id == id))
            .map(|t| (t.thread_id.clone(), topic_label(t)));
        let before_rows = page.row_keys();

        self.mailbox.messages_page.mark_done_here(&topic.thread_id);
        let note = if let Some((thread, label)) = next_topic {
            let page = &mut self.mailbox.messages_page;
            if let Some(index) = page.index_of(&key) {
                self.mailbox.selected_index = index;
            }
            page.ask_person(row_id, Some(thread));
            page.expanded.clear();
            DoneNote {
                head: format!("Done: {subject}."),
                next: Some(label),
            }
        } else {
            let page = &self.mailbox.messages_page;
            let shown_now = page.row_keys();
            let next = next_after_removal(&before_rows, &key, |other| shown_now.contains(other));
            let index = next.and_then(|next| page.index_of(next));
            let next_title = index
                .and_then(|at| page.row_at(at))
                .map(|r| r.title.clone());
            let count = page.item_count();
            self.mailbox.selected_index =
                index.unwrap_or_else(|| self.mailbox.selected_index.min(count.saturating_sub(1)));
            self.sync_messages_page();
            DoneNote {
                head: format!("Done with {title}."),
                next: next_title,
            }
        };
        let mutation = self.queue_mode_done(ModeKindData::Messages, topic.thread_id);
        self.mailbox.messages_page.done_notes.insert(mutation, note);
        self.explain_done_here_once();
    }

    fn messages_pin(&mut self) {
        let Some(row) = self.selected_messages_row() else {
            return;
        };
        let Some(person) = row.person.clone() else {
            self.status_message = Some("Pin a person; a group thread can't be pinned".into());
            return;
        };
        let account_id = row.account_id.clone();
        let label = crate::ui::sanitize::one_line(person.label());
        let (request, status) = if row.pinned {
            (
                Command::UnwatchCadence(ops::UnwatchCadence {
                    account_id,
                    email: person.id.clone(),
                }),
                format!("Unpinned {label}"),
            )
        } else {
            (
                Command::WatchCadence(ops::WatchCadence {
                    account_id,
                    email: person.id.clone(),
                    expected_days: None,
                    note: None,
                    allow_list_sender: false,
                }),
                format!("Pinned {label}"),
            )
        };
        self.queue_mutation(request, MutationEffect::Messages(status), "Saving…".into());
    }

    fn messages_new_topic(&mut self) {
        let Some(row) = self.selected_messages_row() else {
            return;
        };
        let to = match &row.person {
            Some(person) => person.id.clone(),
            None => row
                .members
                .iter()
                .map(|member| member.id.clone())
                .collect::<Vec<_>>()
                .join(", "),
        };
        self.compose.pending_compose = Some(ComposeAction::New {
            to,
            subject: String::new(),
        });
    }

    fn step_topic(&mut self, forward: bool) {
        let Some(row) = self.selected_messages_row() else {
            return;
        };
        let row_id = row.id.clone();
        let Some(page) = self.mailbox.messages_page.page_for_row(row) else {
            return;
        };
        let topics = &page.topics;
        if topics.len() < 2 {
            return;
        }
        let current = page
            .conversation
            .as_ref()
            .and_then(|c| topics.iter().position(|t| t.thread_id == c.thread_id))
            .unwrap_or(0);
        let next = if forward {
            (current + 1) % topics.len()
        } else {
            (current + topics.len() - 1) % topics.len()
        };
        let thread = topics[next].thread_id.clone();
        let state = &mut self.mailbox.messages_page;
        state.ask_person(row_id, Some(thread));
        state.expanded.clear();
    }

    fn messages_as_sent(&mut self) {
        let Some(topic) = self.selected_messages_topic() else {
            return;
        };
        self.mailbox.pending_invite_open = Some(topic.latest);
        self.status_message = Some("Opening the email as sent…".into());
    }

    fn messages_back(&mut self) {
        if self.mailbox.messages_page.focus == MessagesFocus::Person {
            self.mailbox.messages_page.focus = MessagesFocus::List;
        }
    }

    pub(super) fn messages_filter_picker_key(&mut self, key: crossterm::event::KeyEvent) {
        let Some(picker) = self.modals.messages_filter else {
            return;
        };
        let plain = key.modifiers == KeyModifiers::NONE;
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => self.modals.messages_filter = None,
            KeyCode::Char('f') if key.modifiers == KeyModifiers::CONTROL => {
                self.modals.messages_filter = None;
            }
            KeyCode::Char('j') | KeyCode::Down if plain => {
                self.set_messages_filter_cursor(
                    (picker.cursor + 1).min(MessagesFilterPicker::LAST),
                );
            }
            KeyCode::Char('k') | KeyCode::Up if plain => {
                self.set_messages_filter_cursor(picker.cursor.saturating_sub(1));
            }
            KeyCode::Enter | KeyCode::Char(' ') if plain => {
                self.apply_messages_filter_choice(picker.cursor);
            }
            _ => {}
        }
    }

    fn set_messages_filter_cursor(&mut self, cursor: usize) {
        self.modals.messages_filter = Some(MessagesFilterPicker { cursor });
    }

    fn apply_messages_filter_choice(&mut self, cursor: usize) {
        let page = &mut self.mailbox.messages_page;
        let previous_view = page.filter.turn;
        match cursor {
            0 => page.filter.turn = None,
            1 => page.filter.turn = Some(mxr_client::types::MessagesTurnData::All),
            2 => page.filter.turn = Some(mxr_client::types::MessagesTurnData::Mine),
            3 => page.filter.turn = Some(mxr_client::types::MessagesTurnData::Theirs),
            4 => page.filter.unread = !page.filter.unread,
            5 => page.filter.past_pace = !page.filter.past_pace,
            6 => page.filter = mxr_client::types::MessagesFilterData::default(),
            _ => return,
        }
        if previous_view != page.filter.turn {
            page.messages = None;
            page.page = None;
            page.page_for = None;
            page.pending_person = None;
            page.person_target = None;
        }
        page.pending_refresh = true;
    }

    pub(super) fn messages_lens_key(&mut self, key: crossterm::event::KeyEvent) -> Option<Action> {
        let plain = key.modifiers == KeyModifiers::NONE;
        let page = &self.mailbox.messages_page;
        if page.ack.is_some() || page.ack_requested.is_some() {
            match key.code {
                KeyCode::Char('u') if plain => return Some(Action::MessagesCancelAck),
                KeyCode::Esc => return Some(Action::MessagesCancelAck),
                _ => {}
            }
        }
        if key.code == KeyCode::Esc && self.active_hint().is_some() {
            return Some(Action::DismissHint);
        }
        match self.defined_key("messages", key) {
            DefinedKey::Inline("inline:focus_sidebar") => {
                if self.mailbox.messages_page.focus == MessagesFocus::Person {
                    self.mailbox.messages_page.focus = MessagesFocus::List;
                } else {
                    self.mailbox.active_pane = ActivePane::Sidebar;
                    self.guard_messages_ack();
                }
                None
            }
            defined => self.run_defined_key(defined),
        }
    }
}
