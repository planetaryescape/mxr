use comrak::{
    format_html,
    nodes::{AstNode, LineColumn, NodeValue, Sourcepos},
    parse_document, Arena, Options,
};
use mxr_core::types::{Draft, DraftContent, DraftIntent};

/// The line that opens the forwarded part of a body (`mxr-compose` writes it).
pub const FORWARD_HEADER: &str = "---------- Forwarded message ----------";

const HTML_TEMPLATE: &str = r#"<!DOCTYPE html>
<html>
<head><meta charset="utf-8"></head>
<body style="font-family: -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif; font-size: 14px; line-height: 1.5; color: #333; max-width: 600px;">
{content}
</body>
</html>"#;

const DELIM_SENTINELS: &[char] = &['\u{E000}', '\u{E001}', '\u{E002}', '\u{E003}'];

pub struct RenderedMessage {
    pub plain: String,
    pub html: String,
}

fn markdown_options() -> Options<'static> {
    let mut options = Options::default();
    options.extension.strikethrough = true;
    options.extension.table = true;
    options.extension.autolink = false;
    options.extension.tasklist = true;
    options.render.r#unsafe = false;
    options
}

fn render_html_fragment(markdown: &str) -> String {
    let options = markdown_options();
    let sentinel = DELIM_SENTINELS
        .iter()
        .copied()
        .find(|ch| !markdown.contains(*ch));
    let prepared = prepare_markdown(markdown, sentinel);
    let arena = Arena::new();
    let document = parse_document(&arena, &prepared, &options);
    if let Some(sentinel) = sentinel {
        strip_sentinel(document, sentinel);
    }
    format_typed(&arena, document, &options)
}

pub fn render_markdown(markdown: &str) -> RenderedMessage {
    let html_content = render_html_fragment(markdown);
    let html = HTML_TEMPLATE.replace("{content}", &html_content);

    let options = markdown_options();
    let arena = Arena::new();
    let original_doc = parse_document(&arena, markdown, &options);
    let code: Vec<Sourcepos> = original_doc
        .descendants()
        .filter(|node| {
            matches!(
                node.data().value,
                NodeValue::Code(_) | NodeValue::CodeBlock(_)
            )
        })
        .map(|node| node.data().sourcepos)
        .collect();

    RenderedMessage {
        plain: with_signs(markdown, &code),
        html,
    }
}

/// The `text/plain` and `text/html` halves of the email that a draft becomes.
/// A supplied HTML document passes through untouched. The note of a forward
/// gets the signs back that Rich text names by number; its original does not
/// change.
pub fn render_draft(draft: &Draft) -> RenderedMessage {
    let (html, text) = match &draft.content {
        DraftContent::Markdown { source } => return render_markdown(source),
        DraftContent::Html { html, text } => (html, text),
    };
    let mut plain = text
        .clone()
        .unwrap_or_else(|| crate::html::generate_text_alternative(html));
    if draft.intent == DraftIntent::Forward {
        if let Some(note) = plain.find(FORWARD_HEADER).filter(|start| *start > 0) {
            plain = render_markdown(&plain[..note]).plain + &plain[note..];
        }
    }
    RenderedMessage {
        plain,
        html: html.clone(),
    }
}

/// Render a note as an HTML fragment.
pub fn render_fragment(markdown: &str) -> String {
    render_html_fragment(markdown)
}

/// Legacy fragment renderer kept only to reopen stored forwards written before
/// `render_fragment` adopted the full Markdown options (D308).
pub fn render_fragment_legacy(markdown: &str) -> String {
    let options = Options::default();
    let arena = Arena::new();
    let document = parse_document(&arena, markdown, &options);
    format_typed(&arena, document, &options)
}

fn format_typed<'a>(
    arena: &'a Arena<'a>,
    document: &'a AstNode<'a>,
    options: &Options<'_>,
) -> String {
    show_typed_html(arena, document);
    let mut html = String::new();
    format_html(document, options, &mut html).expect("writing to a string cannot fail");
    html
}

fn strip_sentinel<'a>(document: &'a AstNode<'a>, sentinel: char) {
    for node in document.descendants() {
        let mut data = node.data_mut();
        if let NodeValue::Text(ref mut text) = data.value {
            if text.contains(sentinel) {
                let cleaned = text.replace(sentinel, "");
                *text = cleaned.into();
            }
        }
    }
}

