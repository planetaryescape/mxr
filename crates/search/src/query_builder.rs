use crate::id_set::IdSetQuery;
use crate::schema::MxrSchema;
use crate::{
    is_owed_reply_filter, parse_query, DateBound, DateValue, FilterKind, ParseError, QueryField,
    QueryNode, RelativeUnit, SizeOp, FILTER_REPLY_LATER,
};
use chrono::{Datelike, Local, NaiveDate};
use mxr_core::{AccountId, MessageId, ThreadId};
use std::collections::HashSet;
use std::ops::Bound;
use tantivy::query::{
    AllQuery, BooleanQuery, BoostQuery, Occur, PhraseQuery, Query, RangeQuery, TermQuery,
};
use tantivy::schema::{Field, IndexRecordOption};
use tantivy::Term;

#[derive(Default)]
pub struct OwedReplyScope {
    pub threads: HashSet<ThreadId>,
    pub live_messages: Vec<MessageId>,
}

pub struct QueryBuilder<'a> {
    /// [`MxrSchema::default_text_fields`], which prose queries search.
    prose_fields: Vec<(Field, f32)>,
    account_id: Field,
    thread_id: Field,
    owed_threads: Option<&'a HashSet<ThreadId>>,
    subject: Field,
    from_name: Field,
    from_email: Field,
    to_email: Field,
    cc_email: Field,
    bcc_email: Field,
    message_id_header: Field,
    snippet: Field,
    body_text: Field,
    attachment_filenames: Field,
    list_id: Field,
    delivered_to: Field,
    content_hints: Field,
    labels: Field,
    is_read: Field,
    is_starred: Field,
    is_draft: Field,
    is_sent: Field,
    is_trash: Field,
    is_spam: Field,
    is_answered: Field,
    is_reply_later: Field,
    has_attachments: Field,
    has_calendar: Field,
    has_link: Field,
    link_density: Field,
    has_user_labels: Field,
    keywords: Field,
    date: Field,
    size_bytes: Field,
}

/// Enough words to name a topic or a question; past this a long
/// paragraph adds noise to the ranking, not signal.
pub const MAX_PROSE_WORDS: usize = 32;

impl<'a> QueryBuilder<'a> {
    pub fn new(schema: &MxrSchema) -> Self {
        Self {
            prose_fields: schema.default_text_fields(),
            account_id: schema.account_id,
            thread_id: schema.thread_id,
            owed_threads: None,
            subject: schema.subject,
            from_name: schema.from_name,
            from_email: schema.from_email,
            to_email: schema.to_email,
            cc_email: schema.cc_email,
            bcc_email: schema.bcc_email,
            message_id_header: schema.message_id_header,
            snippet: schema.snippet,
            body_text: schema.body_text,
            attachment_filenames: schema.attachment_filenames,
            list_id: schema.list_id,
            delivered_to: schema.delivered_to,
            content_hints: schema.content_hints,
            labels: schema.labels,
            is_read: schema.is_read,
            is_starred: schema.is_starred,
            is_draft: schema.is_draft,
            is_sent: schema.is_sent,
            is_trash: schema.is_trash,
            is_spam: schema.is_spam,
            is_answered: schema.is_answered,
            is_reply_later: schema.is_reply_later,
            has_attachments: schema.has_attachments,
            has_calendar: schema.has_calendar,
            has_link: schema.has_link,
            link_density: schema.link_density,
            has_user_labels: schema.has_user_labels,
            keywords: schema.keywords,
            date: schema.date,
            size_bytes: schema.size_bytes,
        }
    }

    pub fn build_scoped(
        node: &QueryNode,
        account_id: Option<&AccountId>,
        owed: Option<&'a OwedReplyScope>,
    ) -> Box<dyn Query> {
        let schema = MxrSchema::build();
        let mut builder = Self::new(&schema);
        builder.owed_threads = owed.map(|scope| &scope.threads);
        let query = match account_id {
            Some(id) => builder.build_in_account(node, &id.as_str()),
            None => builder.build(node),
        };
        let Some(scope) = owed else {
            return query;
        };
        let live = scope.live_messages.iter().map(MessageId::as_str);
        Box::new(BooleanQuery::intersection(vec![
            query,
            Box::new(IdSetQuery::new(schema.message_id, live)),
        ]))
    }

