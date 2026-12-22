use super::*;
use crate::app::state::{
    AnalyticsFilterField, AnalyticsFilterModalState, ContactsMode, StorageMode, WrappedWindow,
};
use chrono::{Datelike, TimeZone, Utc};
use mxr_client::{ops, Command};

impl App {
    pub(super) fn apply_analytics_action(&mut self, action: Action) {
        match action {
            Action::OpenAnalyticsScreen => {
                self.close_transient_modals();
                self.mailbox.pending_preview_read = None;
                self.screen = Screen::Analytics;
                let view = self.analytics.view;
                if !self.analytics.has_data_for_view(view) || !self.analytics.cache_is_fresh(view) {
                    self.analytics.refresh_pending = true;
                }
            }
            Action::OpenAnalyticsView(view) => {
                self.mailbox.pending_preview_read = None;
                self.screen = Screen::Analytics;
                self.analytics.view = view;
                self.analytics.selected_index = 0;
                self.analytics.error = None;
                if !self.analytics.has_data_for_view(view) || !self.analytics.cache_is_fresh(view) {
                    self.analytics.refresh_pending = true;
                }
            }
            Action::NextAnalyticsView => {
                let next = next_analytics_view(self.analytics.view);
                self.analytics.view = next;
                self.analytics.selected_index = 0;
                self.analytics.error = None;
                if !self.analytics.has_data_for_view(next) || !self.analytics.cache_is_fresh(next) {
                    self.analytics.refresh_pending = true;
                }
            }
            Action::PrevAnalyticsView => {
                let prev = prev_analytics_view(self.analytics.view);
                self.analytics.view = prev;
                self.analytics.selected_index = 0;
                self.analytics.error = None;
                if !self.analytics.has_data_for_view(prev) || !self.analytics.cache_is_fresh(prev) {
                    self.analytics.refresh_pending = true;
                }
            }
            Action::RefreshAnalytics => {
                self.analytics.error = None;
                self.analytics.refresh_pending = true;
            }
            Action::CycleStorageMode => {
                self.analytics.storage_mode = match self.analytics.storage_mode {
                    StorageMode::Breakdown => StorageMode::LargestMessages,
                    StorageMode::LargestMessages => StorageMode::Breakdown,
                };
                self.analytics.selected_index = 0;
                self.analytics.refresh_pending = true;
            }
            Action::CycleStorageGroupBy => {
                use mxr_core::types::StorageGroupBy;
                self.analytics.storage_group_by = match self.analytics.storage_group_by {
                    StorageGroupBy::Sender => StorageGroupBy::Mimetype,
                    StorageGroupBy::Mimetype => StorageGroupBy::Label,
                    StorageGroupBy::Label => StorageGroupBy::Sender,
                };
                self.analytics.selected_index = 0;
                self.analytics.refresh_pending = true;
            }
            Action::ToggleStalePerspective => {
                use mxr_core::types::StaleBallInCourt;
                self.analytics.stale_perspective = match self.analytics.stale_perspective {
                    StaleBallInCourt::Mine => StaleBallInCourt::Theirs,
                    StaleBallInCourt::Theirs => StaleBallInCourt::Mine,
                };
                self.analytics.selected_index = 0;
                self.analytics.refresh_pending = true;
            }
            Action::AdjustStaleOlderThanDays(delta) => {
                let curr = self.analytics.stale_older_than_days as i64;
                let next = (curr + delta as i64).clamp(1, 3650);
                self.analytics.stale_older_than_days = next as u32;
                self.analytics.refresh_pending = true;
            }
            Action::AdjustStaleWithinDays(delta) => {
                let curr = self.analytics.stale_within_days as i64;
                let next = (curr + delta as i64).clamp(1, 36500);
                self.analytics.stale_within_days = next as u32;
                self.analytics.refresh_pending = true;
            }
            Action::CycleContactsMode => {
                self.analytics.contacts_mode = match self.analytics.contacts_mode {
                    ContactsMode::Asymmetry => ContactsMode::Decay,
                    ContactsMode::Decay => ContactsMode::Asymmetry,
                };
                self.analytics.selected_index = 0;
                self.analytics.refresh_pending = true;
            }
            Action::RefreshContacts => {
                self.analytics.pending_contacts_refresh = true;
            }
            Action::ToggleResponseTimeDirection => {
                use mxr_core::types::ResponseTimeDirection;
                self.analytics.response_time_direction =
                    match self.analytics.response_time_direction {
                        ResponseTimeDirection::IReplied => ResponseTimeDirection::TheyReplied,
                        ResponseTimeDirection::TheyReplied => ResponseTimeDirection::IReplied,
                    };
                self.analytics.refresh_pending = true;
            }
            Action::ToggleSubscriptionsRank => {
                self.analytics.subscriptions_rank = !self.analytics.subscriptions_rank;
            }
            Action::CycleWrappedWindow => {
                let now_year = Utc::now().year();
                self.analytics.wrapped_window = match self.analytics.wrapped_window {
                    WrappedWindow::Ytd => WrappedWindow::Year(now_year),
                    WrappedWindow::Year(_) => WrappedWindow::SinceDays(90),
                    WrappedWindow::SinceDays(d) if d <= 90 => WrappedWindow::SinceDays(365),
                    WrappedWindow::SinceDays(_) => WrappedWindow::Ytd,
                };
                self.analytics.refresh_pending = true;
            }
            Action::StepWrappedYear(delta) => {
                let now_year = Utc::now().year();
                let curr = match self.analytics.wrapped_window {
                    WrappedWindow::Year(y) => y,
                    _ => now_year,
                };
                self.analytics.wrapped_window = WrappedWindow::Year(curr + delta);
                self.analytics.refresh_pending = true;
            }
            Action::AnalyticsRowDrillDown => {
                self.handle_analytics_drill_down();
            }
            Action::AnalyticsUnsubscribe => {
                self.handle_analytics_unsubscribe();
            }
            Action::OpenAnalyticsFilterModal => {
                self.modals.analytics_filter = Some(filter_modal_for_view(&self.analytics));
            }
            Action::CloseAnalyticsFilterModal => {
                self.modals.analytics_filter = None;
            }
            Action::SubmitAnalyticsFilterModal => {
                self.submit_analytics_filter_modal();
            }
            _ => unreachable!("action routed to wrong handler"),
        }
    }

