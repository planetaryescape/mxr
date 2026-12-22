use super::*;

impl App {
    fn all_mail_total_count(&self) -> Option<usize> {
        if let Some(count) = self.diagnostics.page.total_messages {
            return Some(count as usize);
        }
        if self.diagnostics.page.status_degraded {
            return None;
        }
        Some(self.mailbox.all_envelopes.len())
    }

    pub(super) fn active_body_status(&self) -> Option<String> {
        let BodyViewState::Ready {
            source, metadata, ..
        } = &self.mailbox.body_view_state
        else {
            return None;
        };

        Some(body_status_labels(metadata, source, self.mailbox.show_reader_stats).join(" "))
    }

    pub(crate) fn current_body_mode_status_message(&self) -> Option<String> {
        let BodyViewState::Ready {
            source, metadata, ..
        } = &self.mailbox.body_view_state
        else {
            return None;
        };

        Some(primary_body_label(metadata, source).to_string())
    }

    pub fn status_bar_state(&self) -> ui::status_bar::StatusBarState {
        let mut state = self.base_status_bar_state();
        if self.mailbox.mailbox_view == MailboxView::People {
            if let Some(label) =
                mxr_client::types::messages_copy::filter_label(self.mailbox.messages_page.filter)
            {
                state.mailbox_name = format!("MESSAGES · {label}");
            }
        }
        let urgent = [
            self.connection_state_label(),
            self.current_user_warn(std::time::Instant::now()),
        ];
        let warned = state.status_message.as_deref().is_some_and(|message| {
            message.starts_with("Error:") || urgent.iter().flatten().any(|u| u == message)
        });
        if !warned {
            if let Some(hint) = self.hint_status_line() {
                state.status_message = Some(hint);
            }
        }
        state
    }

    fn base_status_bar_state(&self) -> ui::status_bar::StatusBarState {
        let starred_count = self.global_starred_count();
        let body_status = self.active_body_status();
        let feature_health_status = self.feature_health_status_label();

        if self.mailbox.mailbox_view == MailboxView::Subscriptions {
            let unread_count = self
                .mailbox
                .subscriptions_page
                .entries
                .iter()
                .filter(|entry| !entry.envelope.flags.contains(MessageFlags::READ))
                .count();
            return ui::status_bar::StatusBarState {
                mailbox_name: "SUBSCRIPTIONS".into(),
                total_count: Some(self.mailbox.subscriptions_page.entries.len()),
                unread_count,
                starred_count,
                body_status: body_status.clone(),
                sync_status: self.sync_status_label(),
                compact_sync_status: self.compact_sync_status_label(),
                sync_warning: self.sync_warning(),
                feature_health_status: feature_health_status.clone(),
                status_message: self
                    .connection_state_label()
                    .or_else(|| self.current_user_warn(std::time::Instant::now()))
                    .or_else(|| self.recovery_pause_warning())
                    .or_else(|| self.status_message.clone()),
                pending_mutation_count: self.pending_mutation_count,
                pending_mutation_status: self.pending_mutation_status.clone(),
                mutation_batch_total: self.mutation_batch_total,
                busy: self.has_in_flight_work(),
                search_mode: self.active_search_mode(),
            };
        }

        if self.screen == Screen::Search || self.search.active {
            let results = if self.screen == Screen::Search {
                &self.search.page.results
            } else {
                &self.mailbox.envelopes
            };
            let unread_count = results
                .iter()
                .filter(|envelope| !envelope.flags.contains(MessageFlags::READ))
                .count();
            return ui::status_bar::StatusBarState {
                mailbox_name: "SEARCH".into(),
                total_count: Some(results.len()),
                unread_count,
                starred_count,
                body_status: body_status.clone(),
                sync_status: self.sync_status_label(),
                compact_sync_status: self.compact_sync_status_label(),
                sync_warning: self.sync_warning(),
                feature_health_status: feature_health_status.clone(),
                status_message: self
                    .connection_state_label()
                    .or_else(|| self.current_user_warn(std::time::Instant::now()))
                    .or_else(|| self.recovery_pause_warning())
                    .or_else(|| self.status_message.clone()),
                pending_mutation_count: self.pending_mutation_count,
                pending_mutation_status: self.pending_mutation_status.clone(),
                mutation_batch_total: self.mutation_batch_total,
                busy: self.has_in_flight_work(),
                search_mode: self.active_search_mode(),
            };
        }

        if let Some(label) = self.active_label_record() {
            return ui::status_bar::StatusBarState {
                mailbox_name: label.name.clone(),
                total_count: Some(label.total_count as usize),
                unread_count: label.unread_count as usize,
                starred_count,
                body_status: body_status.clone(),
                sync_status: self.sync_status_label(),
                compact_sync_status: self.compact_sync_status_label(),
                sync_warning: self.sync_warning(),
                feature_health_status: feature_health_status.clone(),
                status_message: self
                    .connection_state_label()
                    .or_else(|| self.current_user_warn(std::time::Instant::now()))
                    .or_else(|| self.recovery_pause_warning())
                    .or_else(|| self.status_message.clone()),
                pending_mutation_count: self.pending_mutation_count,
                pending_mutation_status: self.pending_mutation_status.clone(),
                mutation_batch_total: self.mutation_batch_total,
                busy: self.has_in_flight_work(),
                search_mode: self.active_search_mode(),
            };
        }

        let unread_count = self
            .mailbox
            .envelopes
            .iter()
            .filter(|envelope| !envelope.flags.contains(MessageFlags::READ))
            .count();
        ui::status_bar::StatusBarState {
            mailbox_name: "ALL MAIL".into(),
            total_count: self.all_mail_total_count(),
            unread_count,
            starred_count,
            body_status,
            sync_status: self.sync_status_label(),
            compact_sync_status: self.compact_sync_status_label(),
            sync_warning: self.sync_warning(),
            feature_health_status,
            status_message: self
                .recovery_pause_warning()
                .or_else(|| self.status_message.clone()),
            pending_mutation_count: self.pending_mutation_count,
            pending_mutation_status: self.pending_mutation_status.clone(),
            mutation_batch_total: self.mutation_batch_total,
            busy: self.has_in_flight_work(),
            search_mode: self.active_search_mode(),
        }
    }

