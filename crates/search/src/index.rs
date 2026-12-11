use crate::schema::MxrSchema;
use mxr_core::id::{AccountId, MessageId, ThreadId};
use mxr_core::types::MessageFlags;
use mxr_core::types::{Envelope, MessageBody, SortOrder};
use mxr_core::MxrError;
use mxr_reader::searchable_text;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tantivy::{
    collector::{Count, TopDocs},
    directory::{Directory, DirectoryLock, INDEX_WRITER_LOCK},
    query::{AllQuery, BooleanQuery, Occur, Query, QueryParser, TermQuery},
    schema::IndexRecordOption,
    schema::Value,
    Index, IndexReader, IndexWriter, Order, ReloadPolicy, TantivyDocument,
};

const CONTENT_HINT_SCAN_LIMIT: usize = 256 * 1024;
const WRITER_HEAP_BYTES: usize = 15_000_000;

pub struct SearchIndex {
    index: Index,
    reader: IndexReader,
    writer: Option<IndexWriter>,
    idle_writer_lock: Option<DirectoryLock>,
    schema: MxrSchema,
    pub(crate) clean_fallbacks: Arc<AtomicU64>,
}

/// The body text added to the index: the text rules match too, from
/// `mxr_reader::searchable_text`. The reader's built-in converter is used,
/// never `render.html_command`. Panics counted in `clean_fallbacks`.
fn indexed_body_text(body: &MessageBody, clean_fallbacks: &AtomicU64) -> String {
    let searchable = searchable_text(body.text_plain.as_deref(), body.text_html.as_deref());
    clean_fallbacks.fetch_add(
        u64::try_from(searchable.fallbacks).unwrap_or(u64::MAX),
        Ordering::Relaxed,
    );
    searchable.text
}

#[derive(Debug, Clone)]
pub struct SearchResult {
    pub message_id: String,
    pub account_id: String,
    pub thread_id: String,
    pub score: f32,
}

#[derive(Debug, Clone)]
pub struct SearchPage {
    pub results: Vec<SearchResult>,
    pub total: usize,
    pub has_more: bool,
    pub next_offset: Option<usize>,
}

fn sane_search_sort_timestamp(timestamp: i64) -> i64 {
    let cutoff = (chrono::Utc::now() + chrono::Duration::days(1)).timestamp();
    if timestamp > cutoff {
        0
    } else {
        timestamp
    }
}

fn normalized_message_id_header(value: Option<&str>) -> String {
    value
        .map(mxr_core::text::normalize_message_id_header)
        .unwrap_or_default()
}

fn has_user_label(labels: &[String]) -> bool {
    labels.iter().any(|label| !is_system_label(label))
}

fn is_system_label(label: &str) -> bool {
    let label = label.to_ascii_uppercase();
    label.starts_with("CATEGORY_")
        || matches!(
            label.as_str(),
            "INBOX"
                | "SENT"
                | "DRAFT"
                | "DRAFTS"
                | "TRASH"
                | "DELETED"
                | "SPAM"
                | "JUNK"
                | "STARRED"
                | "UNREAD"
                | "IMPORTANT"
                | "CHAT"
                | "ARCHIVE"
                | "ARCHIVED"
                | "SNOOZED"
                | "MUTED"
                | "MUTE"
        )
}

fn delivered_to_values(raw_headers: Option<&str>) -> Vec<String> {
    let mut values = Vec::new();
    let Some(raw_headers) = raw_headers else {
        return values;
    };

    for line in raw_headers.lines() {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let name = name.trim();
        if name.eq_ignore_ascii_case("delivered-to") || name.eq_ignore_ascii_case("x-original-to") {
            let value = value.trim().trim_matches('<').trim_matches('>');
            if !value.is_empty() {
                values.push(value.to_ascii_lowercase());
            }
        }
    }

    values
}

fn contains_ascii_ci(haystack: &str, needle: &str) -> bool {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() {
        return true;
    }
    if h.len() < n.len() {
        return false;
    }
    h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n))
}