fn show_typed_html<'a>(arena: &'a Arena<'a>, document: &'a AstNode<'a>) {
    for node in document.descendants().collect::<Vec<_>>() {
        let value = node.data().value.clone();
        match value {
            NodeValue::HtmlInline(typed) => {
                node.data_mut().value = NodeValue::Text(typed.into());
            }
            NodeValue::HtmlBlock(block) => {
                node.data_mut().value = NodeValue::Paragraph;
                for (index, line) in block.literal.trim_end().lines().enumerate() {
                    if index > 0 {
                        node.append(arena.alloc(NodeValue::SoftBreak.into()));
                    }
                    node.append(arena.alloc(NodeValue::Text(line.to_owned().into()).into()));
                }
            }
            _ => {}
        }
    }
}

fn fence_marker(line: &str) -> Option<(char, usize)> {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() && i < 3 && bytes[i] == b' ' {
        i += 1;
    }
    let ch = *bytes.get(i)? as char;
    if ch != '`' && ch != '~' {
        return None;
    }
    let start = i;
    while i < bytes.len() && bytes[i] == ch as u8 {
        i += 1;
    }
    let len = i - start;
    (len >= 3).then_some((ch, len))
}

fn is_closing_fence(line: &str, ch: char, min_len: usize) -> bool {
    let trimmed = line.trim_end_matches(['\r', '\n']);
    let Some((marker, len)) = fence_marker(trimmed) else {
        return false;
    };
    if marker != ch || len < min_len {
        return false;
    }
    let after = trimmed.trim_start_matches(' ');
    after[len..].trim().is_empty()
}