    fn active_search_mode(&self) -> Option<mxr_core::SearchMode> {
        if self.screen == Screen::Search {
            return (!self.search.page.query.is_empty()).then_some(self.search.page.mode);
        }
        (self.search.active && !self.search.bar.query.is_empty()).then_some(self.search.bar.mode)
    }

    fn recovery_pause_warning(&self) -> Option<String> {
        self.diagnostics
            .page
            .recovery
            .as_ref()
            .filter(|recovery| recovery.restore_pending)
            .map(|recovery| {
                format!(
                    "RESTORE PAUSED · {} held drafts · inspect Diagnostics or run `mxr recovery status`",
                    recovery.held_drafts.len()
                )
            })
    }

    pub(super) fn sync_status_label(&self) -> Option<String> {
        let Some(data) = self.freshness.as_ref() else {
            return self.last_sync_status.clone();
        };
        let now = chrono::Utc::now();
        let mut label = mxr_client::types::freshness_copy::latest_mail(data.newest_message_at, now);
        if let Some(worst) = data.worst_account(now) {
            label.push_str(" · ");
            label.push_str(&mxr_client::types::freshness_copy::sync_line(
                worst,
                data.stale_after_secs,
                now,
                &chrono::Local,
            ));
        }
        Some(label)
    }

    fn compact_sync_status_label(&self) -> Option<String> {
        let data = self.freshness.as_ref()?;
        let now = chrono::Utc::now();
        let account = data.worst_account(now)?;
        let error = account.last_sync_error.as_ref()?;
        let retry_at = error.retry_at.filter(|at| *at > now);
        let detail = match (account.sync_in_progress, error.kind, retry_at) {
            (true, _, _) => "syncing now".to_string(),
            (_, mxr_client::types::SyncErrorKindData::Auth, _) => "sign in again".to_string(),
            (_, _, Some(at)) => format!(
                "retrying {}",
                at.with_timezone(&chrono::Local).format("%H:%M")
            ),
            (_, mxr_client::types::SyncErrorKindData::Offline, None) => "can't reach".to_string(),
            (_, mxr_client::types::SyncErrorKindData::RateLimited, None) => {
                "rate limited".to_string()
            }
            _ => "sync failing".to_string(),
        };
        Some(format!("{}: {detail}", account.label))
    }

    pub(crate) fn account_display_name(&self, account_id: &mxr_core::AccountId) -> String {
        self.freshness
            .as_ref()
            .and_then(|data| {
                data.accounts
                    .iter()
                    .find(|account| &account.account_id == account_id)
            })
            .map_or_else(
                || "an account".to_string(),
                |account| account.account_name.clone(),
            )
    }

