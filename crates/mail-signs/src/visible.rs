const SKIPPED: &[&str] = &["style", "script", "title", "noscript", "template"];

const BLOCKS: &[&str] = &[
    "p",
    "div",
    "br",
    "tr",
    "td",
    "th",
    "table",
    "li",
    "ul",
    "ol",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "blockquote",
    "hr",
    "section",
    "article",
    "header",
    "footer",
    "center",
    "pre",
    "body",
];

fn tag_name(tag: &str) -> String {
    tag.trim_start_matches('/')
        .chars()
        .take_while(char::is_ascii_alphanumeric)
        .take(12)
        .collect::<String>()
        .to_ascii_lowercase()
}

fn find_ignoring_case(haystack: &str, needle: &str) -> Option<usize> {
    haystack
        .as_bytes()
        .windows(needle.len())
        .position(|window| window.eq_ignore_ascii_case(needle.as_bytes()))
}

fn entity(text: &str) -> Option<(char, usize)> {
    let end = text.bytes().take(12).position(|byte| byte == b';')?;
    let name = text.get(1..end)?;
    let decoded = match name {
        "nbsp" | "ensp" | "emsp" | "thinsp" => ' ',
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" | "rsquo" | "lsquo" => '\'',
        "ldquo" | "rdquo" => '"',
        "ndash" | "mdash" => '-',
        "pound" => '£',
        "euro" => '€',
        "auml" => 'ä',
        "ouml" => 'ö',
        "uuml" => 'ü',
        "szlig" => 'ß',
        "eacute" => 'é',
        "egrave" => 'è',
        "agrave" => 'à',
        "ccedil" => 'ç',
        "ntilde" => 'ñ',
        "oacute" => 'ó',
        "iacute" => 'í',
        "aacute" => 'á',
        "atilde" => 'ã',
        "zwnj" | "zwj" | "shy" => '\u{200b}',
        _ => {
            let digits = name.strip_prefix('#')?;
            let code = match digits.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => digits.parse().ok()?,
            };
            char::from_u32(code)?
        }
    };
    Some((decoded, end + 1))
}

const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track",
    "wbr",
];

const RESIZED_INSIDE: &[&str] = &["div", "td", "th", "tr", "table", "center", "body"];

fn is_zero(value: &str) -> bool {
    let end = value
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(value.len());
    value[..end].parse::<f32>() == Ok(0.0)
}

fn attributes(tag: &str) -> Vec<(String, String)> {
    let mut rest = tag.trim_start_matches(|c: char| !c.is_whitespace());
    let mut found = Vec::new();
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
        if rest.is_empty() {
            return found;
        }
        let end = rest
            .char_indices()
            .skip(1)
            .find(|(_, c)| c.is_whitespace() || matches!(c, '=' | '/'))
            .map_or(rest.len(), |(at, _)| at);
        let name = rest[..end].to_ascii_lowercase();
        rest = rest[end..].trim_start();
        let Some(given) = rest.strip_prefix('=') else {
            found.push((name, String::new()));
            continue;
        };
        let given = given.trim_start();
        let quote = given.chars().next().filter(|c| matches!(c, '"' | '\''));
        let given = quote.map_or(given, |_| &given[1..]);
        let end = given
            .find(|c: char| quote.map_or_else(|| c.is_whitespace(), |quote| c == quote))
            .unwrap_or(given.len());
        found.push((name, given[..end].to_ascii_lowercase()));
        rest = given
            .get(end + usize::from(quote.is_some())..)
            .unwrap_or("");
    }
}

fn hidden(name: &str, tag: &str) -> bool {
    let attributes = attributes(tag);
    if attributes.iter().any(|(name, _)| name == "hidden") {
        return true;
    }
    let Some((_, style)) = attributes.iter().find(|(name, _)| name == "style") else {
        return false;
    };
    let style: String = style.chars().filter(|c| !c.is_whitespace()).collect();
    let declares = |property: &str, test: &dyn Fn(&str) -> bool| {
        style
            .split(';')
            .filter_map(|declaration| declaration.split_once(':'))
            .any(|(name, value)| name == property && test(value))
    };
    declares("display", &|value| value.starts_with("none"))
        || declares("visibility", &|value| value.starts_with("hidden"))
        || declares("opacity", &is_zero)
        || declares("max-height", &is_zero)
        || (declares("overflow", &|value| value.starts_with("hidden"))
            && declares("height", &is_zero))
        || (declares("font-size", &is_zero) && !RESIZED_INSIDE.contains(&name))
}

fn after_element<'a>(html: &'a str, name: &str) -> &'a str {
    let mut rest = html;
    let mut depth = 1usize;
    while let Some(start) = rest.find('<') {
        let tag = &rest[start + 1..];
        let Some(end) = tag.find('>') else {
            return "";
        };
        if tag_name(&tag[..end]) == name {
            if tag.starts_with('/') {
                depth -= 1;
            } else if !tag[..end].ends_with('/') {
                depth += 1;
            }
        }
        rest = &tag[end + 1..];
        if depth == 0 {
            return rest;
        }
    }
    ""
}