    fn handle_analytics_drill_down(&mut self) {
        use crate::app::AnalyticsView;
        match self.analytics.view {
            AnalyticsView::Storage => match self.analytics.storage_mode {
                StorageMode::Breakdown => {
                    let Some(row) = self
                        .analytics
                        .storage_rows
                        .get(self.analytics.selected_index)
                    else {
                        return;
                    };
                    use mxr_core::types::StorageGroupBy;
                    let query = match self.analytics.storage_group_by {
                        StorageGroupBy::Sender => format!("from:{}", row.key),
                        StorageGroupBy::Label => format!("label:{}", row.key),
                        StorageGroupBy::Mimetype => {
                            self.status_message =
                                Some("Choose a sender or label bucket to search its mail".into());
                            return;
                        }
                    };
                    self.jump_to_search(query);
                }
                StorageMode::LargestMessages => {
                    let Some(row) = self
                        .analytics
                        .largest_message_rows
                        .get(self.analytics.selected_index)
                    else {
                        return;
                    };
                    self.jump_to_search(format!("from:{}", row.from_email));
                }
            },
            AnalyticsView::StaleThreads => {
                let Some(row) = self.analytics.stale_rows.get(self.analytics.selected_index) else {
                    return;
                };
                self.jump_to_search(format!("from:{}", row.counterparty_email));
            }
            AnalyticsView::Contacts => {
                let email = match self.analytics.contacts_mode {
                    ContactsMode::Asymmetry => self
                        .analytics
                        .asymmetry_rows
                        .get(self.analytics.selected_index)
                        .map(|r| r.email.clone()),
                    ContactsMode::Decay => self
                        .analytics
                        .decay_rows
                        .get(self.analytics.selected_index)
                        .map(|r| r.email.clone()),
                };
                if let Some(email) = email {
                    self.jump_to_search(format!("from:{email}"));
                }
            }
            AnalyticsView::CadenceDrift => {
                if let Some(row) = self
                    .analytics
                    .cadence_drift_rows
                    .get(self.analytics.selected_index)
                {
                    self.jump_to_search(format!("from:{}", row.email));
                }
            }
            AnalyticsView::Subscriptions => {
                let Some(row) = self
                    .analytics
                    .subscriptions
                    .get(self.analytics.selected_index)
                else {
                    return;
                };
                self.jump_to_search(format!("from:{}", row.sender_email));
            }
            AnalyticsView::SearchAggregation => {
                let Some(row) = self
                    .analytics
                    .search_aggregation_rows
                    .get(self.analytics.selected_index)
                else {
                    return;
                };
                let query = match self.analytics.search_aggregation_group_by {
                    mxr_client::types::SearchAggregationGroupBy::From => {
                        format!("from:{}", row.key)
                    }
                    mxr_client::types::SearchAggregationGroupBy::List => {
                        format!("list:{}", row.key)
                    }
                    mxr_client::types::SearchAggregationGroupBy::Category => {
                        format!("category:{}", row.key)
                    }
                };
                self.jump_to_search(format!(
                    "{} {}",
                    self.analytics.search_aggregation_query, query
                ));
            }
            AnalyticsView::ResponseTime => {}
            AnalyticsView::Wrapped => {
                self.handle_wrapped_tile_drill_down();
            }
        }
    }