    pub(super) fn sync_warning(&self) -> bool {
        let now = chrono::Utc::now();
        self.freshness.as_ref().is_some_and(|data| {
            data.worst_account(now).is_some_and(|account| {
                !account
                    .effective_health(now, data.stale_after_secs)
                    .is_calm()
            })
        })
    }

    fn feature_health_status_label(&self) -> Option<String> {
        let report = self
            .diagnostics
            .page
            .doctor
            .as_ref()?
            .feature_health
            .as_ref()?;
        let features = [
            &report.semantic,
            &report.summarize,
            &report.relationship_profile,
            &report.commitments,
            &report.draft_assist,
            &report.voice_match,
            &report.humanizer,
        ];
        let degraded = features
            .iter()
            .filter(|health| matches!(health, mxr_client::types::FeatureHealth::Degraded { .. }))
            .count();
        if degraded > 0 {
            return Some(format!("AI degraded:{degraded}"));
        }
        let disabled = features
            .iter()
            .filter(|health| matches!(health, mxr_client::types::FeatureHealth::Disabled))
            .count();
        if disabled > 0 {
            return Some(format!("AI partial:{disabled}"));
        }
        Some("AI ok".into())
    }

    pub(super) fn summarize_sync_status(
        sync_statuses: &[mxr_client::types::AccountSyncStatus],
    ) -> String {
        if sync_statuses.is_empty() {
            return "not synced".into();
        }
        let last_synced_age = sync_statuses
            .iter()
            .filter_map(|sync| sync.last_success_at.as_deref())
            .filter_map(Self::format_sync_age)
            .max_by_key(|(_, sort_key)| *sort_key)
            .map(|(display, _)| display);
        if sync_statuses.iter().any(|sync| sync.sync_in_progress) {
            return match last_synced_age {
                Some(age) => format!("syncing · synced {age}"),
                None => "syncing".into(),
            };
        }
        if sync_statuses
            .iter()
            .any(|sync| !sync.healthy || sync.last_error.is_some())
        {
            return match last_synced_age {
                Some(age) => format!("degraded · synced {age}"),
                None => "degraded".into(),
            };
        }
        last_synced_age.map_or_else(|| "not synced".into(), |age| format!("synced {age}"))
    }

    pub(super) fn format_sync_age(timestamp: &str) -> Option<(String, i64)> {
        let parsed = chrono::DateTime::parse_from_rfc3339(timestamp).ok()?;
        let synced_at = parsed.with_timezone(&chrono::Utc);
        let elapsed = chrono::Utc::now().signed_duration_since(synced_at);
        let seconds = elapsed.num_seconds().max(0);
        let display = if seconds < 60 {
            "just now".to_string()
        } else if seconds < 3_600 {
            format!("{}m ago", seconds / 60)
        } else if seconds < 86_400 {
            format!("{}h ago", seconds / 3_600)
        } else {
            format!("{}d ago", seconds / 86_400)
        };
        Some((display, synced_at.timestamp()))
    }

    pub(super) fn envelope_preview(envelope: &Envelope) -> Option<String> {
        let snippet = envelope.snippet.trim();
        if snippet.is_empty() {
            None
        } else {
            Some(envelope.snippet.clone())
        }
    }

    pub(super) fn reader_config(&self) -> mxr_reader::ReaderConfig {
        mxr_reader::ReaderConfig {
            html_command: self.mailbox.render_html_command.clone(),
            collapse_quotes: !self.mailbox.quotes_expanded,
            ..Default::default()
        }
    }

    pub(super) fn render_body(
        &self,
        raw: &str,
        source: BodySource,
    ) -> (String, Option<(usize, usize)>) {
        if !self.mailbox.reader_mode || source == BodySource::Snippet {
            return (raw.to_string(), None);
        }

        let output = match source {
            BodySource::Plain => mxr_reader::clean(Some(raw), None, &self.reader_config()),
            BodySource::Html => return Self::render_html_body(raw, self.reader_config()),
            BodySource::Fallback => mxr_reader::clean(Some(raw), None, &self.reader_config()),
            BodySource::Snippet => unreachable!("snippet bodies bypass reader mode"),
        };

        (
            output.content,
            Some((output.original_lines, output.cleaned_lines)),
        )
    }