    pub fn build(&self, node: &QueryNode) -> Box<dyn Query> {
        match node {
            QueryNode::Text(text) => self.build_text_query(text),
            QueryNode::Exact(text) => self.build_text_query(text),
            QueryNode::Phrase(phrase) => self.build_phrase_query(phrase),
            QueryNode::Field { field, value } => self.build_field_query(field, value),
            QueryNode::Filter(filter) => self.build_filter_query(filter),
            QueryNode::Label(label) => self.build_label_query(label),
            QueryNode::DateRange { bound, date } => self.build_date_query(bound, date),
            QueryNode::Size { op, bytes } => self.build_size_query(op, *bytes),
            QueryNode::Near {
                left,
                right,
                distance,
            } => self.build_near_query(left, right, *distance),
            QueryNode::And(left, right) => {
                let left_q = self.build(left);
                let right_q = self.build(right);
                Box::new(BooleanQuery::new(vec![
                    (Occur::Must, left_q),
                    (Occur::Must, right_q),
                ]))
            }
            QueryNode::Or(left, right) => {
                let left_q = self.build(left);
                let right_q = self.build(right);
                Box::new(BooleanQuery::new(vec![
                    (Occur::Should, left_q),
                    (Occur::Should, right_q),
                ]))
            }
            QueryNode::Not(inner) => {
                let inner_q = self.build(inner);
                Box::new(BooleanQuery::new(vec![
                    (Occur::MustNot, inner_q),
                    (Occur::Should, Box::new(AllQuery)),
                ]))
            }
            // Forward-compat for #[non_exhaustive] mail-query additions.
            _ => Box::new(AllQuery),
        }
    }

    pub fn build_in_account(&self, node: &QueryNode, account_id: &str) -> Box<dyn Query> {
        Box::new(BooleanQuery::new(vec![
            (Occur::Must, self.build(node)),
            (Occur::Must, self.build_account_query(account_id)),
        ]))
    }

    fn build_account_query(&self, account_id: &str) -> Box<dyn Query> {
        let term = Term::from_field_text(self.account_id, account_id);
        Box::new(TermQuery::new(term, IndexRecordOption::Basic))
    }

    /// Any of the words in free prose (a draft, a question, a subject),
    /// ranked by relevance. Prose is not query syntax: "Re: ..." or
    /// "foo: bar" must not parse as a field filter. It searches the same
    /// fields as the default string search, and stays one flat, bounded
    /// OR however long the text (see `prose_words`). `None` when the
    /// text has no words.
    pub fn build_any_words(&self, text: &str) -> Option<Box<dyn Query>> {
        let clauses: Vec<_> = prose_words(text)
            .iter()
            .map(|word| (Occur::Should, self.build_prose_word(word)))
            .collect();
        (!clauses.is_empty()).then(|| Box::new(BooleanQuery::new(clauses)) as Box<dyn Query>)
    }

    /// Every word of free prose, within a structured `filter` (sender,
    /// dates): a question narrowed to one sender keeps all its words, so
    /// mail that mentions only one of them cannot crowd out the answer.
    /// Words are read as in [`Self::build_any_words`], never as query
    /// syntax. With no words in `text`, the filter alone.
    pub fn build_all_words_where(&self, text: &str, filter: &QueryNode) -> Box<dyn Query> {
        let mut clauses = vec![(Occur::Must, self.build(filter))];
        clauses.extend(
            prose_words(text)
                .iter()
                .map(|word| (Occur::Must, self.build_prose_word(word))),
        );
        Box::new(BooleanQuery::new(clauses))
    }

    fn build_prose_word(&self, word: &str) -> Box<dyn Query> {
        self.build_text_token_query(&self.prose_fields, word)
    }

    fn build_text_query(&self, text: &str) -> Box<dyn Query> {
        let tokens = tokenize_text_value(text);
        let prose_query: Box<dyn Query> = match tokens.as_slice() {
            [] => self.build_text_token_query(&self.prose_fields, &text.to_lowercase()),
            [token] => self.build_text_token_query(&self.prose_fields, token),
            tokens => {
                let token_groups = tokens
                    .iter()
                    .map(|token| {
                        (
                            Occur::Must,
                            self.build_text_token_query(&self.prose_fields, token),
                        )
                    })
                    .collect();
                Box::new(BooleanQuery::new(token_groups))
            }
        };

        let trimmed = text.trim();
        if trimmed.contains('@') && !trimmed.is_empty() {
            let term = Term::from_field_text(self.from_email, &trimmed.to_ascii_lowercase());
            let from_email_query: Box<dyn Query> = Box::new(BoostQuery::new(
                Box::new(TermQuery::new(term, IndexRecordOption::WithFreqs)),
                2.0,
            ));
            return Box::new(BooleanQuery::new(vec![
                (Occur::Should, prose_query),
                (Occur::Should, from_email_query),
            ]));
        }

        prose_query
    }