    fn handle_wrapped_tile_drill_down(&mut self) {
        let Some(summary) = self.analytics.wrapped.as_ref() else {
            return;
        };
        let tile = self.analytics.wrapped_selected_tile;
        match tile {
            2 => {
                if let Some(g) = summary.superlatives.most_ghosted.as_ref() {
                    let email = g.email.clone();
                    self.jump_to_search(format!("from:{email}"));
                }
            }
            4 => {
                if let Some(heaviest) = summary.storage.heaviest_message.as_ref() {
                    self.jump_to_search(format!("from:{}", heaviest.from_email));
                }
            }
            _ => {}
        }
    }

    fn handle_analytics_unsubscribe(&mut self) {
        use crate::app::PendingUnsubscribeConfirm;
        use mxr_core::types::UnsubscribeMethod;
        let Some(row) = self
            .analytics
            .subscriptions
            .get(self.analytics.selected_index)
        else {
            return;
        };
        let method_label = match &row.unsubscribe {
            UnsubscribeMethod::OneClick { url } => format!("one-click → {url}"),
            UnsubscribeMethod::HttpLink { url } => format!("link → {url}"),
            UnsubscribeMethod::Mailto { address, .. } => format!("mailto: {address}"),
            UnsubscribeMethod::BodyLink { url } => format!("body link ({url})"),
            UnsubscribeMethod::None => {
                self.report_warn("This sender has no unsubscribe method.");
                return;
            }
        };
        self.modals.pending_unsubscribe_confirm = Some(PendingUnsubscribeConfirm {
            message_id: row.latest_message_id.clone(),
            account_id: row.account_id.clone(),
            sender_email: row.sender_email.clone(),
            method_label,
            archive_message_ids: Vec::new(),
        });
    }

    fn submit_analytics_filter_modal(&mut self) {
        let Some(modal) = self.modals.analytics_filter.as_ref() else {
            return;
        };
        let view = modal.view;
        let fields = modal.fields.clone();
        let result = apply_filter_modal_fields(&mut self.analytics, view, &fields);
        match result {
            Ok(()) => {
                self.modals.analytics_filter = None;
                self.analytics.refresh_pending = true;
            }
            Err(err) => {
                if let Some(modal) = self.modals.analytics_filter.as_mut() {
                    modal.validation_error = Some(err);
                }
            }
        }
    }