fn bounded_prefix(text: &str, max_bytes: usize) -> &str {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

fn contains_ascii_ci_path_prefix(raw: &str, scan_limit: usize, needle: &str) -> bool {
    let full = raw.as_bytes();
    let n = needle.as_bytes();
    let limit = full.len().min(scan_limit);
    if n.is_empty() || n.len() > limit {
        return false;
    }
    for idx in 0..=(limit - n.len()) {
        if full[idx..idx + n.len()].eq_ignore_ascii_case(n) {
            let prev_ok = idx == 0
                || matches!(
                    full[idx - 1],
                    b'/' | b' ' | b'\t' | b'\r' | b'\n' | b'"' | b'\'' | b'(' | b'<' | b'='
                );
            let next_ok = full.get(idx + n.len()).copied().is_none_or(|b| {
                matches!(
                    b,
                    b'/' | b'?' | b'#' | b' ' | b'\t' | b'\r' | b'\n' | b'"' | b'\'' | b')' | b'>'
                )
            });
            if prev_ok && next_ok {
                return true;
            }
        }
    }
    false
}

fn content_hints(body: &MessageBody) -> String {
    let mut has_drive = false;
    let mut has_docs = false;
    let mut has_doc = false;
    let mut has_sheet = false;
    let mut has_pres = false;
    let mut has_youtube = false;
    let mut has_youtu_be = false;
    let mut has_content_id = false;
    let mut has_image = false;

    let mut scan = |raw: &str| {
        let s = bounded_prefix(raw, CONTENT_HINT_SCAN_LIMIT);
        if !has_drive && contains_ascii_ci(s, "drive.google.com") {
            has_drive = true;
        }
        if contains_ascii_ci(s, "docs.google.com") {
            has_docs = true;
            if !has_doc
                && contains_ascii_ci_path_prefix(
                    raw,
                    CONTENT_HINT_SCAN_LIMIT,
                    "docs.google.com/document",
                )
            {
                has_doc = true;
            }
            if !has_sheet
                && contains_ascii_ci_path_prefix(
                    raw,
                    CONTENT_HINT_SCAN_LIMIT,
                    "docs.google.com/spreadsheets",
                )
            {
                has_sheet = true;
            }
            if !has_pres
                && contains_ascii_ci_path_prefix(
                    raw,
                    CONTENT_HINT_SCAN_LIMIT,
                    "docs.google.com/presentation",
                )
            {
                has_pres = true;
            }
        }
        if !has_youtube && contains_ascii_ci(s, "youtube.com") {
            has_youtube = true;
        }
        if !has_youtu_be && contains_ascii_ci(s, "youtu.be") {
            has_youtu_be = true;
        }
        if !has_content_id && contains_ascii_ci(s, "content-id") {
            has_content_id = true;
        }
        if !has_image && contains_ascii_ci(s, "image") {
            has_image = true;
        }
    };

    if let Some(text) = body.text_plain.as_deref() {
        scan(text);
    }
    if let Some(html) = body.text_html.as_deref() {
        scan(html);
    }
    if let Some(list_id) = body.metadata.list_id.as_deref() {
        scan(list_id);
    }
    for attachment in &body.attachments {
        if let Some(location) = attachment.content_location.as_deref() {
            scan(location);
        }
    }

    let mut tokens: Vec<&'static str> = Vec::new();
    for attachment in &body.attachments {
        let mime = attachment.mime_type.as_str();
        if contains_ascii_ci(mime, "application/vnd.google-apps") {
            has_drive = true;
            if contains_ascii_ci(mime, "document") {
                has_doc = true;
            }
            if contains_ascii_ci(mime, "spreadsheet") {
                has_sheet = true;
            }
            if contains_ascii_ci(mime, "presentation") {
                has_pres = true;
            }
        }
        if contains_ascii_ci(
            mime,
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        ) {
            tokens.push("application/vnd.openxmlformats-officedocument.wordprocessingml.document");
        }
        if contains_ascii_ci(
            mime,
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        ) {
            tokens.push("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet");
        }
        if contains_ascii_ci(
            mime,
            "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        ) {
            tokens
                .push("application/vnd.openxmlformats-officedocument.presentationml.presentation");
        }
        if contains_ascii_ci(mime, "image") || contains_ascii_ci(&attachment.filename, "image") {
            has_image = true;
        }
        if attachment.content_id.is_some()
            || attachment
                .content_location
                .as_deref()
                .is_some_and(|v| contains_ascii_ci(v, "content-id"))
        {
            has_content_id = true;
        }
    }

    if has_drive {
        tokens.push("drive.google.com");
    }
    if has_docs {
        tokens.push("docs.google.com");
    }
    if has_doc {
        tokens.push("docs.google.com document");
        tokens.push("application/vnd.google-apps.document");
    }
    if has_sheet {
        tokens.push("docs.google.com spreadsheets");
        tokens.push("application/vnd.google-apps.spreadsheet");
    }
    if has_pres {
        tokens.push("docs.google.com presentation");
        tokens.push("application/vnd.google-apps.presentation");
    }
    if has_youtube {
        tokens.push("youtube.com");
    }
    if has_youtu_be {
        tokens.push("youtu.be");
    }
    if has_content_id {
        tokens.push("content-id");
    }
    if has_image {
        tokens.push("image");
    }
    tokens.join(" ")
}

impl SearchIndex {
    pub fn schema(&self) -> &MxrSchema {
        &self.schema
    }

    pub fn open(index_path: &Path) -> Result<Self, MxrError> {
        let (index, _) = Self::open_with_rebuild_status(index_path)?;
        Ok(index)
    }

    pub fn open_with_rebuild_status(index_path: &Path) -> Result<(Self, bool), MxrError> {
        let schema_def = MxrSchema::build();
        let dir = tantivy::directory::MmapDirectory::open(index_path)
            .map_err(|e| MxrError::Search(e.to_string()))?;
        let idle_writer_lock = dir
            .acquire_lock(&INDEX_WRITER_LOCK)
            .map_err(|e| MxrError::Search(format!("Failed to acquire Lockfile (LockBusy): {e}")))?;

        let (index, rebuilt) = match Index::open_or_create(dir, schema_def.schema.clone()) {
            Ok(idx) => (idx, false),
            Err(e) => {
                tracing::warn!("Search index unusable ({e}); wiping and rebuilding from store");
                if index_path.exists() {
                    for entry in std::fs::read_dir(index_path)
                        .map_err(|e| MxrError::Search(e.to_string()))?
                    {
                        let entry = entry.map_err(|e| MxrError::Search(e.to_string()))?;
                        if entry.file_name() == ".tantivy-writer.lock" {
                            continue;
                        }
                        let path = entry.path();
                        if path.is_dir() {
                            std::fs::remove_dir_all(&path)
                                .map_err(|e| MxrError::Search(e.to_string()))?;
                        } else {
                            std::fs::remove_file(&path)
                                .map_err(|e| MxrError::Search(e.to_string()))?;
                        }
                    }
                }
                let dir = tantivy::directory::MmapDirectory::open(index_path)
                    .map_err(|e| MxrError::Search(e.to_string()))?;
                (
                    Index::open_or_create(dir, schema_def.schema.clone())
                        .map_err(|e| MxrError::Search(e.to_string()))?,
                    true,
                )
            }
        };

        let reader = index
            .reader_builder()
            .reload_policy(ReloadPolicy::Manual)
            .try_into()
            .map_err(|e: tantivy::TantivyError| MxrError::Search(e.to_string()))?;

        Ok((
            Self {
                index,
                reader,
                writer: None,
                idle_writer_lock: Some(idle_writer_lock),
                schema: schema_def,
                clean_fallbacks: Arc::new(AtomicU64::new(0)),
            },
            rebuilt,
        ))
    }

    pub fn in_memory() -> Result<Self, MxrError> {
        let schema_def = MxrSchema::build();
        let index = Index::create_in_ram(schema_def.schema.clone());
        let idle_writer_lock = index
            .directory()
            .acquire_lock(&INDEX_WRITER_LOCK)
            .map_err(|e| MxrError::Search(e.to_string()))?;

        let reader = index
            .reader_builder()
            .reload_policy(ReloadPolicy::Manual)
            .try_into()
            .map_err(|e: tantivy::TantivyError| MxrError::Search(e.to_string()))?;

        Ok(Self {
            index,
            reader,
            writer: None,
            idle_writer_lock: Some(idle_writer_lock),
            schema: schema_def,
            clean_fallbacks: Arc::new(AtomicU64::new(0)),
        })
    }

    fn ensure_writer(&mut self) -> Result<&mut IndexWriter, MxrError> {
        if self.writer.is_none() {
            drop(self.idle_writer_lock.take());
            match self.index.writer_with_num_threads(1, WRITER_HEAP_BYTES) {
                Ok(writer) => {
                    self.writer = Some(writer);
                }
                Err(e) => {
                    self.idle_writer_lock =
                        self.index.directory().acquire_lock(&INDEX_WRITER_LOCK).ok();
                    return Err(MxrError::Search(e.to_string()));
                }
            }
        }
        self.writer
            .as_mut()
            .ok_or_else(|| MxrError::Search("search writer unavailable".to_string()))
    }

    pub fn has_writer(&self) -> bool {
        self.writer.is_some()
    }

    pub fn release_writer(&mut self) -> Result<(), MxrError> {
        if let Some(writer) = self.writer.take() {
            drop(writer);
            self.idle_writer_lock = Some(
                self.index
                    .directory()
                    .acquire_lock(&INDEX_WRITER_LOCK)
                    .map_err(|e| MxrError::Search(e.to_string()))?,
            );
            self.reader
                .reload()
                .map_err(|e| MxrError::Search(e.to_string()))?;
        }
        Ok(())
    }

    pub fn index_envelope(&mut self, envelope: &Envelope) -> Result<(), MxrError> {
        self.index_envelope_with_reply_later(envelope, false)
    }

    pub fn index_envelope_with_reply_later(
        &mut self,
        envelope: &Envelope,
        reply_later: bool,
    ) -> Result<(), MxrError> {
        let term = tantivy::Term::from_field_text(self.schema.message_id, &envelope.id.as_str());
        self.ensure_writer()?.delete_term(term);

        let s = &self.schema;
        let mut doc = TantivyDocument::new();
        doc.add_text(s.message_id, envelope.id.as_str());
        doc.add_text(s.account_id, envelope.account_id.as_str());
        doc.add_text(s.thread_id, envelope.thread_id.as_str());
        doc.add_text(
            s.message_id_header,
            normalized_message_id_header(envelope.message_id_header.as_deref()),
        );
        doc.add_text(s.subject, &envelope.subject);
        doc.add_text(s.from_name, envelope.from.name.as_deref().unwrap_or(""));
        doc.add_text(s.from_email, envelope.from.email.to_ascii_lowercase());
        for addr in &envelope.to {
            doc.add_text(s.to_email, addr.email.to_ascii_lowercase());
        }
        for addr in &envelope.cc {
            doc.add_text(s.cc_email, addr.email.to_ascii_lowercase());
        }
        for addr in &envelope.bcc {
            doc.add_text(s.bcc_email, addr.email.to_ascii_lowercase());
        }
        doc.add_text(s.snippet, &envelope.snippet);
        for label in &envelope.label_provider_ids {
            doc.add_text(s.labels, label.to_lowercase());
        }
        doc.add_u64(s.size_bytes, envelope.size_bytes);
        doc.add_u64(s.flags, envelope.flags.bits() as u64);
        doc.add_bool(s.has_attachments, envelope.has_attachments);
        doc.add_bool(s.has_calendar, false);
        doc.add_bool(s.has_link, envelope.link_count > 0);
        doc.add_u64(s.link_density, envelope.link_density().as_db_u8() as u64);
        doc.add_bool(
            s.has_user_labels,
            has_user_label(&envelope.label_provider_ids),
        );
        doc.add_bool(s.is_read, envelope.flags.contains(MessageFlags::READ));
        doc.add_bool(s.is_starred, envelope.flags.contains(MessageFlags::STARRED));
        doc.add_bool(s.is_draft, envelope.flags.contains(MessageFlags::DRAFT));
        doc.add_bool(s.is_sent, envelope.flags.contains(MessageFlags::SENT));
        doc.add_bool(s.is_trash, envelope.flags.contains(MessageFlags::TRASH));
        doc.add_bool(s.is_spam, envelope.flags.contains(MessageFlags::SPAM));
        doc.add_bool(
            s.is_answered,
            envelope.flags.contains(MessageFlags::ANSWERED),
        );
        doc.add_bool(s.is_reply_later, reply_later);
        for keyword in &envelope.keywords {
            doc.add_text(s.keywords, keyword.to_lowercase());
        }

        let timestamp = envelope.date.timestamp();
        let dt = tantivy::DateTime::from_timestamp_secs(timestamp);
        doc.add_date(s.date, dt);
        doc.add_i64(s.sort_date_ts, sane_search_sort_timestamp(timestamp));

        self.ensure_writer()?
            .add_document(doc)
            .map_err(|e| MxrError::Search(e.to_string()))?;
        Ok(())
    }

    pub fn index_body(&mut self, envelope: &Envelope, body: &MessageBody) -> Result<(), MxrError> {
        self.index_body_with_reply_later(envelope, body, false)
    }

    pub fn index_body_with_reply_later(
        &mut self,
        envelope: &Envelope,
        body: &MessageBody,
        reply_later: bool,
    ) -> Result<(), MxrError> {
        let term = tantivy::Term::from_field_text(self.schema.message_id, &envelope.id.as_str());
        self.ensure_writer()?.delete_term(term);

        let s = &self.schema;
        let mut doc = TantivyDocument::new();
        doc.add_text(s.message_id, envelope.id.as_str());
        doc.add_text(s.account_id, envelope.account_id.as_str());
        doc.add_text(s.thread_id, envelope.thread_id.as_str());
        doc.add_text(
            s.message_id_header,
            normalized_message_id_header(envelope.message_id_header.as_deref()),
        );
        doc.add_text(s.subject, &envelope.subject);
        doc.add_text(s.from_name, envelope.from.name.as_deref().unwrap_or(""));
        doc.add_text(s.from_email, envelope.from.email.to_ascii_lowercase());
        for addr in &envelope.to {
            doc.add_text(s.to_email, addr.email.to_ascii_lowercase());
        }
        for addr in &envelope.cc {
            doc.add_text(s.cc_email, addr.email.to_ascii_lowercase());
        }
        for addr in &envelope.bcc {
            doc.add_text(s.bcc_email, addr.email.to_ascii_lowercase());
        }
        doc.add_text(s.snippet, &envelope.snippet);
        for label in &envelope.label_provider_ids {
            doc.add_text(s.labels, label.to_lowercase());
        }

        let body_text = indexed_body_text(body, &self.clean_fallbacks);
        if !body_text.is_empty() {
            doc.add_text(s.body_text, body_text);
        }
        for attachment in &body.attachments {
            doc.add_text(s.attachment_filenames, attachment.filename.to_lowercase());
            doc.add_text(s.attachment_filenames, attachment.mime_type.to_lowercase());
        }
        if let Some(list_id) = body.metadata.list_id.as_deref() {
            doc.add_text(s.list_id, list_id);
        }
        for delivered_to in delivered_to_values(body.metadata.raw_headers.as_deref()) {
            doc.add_text(s.delivered_to, delivered_to);
        }
        doc.add_text(s.content_hints, content_hints(body));

        doc.add_u64(s.size_bytes, envelope.size_bytes);
        doc.add_u64(s.flags, envelope.flags.bits() as u64);
        doc.add_bool(s.has_attachments, envelope.has_attachments);
        doc.add_bool(s.has_calendar, body.metadata.calendar.is_some());
        doc.add_bool(s.has_link, envelope.link_count > 0);
        doc.add_u64(s.link_density, envelope.link_density().as_db_u8() as u64);
        doc.add_bool(
            s.has_user_labels,
            has_user_label(&envelope.label_provider_ids),
        );
        doc.add_bool(s.is_read, envelope.flags.contains(MessageFlags::READ));
        doc.add_bool(s.is_starred, envelope.flags.contains(MessageFlags::STARRED));
        doc.add_bool(s.is_draft, envelope.flags.contains(MessageFlags::DRAFT));
        doc.add_bool(s.is_sent, envelope.flags.contains(MessageFlags::SENT));
        doc.add_bool(s.is_trash, envelope.flags.contains(MessageFlags::TRASH));
        doc.add_bool(s.is_spam, envelope.flags.contains(MessageFlags::SPAM));
        doc.add_bool(
            s.is_answered,
            envelope.flags.contains(MessageFlags::ANSWERED),
        );
        doc.add_bool(s.is_reply_later, reply_later);
        for keyword in &envelope.keywords {
            doc.add_text(s.keywords, keyword.to_lowercase());
        }
        let timestamp = envelope.date.timestamp();
        let dt = tantivy::DateTime::from_timestamp_secs(timestamp);
        doc.add_date(s.date, dt);
        doc.add_i64(s.sort_date_ts, sane_search_sort_timestamp(timestamp));

        self.ensure_writer()?
            .add_document(doc)
            .map_err(|e| MxrError::Search(e.to_string()))?;
        Ok(())
    }

    pub fn remove_document(&mut self, message_id: &MessageId) -> Result<(), MxrError> {
        let term = tantivy::Term::from_field_text(self.schema.message_id, &message_id.as_str());
        let writer = self.ensure_writer()?;
        writer.delete_term(term);
        Ok(())
    }

    pub fn commit(&mut self) -> Result<(), MxrError> {
        if let Some(writer) = self.writer.as_mut() {
            writer
                .commit()
                .map_err(|e| MxrError::Search(e.to_string()))?;
            self.reader
                .reload()
                .map_err(|e| MxrError::Search(e.to_string()))?;
        }
        Ok(())
    }

    pub fn search(
        &self,
        query_str: &str,
        limit: usize,
        offset: usize,
        sort: SortOrder,
    ) -> Result<SearchPage, MxrError> {
        self.search_in_account(query_str, None, limit, offset, sort)
    }

    /// The query `search_in_account` runs for free text: the default text
    /// fields, narrowed to one account when given.
    pub fn text_query(
        &self,
        query_str: &str,
        account_id: Option<&str>,
    ) -> Result<Box<dyn Query>, MxrError> {
        let s = &self.schema;

        let fields = s.default_text_fields();
        let mut query_parser = QueryParser::for_index(
            &self.index,
            fields.iter().map(|(field, _)| *field).collect(),
        );
        for (field, boost) in fields {
            query_parser.set_field_boost(field, boost);
        }

        let query = query_parser
            .parse_query(query_str)
            .map_err(|e| MxrError::Search(e.to_string()))?;
        Ok(match account_id {
            Some(account_id) => {
                let account_term = tantivy::Term::from_field_text(s.account_id, account_id);
                Box::new(BooleanQuery::new(vec![
                    (Occur::Must, query),
                    (
                        Occur::Must,
                        Box::new(TermQuery::new(account_term, IndexRecordOption::Basic)),
                    ),
                ])) as Box<dyn Query>
            }
            None => query,
        })
    }

    /// A handle that reads the index as it is now and can run a whole-result
    /// scan off the index worker (see [`SearchResolver`]).
    pub fn resolver(&self) -> SearchResolver {
        SearchResolver {
            searcher: self.reader.searcher(),
            message_id: self.schema.message_id,
            account_id: self.schema.account_id,
            thread_id: self.schema.thread_id,
        }
    }

    pub fn search_in_account(
        &self,
        query_str: &str,
        account_id: Option<&str>,
        limit: usize,
        offset: usize,
        sort: SortOrder,
    ) -> Result<SearchPage, MxrError> {
        let s = &self.schema;
        let query = self.text_query(query_str, account_id)?;
        let searcher = self.reader.searcher();
        let total = searcher
            .search(&query, &Count)
            .map_err(|e| MxrError::Search(e.to_string()))?;
        let fetch_limit = limit.saturating_add(1);
        let top_docs = match sort {
            SortOrder::Relevance => searcher
                .search(
                    &query,
                    &TopDocs::with_limit(fetch_limit)
                        .and_offset(offset)
                        .order_by_score(),
                )
                .map_err(|e| MxrError::Search(e.to_string()))?
                .into_iter()
                .collect::<Vec<_>>(),
            SortOrder::DateDesc => searcher
                .search(
                    &query,
                    &TopDocs::with_limit(fetch_limit)
                        .and_offset(offset)
                        .order_by_fast_field::<i64>("sort_date_ts", Order::Desc),
                )
                .map_err(|e| MxrError::Search(e.to_string()))?
                .into_iter()
                .map(|(sort_score, doc_address)| {
                    (sort_score.map_or(0.0, |v| v as f32), doc_address)
                })
                .collect::<Vec<_>>(),
            SortOrder::DateAsc => searcher
                .search(
                    &query,
                    &TopDocs::with_limit(fetch_limit)
                        .and_offset(offset)
                        .order_by_fast_field::<i64>("sort_date_ts", Order::Asc),
                )
                .map_err(|e| MxrError::Search(e.to_string()))?
                .into_iter()
                .map(|(sort_score, doc_address)| {
                    (sort_score.map_or(0.0, |v| v as f32), doc_address)
                })
                .collect::<Vec<_>>(),
        };

        let has_more = offset.saturating_add(limit) < total;
        let next_offset = has_more.then_some(offset.saturating_add(limit));
        let mut results = Vec::with_capacity(top_docs.len().min(limit));
        for (score, doc_address) in top_docs.into_iter().take(limit) {
            let doc: TantivyDocument = searcher
                .doc(doc_address)
                .map_err(|e| MxrError::Search(e.to_string()))?;

            let message_id = doc
                .get_first(s.message_id)
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let account_id = doc
                .get_first(s.account_id)
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let thread_id = doc
                .get_first(s.thread_id)
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();

            results.push(SearchResult {
                message_id,
                account_id,
                thread_id,
                score,
            });
        }

        Ok(SearchPage {
            results,
            total,
            has_more,
            next_offset,
        })
    }

    pub fn num_docs(&self) -> u64 {
        self.reader.searcher().num_docs()
    }

    /// Touch the index structures used by the first interactive search.
    ///
    /// Tantivy memory-maps its index files, so opening the index does not read
    /// their pages into memory. A small all-documents query loads the count,
    /// date sort, and first document-store blocks before a user searches.
    pub fn warm(&self) -> Result<(), MxrError> {
        const WARM_DOCUMENTS: usize = 40;

        let searcher = self.reader.searcher();
        if searcher.num_docs() == 0 {
            return Ok(());
        }

        let query = AllQuery;
        searcher
            .search(&query, &Count)
            .map_err(|error| MxrError::Search(error.to_string()))?;
        let top_docs = searcher
            .search(
                &query,
                &TopDocs::with_limit(WARM_DOCUMENTS)
                    .order_by_fast_field::<i64>("sort_date_ts", Order::Desc),
            )
            .map_err(|error| MxrError::Search(error.to_string()))?;

        for (_, address) in top_docs {
            let _: TantivyDocument = searcher
                .doc(address)
                .map_err(|error| MxrError::Search(error.to_string()))?;
        }

        Ok(())
    }

    pub fn clear(&mut self) -> Result<(), MxrError> {
        self.ensure_writer()?
            .delete_all_documents()
            .map_err(|e| MxrError::Search(e.to_string()))?;
        self.commit()?;
        Ok(())
    }

    pub fn search_ast(
        &self,
        query: Box<dyn Query>,
        limit: usize,
        offset: usize,
        sort: SortOrder,
    ) -> Result<SearchPage, MxrError> {
        let s = &self.schema;
        let searcher = self.reader.searcher();
        let total = searcher
            .search(&*query, &Count)
            .map_err(|e| MxrError::Search(e.to_string()))?;
        let fetch_limit = limit.saturating_add(1);
        let top_docs = match sort {
            SortOrder::Relevance => searcher
                .search(
                    &*query,
                    &TopDocs::with_limit(fetch_limit)
                        .and_offset(offset)
                        .order_by_score(),
                )
                .map_err(|e| MxrError::Search(e.to_string()))?
                .into_iter()
                .collect::<Vec<_>>(),
            SortOrder::DateDesc => searcher
                .search(
                    &*query,
                    &TopDocs::with_limit(fetch_limit)
                        .and_offset(offset)
                        .order_by_fast_field::<i64>("sort_date_ts", Order::Desc),
                )
                .map_err(|e| MxrError::Search(e.to_string()))?
                .into_iter()
                .map(|(sort_score, doc_address)| {
                    (sort_score.map_or(0.0, |v| v as f32), doc_address)
                })
                .collect::<Vec<_>>(),
            SortOrder::DateAsc => searcher
                .search(
                    &*query,
                    &TopDocs::with_limit(fetch_limit)
                        .and_offset(offset)
                        .order_by_fast_field::<i64>("sort_date_ts", Order::Asc),
                )
                .map_err(|e| MxrError::Search(e.to_string()))?
                .into_iter()
                .map(|(sort_score, doc_address)| {
                    (sort_score.map_or(0.0, |v| v as f32), doc_address)
                })
                .collect::<Vec<_>>(),
        };

        let has_more = offset.saturating_add(limit) < total;
        let next_offset = has_more.then_some(offset.saturating_add(limit));
        let mut results = Vec::with_capacity(top_docs.len().min(limit));
        for (score, doc_address) in top_docs.into_iter().take(limit) {
            let doc: TantivyDocument = searcher
                .doc(doc_address)
                .map_err(|e| MxrError::Search(e.to_string()))?;

            let message_id = doc
                .get_first(s.message_id)
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let account_id = doc
                .get_first(s.account_id)
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let thread_id = doc
                .get_first(s.thread_id)
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();

            results.push(SearchResult {
                message_id,
                account_id,
                thread_id,
                score,
            });
        }

        Ok(SearchPage {
            results,
            total,
            has_more,
            next_offset,
        })
    }
}

#[cfg(test)]
mod reader_text_tests {
    #![expect(
        clippy::unwrap_used,
        reason = "tests unwrap fixture setup for direct failures"
    )]

    use super::*;
    use crate::parse_query;
    use crate::query_builder::QueryBuilder;
    use crate::test_fixtures::TestEnvelopeBuilder;
    use mxr_core::types::MessageMetadata;

    fn body_for(
        envelope: &Envelope,
        text_plain: Option<&str>,
        text_html: Option<&str>,
    ) -> MessageBody {
        MessageBody {
            message_id: envelope.id.clone(),
            text_plain: text_plain.map(str::to_string),
            text_html: text_html.map(str::to_string),
            attachments: vec![],
            fetched_at: chrono::Utc::now(),
            metadata: MessageMetadata::default(),
        }
    }

    fn search_ids(index: &SearchIndex, query: &str) -> Vec<String> {
        let ast = parse_query(query).unwrap();
        let schema = MxrSchema::build();
        let built = QueryBuilder::new(&schema).build(&ast);
        index
            .search_ast(built, 50, 0, SortOrder::Relevance)
            .unwrap()
            .results
            .into_iter()
            .map(|result| result.message_id)
            .collect()
    }

    fn index_one(text_plain: Option<&str>, text_html: Option<&str>) -> (SearchIndex, String) {
        let mut index = SearchIndex::in_memory().unwrap();
        let envelope = TestEnvelopeBuilder::new().subject("Notes").build();
        let body = body_for(&envelope, text_plain, text_html);
        index.index_body(&envelope, &body).unwrap();
        index.commit().unwrap();
        (index, envelope.id.as_str())
    }

    const HTML_MESSAGE: &str = r#"<html><head><style>.cssproperty{color:red}</style></head><body>