    fn render_html_body(
        raw: &str,
        config: mxr_reader::ReaderConfig,
    ) -> (String, Option<(usize, usize)>) {
        let key = (
            raw,
            &config.html_command,
            config.strip_signatures,
            config.collapse_quotes,
            config.strip_boilerplate,
            config.strip_tracking,
        );
        let html = raw.to_string();
        let parse_config = config.clone();
        let rendered = crate::deferred_html::answer(&key, move || {
            let output = mxr_reader::clean(None, Some(&html), &parse_config);
            (
                output.content,
                (output.original_lines, output.cleaned_lines),
            )
        });
        match rendered {
            Some(rendered) => (rendered.0.clone(), Some(rendered.1)),
            None => (mxr_reader::strip_html_tags(raw), None),
        }
    }

    pub(super) fn body_inline_images(body: &MessageBody) -> bool {
        body.attachments.iter().any(Self::attachment_is_inlineish)
    }

    pub(super) fn attachment_is_inlineish(attachment: &AttachmentMeta) -> bool {
        attachment.disposition == AttachmentDisposition::Inline
            || attachment.content_id.is_some()
            || attachment.content_location.is_some()
    }

    pub(super) fn sorted_attachment_panel_attachments(body: &MessageBody) -> Vec<AttachmentMeta> {
        let mut attachments = body.attachments.clone();
        attachments.sort_by_key(Self::attachment_is_inlineish);
        attachments
    }

