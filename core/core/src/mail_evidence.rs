//! Local, provider-neutral observations, not a sender identity or reply obligation.

pub use mail_judge::{
    has_reply_reference, header_values, normalize_list_id, page_read, page_text, Headers, HtmlPage,
};

/// Cached evidence shared by every automatic mail view. Missing content is unknown.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct MailEvidence {
    pub headers: Headers,
    /// Another outbound message establishes local thread correspondence;
    /// this observation is independent of initial import order.
    pub thread_correspondence: bool,
    /// Bounded cached text of the referenced or preceding thread message,
    /// for the shared reader's unmarked-history comparison.
    pub previous_text: Option<String>,
    /// Only the authored plain text is used for conservative attention detection.
    pub text: Option<String>,
    pub page_text: Option<String>,
    pub html_page: Option<HtmlPage>,
    pub files: Vec<String>,
    pub same_domain: bool,
}

impl std::fmt::Debug for MailEvidence {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MailEvidence")
            .field("has_list_id", &self.headers.list_id.is_some())
            .field("unsubscribe", &self.headers.unsubscribe)
            .field("auto_generated", &self.headers.auto_generated)
            .field("bulk", &self.headers.bulk)
            .field("is_reply", &self.headers.is_reply)
            .field("thread_correspondence", &self.thread_correspondence)
            .field("text_cached", &self.text.is_some())
            .field("page_text_cached", &self.page_text.is_some())
            .field("files", &self.files.len())
            .field("same_domain", &self.same_domain)
            .field("previous_text_cached", &self.previous_text.is_some())
            .finish()
    }
}

impl MailEvidence {
    pub fn written_text(&self) -> Option<&str> {
        self.text
            .as_deref()
            .filter(|text| !text.trim().is_empty())
            .or(self.page_text.as_deref())
    }

    pub fn cached(metadata: &crate::MessageMetadata, text: Option<String>) -> Self {
        let mut headers = Headers::parse(metadata.raw_headers.as_deref().unwrap_or_default());
        headers.list_id = headers
            .list_id
            .or_else(|| metadata.list_id.as_deref().and_then(normalize_list_id));
        Self {
            headers,
            text,
            ..Self::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_evidence_never_contains_cached_mail_text() {
        let evidence = MailEvidence {
            text: Some("private current content".into()),
            previous_text: Some("private earlier content".into()),
            files: vec!["private file.pdf".into()],
            ..Default::default()
        };
        let debug = format!("{evidence:?}");
        assert!(!debug.contains("private"), "{debug}");
        assert!(debug.contains("text_cached: true") && debug.contains("files: 1"));
    }

    #[test]
    fn cached_headers_are_folded_case_insensitive_and_bounded_by_header_end() {
        let metadata = crate::MessageMetadata {
            raw_headers: Some("LiSt-Id: Example\r\n\t<Weekly.Example.org>\r\nAuto-Submitted: auto-generated\r\nPrecedence: bulk\r\n\r\nList-Unsubscribe: <https://ignored.example>".into()),
            ..Default::default()
        };
        let evidence = MailEvidence::cached(&metadata, None).headers;
        assert_eq!(evidence.list_id.as_deref(), Some("weekly.example.org"));
        assert!(evidence.auto_generated && evidence.bulk);
        assert!(!evidence.unsubscribe);
        assert_eq!(normalize_list_id("Broken <"), None);
    }
}