<div class="mxrclassword">Visible visiblebananaword sentence.</div>
<img src="https://track.example.net/pixel?id=quuxtoken">
<blockquote>earlierquotedword from the last message</blockquote>
<div>On Mon, Jan 1, someone wrote:</div>
<div class="gmail_signature">sigwordzeta</div>
</body></html>"#;

    const SCRIPT_MESSAGE: &str = r#"<p>Visible tail</p><script>var zzscriptword = 1;</script><div class="zzclassword">x</div><zztagword>tail</zztagword>"#;

    /// html2text panics on this table (unchecked column arithmetic).
    const PANICKING_HTML: &str = r#"<table><tr><td colspan="18446744073709551615">tablewordalpha</td><td>tablewordbeta</td></tr></table>"#;

    #[test]
    fn html_only_message_matches_visible_words_not_markup() {
        let (index, id) = index_one(None, Some(HTML_MESSAGE));

        assert_eq!(search_ids(&index, "body:visiblebananaword"), vec![id]);
        for hidden in ["cssproperty", "mxrclassword", "quuxtoken", "track"] {
            assert!(
                search_ids(&index, &format!("body:{hidden}")).is_empty(),
                "{hidden} is markup and must not match"
            );
        }
    }

    #[test]
    fn script_contents_class_names_and_tag_names_do_not_match() {
        let (index, id) = index_one(None, Some(SCRIPT_MESSAGE));

        assert_eq!(search_ids(&index, "body:tail"), vec![id]);
        for hidden in ["zzscriptword", "zzclassword", "zztagword"] {
            assert!(
                search_ids(&index, &format!("body:{hidden}")).is_empty(),
                "{hidden} is code or markup and must not match"
            );
        }
    }

    #[test]
    fn plain_text_quoted_block_is_searchable() {
        let text =
            "Fresh plainwordalpha reply.\n\n> quotedplainword from before\n> more quoted text";
        let (index, id) = index_one(Some(text), None);

        assert_eq!(search_ids(&index, "body:plainwordalpha"), vec![id.clone()]);
        assert_eq!(search_ids(&index, "body:quotedplainword"), vec![id]);
    }

    #[test]
    fn malformed_table_with_huge_colspan_still_indexes() {
        let (index, id) = index_one(None, Some(PANICKING_HTML));
        assert_eq!(search_ids(&index, "body:tablewordalpha"), vec![id.clone()]);
        assert_eq!(search_ids(&index, "body:tablewordbeta"), vec![id]);
        assert_eq!(index.clean_fallbacks.load(Ordering::Relaxed), 0);
    }
}