    pub(super) fn html_has_remote_content(html: &str) -> bool {
        static REMOTE_IMAGE_RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
        REMOTE_IMAGE_RE
            .get_or_init(|| {
                crate::bounded_regex(r#"(?is)<img\b[^>]*\bsrc\s*=\s*["']https?://[^"']+["']"#)
            })
            .is_match(html)
    }

    pub(super) fn body_view_metadata(
        &self,
        body: &MessageBody,
        source: BodySource,
        mode: BodyViewMode,
        reader_applied: bool,
        stats: Option<(usize, usize)>,
    ) -> BodyViewMetadata {
        BodyViewMetadata {
            mode,
            provenance: match source {
                BodySource::Plain => body.metadata.text_plain_source,
                BodySource::Html => body.metadata.text_html_source,
                BodySource::Fallback | BodySource::Snippet => None,
            },
            reader_applied,
            flowed: matches!(
                body.metadata.text_plain_format,
                Some(TextPlainFormat::Flowed { .. })
            ),
            inline_images: Self::body_inline_images(body),
            remote_content_available: body
                .text_html
                .as_deref()
                .is_some_and(Self::html_has_remote_content),
            remote_content_enabled: self.mailbox.remote_content_enabled,
            calendar: body.metadata.calendar.clone(),
            original_lines: stats.map(|(original, _)| original),
            cleaned_lines: stats.map(|(_, cleaned)| cleaned),
        }
    }

    pub(super) fn resolve_body_view_state(&self, envelope: &Envelope) -> BodyViewState {
        let preview = Self::envelope_preview(envelope);

        if let Some(body) = self.mailbox.body_cache.get(&envelope.id) {
            if self.mailbox.html_view {
                if let Some(raw) = body.text_html.clone() {
                    let metadata = self.body_view_metadata(
                        body,
                        BodySource::Html,
                        BodyViewMode::Html,
                        false,
                        None,
                    );
                    return BodyViewState::ready(
                        raw.clone(),
                        raw.clone(),
                        BodySource::Html,
                        metadata,
                    );
                }

                if let Some(raw) = body.text_plain.clone() {
                    let metadata = self.body_view_metadata(
                        body,
                        BodySource::Plain,
                        BodyViewMode::Html,
                        false,
                        None,
                    );
                    return BodyViewState::ready(
                        raw.clone(),
                        raw.clone(),
                        BodySource::Plain,
                        metadata,
                    );
                }
            }

            let non_empty_plain = body
                .text_plain
                .as_ref()
                .filter(|t| !t.trim().is_empty())
                .cloned();
            if let Some(raw) = non_empty_plain {
                let (rendered, stats) = self.render_body(&raw, BodySource::Plain);
                let metadata = self.body_view_metadata(
                    body,
                    BodySource::Plain,
                    BodyViewMode::Text,
                    self.mailbox.reader_mode,
                    stats,
                );
                return BodyViewState::ready(raw, rendered, BodySource::Plain, metadata);
            }

            if let Some(raw) = body.text_html.clone() {
                let (rendered, stats) = self.render_body(&raw, BodySource::Html);
                let metadata = self.body_view_metadata(
                    body,
                    BodySource::Html,
                    BodyViewMode::Text,
                    self.mailbox.reader_mode,
                    stats,
                );
                return BodyViewState::ready(raw, rendered, BodySource::Html, metadata);
            }

            if let Some(raw) = body.text_plain.clone() {
                let (rendered, stats) = self.render_body(&raw, BodySource::Plain);
                let metadata = self.body_view_metadata(
                    body,
                    BodySource::Plain,
                    BodyViewMode::Text,
                    self.mailbox.reader_mode,
                    stats,
                );
                return BodyViewState::ready(raw, rendered, BodySource::Plain, metadata);
            }

            if let Some(raw) = body.best_effort_readable_summary() {
                let (rendered, stats) = self.render_body(&raw, BodySource::Fallback);
                let metadata = self.body_view_metadata(
                    body,
                    BodySource::Fallback,
                    BodyViewMode::Text,
                    self.mailbox.reader_mode,
                    stats,
                );
                return BodyViewState::ready(raw, rendered, BodySource::Fallback, metadata);
            }

            return BodyViewState::Empty { preview };
        }

        if self.mailbox.in_flight_body_requests.contains(&envelope.id) {
            BodyViewState::Loading { preview }
        } else {
            BodyViewState::Empty { preview }
        }
    }

    pub fn resolve_body_success(&mut self, body: MessageBody) {
        let message_id = body.message_id.clone();
        self.mailbox.in_flight_body_requests.remove(&message_id);
        self.mailbox
            .priority_body_fetches
            .retain(|id| id != &message_id);
        self.mailbox
            .queued_body_fetches
            .retain(|id| id != &message_id);
        const MAX_TUI_BODY_CACHE: usize = 64;
        self.mailbox.body_cache.insert(message_id.clone(), body);
        if self.mailbox.body_cache.len() > MAX_TUI_BODY_CACHE {
            let viewing_id = self.mailbox.viewing_envelope.as_ref().map(|e| &e.id);
            let pending_browser = self.mailbox.pending_browser_open_after_load.as_ref();
            let thread_ids: std::collections::HashSet<&MessageId> = self
                .mailbox
                .viewed_thread_messages
                .iter()
                .map(|e| &e.id)
                .collect();
            let evict_keys: Vec<MessageId> = self
                .mailbox
                .body_cache
                .keys()
                .filter(|id| {
                    *id != &message_id
                        && viewing_id != Some(*id)
                        && pending_browser != Some(*id)
                        && !thread_ids.contains(*id)
                })
                .take(self.mailbox.body_cache.len() - MAX_TUI_BODY_CACHE)
                .cloned()
                .collect();
            for key in evict_keys {
                self.mailbox.body_cache.remove(&key);
            }
        }
        self.queue_html_assets_for_message(&message_id);
        self.focus_body_arrived(&message_id);

        if self.mailbox.pending_browser_open_after_load.as_ref() == Some(&message_id) {
            self.mailbox.pending_browser_open_after_load = None;
            if let Some(body) = self.mailbox.body_cache.get(&message_id).cloned() {
                self.queue_browser_open_for_body(message_id.clone(), &body);
            }
        }

        if self
            .mailbox
            .viewing_envelope
            .as_ref()
            .map(|env| env.id.clone())
            == Some(message_id)
        {
            self.ensure_current_body_state();
        }
    }

    pub fn resolve_body_batch(
        &mut self,
        requested: Vec<MessageId>,
        bodies: Vec<MessageBody>,
        failures: Vec<mxr_client::types::BodyFailure>,
    ) {
        let mut returned = std::collections::HashSet::new();
        for body in bodies {
            returned.insert(body.message_id.clone());
            self.resolve_body_success(body);
        }

        let failures: std::collections::HashMap<_, _> = failures
            .into_iter()
            .map(|failure| (failure.message_id, failure.error))
            .collect();
        for message_id in requested {
            if returned.contains(&message_id) {
                continue;
            }
            if self.mailbox.body_cache.contains_key(&message_id) {
                continue;
            }
            let message = failures
                .get(&message_id)
                .cloned()
                .unwrap_or_else(|| "body not available".into());
            self.resolve_body_fetch_error(&message_id, message);
        }
    }

    pub fn resolve_body_fetch_error(&mut self, message_id: &MessageId, message: String) {
        self.mailbox.in_flight_body_requests.remove(message_id);
        self.mailbox
            .priority_body_fetches
            .retain(|id| id != message_id);
        self.mailbox
            .queued_body_fetches
            .retain(|id| id != message_id);
        if self.mailbox.pending_browser_open_after_load.as_ref() == Some(message_id) {
            self.mailbox.pending_browser_open_after_load = None;
        }
        self.focus_body_failed(message_id, &message);

        if let Some(env) = self
            .mailbox
            .viewing_envelope
            .as_ref()
            .filter(|env| &env.id == message_id)
        {
            self.mailbox.body_view_state = BodyViewState::Error {
                message,
                preview: Self::envelope_preview(env),
            };
        }
    }

    pub fn queue_html_assets_for_current_view(&mut self) {
        if !self.mailbox.html_view {
            return;
        }

        let message_ids = self
            .mailbox
            .viewed_thread_messages
            .iter()
            .map(|message| message.id.clone())
            .collect::<Vec<_>>();
        for message_id in message_ids {
            self.queue_html_assets_for_message(&message_id);
        }
    }

    pub fn queue_html_assets_for_message(&mut self, message_id: &MessageId) {
        if !self.mailbox.html_view {
            return;
        }
        let Some(body) = self.mailbox.body_cache.get(message_id) else {
            return;
        };
        if body.text_html.is_none() {
            return;
        }
        if self
            .in_flight_html_image_asset_requests
            .contains(message_id)
            || self
                .queued_html_image_asset_fetches
                .iter()
                .any(|queued| queued == message_id)
        {
            return;
        }
        self.queued_html_image_asset_fetches
            .push(message_id.clone());
    }

    pub fn invalidate_html_assets_for_current_view(&mut self) {
        let message_ids = self
            .mailbox
            .viewed_thread_messages
            .iter()
            .map(|message| message.id.clone())
            .collect::<Vec<_>>();
        self.invalidate_html_assets_for_messages(&message_ids);
    }

    pub fn invalidate_html_assets_for_messages(&mut self, message_ids: &[MessageId]) {
        for message_id in message_ids {
            self.html_image_assets.remove(message_id);
            self.in_flight_html_image_asset_requests.remove(message_id);
            self.queued_html_image_asset_fetches
                .retain(|queued| queued != message_id);
            self.queued_html_image_decodes
                .retain(|queued| &queued.message_id != message_id);
        }
    }

    pub fn resolve_html_image_assets_success(
        &mut self,
        message_id: MessageId,
        assets: Vec<HtmlImageAsset>,
        allow_remote: bool,
    ) {
        self.in_flight_html_image_asset_requests.remove(&message_id);
        let mut entries = HashMap::new();
        for asset in assets {
            let source = asset.source.clone();
            let should_decode = asset.status == HtmlImageAssetStatus::Ready
                && asset.path.is_some()
                && !self
                    .queued_html_image_decodes
                    .iter()
                    .any(|queued| queued.message_id == message_id && queued.source == source);
            if should_decode {
                self.queued_html_image_decodes.push(HtmlImageKey {
                    message_id: message_id.clone(),
                    source: source.clone(),
                });
            }
            entries.insert(source, HtmlImageEntry::new(asset));
        }
        const MAX_TUI_HTML_ASSETS: usize = 32;
        self.html_image_assets.insert(message_id.clone(), entries);
        if self.html_image_assets.len() > MAX_TUI_HTML_ASSETS {
            let viewing_id = self.mailbox.viewing_envelope.as_ref().map(|e| &e.id);
            let thread_ids: std::collections::HashSet<&MessageId> = self
                .mailbox
                .viewed_thread_messages
                .iter()
                .map(|e| &e.id)
                .collect();
            let evict_keys: Vec<MessageId> = self
                .html_image_assets
                .keys()
                .filter(|id| {
                    *id != &message_id && viewing_id != Some(*id) && !thread_ids.contains(*id)
                })
                .take(self.html_image_assets.len() - MAX_TUI_HTML_ASSETS)
                .cloned()
                .collect();
            for key in evict_keys {
                self.html_image_assets.remove(&key);
            }
        }

        if self.mailbox.remote_content_enabled != allow_remote {
            return;
        }
        if self
            .mailbox
            .viewing_envelope
            .as_ref()
            .map(|env| env.id.clone())
            == Some(message_id)
        {
            self.ensure_current_body_state();
        }
    }

    pub fn resolve_html_image_assets_error(&mut self, message_id: &MessageId, message: String) {
        self.in_flight_html_image_asset_requests.remove(message_id);
        let mut entries = HashMap::new();
        entries.insert(
            "__error__".into(),
            HtmlImageEntry {
                asset: HtmlImageAsset {
                    source: "__error__".into(),
                    kind: HtmlImageSourceKind::File,
                    status: HtmlImageAssetStatus::Failed,
                    mime_type: None,
                    path: None,
                    detail: Some(message),
                },
                render: crate::terminal_images::HtmlImageRenderState::Failed(
                    "asset resolution failed".into(),
                ),
            },
        );
        const MAX_TUI_HTML_ASSETS: usize = 32;
        self.html_image_assets.insert(message_id.clone(), entries);
        if self.html_image_assets.len() > MAX_TUI_HTML_ASSETS {
            let viewing_id = self.mailbox.viewing_envelope.as_ref().map(|e| &e.id);
            let thread_ids: std::collections::HashSet<&MessageId> = self
                .mailbox
                .viewed_thread_messages
                .iter()
                .map(|e| &e.id)
                .collect();
            let evict_keys: Vec<MessageId> = self
                .html_image_assets
                .keys()
                .filter(|id| {
                    *id != message_id && viewing_id != Some(*id) && !thread_ids.contains(*id)
                })
                .take(self.html_image_assets.len() - MAX_TUI_HTML_ASSETS)
                .cloned()
                .collect();
            for key in evict_keys {
                self.html_image_assets.remove(&key);
            }
        }
    }

    pub fn resolve_html_image_protocol(
        &mut self,
        key: &HtmlImageKey,
        protocol: ratatui_image::thread::ThreadProtocol,
    ) {
        if let Some(entry) = self
            .html_image_assets
            .get_mut(&key.message_id)
            .and_then(|assets| assets.get_mut(&key.source))
        {
            entry.render = crate::terminal_images::HtmlImageRenderState::Ready(Box::new(protocol));
        }
    }

    pub fn resolve_html_image_resize(
        &mut self,
        key: &HtmlImageKey,
        response: ratatui_image::thread::ResizeResponse,
    ) {
        if let Some(protocol) = self
            .html_image_assets
            .get_mut(&key.message_id)
            .and_then(|assets| assets.get_mut(&key.source))
            .and_then(HtmlImageEntry::ready_protocol_mut)
        {
            protocol.update_resized_protocol(response);
        }
    }

    pub fn resolve_html_image_failure(&mut self, key: &HtmlImageKey, message: String) {
        if let Some(entry) = self
            .html_image_assets
            .get_mut(&key.message_id)
            .and_then(|assets| assets.get_mut(&key.source))
        {
            entry.render = crate::terminal_images::HtmlImageRenderState::Failed(message);
        }
    }

    pub fn current_viewing_body(&self) -> Option<&MessageBody> {
        self.mailbox
            .viewing_envelope
            .as_ref()
            .and_then(|env| self.mailbox.body_cache.get(&env.id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(
        sync_in_progress: bool,
        healthy: bool,
        last_success_at: Option<String>,
    ) -> mxr_client::types::AccountSyncStatus {
        mxr_client::types::AccountSyncStatus {
            account_id: mxr_core::AccountId::new(),
            account_name: "test".into(),
            last_attempt_at: None,
            last_success_at,
            last_error: if healthy { None } else { Some("boom".into()) },
            failure_class: None,
            consecutive_failures: 0,
            backoff_until: None,
            sync_in_progress,
            current_cursor_summary: None,
            last_synced_count: 0,
            healthy,
            progress: None,
        }
    }

    fn recent_success() -> Option<String> {
        Some(chrono::Utc::now().to_rfc3339())
    }

    #[test]
    fn multi_account_uses_newest_success_while_syncing() {
        let old = Some((chrono::Utc::now() - chrono::Duration::hours(3)).to_rfc3339());
        let statuses = vec![
            status(true, true, old),
            status(false, true, recent_success()),
        ];
        assert_eq!(
            App::summarize_sync_status(&statuses),
            "syncing · synced just now"
        );
    }
}
