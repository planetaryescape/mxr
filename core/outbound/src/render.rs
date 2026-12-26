use std::collections::HashSet;

use comrak::{format_html, nodes::NodeValue, parse_document, Arena, Options};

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
    options.parse.escaped_char_spans = true;
    options.render.r#unsafe = false;

    let arena = Arena::new();
    let document = parse_document(&arena, markdown, &options);
    let mut html_content = String::new();
    format_html(document, &options, &mut html_content).expect("writing to a string cannot fail");
    let html = HTML_TEMPLATE.replace("{content}", &html_content);

    let backslashes = document
        .descendants()
        .filter(|node| matches!(node.data().value, NodeValue::Escaped))
        .map(|node| node.data().sourcepos.start)
        .map(|start| (start.line, start.column))
        .collect();

    RenderedMessage {
        plain: without_backslashes(markdown, &backslashes),
        html,
    }
}

fn without_backslashes(markdown: &str, places: &HashSet<(usize, usize)>) -> String {
    if places.is_empty() {
        return markdown.to_string();
    }
    let mut plain = String::with_capacity(markdown.len());
    for (line, text) in markdown.split_inclusive('\n').enumerate() {
        plain.extend(text.char_indices().filter_map(|(at, character)| {
            let is_escape = character == '\\' && places.contains(&(line + 1, at + 1));
            (!is_escape).then_some(character)
        }));
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_has_no_backslash_that_only_protects_a_sign() {
        let source = concat!(
            "Hé \\<First Last>, 4\\*5\\*3 & C:\\dir\n\n",
            "> - \\# one `a\\*b`\n>   \\_two\\_ [x\\]y](https://x.test/a\\_b)\n\n",
            "```\nkeep \\* this\n```\n",
        );
        let rendered = render_markdown(source);
        assert_eq!(
            rendered.plain,
            concat!(
                "Hé <First Last>, 4*5*3 & C:\\dir\n\n",
                "> - # one `a\\*b`\n>   _two_ [x]y](https://x.test/a\\_b)\n\n",
                "```\nkeep \\* this\n```\n",
            )
        );
        assert!(rendered.html.contains("Hé &lt;First Last&gt;, 4*5*3"));
    }
}