    fn jump_to_search(&mut self, query: String) {
        self.maybe_preserve_new_account_form_draft();
        self.mailbox.pending_preview_read = None;
        self.search.bar.deactivate();
        self.screen = Screen::Search;
        self.reset_search_page_workspace();
        self.search.page.query = query;
        self.search.page.editing = false;
        self.search.page.active_pane = crate::app::SearchPane::Results;
        self.apply(Action::SubmitSearch);
    }

    pub(crate) fn analytics_request_for_active_view(&self) -> Option<mxr_client::Command> {
        match self.analytics.view {
            AnalyticsView::Storage => match self.analytics.storage_mode {
                StorageMode::Breakdown => {
                    Some(Command::ListStorageBreakdown(ops::ListStorageBreakdown {
                        account_id: None,
                        group_by: self.analytics.storage_group_by,
                        limit: 100,
                    }))
                }
                StorageMode::LargestMessages => {
                    Some(Command::ListLargestMessages(ops::ListLargestMessages {
                        account_id: None,
                        since_days: self.analytics.largest_since_days,
                        limit: self.analytics.largest_limit,
                    }))
                }
            },
            AnalyticsView::StaleThreads => Some(Command::ListStaleThreads(ops::ListStaleThreads {
                account_id: None,
                perspective: self.analytics.stale_perspective,
                older_than_days: self.analytics.stale_older_than_days,
                within_days: self.analytics.stale_within_days,
                limit: 100,
            })),
            AnalyticsView::Contacts => match self.analytics.contacts_mode {
                ContactsMode::Asymmetry => {
                    Some(Command::ListContactAsymmetry(ops::ListContactAsymmetry {
                        account_id: None,
                        min_inbound: self.analytics.asymmetry_min_inbound,
                        limit: 100,
                    }))
                }
                ContactsMode::Decay => Some(Command::ListContactDecay(ops::ListContactDecay {
                    account_id: None,
                    threshold_days: self.analytics.decay_threshold_days,
                    max_lookback_days: self.analytics.decay_max_lookback_days,
                    limit: 100,
                })),
            },
            AnalyticsView::CadenceDrift => self
                .default_account_id()
                .cloned()
                .map(|account_id| Command::ListCadenceDrift(ops::ListCadenceDrift { account_id })),
            AnalyticsView::ResponseTime => Some(Command::ListResponseTime(ops::ListResponseTime {
                account_id: None,
                direction: self.analytics.response_time_direction,
                counterparty: self.analytics.response_time_counterparty.clone(),
                since_days: self.analytics.response_time_since_days,
            })),
            AnalyticsView::Subscriptions => {
                Some(Command::ListSubscriptions(ops::ListSubscriptions {
                    account_id: None,
                    limit: self.analytics.subscriptions_limit,
                    all_accounts: false,
                }))
            }
            AnalyticsView::SearchAggregation => {
                Some(Command::SearchAggregation(ops::SearchAggregation {
                    query: self.analytics.search_aggregation_query.clone(),
                    account_id: None,
                    mode: Some(mxr_core::types::SearchMode::Lexical),
                    group_by: self.analytics.search_aggregation_group_by,
                    limit: Some(self.analytics.search_aggregation_limit),
                }))
            }
            AnalyticsView::Wrapped => {
                let (since_unix, until_unix, label) =
                    wrapped_window_to_request(self.analytics.wrapped_window);
                Some(Command::Wrapped(ops::Wrapped {
                    account_id: None,
                    since_unix,
                    until_unix,
                    label,
                }))
            }
        }
    }
}