fn prepare_markdown(markdown: &str, sentinel: Option<char>) -> String {
    let mut out = String::with_capacity(markdown.len() + 32);
    let mut active_fence: Option<(char, usize)> = None;
    let mut paragraph = String::new();

    let flush_paragraph = |buf: &mut String, out: &mut String| {
        if buf.is_empty() {
            return;
        }
        let processed = prepare_inline_chunk(buf, sentinel);
        out.push_str(&processed);
        buf.clear();
    };

    for line in markdown.split_inclusive('\n') {
        if let Some((ch, min_len)) = active_fence {
            out.push_str(line);
            if is_closing_fence(line, ch, min_len) {
                active_fence = None;
            }
            continue;
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if let Some((ch, len)) = fence_marker(trimmed) {
            let after_marker = &trimmed.trim_start_matches(' ')[len..];
            if ch == '~' || !after_marker.contains('`') {
                flush_paragraph(&mut paragraph, &mut out);
                active_fence = Some((ch, len));
                out.push_str(line);
                continue;
            }
        }
        if trimmed.trim().is_empty() {
            flush_paragraph(&mut paragraph, &mut out);
            out.push_str(line);
            continue;
        }
        paragraph.push_str(line);
    }
    flush_paragraph(&mut paragraph, &mut out);
    out
}

fn prepare_inline_chunk(chunk: &str, sentinel: Option<char>) -> String {
    let escaped = escape_html_and_linkify(chunk);
    match sentinel {
        Some(s) => guard_punctuation_emphasis(&escaped, s),
        None => escaped,
    }
}

fn escape_html_and_linkify(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len() + 32);
    let mut i = 0;

    while let Some(ch) = input[i..].chars().next() {
        if ch == '\\' {
            if let Some(next) = input[i + 1..].chars().next() {
                out.push(ch);
                out.push(next);
                i += 1 + next.len_utf8();
                continue;
            }
        }

        if ch == '`' {
            let tick_len = bytes[i..].iter().take_while(|&&b| b == b'`').count();
            if let Some(end) = find_closing_ticks(input, i + tick_len, tick_len) {
                out.push_str(&input[i..end]);
                i = end;
                continue;
            }
            out.push_str(&input[i..i + tick_len]);
            i += tick_len;
            continue;
        }

        if ch == '[' {
            if let Some(end) = skip_markdown_link(input, i) {
                out.push_str(&input[i..end]);
                i = end;
                continue;
            }
        }

        if ch == '<' {
            if let Some(end) = match_angle_autolink(input, i) {
                out.push_str(&input[i..end]);
                i = end;
                continue;
            }
            out.push_str("&lt;");
            i += 1;
            continue;
        }

        let prev_char = input[..i].chars().next_back();
        if prev_char.is_none_or(|c| !c.is_alphanumeric()) {
            if let Some((raw_url, href, consumed)) = match_bare_url(input, i) {
                out.push('[');
                out.push_str(&escape_link_label(raw_url));
                out.push_str("](<");
                out.push_str(&href);
                out.push_str(">)");
                i += consumed;
                continue;
            }
            if prev_char.is_none_or(|c| !matches!(c, '/' | ':' | '@')) {
                if let Some((email, consumed)) = match_bare_email(input, i) {
                    out.push('[');
                    out.push_str(&escape_link_label(email));
                    out.push_str("](<mailto:");
                    out.push_str(email);
                    out.push_str(">)");
                    i += consumed;
                    continue;
                }
            }
        }

        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

fn find_closing_ticks(input: &str, start: usize, tick_len: usize) -> Option<usize> {
    let bytes = input.as_bytes();
    let mut j = start;
    while j < bytes.len() {
        if bytes[j] == b'`' {
            let run = bytes[j..].iter().take_while(|&&b| b == b'`').count();
            if run == tick_len {
                return Some(j + run);
            }
            j += run;
        } else {
            j += 1;
        }
    }
    None
}

fn skip_markdown_link(input: &str, start: usize) -> Option<usize> {
    let bytes = input.as_bytes();
    let mut j = start + 1;
    let mut depth = 1usize;
    while j < bytes.len() && depth > 0 {
        match bytes[j] {
            b'\\' => j = (j + 2).min(bytes.len()),
            b'`' => {
                let tick_len = bytes[j..].iter().take_while(|&&b| b == b'`').count();
                j = find_closing_ticks(input, j + tick_len, tick_len).unwrap_or(j + tick_len);
            }
            b'[' => {
                depth += 1;
                j += 1;
            }
            b']' => {
                depth -= 1;
                j += 1;
            }
            b'\n' => return None,
            _ => j += 1,
        }
    }
    if depth != 0 || bytes.get(j) != Some(&b'(') {
        return None;
    }
    j += 1;
    let mut paren_depth = 1usize;
    while j < bytes.len() && paren_depth > 0 {
        match bytes[j] {
            b'\\' => j = (j + 2).min(bytes.len()),
            b'(' => {
                paren_depth += 1;
                j += 1;
            }
            b')' => {
                paren_depth -= 1;
                j += 1;
            }
            b'\n' => return None,
            _ => j += 1,
        }
    }
    (paren_depth == 0).then_some(j)
}

fn match_angle_autolink(input: &str, start: usize) -> Option<usize> {
    let rest = &input[start + 1..];
    let close = rest.find('>')?;
    let inner = &rest[..close];
    if inner.is_empty()
        || inner
            .chars()
            .any(|c| c.is_whitespace() || c == '<' || c == '>')
    {
        return None;
    }
    let lower = inner.to_ascii_lowercase();
    let is_uri = lower.starts_with("https://")
        || lower.starts_with("http://")
        || lower.starts_with("mailto:");
    let is_email = !is_uri && is_valid_email(inner);
    (is_uri || is_email).then_some(start + 1 + close + 1)
}

fn match_bare_url(input: &str, start: usize) -> Option<(&str, String, usize)> {
    let rest = &input[start..];
    let lower_prefix: String = rest
        .chars()
        .take(8)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    let (scheme_len, prepend_http) = if lower_prefix.starts_with("https://") {
        (8, false)
    } else if lower_prefix.starts_with("http://") {
        (7, false)
    } else if lower_prefix.starts_with("www.") {
        (4, true)
    } else {
        return None;
    };

    let mut end = scheme_len;
    while let Some(ch) = rest[end..].chars().next() {
        if ch.is_whitespace() || matches!(ch, '<' | '>' | '"' | '\'' | '`') {
            break;
        }
        if rest[end..].starts_with("**") || rest[end..].starts_with("~~") {
            break;
        }
        if named_sign(&rest[end..]).is_some() {
            break;
        }
        end += ch.len_utf8();
    }

    let mut candidate = &rest[..end];
    while let Some(last) = candidate.chars().next_back() {
        if matches!(
            last,
            '.' | ',' | ':' | ';' | '!' | '?' | '\u{2014}' | '\u{2013}'
        ) {
            candidate = &candidate[..candidate.len() - last.len_utf8()];
            continue;
        }
        if last == ')' && unmatched_closer(candidate, '(', ')') {
            candidate = &candidate[..candidate.len() - 1];
            continue;
        }
        if last == ']' && unmatched_closer(candidate, '[', ']') {
            candidate = &candidate[..candidate.len() - 1];
            continue;
        }
        if last == '}' && unmatched_closer(candidate, '{', '}') {
            candidate = &candidate[..candidate.len() - 1];
            continue;
        }
        break;
    }

    if candidate.len() <= scheme_len {
        return None;
    }
    let after_scheme = &candidate[scheme_len..];
    let host_end = after_scheme
        .find(['/', '?', '#'])
        .unwrap_or(after_scheme.len());
    let host = &after_scheme[..host_end];
    if !host.contains('.') || host.starts_with('.') || host.ends_with('.') {
        return None;
    }
    let href = if prepend_http {
        format!("http://{candidate}")
    } else {
        candidate.to_string()
    };
    Some((candidate, href, candidate.len()))
}

fn unmatched_closer(s: &str, open: char, close: char) -> bool {
    let opens = s.chars().filter(|&c| c == open).count();
    let closes = s.chars().filter(|&c| c == close).count();
    closes > opens
}

fn match_bare_email(input: &str, start: usize) -> Option<(&str, usize)> {
    let rest = &input[start..];
    let first = rest.chars().next()?;
    if !first.is_ascii_alphanumeric() {
        return None;
    }
    let mut end = 0;
    while let Some(ch) = rest[end..].chars().next() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '%' | '+' | '-' | '@') {
            end += 1;
        } else {
            break;
        }
    }
    let mut candidate = &rest[..end];
    while candidate.ends_with(['.', '-', '_']) {
        candidate = &candidate[..candidate.len() - 1];
    }
    if !is_valid_email(candidate) {
        return None;
    }
    Some((candidate, candidate.len()))
}

