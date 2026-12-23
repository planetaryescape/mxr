use mxr_protocol::MAX_CACHED_QUOTE_BYTES;

pub(crate) fn render_reply_quoted_text(body: &mxr_core::types::MessageBody) -> String {
    if let Some(text) = body.text_plain.as_deref() {
        if !text.is_empty() {
            return text.to_string();
        }
    }
    if let Some(html) = body.text_html.as_deref() {
        if !html.is_empty() {
            return mxr_reader::html_to_plain_text(html, "reply quote");
        }
    }
    String::new()
}

const MAX_REPLY_CONTEXT_CACHE: usize = 64;

pub(crate) fn get_or_render_reply_context(
    state: &crate::state::AppState,
    message_id: &mxr_core::MessageId,
    mut body: mxr_core::types::MessageBody,
) -> String {
    if let Some(text) = body.text_plain.take().filter(|text| !text.is_empty()) {
        return text;
    }
    {
        let cache = state.reply_context_cache.lock();
        if let Some(cached) = cache.get(message_id) {
            let cached = cached.clone();
            drop(cache);
            return (*cached).clone();
        }
    }
    let rendered = render_reply_quoted_text(&body);
    if rendered.len() > MAX_CACHED_QUOTE_BYTES {
        return rendered;
    }
    let cached = std::sync::Arc::new(rendered.clone());
    let mut cache = state.reply_context_cache.lock();
    if cache.len() >= MAX_REPLY_CONTEXT_CACHE && !cache.contains_key(message_id) {
        if let Some(evict_key) = cache.keys().next().cloned() {
            cache.remove(&evict_key);
        }
    }
    cache.insert(message_id.clone(), cached);
    rendered
}

#[cfg(test)]
mod reply_quote_tests {
    use super::{get_or_render_reply_context, render_reply_quoted_text, MAX_CACHED_QUOTE_BYTES};

    #[tokio::test]
    async fn reply_quotes_keep_full_text_without_caching_plain_or_large_bodies() {
        let state = crate::state::AppState::in_memory().await.unwrap();
        for (plain, size, cached) in [
            (true, 12, false),
            (false, 12, true),
            (false, MAX_CACHED_QUOTE_BYTES + 1, false),
        ] {
            let id = mxr_core::MessageId::new();
            let text = "a".repeat(size);
            let body = mxr_core::types::MessageBody {
                message_id: id.clone(),
                text_plain: plain.then(|| text.clone()),
                text_html: Some(format!("<p>{text}</p>")),
                attachments: vec![],
                fetched_at: chrono::Utc::now(),
                metadata: Default::default(),
            };
            for _ in 0..2 {
                let quote = get_or_render_reply_context(&state, &id, body.clone());
                assert_eq!(quote.split_whitespace().collect::<String>(), text);
                assert_eq!(state.reply_context_cache.lock().contains_key(&id), cached);
            }
        }
    }

    #[test]
    fn reply_quote_of_a_malformed_table_span_keeps_its_text() {
        let body = mxr_core::types::MessageBody {
            message_id: mxr_core::MessageId::new(),
            text_plain: None,
            text_html: Some(
                r#"<table><tr><td colspan="18446744073709551615">A</td><td>B</td></tr></table>"#
                    .into(),
            ),
            attachments: vec![],
            fetched_at: chrono::Utc::now(),
            metadata: Default::default(),
        };
        let quoted = render_reply_quoted_text(&body);
        assert!(
            quoted.contains('A') && quoted.contains('B'),
            "got {quoted:?}"
        );
    }
}
