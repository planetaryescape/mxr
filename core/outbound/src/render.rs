use comrak::{
    format_html,
    nodes::{LineColumn, NodeValue, Sourcepos},
    parse_document, Arena, Options,
};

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
    let mut html_content = String::new();
    format_html(document, &options, &mut html_content).expect("writing to a string cannot fail");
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
    let number = &after[..after.bytes().take(4).position(|byte| byte == b';')?];
    let sign = char::from(number.parse::<u8>().ok()?);
    let is_sign = sign.is_ascii_punctuation() && !number.starts_with(['0', '+']);
    is_sign.then_some((sign, number.len() + 3))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_shows_the_signs_that_rich_text_names() {
        let source = concat!(
            "Hé &#60;First Last>, 4&#42;5&#42;3 &#38;#42; & C:\\_dir\\*.txt\n\n",
            "> - &#35; one `a&#42;b`\n>   &#95;two&#95; [x](https://x.test/~a_b) &#8364; &#042;\n\n",
            "```\nkeep &#42; this\n```\n",
        );
        let rendered = render_markdown(source);
        assert_eq!(
            rendered.plain,
            concat!(
                "Hé <First Last>, 4*5*3 &#42; & C:\\_dir\\*.txt\n\n",
                "> - # one `a&#42;b`\n>   _two_ [x](https://x.test/~a_b) &#8364; &#042;\n\n",
                "```\nkeep &#42; this\n```\n",
            )
        );
        assert!(rendered
            .html
            .contains("Hé &lt;First Last&gt;, 4*5*3 &amp;#42; &amp; C:"));
    }

    #[test]
    fn plain_text_keeps_every_backslash_that_was_typed() {
        for source in [
            "C:\\_work\\*.txt",
            r"^\d+\.\d+$",
            r"\\server\share",
            r"2 \* 3",
        ] {
            assert_eq!(render_markdown(source).plain, source);
        }
    }
}