fn is_valid_email(candidate: &str) -> bool {
    let Some((local, domain)) = candidate.split_once('@') else {
        return false;
    };
    if local.is_empty()
        || domain.is_empty()
        || domain.contains('@')
        || !domain.contains('.')
        || domain.starts_with('.')
        || domain.ends_with('.')
        || domain.contains("..")
    {
        return false;
    }
    let tld = domain.rsplit('.').next().unwrap_or("");
    tld.len() >= 2 && tld.chars().all(|c| c.is_ascii_alphabetic())
}

fn escape_link_label(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    for ch in label.chars() {
        match ch {
            '*' => out.push_str("&#0042;"),
            '_' => out.push_str("&#0095;"),
            '~' => out.push_str("&#0126;"),
            '[' => out.push_str("&#0091;"),
            ']' => out.push_str("&#0093;"),
            '\\' => out.push_str("&#0092;"),
            _ => out.push(ch),
        }
    }
    out
}

fn is_md_punctuation(ch: char) -> bool {
    ch.is_ascii_punctuation() || matches!(ch, '\u{2013}' | '\u{2014}')
}

fn guard_punctuation_emphasis(input: &str, sentinel: char) -> String {
    #[derive(Clone, Copy)]
    struct StarRun {
        start: usize,
        len: usize,
    }

    let bytes = input.as_bytes();
    let mut runs = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i = (i + 2).min(bytes.len()),
            b'`' => {
                let tick_len = bytes[i..].iter().take_while(|&&b| b == b'`').count();
                i = find_closing_ticks(input, i + tick_len, tick_len).unwrap_or(i + tick_len);
            }
            b'[' => {
                if let Some(end) = skip_markdown_link(input, i) {
                    i = end;
                } else {
                    i += 1;
                }
            }
            b'*' => {
                let start = i;
                while i < bytes.len() && bytes[i] == b'*' {
                    i += 1;
                }
                let len = i - start;
                if len == 1 || len == 2 {
                    runs.push(StarRun { start, len });
                }
            }
            _ => {
                if let Some(ch) = input[i..].chars().next() {
                    i += ch.len_utf8();
                } else {
                    break;
                }
            }
        }
    }

    if runs.len() < 2 {
        return input.to_string();
    }

    let mut insertions: Vec<(usize, char)> = Vec::new();
    for target_len in [2usize, 1usize] {
        let matching: Vec<StarRun> = runs
            .iter()
            .copied()
            .filter(|run| run.len == target_len)
            .collect();
        if matching.len() < 2 {
            continue;
        }
        let mut idx = 0;
        while idx + 1 < matching.len() {
            let open = matching[idx];
            let close = matching[idx + 1];
            let open_after = input[open.start + open.len..].chars().next();
            let close_before = input[..close.start].chars().next_back();
            let valid_interior = open_after.is_some_and(|c| !c.is_whitespace())
                && close_before.is_some_and(|c| !c.is_whitespace());
            if !valid_interior {
                idx += 1;
                continue;
            }
            let open_before = input[..open.start].chars().next_back();
            let close_after = input[close.start + close.len..].chars().next();
            if open_before.is_some_and(char::is_alphanumeric)
                && open_after.is_some_and(is_md_punctuation)
            {
                insertions.push((open.start + open.len, sentinel));
            }
            if close_before.is_some_and(is_md_punctuation)
                && close_after.is_some_and(char::is_alphanumeric)
            {
                insertions.push((close.start, sentinel));
            }
            idx += 2;
        }
    }

    if insertions.is_empty() {
        return input.to_string();
    }
    insertions.sort_by_key(|(pos, _)| *pos);
    let mut out = String::with_capacity(input.len() + insertions.len() * sentinel.len_utf8());
    let mut cursor = 0;
    for (pos, ch) in insertions {
        out.push_str(&input[cursor..pos]);
        out.push(ch);
        cursor = pos;
    }
    out.push_str(&input[cursor..]);
    out
}