fn filter_modal_for_view(state: &AnalyticsState) -> AnalyticsFilterModalState {
    use crate::app::AnalyticsView;
    let fields = match state.view {
        AnalyticsView::Storage => match state.storage_mode {
            StorageMode::Breakdown => vec![select_filter_field(
                "group_by",
                match state.storage_group_by {
                    mxr_core::types::StorageGroupBy::Sender => "sender".into(),
                    mxr_core::types::StorageGroupBy::Mimetype => "mimetype".into(),
                    mxr_core::types::StorageGroupBy::Label => "label".into(),
                },
                &["sender", "mimetype", "label"],
            )],
            StorageMode::LargestMessages => vec![
                text_filter_field("limit", state.largest_limit.to_string()),
                text_filter_field(
                    "since_days (blank = all)",
                    state
                        .largest_since_days
                        .map(|d| d.to_string())
                        .unwrap_or_default(),
                ),
            ],
        },
        AnalyticsView::StaleThreads => vec![
            select_filter_field(
                "perspective",
                match state.stale_perspective {
                    mxr_core::types::StaleBallInCourt::Mine => "mine".into(),
                    mxr_core::types::StaleBallInCourt::Theirs => "theirs".into(),
                },
                &["mine", "theirs"],
            ),
            text_filter_field("older_than_days", state.stale_older_than_days.to_string()),
            text_filter_field("within_days", state.stale_within_days.to_string()),
        ],
        AnalyticsView::Contacts => match state.contacts_mode {
            ContactsMode::Asymmetry => vec![text_filter_field(
                "min_inbound",
                state.asymmetry_min_inbound.to_string(),
            )],
            ContactsMode::Decay => vec![
                text_filter_field("threshold_days", state.decay_threshold_days.to_string()),
                text_filter_field(
                    "max_lookback_days",
                    state.decay_max_lookback_days.to_string(),
                ),
            ],
        },
        AnalyticsView::CadenceDrift => Vec::new(),
        AnalyticsView::ResponseTime => vec![
            select_filter_field(
                "direction",
                match state.response_time_direction {
                    mxr_core::types::ResponseTimeDirection::IReplied => "i_replied".into(),
                    mxr_core::types::ResponseTimeDirection::TheyReplied => "they_replied".into(),
                },
                &["i_replied", "they_replied"],
            ),
            text_filter_field(
                "counterparty (blank = all)",
                state.response_time_counterparty.clone().unwrap_or_default(),
            ),
            text_filter_field(
                "since_days (blank = all)",
                state
                    .response_time_since_days
                    .map(|d| d.to_string())
                    .unwrap_or_default(),
            ),
        ],
        AnalyticsView::Subscriptions => vec![
            text_filter_field("limit", state.subscriptions_limit.to_string()),
            select_filter_field(
                "rank",
                state.subscriptions_rank.to_string(),
                &["true", "false"],
            ),
        ],
        AnalyticsView::SearchAggregation => vec![
            text_filter_field("query", state.search_aggregation_query.clone()),
            select_filter_field(
                "group_by",
                state.search_aggregation_group_by.as_str().to_string(),
                &["from", "list", "category"],
            ),
            text_filter_field("limit", state.search_aggregation_limit.to_string()),
        ],
        AnalyticsView::Wrapped => vec![
            select_filter_field(
                "window",
                match state.wrapped_window {
                    WrappedWindow::Ytd => "ytd".into(),
                    WrappedWindow::Year(_) => "year".into(),
                    WrappedWindow::SinceDays(_) => "since_days".into(),
                },
                &["ytd", "year", "since_days"],
            ),
            text_filter_field(
                "year (used when window=year)",
                match state.wrapped_window {
                    WrappedWindow::Year(y) => y.to_string(),
                    _ => Utc::now().year().to_string(),
                },
            ),
            text_filter_field(
                "days (used when window=since_days)",
                match state.wrapped_window {
                    WrappedWindow::SinceDays(d) => d.to_string(),
                    _ => "90".into(),
                },
            ),
        ],
    };
    AnalyticsFilterModalState {
        view: state.view,
        active_field: 0,
        fields,
        validation_error: None,
    }
}

