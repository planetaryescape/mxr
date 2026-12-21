use super::*;

impl App {
    pub(super) fn apply_compose_action(&mut self, action: Action) {
        match action {
            Action::Compose => {
                let mut seen = std::collections::HashMap::new();
                for env in &self.mailbox.all_envelopes {
                    seen.entry(env.from.email.clone()).or_insert_with(|| {
                        crate::ui::compose_picker::Contact {
                            name: env.from.name.clone().unwrap_or_default(),
                            email: env.from.email.clone(),
                        }
                    });
                }
                let mut contacts: Vec<_> = seen.into_values().collect();
                contacts.sort_by_key(|contact| contact.email.to_lowercase());
                self.compose.compose_picker.open_to(contacts);
            }
            Action::Reply | Action::ReplyAll if self.messages_list_focused() => {
                if let Some(topic) = self.selected_messages_topic() {
                    let drafted = self
                        .selected_messages_row()
                        .and_then(|row| row.draft.as_ref())
                        .is_some_and(|draft| draft.thread_id == topic.thread_id);
                    if drafted {
                        self.pending_reply_draft_resume = Some(ReplyDraftResume {
                            message_id: topic.reply_to,
                            reply_all: action == Action::ReplyAll,
                        });
                        self.status_message = Some("Opening your draft…".into());
                        return;
                    }
                    self.dispatch_or_defer_reply(
                        topic.reply_to,
                        topic.account_id,
                        action == Action::ReplyAll,
                    );
                }
            }
            Action::Reply | Action::ReplyAll if self.now_list_focused() => {
                if let Some((message_id, account_id)) = self.now_person_email() {
                    self.dispatch_or_defer_reply(
                        message_id,
                        account_id,
                        action == Action::ReplyAll,
                    );
                }
            }
            Action::Forward if self.now_list_focused() => {
                if let Some((message_id, account_id)) = self.now_person_email() {
                    self.compose.pending_compose = Some(ComposeAction::Forward {
                        message_id,
                        account_id,
                    });
                }
            }
            Action::Reply => {
                if let Some(env) = self.context_envelope() {
                    let message_id = env.id.clone();
                    let account_id = env.account_id.clone();
                    self.dispatch_or_defer_reply(message_id, account_id, false);
                }
            }
            Action::ReplyAll => {
                if let Some(env) = self.context_envelope() {
                    let message_id = env.id.clone();
                    let account_id = env.account_id.clone();
                    self.dispatch_or_defer_reply(message_id, account_id, true);
                }
            }
            Action::Forward => {
                if let Some(env) = self.context_envelope() {
                    self.compose.pending_compose = Some(ComposeAction::Forward {
                        message_id: env.id.clone(),
                        account_id: env.account_id.clone(),
                    });
                }
            }
            _ => unreachable!("action routed to wrong handler"),
        }
    }

    fn now_person_email(&self) -> Option<(mxr_core::MessageId, mxr_core::AccountId)> {
        match self.selected_now_row()? {
            NowRow::Person(person) => {
                Some((person.row.message_id.clone(), person.row.account_id.clone()))
            }
            NowRow::NotSure(question) => {
                Some((question.message_id.clone(), question.account_id.clone()))
            }
            NowRow::Breakthrough(item) => {
                Some((item.message_id.clone(), item.account_id.clone()))
            }
            _ => None,
        }
    }

    pub(super) fn dispatch_or_defer_reply(
        &mut self,
        message_id: mxr_core::MessageId,
        account_id: mxr_core::AccountId,
        reply_all: bool,
    ) {
        let cached = self
            .compose
            .reply_context_cache
            .get(&message_id)
            .and_then(|pair| {
                if reply_all {
                    pair.reply_all.clone()
                } else {
                    pair.reply.clone()
                }
            });
        if cached.is_some() {
            self.compose.pending_compose =
                Some(reply_action(reply_all, message_id, account_id, cached));
            return;
        }
        let prewarm_running = self
            .compose
            .last_prewarmed_message_id
            .as_ref()
            .is_some_and(|id| id == &message_id);
        if prewarm_running {
            self.compose.deferred_compose = Some(DeferredCompose {
                message_id,
                account_id,
                reply_all,
            });
            self.status_message = Some("Preparing reply…".into());
            return;
        }
        self.compose.pending_compose = Some(reply_action(reply_all, message_id, account_id, None));
    }
}

fn reply_action(
    reply_all: bool,
    message_id: mxr_core::MessageId,
    account_id: mxr_core::AccountId,
    preloaded: Option<mxr_protocol::ReplyContext>,
) -> ComposeAction {
    if reply_all {
        ComposeAction::ReplyAll {
            message_id,
            account_id,
            preloaded,
        }
    } else {
        ComposeAction::Reply {
            message_id,
            account_id,
            preloaded,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oversized_reply_quotes_fall_back_to_compose_without_waiting_for_another_prewarm() {
        let mut app = App::new();
        let id = mxr_core::MessageId::new();
        let account = mxr_core::AccountId::new();
        let mut context = mxr_protocol::ReplyContext {
            account_id: account.clone(),
            in_reply_to: String::new(),
            references: vec![],
            reply_to: String::new(),
            cc: String::new(),
            subject: String::new(),
            from: String::new(),
            thread_context: "a".repeat(mxr_protocol::MAX_CACHED_QUOTE_BYTES + 1),
            thread_id: None,
        };
        app.compose.last_prewarmed_message_id = Some(id.clone());
        assert!(app.compose.cache_warmed_reply_context(
            app.compose.reply_context_generation,
            id.clone(),
            Some(&context),
            Some(&context),
        ));
        let pair = &app.compose.reply_context_cache[&id];
        assert!(pair.reply.is_none() && pair.reply_all.is_none());
        app.dispatch_or_defer_reply(id.clone(), account, true);
        assert!(matches!(
            app.compose.pending_compose,
            Some(ComposeAction::ReplyAll {
                preloaded: None,
                ..
            })
        ));
        assert!(app.compose.deferred_compose.is_none());
        context.thread_context.pop();
        assert!(app.compose.cache_warmed_reply_context(
            app.compose.reply_context_generation,
            id.clone(),
            Some(&context),
            None,
        ));
        assert_eq!(
            app.compose.reply_context_cache[&id]
                .reply
                .as_ref()
                .unwrap()
                .thread_context,
            context.thread_context
        );
    }
}