fn with_signs(markdown: &str, code: &[Sourcepos]) -> String {
    let mut plain = String::with_capacity(markdown.len());
    for (line, mut text) in markdown.split_inclusive('\n').enumerate() {
        let whole = text;
        while let Some(at) = text.find("&#") {
            let place = LineColumn {
                line: line + 1,
                column: whole.len() - text.len() + at + 1,
            };
            plain.push_str(&text[..at]);
            text = &text[at..];
            let in_code = code
                .iter()
                .any(|range| (range.start..=range.end).contains(&place));
            let (shown, length) = match named_sign(text) {
                Some((sign, length)) if !in_code => (sign, length),
                _ => ('&', 1),
            };
            plain.push(shown);
            text = &text[length..];
        }
        plain.push_str(text);
    }
    plain
}

fn named_sign(text: &str) -> Option<(char, usize)> {
    let after = text.strip_prefix("&#")?;
    let (number, rest) = after.split_at_checked(4)?;
    let sign = char::from(number.parse::<u8>().ok()?);
    let is_sign = sign.is_ascii_punctuation() && number.starts_with('0') && rest.starts_with(';');
    is_sign.then_some((sign, number.len() + 3))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_shows_the_signs_that_rich_text_names() {
        let source = concat!(
            "Hé &#0060;First Last>, 4&#0042;5&#0042;3 &#0038;#0042; & C:\\_dir\\*.txt\n\n",
            "> - &#0035; one `a&#0042;b`\n>   &#0095;two&#0095; [x](https://x.test/~a_b) &#8364; &#42;\n\n",
            "```\nkeep &#0042; this\n```\nhttps&#0058;//x.test/&#0060;id> &#0123;",
        );
        let rendered = render_markdown(source);
        assert_eq!(
            rendered.plain,
            concat!(
                "Hé <First Last>, 4*5*3 &#0042; & C:\\_dir\\*.txt\n\n",
                "> - # one `a&#0042;b`\n>   _two_ [x](https://x.test/~a_b) &#8364; &#42;\n\n",
                "```\nkeep &#0042; this\n```\nhttps://x.test/<id> {",
            )
        );
        assert!(rendered
            .html
            .contains("Hé &lt;First Last&gt;, 4*5*3 &amp;#0042; &amp; C:"));
        assert!(rendered.html.contains("https://x.test/&lt;id&gt; {"));
    }

    #[test]
    fn words_between_angle_brackets_arrive_as_typed() {
        for (source, shown) in [
            (
                "Dear <First Last>, **thanks**",
                "<p>Dear &lt;First Last&gt;, <strong>thanks</strong></p>\n",
            ),
            (
                "Use List<String> and <your name>.",
                "<p>Use List&lt;String&gt; and &lt;your name&gt;.</p>\n",
            ),
            (
                "<deadline is friday>\nSee you then\n\nPat",
                "<p>&lt;deadline is friday&gt;\nSee you then</p>\n<p>Pat</p>\n",
            ),
            (
                "<https://x.test>",
                "<p><a href=\"https://x.test\">https://x.test</a></p>\n",
            ),
            (
                "<script>x</script>",
                "<p>&lt;script&gt;x&lt;/script&gt;</p>\n",
            ),
        ] {
            assert_eq!(render_fragment(source), shown);
            let rendered = render_markdown(source);
            assert!(rendered.html.contains(shown), "{}", rendered.html);
            assert_eq!(rendered.plain, source);
        }
    }

    #[test]
    fn paragraph_starting_with_html_block_tag_keeps_markdown_and_decodes_named_signs() {
        let with_address = "<address>\n**123 Main St** and *Suite 4*";
        let html = render_fragment(with_address);
        assert_eq!(
            html,
            "<p>&lt;address&gt;\n<strong>123 Main St</strong> and <em>Suite 4</em></p>\n"
        );

        let wrapped_entity = "<div>4&#0042;5</div>";
        assert_eq!(
            render_fragment(wrapped_entity),
            "<p>&lt;div&gt;4*5&lt;/div&gt;</p>\n"
        );
    }

    #[test]
    fn web_addresses_keep_trailing_underscores_stars_and_surrounding_formatting() {
        assert_eq!(
            render_fragment("See https://x.io/a_b_ now"),
            "<p>See <a href=\"https://x.io/a_b_\">https://x.io/a_b_</a> now</p>\n"
        );
        assert_eq!(
            render_fragment("Files *.js at https://cdn.x.io/v*/app.js"),
            "<p>Files *.js at <a href=\"https://cdn.x.io/v*/app.js\">https://cdn.x.io/v*/app.js</a></p>\n"
        );
        assert_eq!(
            render_fragment("**https://a.b**- and **https://a.b**—ok"),
            "<p><strong><a href=\"https://a.b\">https://a.b</a></strong>- and <strong><a href=\"https://a.b\">https://a.b</a></strong>—ok</p>\n"
        );
        assert_eq!(
            render_fragment("&#0095;5https://a.b/c.x&#0095;&#0093;"),
            "<p>_5https://a.b/c.x_]</p>\n"
        );
    }

    #[test]
    fn bold_and_italic_touching_angle_brackets_or_bang_before_letter_render_cleanly() {
        assert_eq!(
            render_fragment("**Hi!**there"),
            "<p><strong>Hi!</strong>there</p>\n"
        );
        assert_eq!(
            render_fragment("a**<b** and **a>**b"),
            "<p>a<strong>&lt;b</strong> and <strong>a&gt;</strong>b</p>\n"
        );
        assert_eq!(
            render_fragment("<b>**bold**</b> and *italic*<x>"),
            "<p>&lt;b&gt;<strong>bold</strong>&lt;/b&gt; and <em>italic</em>&lt;x&gt;</p>\n"
        );
    }

    #[test]
    fn render_fragment_supports_strikethrough_tables_and_autolinks() {
        let source = "~~old~~ see https://x.test\n\n| A | B |\n| - | - |\n| 1 | 2 |";
        let html = render_fragment(source);
        assert!(html.contains("<del>old</del>"), "{html}");
        assert!(
            html.contains("<a href=\"https://x.test\">https://x.test</a>"),
            "{html}"
        );
        assert!(html.contains("<table>"), "{html}");
    }

    #[test]
    fn a_forward_names_no_signs_in_its_note_and_keeps_its_original() {
        let original = format!("{FORWARD_HEADER}\nFrom: a\n\nkeep 2&#0042;3");
        let mut draft = Draft {
            revision: None,
            id: mxr_core::DraftId::new(),
            account_id: mxr_core::AccountId::new(),
            from: None,
            intent: DraftIntent::Forward,
            reply_headers: None,
            to: vec![],
            cc: vec![],
            bcc: vec![],
            subject: "Fwd: a".into(),
            content: DraftContent::html(
                "<p>a</p>",
                Some(format!("a&#0060;b and 2&#0042;3\n\n{original}")),
            ),
            attachments: vec![],
            managed_attachments: None,
            inline_assets: vec![],
            inline_calendar_reply: None,
            created_at: chrono::DateTime::UNIX_EPOCH,
            updated_at: chrono::DateTime::UNIX_EPOCH,
        };
        let sent = render_draft(&draft);
        assert_eq!(sent.plain, format!("a<b and 2*3\n\n{original}"));
        assert_eq!(sent.html, "<p>a</p>");
        draft.content = DraftContent::html("<p>a</p>", Some(original.clone()));
        assert_eq!(render_draft(&draft).plain, original);
    }

    #[test]
    fn plain_text_keeps_the_signs_that_were_typed() {
        for source in [
            "C:\\_work\\*.txt",
            r"^\d+\.\d+$",
            r"\\server\share",
            r"2 \* 3",
            "&#42; and &#35;1 at https://x.test/?a=1&#38;b=2",
        ] {
            assert_eq!(render_markdown(source).plain, source);
        }
    }
}