fn text_filter_field(label: &str, value: String) -> AnalyticsFilterField {
    AnalyticsFilterField {
        label: label.into(),
        value,
        options: Vec::new(),
    }
}

fn select_filter_field(label: &str, value: String, options: &[&str]) -> AnalyticsFilterField {
    AnalyticsFilterField {
        label: label.into(),
        value,
        options: options.iter().map(|option| (*option).to_string()).collect(),
    }
}

fn apply_filter_modal_fields(
    state: &mut AnalyticsState,
    view: crate::app::AnalyticsView,
    fields: &[AnalyticsFilterField],
) -> Result<(), String> {
    use crate::app::AnalyticsView;
    let get = |idx: usize| -> &str { fields.get(idx).map_or("", |f| f.value.as_str()) };
    match view {
        AnalyticsView::Storage => match state.storage_mode {
            StorageMode::Breakdown => {
                use mxr_core::types::StorageGroupBy;
                state.storage_group_by = match get(0).trim().to_ascii_lowercase().as_str() {
                    "sender" => StorageGroupBy::Sender,
                    "mimetype" => StorageGroupBy::Mimetype,
                    "label" => StorageGroupBy::Label,
                    other => return Err(format!("invalid group_by: {other}")),
                };
            }
            StorageMode::LargestMessages => {
                state.largest_limit = parse_u32(get(0), "limit")?;
                state.largest_since_days = parse_optional_u32(get(1), "since_days")?;
            }
        },
        AnalyticsView::StaleThreads => {
            use mxr_core::types::StaleBallInCourt;
            state.stale_perspective = match get(0).trim().to_ascii_lowercase().as_str() {
                "mine" => StaleBallInCourt::Mine,
                "theirs" => StaleBallInCourt::Theirs,
                other => return Err(format!("invalid perspective: {other}")),
            };
            state.stale_older_than_days = parse_u32(get(1), "older_than_days")?;
            state.stale_within_days = parse_u32(get(2), "within_days")?;
        }
        AnalyticsView::Contacts => match state.contacts_mode {
            ContactsMode::Asymmetry => {
                state.asymmetry_min_inbound = parse_u32(get(0), "min_inbound")?;
            }
            ContactsMode::Decay => {
                state.decay_threshold_days = parse_u32(get(0), "threshold_days")?;
                state.decay_max_lookback_days = parse_u32(get(1), "max_lookback_days")?;
            }
        },
        AnalyticsView::CadenceDrift => {}
        AnalyticsView::ResponseTime => {
            use mxr_core::types::ResponseTimeDirection;
            state.response_time_direction = match get(0).trim().to_ascii_lowercase().as_str() {
                "i_replied" => ResponseTimeDirection::IReplied,
                "they_replied" => ResponseTimeDirection::TheyReplied,
                other => return Err(format!("invalid direction: {other}")),
            };
            let cp = get(1).trim();
            state.response_time_counterparty = if cp.is_empty() { None } else { Some(cp.into()) };
            state.response_time_since_days = parse_optional_u32(get(2), "since_days")?;
        }
        AnalyticsView::Subscriptions => {
            state.subscriptions_limit = parse_u32(get(0), "limit")?;
            state.subscriptions_rank = match get(1).trim().to_ascii_lowercase().as_str() {
                "true" => true,
                "false" => false,
                other => return Err(format!("invalid rank: {other}")),
            };
        }
        AnalyticsView::SearchAggregation => {
            let query = get(0).trim();
            if query.is_empty() {
                return Err("query cannot be empty".into());
            }
            state.search_aggregation_query = query.into();
            state.search_aggregation_group_by = match get(1).trim().to_ascii_lowercase().as_str() {
                "from" => mxr_client::types::SearchAggregationGroupBy::From,
                "list" => mxr_client::types::SearchAggregationGroupBy::List,
                "category" => mxr_client::types::SearchAggregationGroupBy::Category,
                other => return Err(format!("invalid group_by: {other}")),
            };
            state.search_aggregation_limit = parse_u32(get(2), "limit")?;
        }
        AnalyticsView::Wrapped => {
            let kind = get(0).trim().to_ascii_lowercase();
            let year = parse_i32(get(1), "year")?;
            let days = parse_u32(get(2), "days")?;
            state.wrapped_window = match kind.as_str() {
                "ytd" => WrappedWindow::Ytd,
                "year" => WrappedWindow::Year(year),
                "since_days" => WrappedWindow::SinceDays(days),
                other => return Err(format!("invalid window: {other}")),
            };
        }
    }
    Ok(())
}

