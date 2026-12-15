mod boilerplate;
mod html;
mod html_limits;
mod html_quote;
mod new_text;
mod pipeline;
mod quotes;
mod searchable;
mod signatures;
mod tracking;

pub use html::{
    catch_html2text_panic, guard_html2text, html_to_plain_text, in_guarded_render, strip_html_tags,
    MAX_TABLE_SPAN,
};
pub use html_limits::{bounded_html, clamp_table_spans, within_budget, MAX_HTML_BYTES, MAX_SPAN};
pub use html_quote::{split_html_quote, split_html_quote_keeping_signature, HtmlParts};
pub use new_text::{
    authored_text, new_text, plain_text, EarlierMessage, NewText, Trimmed, ONLY_QUOTED_TEXT,
};
pub use pipeline::{clean, ReaderConfig, ReaderOutput};
pub use quotes::QuotedBlock;
pub use searchable::{body_match_parts, searchable_text, SearchableText};

/// Every parse this crate runs in the HTML helper process. The `mxr` binary
/// registers them in its helper mode.
pub fn html_jobs() -> Vec<&'static dyn mxr_html_worker::AnyJob> {
    vec![&html::RENDER, &html_quote::SPLIT]
}

pub(crate) const REGEX_DFA_SIZE_LIMIT: usize = 16 * 1024;

pub(crate) fn bounded_regex(pattern: &str) -> regex::Regex {
    regex::RegexBuilder::new(pattern)
        .dfa_size_limit(REGEX_DFA_SIZE_LIMIT)
        .build()
        .expect("static regex pattern must compile")
}