/// One indexed message a [`SearchResolver`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedHit {
    pub message_id: MessageId,
    pub account_id: AccountId,
    pub thread_id: ThreadId,
}

/// Reads every match of a query in one pass, newest first.
///
/// `search_ast` pages: each page counts every match again and re-reads the
/// ones before it, so reading M matches costs about M/limit full scans. This
/// scans once. It holds its own searcher, so it can run on the blocking pool
/// while the index worker keeps serving other commands.
#[derive(Clone)]
pub struct SearchResolver {
    searcher: tantivy::Searcher,
    message_id: tantivy::schema::Field,
    account_id: tantivy::schema::Field,
    thread_id: tantivy::schema::Field,
}

impl SearchResolver {
    /// Every match, ordered by the `sort_date_ts` fast field descending: the
    /// same order `search_ast` gives with `SortOrder::DateDesc`. Documents
    /// whose stored ids do not parse are left out, as the live pager does.
    pub fn resolve_date_desc(&self, query: &dyn Query) -> Result<Vec<ResolvedHit>, MxrError> {
        let search_error = |e: tantivy::TantivyError| MxrError::Search(e.to_string());
        let total = self.searcher.search(query, &Count).map_err(search_error)?;
        if total == 0 {
            return Ok(Vec::new());
        }
        let ordered = self
            .searcher
            .search(
                query,
                &TopDocs::with_limit(total).order_by_fast_field::<i64>("sort_date_ts", Order::Desc),
            )
            .map_err(search_error)?;

        let mut by_address: Vec<(usize, tantivy::DocAddress)> = ordered
            .iter()
            .enumerate()
            .map(|(rank, (_, address))| (rank, *address))
            .collect();
        by_address.sort_unstable_by_key(|(_, address)| *address);
        let mut hits: Vec<Option<ResolvedHit>> = vec![None; ordered.len()];
        for (rank, address) in by_address {
            let doc: TantivyDocument = self.searcher.doc(address).map_err(search_error)?;
            hits[rank] = self.hit(&doc);
        }
        Ok(hits.into_iter().flatten().collect())
    }