fn parse_u32(s: &str, name: &str) -> Result<u32, String> {
    s.trim()
        .parse::<u32>()
        .map_err(|_| format!("{name} must be a non-negative integer"))
}

fn parse_optional_u32(s: &str, name: &str) -> Result<Option<u32>, String> {
    let s = s.trim();
    if s.is_empty() {
        Ok(None)
    } else {
        s.parse::<u32>()
            .map(Some)
            .map_err(|_| format!("{name} must be a non-negative integer"))
    }
}

fn parse_i32(s: &str, name: &str) -> Result<i32, String> {
    s.trim()
        .parse::<i32>()
        .map_err(|_| format!("{name} must be an integer"))
}

fn next_analytics_view(view: AnalyticsView) -> AnalyticsView {
    match view {
        AnalyticsView::Storage => AnalyticsView::StaleThreads,
        AnalyticsView::StaleThreads => AnalyticsView::Contacts,
        AnalyticsView::Contacts => AnalyticsView::CadenceDrift,
        AnalyticsView::CadenceDrift => AnalyticsView::ResponseTime,
        AnalyticsView::ResponseTime => AnalyticsView::Subscriptions,
        AnalyticsView::Subscriptions => AnalyticsView::SearchAggregation,
        AnalyticsView::SearchAggregation => AnalyticsView::Wrapped,
        AnalyticsView::Wrapped => AnalyticsView::Storage,
    }
}

fn prev_analytics_view(view: AnalyticsView) -> AnalyticsView {
    match view {
        AnalyticsView::Storage => AnalyticsView::Wrapped,
        AnalyticsView::StaleThreads => AnalyticsView::Storage,
        AnalyticsView::Contacts => AnalyticsView::StaleThreads,
        AnalyticsView::CadenceDrift => AnalyticsView::Contacts,
        AnalyticsView::ResponseTime => AnalyticsView::CadenceDrift,
        AnalyticsView::Subscriptions => AnalyticsView::ResponseTime,
        AnalyticsView::SearchAggregation => AnalyticsView::Subscriptions,
        AnalyticsView::Wrapped => AnalyticsView::SearchAggregation,
    }
}

pub(crate) fn wrapped_window_to_request(window: WrappedWindow) -> (i64, i64, String) {
    let now = Utc::now();
    match window {
        WrappedWindow::Year(y) => {
            let start = Utc
                .with_ymd_and_hms(y, 1, 1, 0, 0, 0)
                .single()
                .unwrap_or(now);
            let end = Utc
                .with_ymd_and_hms(y, 12, 31, 23, 59, 59)
                .single()
                .unwrap_or(now);
            (start.timestamp(), end.timestamp(), format!("{y}"))
        }
        WrappedWindow::SinceDays(d) => {
            let start = now - chrono::Duration::days(d as i64);
            (start.timestamp(), now.timestamp(), format!("last {d} days"))
        }
        WrappedWindow::Ytd => {
            let start = Utc
                .with_ymd_and_hms(now.year(), 1, 1, 0, 0, 0)
                .single()
                .unwrap_or(now);
            (
                start.timestamp(),
                now.timestamp(),
                format!("{} year-to-date", now.year()),
            )
        }
    }
}