/// The text that a reader of `html` sees, up to about `limit` bytes. Styles,
/// scripts and hidden elements are left out.
pub fn page_text(html: &str, limit: usize) -> String {
    let mut out = String::with_capacity(limit.min(html.len()));
    let mut rest = html;
    while !rest.is_empty() && out.len() < limit {
        if rest.starts_with('<') {
            if let Some(comment) = rest.strip_prefix("<!--") {
                rest = comment.find("-->").map_or("", |end| &comment[end + 3..]);
                continue;
            }
            let Some(end) = rest.find('>') else {
                break;
            };
            let name = tag_name(&rest[1..end]);
            let closing = rest[1..].starts_with('/');
            let concealed =
                !closing && !VOID.contains(&name.as_str()) && hidden(&name, &rest[1..end]);
            rest = &rest[end + 1..];
            if concealed {
                rest = after_element(rest, &name);
                continue;
            }
            if !closing && SKIPPED.contains(&name.as_str()) {
                rest = find_ignoring_case(rest, &format!("</{name}"))
                    .and_then(|start| rest[start..].find('>').map(|end| &rest[start + end + 1..]))
                    .unwrap_or("");
            } else if BLOCKS.contains(&name.as_str()) && !out.is_empty() && !out.ends_with('\n') {
                out.truncate(out.trim_end_matches(' ').len());
                out.push('\n');
            }
            continue;
        }
        let Some(first) = rest.chars().next() else {
            break;
        };
        let (c, width) = if first == '&' {
            entity(rest).unwrap_or(('&', 1))
        } else {
            (first, first.len_utf8())
        };
        rest = &rest[width..];
        if matches!(
            c,
            '\u{200b}'..='\u{200f}' | '\u{34f}' | '\u{feff}' | '\u{ad}'
        ) {
            continue;
        }
        if c.is_whitespace() {
            if !out.is_empty() && !out.ends_with([' ', '\n']) {
                out.push(' ');
            }
        } else {
            out.push(c);
        }
    }
    out.truncate(out.trim_end().len());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_keeps_its_lines_and_drops_styles_comments_and_padding() {
        let html = "<html><head><title>T</title><style>.a{color:red}</style></head><body>\
            <!-- hidden --><p>Hi&nbsp;Alex,</p>\n<div>Your  order&#160;<b>shipped</b> &amp; left.</div>\
            <SCRIPT>bad()</SCRIPT>&zwnj;&#8204;<br>Maya</body></html>";
        assert_eq!(
            page_text(html, 8192),
            "Hi Alex,\nYour order shipped & left.\nMaya"
        );
    }

    #[test]
    fn text_the_reader_cannot_see_is_left_out() {
        assert_eq!(
            page_text(
                "<div style=\"DISPLAY: none\">a <div>friend</div> wrote<br></div><p>Sale</p>\
                 <span style='font-size:0px'>x</span><img style=\"display:none\">now",
                100
            ),
            "Sale\nnow"
        );
        for concealed in [
            "<p hidden>a friend</p>Sale",
            "<p hidden=\"\">a friend</p>Sale",
            "<p hidden='hidden'>a friend</p>Sale",
            "<div style=\"height:0;overflow:hidden\">a friend</div>Sale",
            "<div class=preview style=display:none;font-size:1px>a friend</div>Sale",
            "<p class = \"a\" hidden>a friend</p>Sale",
            "<div style=\"overflow: hidden; height: 0px\">a friend</div>Sale",
        ] {
            assert_eq!(page_text(concealed, 100), "Sale", "{concealed}");
        }
        for shown in [
            "<p style=\"font-size:14px\">kept</p>",
            "<p style=\"font-size:0.9em;opacity:0.8\">kept</p>",
            "<td style=\"font-size:0px;padding:10px\"><div style=\"font-size:13px\">kept</div></td>",
            "<a style=\"mso-hide:all\">kept</a>",
            "<p class=\"hidden-xs\">kept</p>",
            "<p style=\"line-height:0;overflow:hidden\">kept</p>",
            "<p style=\"height:0\">kept</p>",
            "<p style=\"border: hidden !important\">kept</p>",
            "<p alt=\"a hidden place\">kept</p>",
        ] {
            assert_eq!(page_text(shown, 100), "kept", "{shown}");
        }
    }

    #[test]
    fn a_second_page_inside_the_first_is_read() {
        assert_eq!(
            page_text(
                "<html><head><title>T</title></head><body><td><html><head><p>Your code is 1234.</p></body></html>",
                100
            ),
            "Your code is 1234."
        );
    }

    #[test]
    fn broken_pages_end_cleanly_at_the_limit() {
        assert_eq!(page_text("a <b", 100), "a");
        assert_eq!(page_text("<style>never closed", 100), "");
        assert_eq!(page_text("5 &amp 6 &#xZZ; é", 100), "5 &amp 6 &#xZZ; é");
        assert!(page_text(&"é".repeat(1000), 10).len() <= 12);
    }
}
