use super::mutation_helpers::BulkActionRequest;
use super::*;
use mxr_sdk::{ops, Command};

impl App {
    pub(super) fn apply_mutation_action(&mut self, action: Action) {
        if matches!(action, Action::Archive | Action::MarkReadAndArchive) && self.done_on_desk_row()
        {
            return;
        }
        if self.desk_list_focused()
            && matches!(
                action,
                Action::ApplyLabel
                    | Action::MoveToLabel
                    | Action::RouteToLabel
                    | Action::Unsubscribe
                    | Action::ToggleSelect
                    | Action::VisualLineMode
                    | Action::PatternSelect(_)
            )
        {
            self.status_message =
                Some("Open the conversation (Enter) to do that from the desk".into());
            return;
        }
        match action {
            Action::ArchiveNext => self.archive_and_step(true),
            Action::ArchivePrev => self.archive_and_step(false),
            Action::Archive => {
                let ids = self.mutation_target_ids();
                if !ids.is_empty() {
                    let removes_from_view = self.active_label_matches("INBOX");
                    let completion_effect = if removes_from_view {
                        remove_from_list_effect(&ids)
                    } else {
                        MutationEffect::StatusOnly(format!(
                            "Archived {} {}",
                            ids.len(),
                            pluralize_messages(ids.len())
                        ))
                    };
                    let optimistic_effect = None;
                    self.queue_or_confirm_bulk_action(BulkActionRequest {
                        title: "Archive messages".into(),
                        detail: bulk_message_detail("archive", ids.len()),
                        request: ops::Mutation::new(MutationCommand::Archive {
                            message_ids: ids.clone(),
                        })
                        .into(),
                        effect: completion_effect,
                        optimistic_effect,
                        status_message: "Archiving...".into(),
                        count: ids.len(),
                    });
                }
            }
            Action::MarkReadAndArchive => {
                let ids = self.mutation_target_ids();
                if !ids.is_empty() {
                    let removes_from_view = self.active_label_matches("INBOX");
                    let completion_effect = if removes_from_view {
                        remove_from_list_effect(&ids)
                    } else {
                        MutationEffect::StatusOnly(format!(
                            "Marked {} {} as read and archived",
                            ids.len(),
                            pluralize_messages(ids.len())
                        ))
                    };
                    let optimistic_effect =
                        removes_from_view.then(|| remove_from_list_effect(&ids));
                    self.queue_or_confirm_bulk_action(BulkActionRequest {
                        title: "Mark messages as read and archive".into(),
                        detail: bulk_message_detail("mark as read and archive", ids.len()),
                        request: ops::Mutation::new(MutationCommand::ReadAndArchive {
                            message_ids: ids.clone(),
                        })
                        .into(),
                        effect: completion_effect,
                        optimistic_effect,
                        status_message: format!(
                            "Marking {} {} as read and archiving...",
                            ids.len(),
                            pluralize_messages(ids.len())
                        ),
                        count: ids.len(),
                    });
                }
            }
            Action::Trash => {
                let ids = self.mutation_target_ids();
                if !ids.is_empty() {
                    let effect = remove_from_list_effect(&ids);
                    self.queue_or_confirm_bulk_action(BulkActionRequest {
                        title: "Delete messages".into(),
                        detail: bulk_message_detail("delete", ids.len()),
                        request: ops::Mutation::new(MutationCommand::Trash {
                            message_ids: ids.clone(),
                        })
                        .into(),
                        effect: effect.clone(),
                        optimistic_effect: Some(effect),
                        status_message: "Trashing...".into(),
                        count: ids.len(),
                    });
                }
            }
            Action::Spam => {
                let ids = self.mutation_target_ids();
                if !ids.is_empty() {
                    let effect = remove_from_list_effect(&ids);
                    self.queue_or_confirm_bulk_action(BulkActionRequest {
                        title: "Mark as spam".into(),
                        detail: bulk_message_detail("mark as spam", ids.len()),
                        request: ops::Mutation::new(MutationCommand::Spam {
                            message_ids: ids.clone(),
                        })
                        .into(),
                        effect: effect.clone(),
                        optimistic_effect: Some(effect),
                        status_message: "Marking as spam...".into(),
                        count: ids.len(),
                    });
                }
            }
            Action::UndoLastMutation => {
                if self.pending_invite_send.take().is_some() {
                    self.status_message =
                        Some(mxr_core::i18n::EN.status.invite_cancelled.to_string());
                } else if self.newest_change_unanswered() {
                    self.undo_when_settled = true;
                    self.status_message =
                        Some(mxr_core::i18n::EN.status.undo_when_settled.to_string());
                } else if let Some(undo) = self.take_pending_undo() {
                    let undone = self.pending_undo_of.take();
                    let status = undo.undoing_label();
                    let focus_effect = self.focus_undo_effect(&undo.verb_past);
                    match undo.action {
                        UndoAction::Mutations(mutation_ids) => {
                            let effect = if let Some(effect) = focus_effect {
                                effect
                            } else if self.mailbox.mailbox_view == MailboxView::Updates {
                                MutationEffect::RefreshUpdates(String::new())
                            } else if self.mailbox.mailbox_view == MailboxView::Reading {
                                MutationEffect::ModeDone(String::new())
                            } else {
                                MutationEffect::RefreshList
                            };
                            self.mailbox.return_to = self.mailbox.last_removed.take();
                            let search_rows =
                                self.search.page.removed.take_if(|rows| rows.by == undone);
                            let mut undo = None;
                            for mutation_id in mutation_ids {
                                undo = Some(self.queue_mutation(
                                    Command::UndoMutation(ops::UndoMutation { mutation_id }),
                                    effect.clone(),
                                    status.clone(),
                                ));
                            }
                            self.search.page.returning.extend(undo.zip(search_rows));
                        }
                        UndoAction::Todos(todo_ids) => {
                            self.queue_mutation(
                                Command::SetTodoState(ops::SetTodoState {
                                    todo_ids,
                                    action: mxr_sdk::types::TodoStateActionData::Undo,
                                    dry_run: false,
                                }),
                                MutationEffect::Todo("Back on the runway".into()),
                                status,
                            );
                        }
                        UndoAction::TodoSchedule { todo_id, previous } => {
                            self.queue_mutation(
                                Command::ScheduleTodo(ops::ScheduleTodo {
                                    todo_id,
                                    when: previous.map(|at| at.to_rfc3339()),
                                    time_zone: None,
                                    dry_run: false,
                                }),
                                MutationEffect::Todo("Date put back".into()),
                                status,
                            );
                        }
                        UndoAction::TodoCorrection {
                            todo_id,
                            correction_id,
                        } => {
                            self.queue_mutation(
                                Command::UndoTodoCorrection(ops::UndoTodoCorrection {
                                    todo_id,
                                    correction_id,
                                    dry_run: false,
                                }),
                                MutationEffect::Todo("Correction undone".into()),
                                status,
                            );
                        }
                        UndoAction::TodoResolution {
                            todo_id,
                            suggestion_id,
                        } => {
                            self.queue_mutation(
                                Command::ResolveTodoSuggestion(ops::ResolveTodoSuggestion {
                                    todo_id,
                                    suggestion_id,
                                    action: mxr_sdk::types::TodoResolutionActionData::Undo,
                                    dry_run: false,
                                }),
                                MutationEffect::Todo("Resolution undone".into()),
                                status,
                            );
                        }
                        UndoAction::Catchup(todo_ids) => {
                            self.queue_mutation(
                                Command::SetTodoCatchup(ops::SetTodoCatchup {
                                    account_id: None,
                                    decision: mxr_sdk::types::TodoCatchupDecisionData::Undecide {
                                        todo_ids,
                                    },
                                    dry_run: false,
                                }),
                                MutationEffect::Todo("Back in the catch-up".into()),
                                status,
                            );
                        }
                        UndoAction::Records(undo) => self.undo_records(undo, status),
                        UndoAction::UpdateSource {
                            account_id,
                            source_key,
                            prior,
                        } => {
                            self.queue_mutation(
                                Command::SetUpdateSource(ops::SetUpdateSource {
                                    account_id: Some(account_id),
                                    source: source_key,
                                    setting: prior,
                                    dry_run: false,
                                }),
                                MutationEffect::ModeDone("Source set back".into()),
                                status,
                            );
                        }
                        UndoAction::UpdatesPin { message_id, pinned } => {
                            self.queue_mutation(
                                Command::PinMessages(ops::PinMessages {
                                    message_ids: vec![message_id],
                                    pinned,
                                }),
                                MutationEffect::RefreshUpdates("Pin set back".into()),
                                status,
                            );
                        }
                        UndoAction::Move(correction_id) => {
                            self.queue_mutation(
                                Command::UndoMove(ops::UndoMove { correction_id }),
                                MutationEffect::ModeDone(String::new()),
                                status,
                            );
                        }
                        UndoAction::CategoryMembership(mutation_id) => {
                            let generation = self.modals.personal_categories.generation;
                            self.pending_category_requests.push((
                                generation,
                                Command::UndoCategoryMembership(ops::UndoCategoryMembership {
                                    mutation_id,
                                }),
                            ));
                            self.status_message = Some(status);
                        }
                        UndoAction::SenderKind {
                            account_id,
                            sender_email,
                            previous,
                        } => {
                            self.queue_mutation(
                                Command::SetSenderKind(ops::SetSenderKind {
                                    account_id,
                                    sender_email,
                                    kind: previous,
                                }),
                                MutationEffect::RefreshPlaces("Sender moved back".into()),
                                status,
                            );
                        }
                    }
                } else {
                    self.status_message =
                        Some("Nothing to undo (window expired or no recent mutation)".into());
                }
            }
            Action::Star => {
                let ids = self.mutation_target_ids();
                if !ids.is_empty() {
                    let conversation_row = self.mailbox.selected_set.is_empty()
                        && self.mailbox.mail_list_mode == MailListMode::Threads;
                    let starred = if let Some(row) = self
                        .desk_list_focused()
                        .then(|| self.selected_desk_row())
                        .flatten()
                    {
                        !row.starred
                    } else if conversation_row {
                        let shown = if self.screen == Screen::Search {
                            self.selected_search_envelope()
                        } else {
                            self.selected_envelope()
                        };
                        shown.is_none_or(|env| !env.flags.contains(MessageFlags::STARRED))
                    } else if ids.len() == 1 {
                        if let Some(env) = self.context_envelope() {
                            !env.flags.contains(MessageFlags::STARRED)
                        } else {
                            true
                        }
                    } else {
                        true
                    };
                    let updates = self.flag_updates_for_ids(&ids, |mut flags| {
                        if starred {
                            flags.insert(MessageFlags::STARRED);
                        } else {
                            flags.remove(MessageFlags::STARRED);
                        }
                        flags
                    });
                    let optimistic_effect = (!updates.is_empty())
                        .then_some(MutationEffect::UpdateFlagsMany { updates });
                    let verb = if starred { "star" } else { "unstar" };
                    let status = if starred {
                        format!(
                            "Starring {} {}...",
                            ids.len(),
                            pluralize_messages(ids.len())
                        )
                    } else {
                        format!(
                            "Unstarring {} {}...",
                            ids.len(),
                            pluralize_messages(ids.len())
                        )
                    };
                    self.queue_or_confirm_bulk_action(BulkActionRequest {
                        title: if starred {
                            "Star messages"
                        } else {
                            "Unstar messages"
                        }
                        .into(),
                        detail: bulk_message_detail(verb, ids.len()),
                        request: ops::Mutation::new(MutationCommand::Star {
                            message_ids: ids.clone(),
                            starred,
                        })
                        .into(),
                        effect: MutationEffect::StatusOnly(if starred {
                            format!("Starred {} {}", ids.len(), pluralize_messages(ids.len()))
                        } else {
                            format!("Unstarred {} {}", ids.len(), pluralize_messages(ids.len()))
                        }),
                        optimistic_effect,
                        status_message: status,
                        count: ids.len(),
                    });
                }
            }
            Action::MarkRead => {
                let ids = self.mutation_target_ids();
                if !ids.is_empty() {
                    let updates = self.flag_updates_for_ids(&ids, |mut flags| {
                        flags.insert(MessageFlags::READ);
                        flags
                    });
                    self.queue_or_confirm_bulk_action(BulkActionRequest {
                        title: "Mark messages as read".into(),
                        detail: bulk_message_detail("mark as read", ids.len()),
                        request: ops::Mutation::new(MutationCommand::SetRead {
                            message_ids: ids.clone(),
                            read: true,
                        })
                        .into(),
                        effect: MutationEffect::StatusOnly(format!(
                            "Marked {} {} as read",
                            ids.len(),
                            pluralize_messages(ids.len())
                        )),
                        optimistic_effect: (!updates.is_empty())
                            .then_some(MutationEffect::UpdateFlagsMany { updates }),
                        status_message: format!(
                            "Marking {} {} as read...",
                            ids.len(),
                            pluralize_messages(ids.len())
                        ),
                        count: ids.len(),
                    });
                }
            }
            Action::MarkUnread => {
                let ids = self.mutation_target_ids();
                if !ids.is_empty() {
                    let updates = self.flag_updates_for_ids(&ids, |mut flags| {
                        flags.remove(MessageFlags::READ);
                        flags
                    });
                    self.queue_or_confirm_bulk_action(BulkActionRequest {
                        title: "Mark messages as unread".into(),
                        detail: bulk_message_detail("mark as unread", ids.len()),
                        request: ops::Mutation::new(MutationCommand::SetRead {
                            message_ids: ids.clone(),
                            read: false,
                        })
                        .into(),
                        effect: MutationEffect::StatusOnly(format!(
                            "Marked {} {} as unread",
                            ids.len(),
                            pluralize_messages(ids.len())
                        )),
                        optimistic_effect: (!updates.is_empty())
                            .then_some(MutationEffect::UpdateFlagsMany { updates }),
                        status_message: format!(
                            "Marking {} {} as unread...",
                            ids.len(),
                            pluralize_messages(ids.len())
                        ),
                        count: ids.len(),
                    });
                }
            }
            Action::ApplyLabel => {
                if let Some((_, ref label_name)) = self.modals.pending_label_action.take() {
                    let ids = self.mutation_target_ids();
                    if let Some(refusal) = self.label_refusal(&ids, label_name) {
                        self.status_message = Some(refusal);
                    } else if !ids.is_empty() {
                        let removing = self.all_have_label(&ids, label_name);
                        let (add, remove) = if removing {
                            (vec![], vec![label_name.clone()])
                        } else {
                            (vec![label_name.clone()], vec![])
                        };
                        let modify = |status: String| MutationEffect::ModifyLabels {
                            message_ids: ids.clone(),
                            add: add.clone(),
                            remove: remove.clone(),
                            status,
                        };
                        let (title, verb, preposition, done, doing) = if removing {
                            ("Remove label", "remove", "from", "Removed", "Removing")
                        } else {
                            ("Apply label", "apply", "to", "Applied", "Applying")
                        };
                        self.queue_or_confirm_bulk_action(BulkActionRequest {
                            title: title.into(),
                            detail: format!(
                                "You are about to {verb} '{label_name}' {preposition} {} {}.",
                                ids.len(),
                                pluralize_messages(ids.len())
                            ),
                            request: ops::Mutation::new(MutationCommand::ModifyLabels {
                                message_ids: ids.clone(),
                                add: add.clone(),
                                remove: remove.clone(),
                            })
                            .into(),
                            effect: modify(format!("{done} label '{label_name}'")),
                            optimistic_effect: Some(modify(String::new())),
                            status_message: format!("{doing} label '{label_name}'..."),
                            count: ids.len(),
                        });
                    }
                } else {
                    self.open_label_picker(LabelPickerMode::Apply);
                }
            }
            Action::MoveToLabel => {
                if let Some((_, ref label_name)) = self.modals.pending_label_action.take() {
                    let ids = self.mutation_target_ids();
                    if let Some(refusal) = self.label_refusal(&ids, label_name) {
                        self.status_message = Some(refusal);
                    } else if !ids.is_empty() {
                        let optimistic_effect = remove_from_list_effect(&ids);
                        self.queue_or_confirm_bulk_action(BulkActionRequest {
                            title: "Move messages".into(),
                            detail: format!(
                                "You are about to move {} {} to '{}'.",
                                ids.len(),
                                pluralize_messages(ids.len()),
                                label_name
                            ),
                            request: ops::Mutation::new(MutationCommand::Move {
                                message_ids: ids.clone(),
                                target_label: label_name.clone(),
                            })
                            .into(),
                            effect: remove_from_list_effect(&ids),
                            optimistic_effect: Some(optimistic_effect),
                            status_message: format!("Moving to '{label_name}'..."),
                            count: ids.len(),
                        });
                    }
                } else {
                    self.open_label_picker(LabelPickerMode::Move);
                }
            }
            Action::RouteToLabel => {
                if let Some((_, ref label_name)) = self.modals.pending_label_action.take() {
                    let from_queue_label = self
                        .active_label_record()
                        .map_or_else(|| "INBOX".to_string(), |label| label.name.clone());
                    let ids = self.mutation_target_ids();
                    if let Some(refusal) = self.label_refusal(&ids, label_name) {
                        self.status_message = Some(refusal);
                    } else if !ids.is_empty() {
                        let optimistic_effect = remove_from_list_effect(&ids);
                        self.queue_or_confirm_bulk_action(BulkActionRequest {
                            title: "Route messages".into(),
                            detail: format!(
                                "You are about to route {} {} from '{}' to '{}' and archive.",
                                ids.len(),
                                pluralize_messages(ids.len()),
                                from_queue_label,
                                label_name
                            ),
                            request: ops::Mutation::new(MutationCommand::Route {
                                message_ids: ids.clone(),
                                to_label: label_name.clone(),
                                from_queue_label: from_queue_label.clone(),
                                archive: true,
                                dry_run: false,
                            })
                            .into(),
                            effect: remove_from_list_effect(&ids),
                            optimistic_effect: Some(optimistic_effect),
                            status_message: format!("Routing to '{label_name}'..."),
                            count: ids.len(),
                        });
                    }
                } else if self.active_label_record().is_some() {
                    self.open_label_picker(LabelPickerMode::Route);
                } else {
                    self.status_message = Some("Open a queue label before routing".into());
                }
            }
            Action::Unsubscribe => {
                if let Some(env) = self.context_envelope() {
                    if matches!(env.unsubscribe, UnsubscribeMethod::None) {
                        self.status_message =
                            Some("No unsubscribe option found for this message".into());
                    } else {
                        let sender_email = env.from.email.clone();
                        let archive_message_ids = self
                            .mailbox
                            .all_envelopes
                            .iter()
                            .filter(|candidate| {
                                candidate.account_id == env.account_id
                                    && candidate.from.email.eq_ignore_ascii_case(&sender_email)
                                    && !matches!(candidate.unsubscribe, UnsubscribeMethod::None)
                            })
                            .map(|candidate| candidate.id.clone())
                            .collect();
                        self.modals.pending_unsubscribe_confirm = Some(PendingUnsubscribeConfirm {
                            message_id: env.id.clone(),
                            account_id: env.account_id.clone(),
                            sender_email,
                            method_label: unsubscribe_method_label(&env.unsubscribe).to_string(),
                            archive_message_ids,
                        });
                    }
                }
            }
            Action::ConfirmUnsubscribeOnly => {
                if let Some(pending) = self.modals.pending_unsubscribe_confirm.take() {
                    self.modals.pending_unsubscribe_action = Some(PendingUnsubscribeAction {
                        message_id: pending.message_id,
                        account_id: pending.account_id,
                        archive_message_ids: Vec::new(),
                        sender_email: pending.sender_email,
                    });
                    self.status_message = Some("Unsubscribing...".into());
                }
            }
            Action::ConfirmUnsubscribeAndArchiveSender => {
                if let Some(pending) = self.modals.pending_unsubscribe_confirm.take() {
                    self.modals.pending_unsubscribe_action = Some(PendingUnsubscribeAction {
                        message_id: pending.message_id,
                        account_id: pending.account_id,
                        archive_message_ids: pending.archive_message_ids,
                        sender_email: pending.sender_email,
                    });
                    self.status_message = Some("Unsubscribing and archiving sender...".into());
                }
            }
            Action::CancelUnsubscribe => {
                self.modals.pending_unsubscribe_confirm = None;
                self.status_message = Some("Unsubscribe cancelled".into());
            }
            Action::Snooze => {
                if self.modals.snooze_panel.visible {
                    self.confirm_not_now();
                } else {
                    self.open_not_now();
                }
            }
            Action::RespondInvite(action) => {
                let message_id = if self.mailbox.mailbox_view == MailboxView::CalendarInvites {
                    let Some(invite) = self.selected_invite() else {
                        self.status_message = Some("No invite selected".into());
                        return;
                    };
                    invite.message_id.clone()
                } else {
                    let Some(env) = self.context_envelope().cloned() else {
                        self.status_message = Some("No message selected".into());
                        return;
                    };
                    if self
                        .mailbox
                        .body_cache
                        .get(&env.id)
                        .and_then(|body| body.metadata.calendar.as_ref())
                        .is_none()
                    {
                        self.status_message =
                            Some("No calendar invite found for this message".into());
                        return;
                    }
                    env.id
                };
                let partstat = invite_action_partstat(action);
                let status_label = mxr_core::i18n::EN
                    .invite_status_pending_for(partstat)
                    .to_string();
                self.status_message = Some(status_label.clone());
                self.pending_invite_send = Some(crate::app::PendingInviteSend {
                    message_id,
                    action,
                    dispatch_at: std::time::Instant::now() + std::time::Duration::from_secs(1),
                    status_label,
                });
            }
            Action::RespondInviteWithComment(action) => {
                let (message_id, account_id) =
                    if self.mailbox.mailbox_view == MailboxView::CalendarInvites {
                        let Some(invite) = self.selected_invite() else {
                            self.status_message = Some("No invite selected".into());
                            return;
                        };
                        (invite.message_id.clone(), invite.account_id.clone())
                    } else {
                        let Some(env) = self.context_envelope().cloned() else {
                            self.status_message = Some("No message selected".into());
                            return;
                        };
                        if self
                            .mailbox
                            .body_cache
                            .get(&env.id)
                            .and_then(|body| body.metadata.calendar.as_ref())
                            .is_none()
                        {
                            self.status_message =
                                Some("No calendar invite found for this message".into());
                            return;
                        }
                        (env.id, env.account_id.clone())
                    };
                self.status_message = Some("Preparing invite reply...".into());
                self.compose.pending_compose =
                    Some(crate::app::ComposeAction::InviteReplyWithComment {
                        message_id,
                        account_id,
                        action,
                    });
            }
            Action::ToggleSelect => {
                if let Some(env) = self.context_envelope() {
                    let should_advance = matches!(
                        self.current_ui_context(),
                        UiContext::MailboxList | UiContext::SearchResults
                    );
                    let id = env.id.clone();
                    if self.mailbox.selected_set.contains(&id) {
                        self.mailbox.selected_set.remove(&id);
                    } else {
                        self.mailbox.selected_set.insert(id);
                    }
                    if should_advance && self.screen == Screen::Search {
                        if self.search.page.selected_index + 1 < self.search_row_count() {
                            self.search.page.selected_index += 1;
                        }
                        self.sync_search_cursor_after_move();
                    } else if should_advance
                        && self.mailbox.selected_index + 1 < self.mail_row_count()
                    {
                        self.mailbox.selected_index += 1;
                        self.ensure_visible();
                        self.auto_preview();
                    }
                    let count = self.mailbox.selected_set.len();
                    self.status_message = Some(format!("{count} selected"));
                }
            }
            Action::VisualLineMode => {
                if self.mailbox.visual_mode {
                    self.mailbox.visual_mode = false;
                    self.mailbox.visual_anchor = None;
                    self.status_message = Some("Visual mode off".into());
                } else {
                    self.mailbox.visual_mode = true;
                    self.mailbox.visual_anchor = Some(if self.screen == Screen::Search {
                        self.search.page.selected_index
                    } else {
                        self.mailbox.selected_index
                    });
                    if let Some(env) = self.context_envelope() {
                        self.mailbox.selected_set.insert(env.id.clone());
                    }
                    self.status_message = Some("-- VISUAL LINE --".into());
                }
            }
            Action::PatternSelect(pattern) => {
                if !self.pattern_select_applies() {
                    self.status_message =
                        Some("Pattern select works in mail lists and search results".into());
                    return;
                }
                let envelopes = if self.screen == Screen::Search {
                    &self.search.page.results
                } else if self.mailbox.mailbox_view == MailboxView::Snoozed {
                    &self.mailbox.snoozed_page.envelopes
                } else {
                    &self.mailbox.envelopes
                };
                self.mailbox.visual_mode = false;
                self.mailbox.visual_anchor = None;
                match pattern {
                    PatternKind::All => {
                        self.mailbox.selected_set =
                            envelopes.iter().map(|e| e.id.clone()).collect();
                    }
                    PatternKind::None => {
                        self.mailbox.selected_set.clear();
                    }
                    PatternKind::Read => {
                        self.mailbox.selected_set = envelopes
                            .iter()
                            .filter(|e| e.flags.contains(MessageFlags::READ))
                            .map(|e| e.id.clone())
                            .collect();
                    }
                    PatternKind::Unread => {
                        self.mailbox.selected_set = envelopes
                            .iter()
                            .filter(|e| !e.flags.contains(MessageFlags::READ))
                            .map(|e| e.id.clone())
                            .collect();
                    }
                    PatternKind::Starred => {
                        self.mailbox.selected_set = envelopes
                            .iter()
                            .filter(|e| e.flags.contains(MessageFlags::STARRED))
                            .map(|e| e.id.clone())
                            .collect();
                    }
                    PatternKind::Thread => {
                        if let Some(env) = self.context_envelope() {
                            let tid = env.thread_id.clone();
                            self.mailbox.selected_set = envelopes
                                .iter()
                                .filter(|e| e.thread_id == tid)
                                .map(|e| e.id.clone())
                                .collect();
                        }
                    }
                }
                let count = self.mailbox.selected_set.len();
                self.status_message = Some(format!("{count} selected"));
            }

            _ => unreachable!("action routed to wrong handler"),
        }
    }
}

fn invite_action_partstat(
    action: mxr_sdk::types::CalendarInviteActionData,
) -> mxr_core::i18n::SendableCalendarPartstat {
    use mxr_core::i18n::SendableCalendarPartstat;
    use mxr_sdk::types::CalendarInviteActionData;
    match action {
        CalendarInviteActionData::Accept => SendableCalendarPartstat::Accepted,
        CalendarInviteActionData::Tentative => SendableCalendarPartstat::Tentative,
        CalendarInviteActionData::Decline => SendableCalendarPartstat::Declined,
    }
}