    fn build_phrase_query(&self, phrase: &str) -> Box<dyn Query> {
        let fields_boosts: Vec<(Field, f32)> = vec![
            (self.subject, 3.0),
            (self.from_name, 2.0),
            (self.snippet, 1.0),
            (self.body_text, 0.5),
            (self.attachment_filenames, 0.75),
        ];

        let subqueries = fields_boosts
            .into_iter()
            .filter_map(|(field, boost)| {
                self.build_phrase_field_query(field, phrase, 0)
                    .map(|query| {
                        (
                            Occur::Should,
                            Box::new(BoostQuery::new(query, boost)) as Box<dyn Query>,
                        )
                    })
            })
            .collect::<Vec<_>>();
        Box::new(BooleanQuery::new(subqueries))
    }

    fn build_field_query(&self, field: &QueryField, value: &str) -> Box<dyn Query> {
        let tantivy_field = match field {
            QueryField::From => self.from_email,
            QueryField::To => self.to_email,
            QueryField::Cc => self.cc_email,
            QueryField::Bcc => self.bcc_email,
            QueryField::Subject => self.subject,
            QueryField::Body => self.body_text,
            QueryField::Filename => self.attachment_filenames,
            QueryField::List => self.list_id,
            QueryField::DeliveredTo => self.delivered_to,
            QueryField::Rfc822MsgId => self.message_id_header,
            // Forward-compat: unknown QueryField variants degrade to a
            // full-text search over the subject field.
            _ => self.subject,
        };

        match field {
            QueryField::Subject | QueryField::Body | QueryField::Filename | QueryField::List => {
                self.build_text_field_query(tantivy_field, value)
            }
            QueryField::From
            | QueryField::To
            | QueryField::Cc
            | QueryField::Bcc
            | QueryField::DeliveredTo => {
                let term = Term::from_field_text(tantivy_field, &value.to_ascii_lowercase());
                Box::new(TermQuery::new(term, IndexRecordOption::WithFreqs))
            }
            QueryField::Rfc822MsgId => {
                let term = Term::from_field_text(tantivy_field, &normalize_message_id(value));
                Box::new(TermQuery::new(term, IndexRecordOption::WithFreqs))
            }
            _ => self.build_text_field_query(tantivy_field, value),
        }
    }

