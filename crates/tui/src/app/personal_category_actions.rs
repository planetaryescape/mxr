use super::*;
use crate::ui::personal_category_picker::{CategoryNameAction, CategorySurface};
use mxr_client::{ops, Command, Reply};

const CATEGORY_MEMBERSHIP_CHUNK: usize = 40;

impl App {
    pub(super) fn apply_personal_category_action(&mut self, action: Action) {
        let (surface, message_ids) = match action {
            Action::OpenPersonalCategories => (CategorySurface::Catalog, Vec::new()),
            Action::AssignPersonalCategory => {
                let ids = self.mutation_target_ids();
                if ids.is_empty() {
                    self.status_message = Some("Select mail to assign a category".into());
                    return;
                }
                (CategorySurface::Assign, ids)
            }
            _ => return,
        };
        self.modals.personal_categories.open(surface, message_ids);
        let generation = self.modals.personal_categories.generation;
        self.pending_category_requests.push((
            generation,
            Command::ListCategories(ops::ListCategories { account_id: None }),
        ));
    }

    fn capture_category_undo(&mut self, mutation_id: String, count: u32) {
        let change = self
            .category_change
            .take()
            .unwrap_or_else(|| self.mutation_id_generator.next_id());
        self.capture_undo(
            change,
            PendingUndo {
                action: UndoAction::CategoryMembership(mutation_id),
                verb_past: "Updated category assignments".into(),
                count,
                applied_at: std::time::Instant::now(),
            },
        );
    }

