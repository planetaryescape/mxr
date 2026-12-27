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

pub struct RenderedMessage {
    pub plain: String,
    pub html: String,
}

pub fn render_markdown(markdown: &str) -> RenderedMessage {
    let mut options = Options::default();
    options.extension.strikethrough = true;
    options.extension.table = true;
    options.extension.autolink = true;
    options.extension.tasklist = true;
    options.render.r#unsafe = false;

    let arena = Arena::new();
    let document = parse_document(&arena, markdown, &options);
    let html_content = format_typed(&arena, document, &options);
    let html = HTML_TEMPLATE.replace("{content}", &html_content);

    let code: Vec<Sourcepos> = document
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