    fn build_filter_query(&self, filter: &FilterKind) -> Box<dyn Query> {
        match filter {
            FilterKind::Read => {
                let term = Term::from_field_bool(self.is_read, true);
                Box::new(TermQuery::new(term, IndexRecordOption::Basic))
            }
            FilterKind::Unread => {
                let term = Term::from_field_bool(self.is_read, false);
                Box::new(TermQuery::new(term, IndexRecordOption::Basic))
            }
            FilterKind::Starred => {
                let term = Term::from_field_bool(self.is_starred, true);
                Box::new(TermQuery::new(term, IndexRecordOption::Basic))
            }
            FilterKind::Draft => {
                let term = Term::from_field_bool(self.is_draft, true);
                Box::new(TermQuery::new(term, IndexRecordOption::Basic))
            }
            FilterKind::Sent => {
                let term = Term::from_field_bool(self.is_sent, true);
                Box::new(TermQuery::new(term, IndexRecordOption::Basic))
            }
            FilterKind::Trash => {
                let term = Term::from_field_bool(self.is_trash, true);
                Box::new(TermQuery::new(term, IndexRecordOption::Basic))
            }
            FilterKind::Spam => {
                let term = Term::from_field_bool(self.is_spam, true);
                Box::new(TermQuery::new(term, IndexRecordOption::Basic))
            }
            FilterKind::Answered => {
                let term = Term::from_field_bool(self.is_answered, true);
                Box::new(TermQuery::new(term, IndexRecordOption::Basic))
            }
            FilterKind::Custom(name) if name == FILTER_REPLY_LATER => {
                let term = Term::from_field_bool(self.is_reply_later, true);
                Box::new(TermQuery::new(term, IndexRecordOption::Basic))
            }
            FilterKind::Custom(name) if name.starts_with('$') => {
                let term = Term::from_field_text(self.keywords, name);
                Box::new(TermQuery::new(term, IndexRecordOption::Basic))
            }
            FilterKind::Inbox => self.build_label_query("INBOX"),
            FilterKind::Anywhere => Box::new(AllQuery),
            FilterKind::Archived => Box::new(BooleanQuery::new(vec![
                (Occur::Should, self.build_label_query("ARCHIVE")),
                (
                    Occur::Should,
                    Box::new(BooleanQuery::new(vec![
                        (Occur::MustNot, self.build_label_query("INBOX")),
                        (Occur::MustNot, self.build_filter_query(&FilterKind::Sent)),
                        (Occur::MustNot, self.build_filter_query(&FilterKind::Draft)),
                        (Occur::MustNot, self.build_filter_query(&FilterKind::Trash)),
                        (Occur::MustNot, self.build_filter_query(&FilterKind::Spam)),
                        (Occur::Should, Box::new(AllQuery)),
                    ])),
                ),
            ])),
            FilterKind::HasAttachment => {
                let term = Term::from_field_bool(self.has_attachments, true);
                Box::new(TermQuery::new(term, IndexRecordOption::Basic))
            }
            FilterKind::HasCalendar => {
                let term = Term::from_field_bool(self.has_calendar, true);
                Box::new(TermQuery::new(term, IndexRecordOption::Basic))
            }
            FilterKind::HasUserLabels => {
                let term = Term::from_field_bool(self.has_user_labels, true);
                Box::new(TermQuery::new(term, IndexRecordOption::Basic))
            }
            FilterKind::NoUserLabels => {
                let term = Term::from_field_bool(self.has_user_labels, false);
                Box::new(TermQuery::new(term, IndexRecordOption::Basic))
            }
            FilterKind::HasDrive => self.build_content_hint_any(&[
                "drive.google.com",
                "docs.google.com",
                "application/vnd.google-apps",
            ]),
            FilterKind::HasDocument => self.build_content_hint_any(&[
                "docs.google.com document",
                "application/vnd.google-apps.document",
                "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            ]),
            FilterKind::HasSpreadsheet => self.build_content_hint_any(&[
                "docs.google.com spreadsheets",
                "application/vnd.google-apps.spreadsheet",
                "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            ]),
            FilterKind::HasPresentation => self.build_content_hint_any(&[
                "docs.google.com presentation",
                "application/vnd.google-apps.presentation",
                "application/vnd.openxmlformats-officedocument.presentationml.presentation",
            ]),
            FilterKind::HasYoutube => self.build_content_hint_any(&["youtube.com", "youtu.be"]),
            FilterKind::HasInlineImage => self.build_content_hint_any(&["content-id", "image"]),
            FilterKind::HasLink => {
                let term = Term::from_field_bool(self.has_link, true);
                Box::new(TermQuery::new(term, IndexRecordOption::Basic))
            }
            FilterKind::HasLinkHeavy => {
                let term = Term::from_field_u64(self.link_density, 2);
                Box::new(TermQuery::new(term, IndexRecordOption::Basic))
            }
            FilterKind::NoLinks => {
                let term = Term::from_field_bool(self.has_link, false);
                Box::new(TermQuery::new(term, IndexRecordOption::Basic))
            }
            FilterKind::Custom(name) if is_owed_reply_filter(name) => {
                let ids = self
                    .owed_threads
                    .into_iter()
                    .flatten()
                    .map(ThreadId::as_str);
                Box::new(IdSetQuery::new(self.thread_id, ids))
            }

            FilterKind::Custom(_) => Box::new(AllQuery),

            // Forward-compat: mail-query may add variants in patch
            // releases. Treat unknowns as no-op (match everything) so
            // mxr never panics; the daemon's tests would flag any new
            // variant that needs real handling.
            _ => Box::new(AllQuery),
        }
    }

    fn build_label_query(&self, label: &str) -> Box<dyn Query> {
        let term = Term::from_field_text(self.labels, &label.to_lowercase());
        Box::new(TermQuery::new(term, IndexRecordOption::Basic))
    }

    fn build_date_query(&self, bound: &DateBound, date_val: &DateValue) -> Box<dyn Query> {
        let resolved = resolve_date(date_val);
        let start = self.date_to_tantivy(resolved);
        // tantivy 0.23+ builds range queries from Terms; the *_for_search
        // variant truncates to the precision the index actually stores so
        // boundary timestamps compare consistently.
        let date_term = |dt| Term::from_field_date_for_search(self.date, dt);

        match bound {
            DateBound::After => Box::new(RangeQuery::new(
                Bound::Included(date_term(start)),
                Bound::Unbounded,
            )),
            DateBound::Before => Box::new(RangeQuery::new(
                Bound::Unbounded,
                Bound::Excluded(date_term(start)),
            )),
            DateBound::Exact => {
                let end_date = resolved.succ_opt().unwrap_or(resolved);
                let end = self.date_to_tantivy(end_date);
                Box::new(RangeQuery::new(
                    Bound::Included(date_term(start)),
                    Bound::Excluded(date_term(end)),
                ))
            }
            _ => Box::new(AllQuery),
        }
    }

    fn build_size_query(&self, op: &SizeOp, bytes: u64) -> Box<dyn Query> {
        let size_term = |val| Term::from_field_u64(self.size_bytes, val);
        match op {
            SizeOp::LessThan => Box::new(RangeQuery::new(
                Bound::Unbounded,
                Bound::Excluded(size_term(bytes)),
            )),
            SizeOp::LessThanOrEqual => Box::new(RangeQuery::new(
                Bound::Unbounded,
                Bound::Included(size_term(bytes)),
            )),
            SizeOp::Equal => Box::new(RangeQuery::new(
                Bound::Included(size_term(bytes)),
                Bound::Included(size_term(bytes)),
            )),
            SizeOp::GreaterThan => Box::new(RangeQuery::new(
                Bound::Excluded(size_term(bytes)),
                Bound::Unbounded,
            )),
            SizeOp::GreaterThanOrEqual => Box::new(RangeQuery::new(
                Bound::Included(size_term(bytes)),
                Bound::Unbounded,
            )),
            _ => Box::new(AllQuery),
        }
    }

    fn build_text_field_query(&self, field: Field, value: &str) -> Box<dyn Query> {
        let terms: Vec<Term> = tokenize_text_value(value)
            .into_iter()
            .map(|word| Term::from_field_text(field, &word))
            .collect();

        if terms.len() <= 1 {
            let term = terms
                .into_iter()
                .next()
                .unwrap_or_else(|| Term::from_field_text(field, &value.to_lowercase()));
            return Box::new(TermQuery::new(term, IndexRecordOption::WithFreqs));
        }

        Box::new(PhraseQuery::new(terms))
    }

    fn build_phrase_field_query(
        &self,
        field: Field,
        value: &str,
        slop: u32,
    ) -> Option<Box<dyn Query>> {
        let terms: Vec<Term> = tokenize_text_value(value)
            .into_iter()
            .map(|word| Term::from_field_text(field, &word))
            .collect();

        if terms.is_empty() {
            return None;
        }
        if terms.len() == 1 {
            return Some(Box::new(TermQuery::new(
                terms.into_iter().next().expect("checked non-empty terms"),
                IndexRecordOption::WithFreqs,
            )));
        }

        let mut phrase_q = PhraseQuery::new(terms);
        if slop > 0 {
            phrase_q.set_slop(slop);
        }
        Some(Box::new(phrase_q))
    }

    fn build_near_query(&self, left: &str, right: &str, distance: u32) -> Box<dyn Query> {
        let value = format!("{left} {right}");
        let fields_boosts: Vec<(Field, f32)> = vec![
            (self.subject, 3.0),
            (self.from_name, 2.0),
            (self.snippet, 1.0),
            (self.body_text, 0.5),
            (self.attachment_filenames, 0.75),
        ];
        let subqueries = fields_boosts
            .into_iter()
            .filter_map(|(field, boost)| {
                self.build_phrase_field_query(field, &value, distance)
                    .map(|query| {
                        (
                            Occur::Should,
                            Box::new(BoostQuery::new(query, boost)) as Box<dyn Query>,
                        )
                    })
            })
            .collect::<Vec<_>>();
        Box::new(BooleanQuery::new(subqueries))
    }

    fn build_content_hint_any(&self, values: &[&str]) -> Box<dyn Query> {
        let subqueries = values
            .iter()
            .map(|value| {
                (
                    Occur::Should,
                    self.build_text_field_query(self.content_hints, value),
                )
            })
            .collect::<Vec<_>>();
        Box::new(BooleanQuery::new(subqueries))
    }

    fn build_text_token_query(
        &self,
        fields_boosts: &[(Field, f32)],
        token: &str,
    ) -> Box<dyn Query> {
        let subqueries = fields_boosts
            .iter()
            .map(|(field, boost)| {
                let term = Term::from_field_text(*field, token);
                let tq = TermQuery::new(term, IndexRecordOption::WithFreqs);
                let boosted: Box<dyn Query> = Box::new(BoostQuery::new(Box::new(tq), *boost));
                (Occur::Should, boosted)
            })
            .collect();
        Box::new(BooleanQuery::new(subqueries))
    }

    fn date_to_tantivy(&self, date: NaiveDate) -> tantivy::DateTime {
        let dt = date
            .and_hms_opt(0, 0, 0)
            .expect("midnight should always be a valid time");
        let ts = dt.and_utc().timestamp();
        tantivy::DateTime::from_timestamp_secs(ts)
    }
}

fn resolve_date(date_val: &DateValue) -> NaiveDate {
    let today = Local::now().date_naive();
    match date_val {
        DateValue::Specific(d) => *d,
        DateValue::Today => today,
        DateValue::Yesterday => today.pred_opt().unwrap_or(today),
        DateValue::ThisWeek => {
            let weekday = today.weekday().num_days_from_monday();
            today - chrono::Duration::days(weekday as i64)
        }
        DateValue::ThisMonth => {
            NaiveDate::from_ymd_opt(today.year(), today.month(), 1).unwrap_or(today)
        }
        DateValue::Relative { amount, unit } => {
            let days = match unit {
                RelativeUnit::Day => i64::from(*amount),
                RelativeUnit::Week => i64::from(*amount) * 7,
                RelativeUnit::Month => i64::from(*amount) * 30,
                RelativeUnit::Year => i64::from(*amount) * 365,
                _ => i64::from(*amount),
            };
            today - chrono::Duration::days(days)
        }
        // Forward-compat: degrade unknown DateValue variants to today.
        _ => today,
    }
}

/// Prose tokenized like bare `Text` terms, deduplicated, and capped at
/// [`MAX_PROSE_WORDS`] so a long paragraph stays a bounded query.
fn prose_words(text: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    for token in tokenize_text_value(text) {
        if words.len() == MAX_PROSE_WORDS {
            break;
        }
        if !words.contains(&token) {
            words.push(token);
        }
    }
    words
}

/// Splits text into the lowercase words the index stores and searches, so
/// other readers of the same mail (the SQLite fallback) cut words identically.
pub fn tokenize_text_value(value: &str) -> Vec<String> {
    value
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|part| !part.is_empty())
        .map(str::to_lowercase)
        .collect()
}

fn normalize_message_id(value: &str) -> String {
    mxr_core::text::normalize_message_id_header(value)
}

/// A parsed query plus the schema needed to compile it, so callers
/// don't repeat the `parse_query` + `MxrSchema::build` + `QueryBuilder`
/// dance at every search site. Holds the schema so it isn't rebuilt per
/// call in a paging loop — Tantivy queries are consumed by `search_ast`,
/// so each page needs a fresh `build()`.
pub struct CompiledQuery {
    schema: MxrSchema,
    ast: QueryNode,
}

impl CompiledQuery {
    pub fn parse(query: &str) -> Result<Self, ParseError> {
        Ok(Self {
            schema: MxrSchema::build(),
            ast: parse_query(query)?,
        })
    }

    pub fn build(&self) -> Box<dyn Query> {
        QueryBuilder::new(&self.schema).build(&self.ast)
    }
}

/// Parse and compile a query string into a Tantivy query in one call.
/// For a paging loop, use [`CompiledQuery::parse`] once and `build()`
/// per page instead so the schema isn't rebuilt each iteration.
pub fn build_query(query: &str) -> Result<Box<dyn Query>, ParseError> {
    Ok(CompiledQuery::parse(query)?.build())
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "tests unwrap fixture setup for direct failures"
    )]

    use super::*;
    use crate::index::SearchIndex;
    use crate::parse_query;
    use crate::test_fixtures::TestEnvelopeBuilder;
    use mxr_core::types::*;

    fn make_test_envelope(
        subject: &str,
        from_email: &str,
        from_name: &str,
        flags: MessageFlags,
        has_attachments: bool,
    ) -> Envelope {
        TestEnvelopeBuilder::new()
            .subject(subject)
            .sender_address(from_name, from_email)
            .recipient_address(None, "recipient@example.com")
            .provider_id(format!("fake-{}", subject.len()))
            .message_id_header(None)
            .flags(flags)
            .has_attachments(has_attachments)
            .snippet(format!("Snippet for {subject}"))
            .size_bytes(1000)
            .build()
    }

    fn build_test_index() -> (SearchIndex, Vec<Envelope>) {
        let mut idx = SearchIndex::in_memory().unwrap();
        let envelopes = vec![
            make_test_envelope(
                "Deployment plan for v2",
                "alice@example.com",
                "Alice",
                MessageFlags::empty(),
                false,
            ),
            make_test_envelope(
                "Invoice #2847",
                "bob@example.com",
                "Bob",
                MessageFlags::READ | MessageFlags::STARRED,
                true,
            ),
            make_test_envelope(
                "Team standup notes",
                "carol@example.com",
                "Carol",
                MessageFlags::READ,
                false,
            ),
            make_test_envelope(
                "crates.io: Successfully published mxr@0.4.6",
                "noreply@crates.io",
                "crates.io",
                MessageFlags::READ,
                false,
            ),
        ];
        for env in &envelopes {
            idx.index_envelope(env).unwrap();
        }
        idx.commit().unwrap();
        (idx, envelopes)
    }

    #[test]
    fn any_words_reads_prose_as_words_not_query_syntax() {
        let (idx, envelopes) = build_test_index();
        let schema = MxrSchema::build();
        let qb = QueryBuilder::new(&schema);

        let query = qb
            .build_any_words("Re: Deployment plan? foo: bar (draft) -minus")
            .unwrap();
        let results = idx.search_ast(query, 10, 0, SortOrder::Relevance).unwrap();
        assert_eq!(results.results[0].message_id, envelopes[0].id.as_str());

        assert!(qb.build_any_words(" :: -- ").is_none());
    }

    fn exact_search_subjects(subjects: &[&str], query_str: &str) -> Vec<String> {
        let mut idx = SearchIndex::in_memory().unwrap();
        let envelopes: Vec<Envelope> = subjects
            .iter()
            .map(|subject| {
                make_test_envelope(
                    subject,
                    "alice@example.com",
                    "Alice",
                    MessageFlags::empty(),
                    false,
                )
            })
            .collect();
        for env in &envelopes {
            idx.index_envelope(env).unwrap();
        }
        idx.commit().unwrap();

        let schema = MxrSchema::build();
        let qb = QueryBuilder::new(&schema);
        let ast = parse_query(query_str).unwrap();
        let results = idx
            .search_ast(qb.build(&ast), 10, 0, SortOrder::Relevance)
            .unwrap();
        results
            .results
            .into_iter()
            .map(|hit| {
                envelopes
                    .iter()
                    .find(|env| env.id.as_str() == hit.message_id)
                    .map(|env| env.subject.clone())
                    .unwrap()
            })
            .collect()
    }

    #[test]
    fn exact_word_matches_the_token_and_not_its_inflections() {
        let subjects = ["Running late", "Run the report", "Runs daily", "Runner up"];
        assert_eq!(
            exact_search_subjects(&subjects, "+running"),
            vec!["Running late".to_string()]
        );
    }

    #[test]
    fn build_text_query_tokenizes_punctuation_heavy_terms() {
        let (idx, envelopes) = build_test_index();
        let schema = MxrSchema::build();
        let qb = QueryBuilder::new(&schema);

        let crates_ast = parse_query("crates.io").unwrap();
        let crates_query = qb.build(&crates_ast);
        let crates_results = idx
            .search_ast(crates_query, 10, 0, SortOrder::Relevance)
            .unwrap();
        assert_eq!(crates_results.results.len(), 1);
        assert_eq!(
            crates_results.results[0].message_id,
            envelopes[3].id.as_str()
        );

        let version_ast = parse_query("mxr@0.4.6").unwrap();
        let version_query = qb.build(&version_ast);
        let version_results = idx
            .search_ast(version_query, 10, 0, SortOrder::Relevance)
            .unwrap();
        assert_eq!(version_results.results.len(), 1);
        assert_eq!(
            version_results.results[0].message_id,
            envelopes[3].id.as_str()
        );
    }

    fn search_message_ids(idx: &SearchIndex, query_str: &str) -> Vec<String> {
        let schema = MxrSchema::build();
        let qb = QueryBuilder::new(&schema);
        let ast = parse_query(query_str).unwrap();
        idx.search_ast(qb.build(&ast), 20, 0, SortOrder::Relevance)
            .unwrap()
            .results
            .into_iter()
            .map(|hit| hit.message_id)
            .collect()
    }

    #[test]
    fn bare_email_address_matches_from_email_without_false_positives() {
        let mut idx = SearchIndex::in_memory().unwrap();
        let billing = make_test_envelope(
            "Monthly statement",
            "billing@vendor.example",
            "Vendor Ops",
            MessageFlags::READ,
            false,
        );
        let plus_sender = make_test_envelope(
            "Plus addressing test",
            "alice.bob+tag@sub.example.com",
            "Alice Tag",
            MessageFlags::READ,
            false,
        );
        let decoy = make_test_envelope(
            "Billing reminder",
            "support@other.org",
            "Support",
            MessageFlags::READ,
            false,
        );
        let unrelated = make_test_envelope(
            "Q4 budget",
            "alice@example.com",
            "Alice",
            MessageFlags::READ,
            false,
        );
        for env in [&billing, &plus_sender, &decoy, &unrelated] {
            idx.index_envelope(env).unwrap();
        }
        idx.commit().unwrap();

        assert_eq!(
            search_message_ids(&idx, "billing@vendor.example"),
            vec![billing.id.as_str()]
        );
        assert_eq!(
            search_message_ids(&idx, "Billing@Vendor.Example"),
            vec![billing.id.as_str()]
        );
        assert_eq!(
            search_message_ids(&idx, "+billing@vendor.example"),
            vec![billing.id.as_str()]
        );
        assert_eq!(
            search_message_ids(&idx, "alice.bob+tag@sub.example.com"),
            vec![plus_sender.id.as_str()]
        );
    }

    #[test]
    fn email_address_mentioned_only_in_body_text_matches() {
        let mut idx = SearchIndex::in_memory().unwrap();
        let mentioned = make_test_envelope(
            "Quarterly handoff",
            "carol@example.com",
            "Carol",
            MessageFlags::READ,
            false,
        );
        let body = MessageBody {
            message_id: mentioned.id.clone(),
            text_plain: Some(
                "Please forward receipts to ap+desk@partner.example for processing.".to_string(),
            ),
            text_html: None,
            attachments: vec![],
            fetched_at: chrono::Utc::now(),
            metadata: MessageMetadata::default(),
        };
        let unrelated = make_test_envelope(
            "Weekly sync",
            "dave@example.com",
            "Dave",
            MessageFlags::READ,
            false,
        );
        idx.index_body(&mentioned, &body).unwrap();
        idx.index_envelope(&unrelated).unwrap();
        idx.commit().unwrap();

        assert_eq!(
            search_message_ids(&idx, "ap+desk@partner.example"),
            vec![mentioned.id.as_str()]
        );
    }

    #[test]
    fn negated_bare_email_address_excludes_matching_sender() {
        let mut idx = SearchIndex::in_memory().unwrap();
        let billing = make_test_envelope(
            "Monthly statement",
            "billing@vendor.example",
            "Vendor Ops",
            MessageFlags::READ,
            false,
        );
        let other = make_test_envelope(
            "Q4 budget",
            "alice@example.com",
            "Alice",
            MessageFlags::READ,
            false,
        );
        idx.index_envelope(&billing).unwrap();
        idx.index_envelope(&other).unwrap();
        idx.commit().unwrap();

        assert_eq!(
            search_message_ids(&idx, "-billing@vendor.example"),
            vec![other.id.as_str()]
        );
    }
}