    pub(crate) fn handle_personal_category_result(
        &mut self,
        generation: u64,
        report_if_stale: bool,
        view_category_id: Option<mxr_core::CategoryId>,
        result: Result<Box<Reply>, MxrError>,
    ) {
        let state = &mut self.modals.personal_categories;
        if !state.visible || state.generation != generation {
            if report_if_stale {
                match result {
                    Ok(data) => match *data {
                        Reply::CategoryMembershipUndone { restored, skipped } => {
                            self.status_message = Some(if skipped == 0 {
                                format!("Restored {restored} category assignment(s)")
                            } else {
                                format!(
                                    "Restored {restored}; skipped {skipped} changed assignment(s)"
                                )
                            });
                        }
                        Reply::CategoryMembershipApplied {
                            mutation_id,
                            added,
                            removed,
                        } if added + removed > 0 => {
                            let count = added + removed;
                            self.capture_category_undo(mutation_id, count);
                            self.status_message = Some(format!(
                                "Added {added}, removed {removed} category assignment(s) · u to undo"
                            ));
                        }
                        Reply::CategoryMembershipApplied { .. } => {
                            self.status_message =
                                Some("Category assignments were unchanged".into());
                        }
                        _ => {}
                    },
                    Err(error) => {
                        self.status_message = Some(format!("Category operation failed: {error}"));
                    }
                }
            }
            return;
        }
        match result {
            Err(error) => {
                state.loading = false;
                state.view_loading = false;
                state.name_preview_pending = false;
                state.membership_failed = state.surface == Some(CategorySurface::Assign);
                state.membership_chunks_pending = 0;
                state.error = Some(error.to_string());
                self.status_message = Some(format!("Category request failed: {error}"));
            }
            Ok(data) => match *data {
                Reply::Categories { categories } => {
                    let replacing_catalog = state.name_action.is_none();
                    state.set_categories(categories);
                    if replacing_catalog && state.surface == Some(CategorySurface::Assign) {
                        let category_ids = state
                            .categories
                            .iter()
                            .map(|category| category.id.clone())
                            .collect::<Vec<_>>();
                        let chunks = category_ids.chunks(CATEGORY_MEMBERSHIP_CHUNK);
                        let requests = chunks
                            .map(|chunk| {
                                Command::GetCategoryMemberships(ops::GetCategoryMemberships {
                                    account_id: None,
                                    message_ids: state.message_ids.clone(),
                                    category_ids: chunk.to_vec(),
                                })
                            })
                            .collect::<Vec<_>>();
                        state.membership_chunks_pending = requests.len();
                        state.membership_failed = false;
                        if requests.is_empty() {
                            state.loading = false;
                        } else {
                            state.loading = true;
                            self.pending_category_requests
                                .extend(requests.into_iter().map(|request| (generation, request)));
                        }
                    } else if state.name_action.is_some() {
                        state.name_action = None;
                        state.name_preview_pending = false;
                        state.input.clear();
                        self.pending_category_requests.push((
                            generation,
                            Command::ListCategories(ops::ListCategories { account_id: None }),
                        ));
                        self.status_message = Some("Category saved".into());
                    }
                }
                Reply::CategoryMembershipExplanation { explanation } => {
                    let decision = match explanation["manual_decision"].as_bool() {
                        Some(true) => "Manual inclusion wins",
                        Some(false) => "Manual exclusion wins",
                        None => "No manual override",
                    };
                    let mut lines = vec![
                        format!("Assigned: {}", explanation["assigned"]),
                        decision.to_string(),
                    ];
                    if let Some(sources) = explanation["sources"].as_array() {
                        for source in sources {
                            lines.push(format!(
                                "{}: {} (priority {})",
                                source["rule_name"].as_str().unwrap_or("rule"),
                                if source["assigned"] == true {
                                    "add"
                                } else {
                                    "remove"
                                },
                                source["priority"]
                            ));
                        }
                    }
                    state.why = Some(lines);
                }
                Reply::CategoryMembershipStates { states } => {
                    state.set_memberships(states);
                }
                Reply::CategoryNamePreview {
                    normalized_name,
                    available,
                } => {
                    if !available {
                        state.name_preview_pending = false;
                        state.error = Some(format!("‘{normalized_name}’ is already in use"));
                        return;
                    }
                    let Some(action) = state.name_action.clone() else {
                        return;
                    };
                    let name = normalized_name;
                    let request = match action {
                        CategoryNameAction::Create => {
                            Command::CreateCategory(ops::CreateCategory { name })
                        }
                        CategoryNameAction::Rename(category_id) => {
                            Command::RenameCategory(ops::RenameCategory {
                                category_id,
                                new_name: name,
                            })
                        }
                    };
                    self.pending_category_requests.push((generation, request));
                }
                Reply::CategoryMessages {
                    envelopes,
                    total,
                    has_more,
                } => {
                    if state.surface != Some(CategorySurface::View)
                        || state.viewing.as_ref() != view_category_id.as_ref()
                    {
                        return;
                    }
                    state.view_loading = false;
                    state.error = None;
                    state.view_total = total;
                    state.view_has_more = has_more;
                    state.view_messages.extend(envelopes);
                    state.selected = state
                        .selected
                        .min(state.view_messages.len().saturating_sub(1));
                }
                Reply::CategoryMembershipPreview { preview } => {
                    state.membership_preview = Some(preview);
                    state.error = None;
                }
                Reply::CategoryMembershipApplied {
                    mutation_id,
                    added,
                    removed,
                } => {
                    let count = added + removed;
                    state.membership_preview = None;
                    state.staged.clear();
                    if count > 0 {
                        self.capture_category_undo(mutation_id, count);
                        self.status_message = Some(format!(
                            "Added {added}, removed {removed} category assignment(s) · u to undo"
                        ));
                    } else {
                        self.status_message = Some("Category assignments were unchanged".into());
                    }
                    let state = &mut self.modals.personal_categories;
                    let categories = state
                        .categories
                        .iter()
                        .map(|category| category.id.clone())
                        .collect::<Vec<_>>();
                    let ids = state.message_ids.clone();
                    state.memberships.clear();
                    if state.surface == Some(CategorySurface::Assign) && !categories.is_empty() {
                        let requests = categories
                            .chunks(CATEGORY_MEMBERSHIP_CHUNK)
                            .map(|chunk| {
                                Command::GetCategoryMemberships(ops::GetCategoryMemberships {
                                    account_id: None,
                                    message_ids: ids.clone(),
                                    category_ids: chunk.to_vec(),
                                })
                            })
                            .collect::<Vec<_>>();
                        state.membership_chunks_pending = requests.len();
                        state.membership_failed = false;
                        state.loading = true;
                        self.pending_category_requests
                            .extend(requests.into_iter().map(|request| (generation, request)));
                    }
                }
                Reply::CategoryDeletePreview { preview } => {
                    state.delete_preview = Some(preview);
                    state.delete_choice = crate::app::ConfirmChoice::default();
                    state.error = None;
                }
                Reply::CategoryDeleted { name, .. } => {
                    state.loading = false;
                    state.error = None;
                    state.delete_preview = None;
                    state.categories.retain(|category| category.name != name);
                    state.selected = state.selected.min(state.categories.len().saturating_sub(1));
                    self.status_message = Some(format!("Deleted category {name}"));
                }
                Reply::CategoryMembershipUndone { restored, skipped } => {
                    self.status_message = Some(if skipped == 0 {
                        format!("Restored {restored} category assignment(s)")
                    } else {
                        format!("Restored {restored}; skipped {skipped} changed assignment(s)")
                    });
                    let categories = state
                        .categories
                        .iter()
                        .map(|category| category.id.clone())
                        .collect::<Vec<_>>();
                    let ids = state.message_ids.clone();
                    if state.visible
                        && state.surface == Some(CategorySurface::Assign)
                        && !categories.is_empty()
                    {
                        state.memberships.clear();
                        let requests = categories
                            .chunks(CATEGORY_MEMBERSHIP_CHUNK)
                            .map(|chunk| {
                                Command::GetCategoryMemberships(ops::GetCategoryMemberships {
                                    account_id: None,
                                    message_ids: ids.clone(),
                                    category_ids: chunk.to_vec(),
                                })
                            })
                            .collect::<Vec<_>>();
                        state.membership_chunks_pending = requests.len();
                        state.membership_failed = false;
                        state.loading = true;
                        self.pending_category_requests
                            .extend(requests.into_iter().map(|request| (generation, request)));
                    }
                }
                _ => {
                    state.loading = false;
                    state.view_loading = false;
                    state.error = Some("Unexpected response to category request".into());
                }
            },
        }
    }