    fn hit(&self, doc: &TantivyDocument) -> Option<ResolvedHit> {
        fn id<T: std::str::FromStr>(
            doc: &TantivyDocument,
            field: tantivy::schema::Field,
        ) -> Option<T> {
            doc.get_first(field)?.as_str()?.parse().ok()
        }
        Some(ResolvedHit {
            message_id: id(doc, self.message_id)?,
            account_id: id(doc, self.account_id)?,
            thread_id: id(doc, self.thread_id)?,
        })
    }
}

#[cfg(test)]
mod resolver_tests {
    #![expect(
        clippy::unwrap_used,
        reason = "tests unwrap fixture setup for direct failures"
    )]

    use super::*;
    use crate::parse_query;
    use crate::query_builder::QueryBuilder;
    use crate::test_fixtures::TestEnvelopeBuilder;

    fn query(text: &str) -> Box<dyn Query> {
        QueryBuilder::new(&MxrSchema::build()).build(&parse_query(text).unwrap())
    }

    /// 25 messages with only 9 distinct dates, so most are ties.
    fn index_with_ties() -> (SearchIndex, Vec<Envelope>) {
        let mut index = SearchIndex::in_memory().unwrap();
        let mut envelopes = Vec::new();
        let account_id = AccountId::new();
        for n in 0..25 {
            let mut envelope = TestEnvelopeBuilder::new()
                .subject(format!("report {n}"))
                .build();
            envelope.account_id = account_id.clone();
            envelope.date = chrono::DateTime::from_timestamp(1_700_000_000 + (n % 9) * 60, 0)
                .expect("a valid timestamp");
            index.index_envelope(&envelope).unwrap();
            envelopes.push(envelope);
        }
        index.commit().unwrap();
        (index, envelopes)
    }

    fn paged(index: &SearchIndex, text: &str, page: usize) -> Vec<String> {
        let mut found = Vec::new();
        let mut offset = 0;
        loop {
            let result = index
                .search_ast(query(text), page, offset, SortOrder::DateDesc)
                .unwrap();
            found.extend(result.results.into_iter().map(|hit| hit.message_id));
            if !result.has_more {
                return found;
            }
            offset += page;
        }
    }

    #[test]
    fn one_scan_lists_what_paging_lists_in_the_same_order() {
        let (index, envelopes) = index_with_ties();
        let resolved: Vec<String> = index
            .resolver()
            .resolve_date_desc(&*query("report"))
            .unwrap()
            .into_iter()
            .map(|hit| hit.message_id.as_str())
            .collect();
        assert_eq!(resolved.len(), envelopes.len());
        for page in [1, 4, 7, 25, 100] {
            assert_eq!(resolved, paged(&index, "report", page), "page size {page}");
        }
    }

    #[test]
    fn a_hit_carries_the_message_account_and_thread() {
        let (index, envelopes) = index_with_ties();
        let hits = index
            .resolver()
            .resolve_date_desc(&*query("report"))
            .unwrap();
        for hit in hits {
            let envelope = envelopes
                .iter()
                .find(|envelope| envelope.id == hit.message_id)
                .unwrap();
            assert_eq!(hit.account_id, envelope.account_id);
            assert_eq!(hit.thread_id, envelope.thread_id);
        }
    }

    #[test]
    fn lazy_writer_releases_cleanly_and_preserves_search() {
        let dir = tempfile::tempdir().unwrap();
        let mut index = SearchIndex::open(dir.path()).unwrap();
        assert!(!index.has_writer());
        let err = SearchIndex::open(dir.path()).err().unwrap().to_string();
        assert!(err.contains("LockBusy"));

        let envelope = TestEnvelopeBuilder::new()
            .subject("quarterly budget")
            .build();
        let expected_id = envelope.id.as_str();
        index.index_envelope(&envelope).unwrap();
        assert!(index.has_writer());
        index.commit().unwrap();
        index.release_writer().unwrap();
        assert!(!index.has_writer());
        let err = SearchIndex::open(dir.path()).err().unwrap().to_string();
        assert!(err.contains("LockBusy"));

        let page = index
            .search("quarterly", 10, 0, SortOrder::DateDesc)
            .unwrap();
        assert_eq!(page.results.len(), 1);
        assert_eq!(page.results[0].message_id, expected_id);
    }

    #[test]
    fn content_hints_extracts_tokens_within_scan_cap() {
        let mut index = SearchIndex::in_memory().unwrap();
        let envelope = TestEnvelopeBuilder::new().subject("shared files").build();
        let padding = "x".repeat(CONTENT_HINT_SCAN_LIMIT + 1024);
        let body = MessageBody {
            message_id: envelope.id.clone(),
            text_plain: Some(format!(
                "See https://drive.google.com/file/d/123 and https://docs.google.com/documentation and https://docs.google.com/forms/d/456 about this document and https://docs.google.com/spreadsheets/d/789 {padding} https://youtu.be/late"
            )),
            text_html: Some("<img src=\"cid:hero\">".to_string()),
            attachments: Vec::new(),
            fetched_at: chrono::Utc::now(),
            metadata: Default::default(),
        };
        index.index_body(&envelope, &body).unwrap();
        index.commit().unwrap();

        for q in ["has:drive", "has:spreadsheet"] {
            let page = index
                .search_ast(query(q), 10, 0, SortOrder::DateDesc)
                .unwrap();
            assert_eq!(page.results.len(), 1, "expected hit for {q}");
        }
        for q in ["has:document", "has:youtube"] {
            let page = index
                .search_ast(query(q), 10, 0, SortOrder::DateDesc)
                .unwrap();
            assert_eq!(page.results.len(), 0, "unexpected hit for {q}");
        }
    }
}