    pub(crate) fn handle_personal_category_key(
        &mut self,
        key: ratatui::crossterm::event::KeyEvent,
    ) -> bool {
        use crate::ui::personal_category_picker::CategoryNameAction;
        use ratatui::crossterm::event::{KeyCode, KeyModifiers};
        let state = &mut self.modals.personal_categories;
        if !state.visible {
            return false;
        }
        let generation = state.generation;
        if state.why.is_some() {
            if matches!(key.code, KeyCode::Esc | KeyCode::Char('q')) {
                state.why = None;
            }
            return true;
        }
        if state.name_action.is_some() {
            if state.name_preview_pending && key.code != KeyCode::Esc {
                return true;
            }
            match (key.code, key.modifiers) {
                (KeyCode::Esc, _) => {
                    state.generation = state.generation.wrapping_add(1);
                    state.name_action = None;
                    state.name_preview_pending = false;
                    state.input.clear();
                    state.error = None;
                }
                (KeyCode::Enter, _) if !state.name_preview_pending => {
                    if state.input.trim().is_empty() {
                        state.error = Some("Category name cannot be blank".into());
                    } else {
                        let category_id = match &state.name_action {
                            Some(CategoryNameAction::Rename(id)) => Some(id.clone()),
                            _ => None,
                        };
                        state.name_preview_pending = true;
                        state.error = None;
                        state.generation = state.generation.wrapping_add(1);
                        let name_generation = state.generation;
                        self.pending_category_requests.push((
                            name_generation,
                            Command::PreviewCategoryName(ops::PreviewCategoryName {
                                category_id,
                                name: state.input.clone(),
                            }),
                        ));
                    }
                }
                (KeyCode::Backspace, _) => {
                    state.input.pop();
                    state.error = None;
                }
                (KeyCode::Char(c), KeyModifiers::NONE | KeyModifiers::SHIFT) if !c.is_control() => {
                    state.input.push(c);
                    state.error = None;
                }
                _ => {}
            }
            return true;
        }
        if state.membership_preview.is_some() {
            match key.code {
                KeyCode::Esc | KeyCode::Char('q') => state.membership_preview = None,
                KeyCode::Enter => {
                    if let Some(preview) = state.membership_preview.take() {
                        self.category_change = Some(self.mutation_id_generator.next_id());
                        self.pending_category_requests.push((
                            generation,
                            Command::ApplyCategoryMembership(ops::ApplyCategoryMembership {
                                preview_token: preview.preview_token,
                            }),
                        ));
                        state.close();
                    }
                }
                _ => {}
            }
            return true;
        }
        if state.delete_preview.is_some() {
            match state.delete_choice.key(key.code) {
                crate::app::ConfirmKey::Keep => state.delete_preview = None,
                crate::app::ConfirmKey::Confirm => {
                    if let Some(preview) = state.delete_preview.take() {
                        self.pending_category_requests.push((
                            generation,
                            Command::DeleteCategory(ops::DeleteCategory {
                                preview_token: preview.preview_token,
                            }),
                        ));
                        state.loading = true;
                    }
                }
                _ => {}
            }
            return true;
        }
        if state.filtering {
            match (key.code, key.modifiers) {
                (KeyCode::Esc, _) => {
                    state.filtering = false;
                    state.input.clear();
                    state.selected = 0;
                    return true;
                }
                (KeyCode::Enter, _) => {
                    state.filtering = false;
                    return true;
                }
                (KeyCode::Backspace, _) => {
                    state.input.pop();
                    state.selected = 0;
                    return true;
                }
                (KeyCode::Char(c), KeyModifiers::NONE | KeyModifiers::SHIFT) if !c.is_control() => {
                    state.input.push(c);
                    state.selected = 0;
                    return true;
                }
                _ => {}
            }
        }
        match (key.code, key.modifiers) {
            (KeyCode::Char('w'), _) => {
                let message_id = if state.surface == Some(CategorySurface::View) {
                    state
                        .view_messages
                        .get(state.selected)
                        .map(|m| m.id.clone())
                } else {
                    state.message_ids.first().cloned()
                };
                let category_id = if state.surface == Some(CategorySurface::View) {
                    state.viewing.clone()
                } else {
                    state.selected_category().map(|c| c.id.clone())
                };
                if let (Some(message_id), Some(category_id)) = (message_id, category_id) {
                    self.pending_category_requests.push((
                        generation,
                        Command::ExplainCategoryMembership(ops::ExplainCategoryMembership {
                            message_id,
                            category_id,
                        }),
                    ));
                }
            }
            (KeyCode::Esc, _) if state.filtering => {
                state.filtering = false;
                state.input.clear();
                state.selected = 0;
            }
            (KeyCode::Esc | KeyCode::Char('q'), _) => {
                if state.surface == Some(CategorySurface::View) {
                    state.surface = Some(CategorySurface::Catalog);
                    state.viewing = None;
                    state.view_messages.clear();
                    state.selected = 0;
                } else {
                    state.close();
                }
            }
            (KeyCode::Down | KeyCode::Char('j'), _) => {
                let count = if state.surface == Some(CategorySurface::View) {
                    state.view_messages.len()
                } else {
                    state.visible_indices().len()
                };
                state.selected = (state.selected + 1).min(count.saturating_sub(1));
            }
            (KeyCode::Up | KeyCode::Char('k'), _) => {
                state.selected = state.selected.saturating_sub(1);
            }
            (KeyCode::PageDown, _)
                if state.surface == Some(CategorySurface::View)
                    && state.view_has_more
                    && !state.view_loading =>
            {
                if let Some(category_id) = state.viewing.clone() {
                    let offset = state.view_messages.len() as u32;
                    state.view_loading = true;
                    self.pending_category_requests.push((
                        generation,
                        Command::ListCategoryMessages(ops::ListCategoryMessages {
                            category_id,
                            account_id: None,
                            limit: 200,
                            offset,
                        }),
                    ));
                }
            }
            (KeyCode::Backspace, _)
                if state.surface == Some(CategorySurface::Assign) || state.filtering =>
            {
                state.input.pop();
                state.selected = 0;
            }
            (KeyCode::Char('/'), KeyModifiers::NONE)
                if state.surface != Some(CategorySurface::View) =>
            {
                state.input.clear();
                state.filtering = true;
            }
            (KeyCode::Char('c'), KeyModifiers::NONE)
                if matches!(
                    state.surface,
                    Some(CategorySurface::Catalog | CategorySurface::Assign)
                ) =>
            {
                state.input.clear();
                state.error = None;
                state.name_action = Some(CategoryNameAction::Create);
            }
            (KeyCode::Char('r'), KeyModifiers::NONE)
                if state.surface == Some(CategorySurface::Catalog) =>
            {
                if let Some((category_id, name)) = state
                    .selected_category()
                    .map(|category| (category.id.clone(), category.name.clone()))
                {
                    state.input = name;
                    state.name_action = Some(CategoryNameAction::Rename(category_id));
                    state.error = None;
                }
            }
            (KeyCode::Char('#'), _) if state.surface == Some(CategorySurface::Catalog) => {
                if let Some(category) = state.selected_category() {
                    self.pending_category_requests.push((
                        generation,
                        Command::PreviewDeleteCategory(ops::PreviewDeleteCategory {
                            category_id: category.id.clone(),
                        }),
                    ));
                    state.loading = true;
                }
            }
            (KeyCode::Char('v'), KeyModifiers::NONE)
                if state.surface == Some(CategorySurface::Assign) =>
            {
                if let Some(category_id) = state
                    .selected_category()
                    .map(|category| category.id.clone())
                {
                    state.viewing = Some(category_id.clone());
                    state.surface = Some(CategorySurface::View);
                    state.view_loading = true;
                    state.selected = 0;
                    self.pending_category_requests.push((
                        generation,
                        Command::ListCategoryMessages(ops::ListCategoryMessages {
                            category_id,
                            account_id: None,
                            limit: 200,
                            offset: 0,
                        }),
                    ));
                }
            }
            (KeyCode::Enter, _) if state.surface == Some(CategorySurface::Assign) => {
                let mut add = Vec::new();
                let mut remove = Vec::new();
                for (category_id, assigned) in &state.staged {
                    let original = state
                        .memberships
                        .get(category_id)
                        .is_some_and(|membership| {
                            membership.selected_messages > 0
                                && membership.assigned_messages == membership.selected_messages
                        });
                    if *assigned && !original {
                        add.push(category_id.clone());
                    }
                    let originally_assigned = state
                        .memberships
                        .get(category_id)
                        .is_some_and(|membership| membership.assigned_messages > 0);
                    if !*assigned && originally_assigned {
                        remove.push(category_id.clone());
                    }
                }
                if !add.is_empty() || !remove.is_empty() {
                    self.pending_category_requests.push((
                        generation,
                        Command::PreviewCategoryMembership(ops::PreviewCategoryMembership {
                            account_id: None,
                            message_ids: state.message_ids.clone(),
                            add_category_ids: add,
                            remove_category_ids: remove,
                        }),
                    ));
                    state.loading = true;
                }
            }
            (KeyCode::Enter, _) if state.surface == Some(CategorySurface::Catalog) => {
                if let Some(category_id) = state
                    .selected_category()
                    .map(|category| category.id.clone())
                {
                    state.viewing = Some(category_id.clone());
                    state.surface = Some(CategorySurface::View);
                    state.view_loading = true;
                    state.selected = 0;
                    self.pending_category_requests.push((
                        generation,
                        Command::ListCategoryMessages(ops::ListCategoryMessages {
                            category_id,
                            account_id: None,
                            limit: 200,
                            offset: 0,
                        }),
                    ));
                }
            }
            (KeyCode::Enter, _) if state.surface == Some(CategorySurface::View) => {
                if let Some(envelope) = state.view_messages.get(state.selected).cloned() {
                    state.close();
                    self.open_envelope(envelope);
                    self.mailbox.layout_mode = LayoutMode::ThreePane;
                    self.screen = Screen::Mailbox;
                }
            }
            (KeyCode::Char(' '), KeyModifiers::NONE)
                if state.surface == Some(CategorySurface::Assign) =>
            {
                state.toggle_selected();
            }
            (KeyCode::Char(c), KeyModifiers::NONE | KeyModifiers::SHIFT)
                if !c.is_control() && state.filtering =>
            {
                state.input.push(c);
                state.selected = 0;
            }
            _ => {}
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    fn category(id: mxr_core::CategoryId, name: &str) -> PersonalCategory {
        PersonalCategory {
            id,
            name: name.into(),
            unread_count: 0,
            total_count: 0,
        }
    }

    #[test]
    fn assignment_uses_the_same_selected_message_ids_for_preview_and_apply() {
        let mut app = App::new();
        let ids = [MessageId::new(), MessageId::new()];
        let category_id = mxr_core::CategoryId::new();
        app.mailbox.selected_set.extend(ids.iter().cloned());
        app.apply(Action::AssignPersonalCategory);
        let generation = app.modals.personal_categories.generation;
        assert!(matches!(
            app.pending_category_requests
                .pop()
                .map(|(_, request)| request),
            Some(Command::ListCategories(ops::ListCategories { .. }))
        ));

        app.handle_personal_category_result(
            generation,
            false,
            None,
            Ok(Box::new(Reply::Categories {
                categories: vec![category(category_id.clone(), "Travel")],
            })),
        );
        let membership_request = app.pending_category_requests.pop().unwrap().1;
        assert!(matches!(
            membership_request,
            Command::GetCategoryMemberships(ops::GetCategoryMemberships { .. })
        ));
        app.handle_personal_category_result(
            generation,
            false,
            None,
            Ok(Box::new(Reply::CategoryMembershipStates { states: vec![] })),
        );

        app.modals.personal_categories.toggle_selected();
        assert!(app.handle_personal_category_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)));
        let Command::PreviewCategoryMembership(ops::PreviewCategoryMembership {
            message_ids: preview_ids,
            add_category_ids,
            remove_category_ids,
            ..
        }) = app.pending_category_requests.pop().unwrap().1
        else {
            panic!("expected membership preview");
        };
        assert_eq!(
            preview_ids
                .into_iter()
                .collect::<std::collections::HashSet<_>>(),
            ids.into_iter().collect()
        );
        assert_eq!(add_category_ids, vec![category_id]);
        assert!(remove_category_ids.is_empty());

        app.handle_personal_category_result(
            generation,
            false,
            None,
            Ok(Box::new(Reply::CategoryMembershipPreview {
                preview: mxr_client::types::CategoryMembershipPreview {
                    effects: vec![],
                    category_ids: add_category_ids,
                    message_count: 2,
                    added: 2,
                    removed: 0,
                    preview_token: "preview".into(),
                },
            })),
        );
        assert!(app.handle_personal_category_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)));
        assert!(!app.modals.personal_categories.visible);
        assert!(matches!(
            app.pending_category_requests.pop().map(|(_, request)| request),
            Some(Command::ApplyCategoryMembership(ops::ApplyCategoryMembership { preview_token })) if preview_token == "preview"
        ));
        app.handle_personal_category_result(
            generation,
            true,
            None,
            Ok(Box::new(Reply::CategoryMembershipApplied {
                mutation_id: "membership-mutation".into(),
                added: 2,
                removed: 0,
            })),
        );
        assert!(matches!(
            app.pending_undo.as_ref().map(|undo| &undo.action),
            Some(UndoAction::CategoryMembership(id)) if id == "membership-mutation"
        ));
        let previous_undo = app.pending_undo.clone();
        app.handle_personal_category_result(
            generation,
            true,
            None,
            Ok(Box::new(Reply::CategoryMembershipApplied {
                mutation_id: "empty-mutation".into(),
                added: 0,
                removed: 0,
            })),
        );
        assert!(matches!(
            (app.pending_undo.as_ref(), previous_undo.as_ref()),
            (Some(current), Some(previous)) if current.action == previous.action
        ));
    }

    fn press(app: &mut App, code: KeyCode) {
        assert!(app.handle_personal_category_key(KeyEvent::new(code, KeyModifiers::NONE)));
    }

    #[test]
    fn late_name_preview_cannot_apply_to_a_new_name_action() {
        let mut app = App::new();
        app.apply(Action::OpenPersonalCategories);
        app.pending_category_requests.clear();
        press(&mut app, KeyCode::Char('c'));
        for letter in "Alpha".chars() {
            press(&mut app, KeyCode::Char(letter));
        }
        press(&mut app, KeyCode::Enter);
        let (old_generation, old_request) = app.pending_category_requests.pop().unwrap();
        assert!(matches!(
            old_request,
            Command::PreviewCategoryName(ops::PreviewCategoryName { .. })
        ));
        press(&mut app, KeyCode::Char('x'));
        assert_eq!(app.modals.personal_categories.input, "Alpha");
        press(&mut app, KeyCode::Esc);
        press(&mut app, KeyCode::Char('c'));
        for letter in "Beta".chars() {
            press(&mut app, KeyCode::Char(letter));
        }

        app.handle_personal_category_result(
            old_generation,
            false,
            None,
            Ok(Box::new(Reply::CategoryNamePreview {
                normalized_name: "Alpha".into(),
                available: true,
            })),
        );
        assert_eq!(app.modals.personal_categories.input, "Beta");
        assert!(matches!(
            app.modals.personal_categories.name_action,
            Some(CategoryNameAction::Create)
        ));
        assert!(app.pending_category_requests.is_empty());
    }
}
