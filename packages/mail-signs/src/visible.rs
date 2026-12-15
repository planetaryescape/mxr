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

const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track",
    "wbr",
];

const RESIZED_INSIDE: &[&str] = &["div", "td", "th", "tr", "table", "center", "body"];

const UNSUBSCRIBE_HINTS: &[&str] = &[
    "unsubscribe",
    "optout",
    "opt-out",
    "opt_out",
    "manage-preferences",
    "manage_preferences",
    "email-preferences",
    "email_preferences",
    "subscription-preferences",
    "preferences",
    "abmelden",
    "abbestellen",
    "desabonner",
    "desinscrire",
    "darse-de-baja",
    "afmelden",
    "list-manage.com/unsubscribe",
    "mailchi.mp",
];

/// Visible text and structural cues extracted from an HTML email in one pass.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HtmlPage {
    /// The text that a reader sees, up to about the requested byte limit.
    pub text: String,
    /// Number of external `<a href="http...">` links seen in the HTML.
    pub links: usize,
    /// True when an anchor URL points to an unsubscribe or preference page.
    pub has_unsubscribe_link: bool,
    /// True when the HTML contains a concealed element (such as a preheader or hidden block).
    pub has_hidden_text: bool,
    /// Number of layout/presentation tables seen in the HTML.
    pub layout_tables: usize,
    /// Number of 1x1 tracking pixel images seen in the HTML.
    pub tracking_pixels: usize,
}

struct TagBuf {
    bytes: [u8; 12],
    len: usize,
}

impl TagBuf {
    fn as_str(&self) -> &str {
        std::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }
}

fn tag_name(tag: &str) -> TagBuf {
    let trimmed = tag.trim_start_matches('/');
    let mut buf = TagBuf {
        bytes: [0; 12],
        len: 0,
    };
    for byte in trimmed.bytes() {
        if !byte.is_ascii_alphanumeric() || buf.len == 12 {
            break;
        }
        buf.bytes[buf.len] = byte.to_ascii_lowercase();
        buf.len += 1;
    }
    buf
}

fn find_ignoring_case(haystack: &str, needle: &str) -> Option<usize> {
    let needle = needle.as_bytes();
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack
        .as_bytes()
        .windows(needle.len())
        .position(|window| window.eq_ignore_ascii_case(needle))
}

fn contains_ignoring_case(haystack: &str, needle: &str) -> bool {
    find_ignoring_case(haystack, needle).is_some()
}

fn entity(text: &str) -> Option<(char, usize)> {
    let end = text.bytes().take(12).position(|byte| byte == b';')?;
    let raw = text.get(1..end)?;
    if let Some(digits) = raw.strip_prefix('#') {
        let code = match digits.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => digits.parse().ok()?,
        };
        return Some((char::from_u32(code)?, end + 1));
    }
    let decoded = match raw {
        "nbsp" | "ensp" | "emsp" | "thinsp" => ' ',
        "amp" | "AMP" => '&',
        "lt" | "LT" => '<',
        "gt" | "GT" => '>',
        "quot" | "QUOT" => '"',
        "apos" | "rsquo" | "lsquo" => '\'',
        "ldquo" | "rdquo" => '"',
        "ndash" | "mdash" => '-',
        "hellip" => '…',
        "bull" | "middot" => '·',
        "copy" | "COPY" => '©',
        "reg" | "REG" => '®',
        "trade" | "TRADE" => '™',
        "pound" => '£',
        "euro" => '€',
        "yen" => '¥',
        "auml" => 'ä',
        "Auml" => 'Ä',
        "ouml" => 'ö',
        "Ouml" => 'Ö',
        "uuml" => 'ü',
        "Uuml" => 'Ü',
        "szlig" => 'ß',
        "eacute" => 'é',
        "Eacute" => 'É',
        "egrave" => 'è',
        "Egrave" => 'È',
        "ecirc" => 'ê',
        "Ecirc" => 'Ê',
        "agrave" => 'à',
        "Agrave" => 'À',
        "acirc" => 'â',
        "Acirc" => 'Â',
        "ccedil" => 'ç',
        "Ccedil" => 'Ç',
        "ntilde" => 'ñ',
        "Ntilde" => 'Ñ',
        "oacute" => 'ó',
        "Oacute" => 'Ó',
        "ograve" => 'ò',
        "Ograve" => 'Ò',
        "ocirc" => 'ô',
        "Ocirc" => 'Ô',
        "otilde" => 'õ',
        "Otilde" => 'Õ',
        "iacute" => 'í',
        "Iacute" => 'Í',
        "igrave" => 'ì',
        "Igrave" => 'Ì',
        "icirc" => 'î',
        "Icirc" => 'Î',
        "aacute" => 'á',
        "Aacute" => 'Á',
        "atilde" => 'ã',
        "Atilde" => 'Ã',
        "uacute" => 'ú',
        "Uacute" => 'Ú',
        "ugrave" => 'ù',
        "Ugrave" => 'Ù',
        "ucirc" => 'û',
        "Ucirc" => 'Û',
        "zwnj" | "zwj" | "shy" => '\u{200b}',
        _ => return None,
    };
    Some((decoded, end + 1))
}

fn is_zero(value: &str) -> bool {
    let value = value.trim_end_matches("!important");
    let end = value
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(value.len());
    !value[..end].is_empty() && value[..end].parse::<f32>() == Ok(0.0)
}

fn is_large_negative_px(value: &str) -> bool {
    let value = value.trim_end_matches("!important");
    let Some(rest) = value.strip_prefix('-') else {
        return false;
    };
    let end = rest
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(rest.len());
    rest[..end]
        .parse::<f32>()
        .is_ok_and(|number| number >= 500.0)
}

fn is_transparent_color(value: &str) -> bool {
    let value = value.trim_end_matches("!important");
    if value == "transparent" {
        return true;
    }
    let inner = value
        .strip_prefix("rgba(")
        .or_else(|| value.strip_prefix("hsla("))
        .and_then(|rest| rest.strip_suffix(')'));
    inner.is_some_and(|args| {
        args.rsplit(',')
            .next()
            .is_some_and(|alpha| is_zero(alpha.trim()))
    })
}

fn is_clipped_empty(value: &str) -> bool {
    let value = value.trim_end_matches("!important");
    if let Some(inner) = value
        .strip_prefix("rect(")
        .and_then(|rest| rest.strip_suffix(')'))
    {
        let mut count = 0usize;
        let all_zero = inner
            .split([',', ' '])
            .filter(|p| !p.is_empty())
            .all(|part| {
                count += 1;
                is_zero(part)
            });
        return count == 4 && all_zero;
    }
    value == "inset(50%)" || value == "inset(100%)"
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
    if !contains_ignoring_case(tag, "style") && !contains_ignoring_case(tag, "hidden") {
        return false;
    }
    let attributes = attributes(tag);
    if attributes.iter().any(|(name, _)| name == "hidden") {
        return true;
    }
    let Some((_, style)) = attributes.iter().find(|(name, _)| name == "style") else {
        return false;
    };
    let style: String = style.chars().filter(|c| !c.is_whitespace()).collect();
    let effective = |property: &str| -> Option<&str> {
        let mut normal = None;
        let mut important = None;
        for (prop, value) in style.split(';').filter_map(|decl| decl.split_once(':')) {
            if prop != property {
                continue;
            }
            if value.ends_with("!important") {
                important = Some(value);
            } else {
                normal = Some(value);
            }
        }
        important.or(normal)
    };
    let declares =
        |property: &str, test: &dyn Fn(&str) -> bool| effective(property).is_some_and(test);
    let positioned = declares("position", &|value| {
        value.starts_with("absolute") || value.starts_with("fixed")
    });
    let overflow_hidden = declares("overflow", &|value| value.starts_with("hidden"));
    let zero_box = overflow_hidden
        && (declares("height", &is_zero)
            || declares("max-height", &is_zero)
            || declares("width", &is_zero)
            || declares("max-width", &is_zero));
    let offscreen = positioned
        && (declares("left", &is_large_negative_px) || declares("top", &is_large_negative_px));
    declares("display", &|value| value.starts_with("none"))
        || declares("visibility", &|value| value.starts_with("hidden"))
        || declares("opacity", &is_zero)
        || zero_box
        || (declares("font-size", &is_zero) && !RESIZED_INSIDE.contains(&name))
        || declares("color", &is_transparent_color)
        || (positioned && declares("clip", &is_clipped_empty))
        || declares("clip-path", &is_clipped_empty)
        || declares("text-indent", &is_large_negative_px)
        || offscreen
}

fn inspect_structural(name: &str, tag: &str, page: &mut HtmlPage) {
    match name {
        "a" if contains_ignoring_case(tag, "href") => {
            for (attr, value) in attributes(tag) {
                if attr == "href" && (value.starts_with("http://") || value.starts_with("https://"))
                {
                    page.links += 1;
                    if !page.has_unsubscribe_link
                        && UNSUBSCRIBE_HINTS.iter().any(|hint| value.contains(hint))
                    {
                        page.has_unsubscribe_link = true;
                    }
                    break;
                }
            }
        }
        "table" if contains_ignoring_case(tag, "role") => {
            if attributes(tag)
                .iter()
                .any(|(k, v)| k == "role" && matches!(v.as_str(), "presentation" | "none"))
            {
                page.layout_tables += 1;
            }
        }
        "img" if contains_ignoring_case(tag, "width") && contains_ignoring_case(tag, "height") => {
            let attrs = attributes(tag);
            let is_one = |key: &str| {
                attrs
                    .iter()
                    .any(|(k, v)| k == key && matches!(v.trim_end_matches("px"), "0" | "1"))
            };
            if is_one("width") && is_one("height") {
                page.tracking_pixels += 1;
            }
        }
        _ => {}
    }
}

fn after_element<'a>(html: &'a str, name: &str) -> &'a str {
    let mut rest = html;
    let mut depth = 1usize;
    while let Some(start) = rest.find('<') {
        let found = &rest[start..];
        if let Some(comment) = found.strip_prefix("<!--") {
            rest = after_comment(comment);
            continue;
        }
        let tag = &found[1..];
        let Some(end) = tag_end(tag) else {
            return "";
        };
        let inner_buf = tag_name(&tag[..end]);
        let inner = inner_buf.as_str();
        let closing = tag.starts_with('/');
        rest = &tag[end + 1..];
        if inner == name && closing {
            depth -= 1;
        } else if depth == 1 && implicitly_closes(name, inner, closing) {
            return found;
        } else if inner == name && !tag[..end].ends_with('/') {
            depth += 1;
        } else if !closing && SKIPPED.contains(&inner) {
            rest = after_raw(rest, inner);
        }
        if depth == 0 {
            return rest;
        }
    }
    ""
}

fn after_comment(comment: &str) -> &str {
    comment.find("-->").map_or("", |end| &comment[end + 3..])
}

fn implicitly_closes(open: &str, seen: &str, closing: bool) -> bool {
    match open {
        "p" => seen != "br" && BLOCKS.contains(&seen),
        "li" => (!closing && seen == "li") || (closing && matches!(seen, "ul" | "ol" | "menu")),
        "dt" | "dd" => (!closing && matches!(seen, "dt" | "dd")) || (closing && seen == "dl"),
        "td" | "th" => {
            (!closing && matches!(seen, "td" | "th" | "tr"))
                || (closing && matches!(seen, "tr" | "tbody" | "thead" | "tfoot" | "table"))
        }
        "tr" => {
            (!closing && seen == "tr")
                || (closing && matches!(seen, "tbody" | "thead" | "tfoot" | "table"))
        }
        _ => false,
    }
}

fn after_raw<'a>(html: &'a str, name: &str) -> &'a str {
    let mut needle = [0u8; 16];
    needle[0] = b'<';
    needle[1] = b'/';
    let len = name.len().min(14);
    needle[2..2 + len].copy_from_slice(&name.as_bytes()[..len]);
    let needle = std::str::from_utf8(&needle[..2 + len]).unwrap_or("");
    find_ignoring_case(html, needle)
        .and_then(|start| html[start..].find('>').map(|end| &html[start + end + 1..]))
        .unwrap_or("")
}

fn tag_end(tag: &str) -> Option<usize> {
    let mut quote = None;
    let mut last = b' ';
    for (at, byte) in tag.bytes().enumerate() {
        match quote {
            Some(open) if byte == open => quote = None,
            Some(_) => {}
            None if byte == b'>' => return Some(at),
            None if matches!(byte, b'"' | b'\'') && last == b'=' => quote = Some(byte),
            None => {}
        }
        if !byte.is_ascii_whitespace() {
            last = byte;
        }
    }
    tag.find('>')
}

fn is_invisible_char(c: char) -> bool {
    matches!(
        c,
        '\u{00ad}'
            | '\u{034f}'
            | '\u{061c}'
            | '\u{115f}'
            | '\u{1160}'
            | '\u{180e}'
            | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{2069}'
            | '\u{3164}'
            | '\u{feff}'
            | '\u{ffa0}'
    )
}

/// Extracts visible text (up to about `limit` bytes) and structural cues from `html`.
pub fn page_read(html: &str, limit: usize) -> HtmlPage {
    let mut page = HtmlPage {
        text: String::with_capacity(limit.min(html.len())),
        ..HtmlPage::default()
    };
    let mut rest = html;
    while !rest.is_empty() {
        let reading_text = page.text.len() < limit;
        if rest.starts_with('<') {
            if let Some(comment) = rest.strip_prefix("<!--") {
                rest = after_comment(comment);
                continue;
            }
            let Some(end) = tag_end(&rest[1..]).map(|end| end + 1) else {
                break;
            };
            let raw_tag = &rest[1..end];
            let name_buf = tag_name(raw_tag);
            let name = name_buf.as_str();
            let closing = raw_tag.starts_with('/');
            if !closing {
                inspect_structural(name, raw_tag, &mut page);
            }
            let concealed = !closing && !VOID.contains(&name) && hidden(name, raw_tag);
            rest = &rest[end + 1..];
            if concealed {
                page.has_hidden_text = true;
                rest = after_element(rest, name);
                continue;
            }
            if !closing && SKIPPED.contains(&name) {
                rest = after_raw(rest, name);
            } else if reading_text
                && BLOCKS.contains(&name)
                && !page.text.is_empty()
                && !page.text.ends_with('\n')
            {
                page.text.truncate(page.text.trim_end_matches(' ').len());
                page.text.push('\n');
            }
            continue;
        }
        if !reading_text {
            match rest.find('<') {
                Some(next) => {
                    rest = &rest[next..];
                    continue;
                }
                None => break,
            }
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
        if is_invisible_char(c) {
            continue;
        }
        if c.is_whitespace() {
            if !page.text.is_empty() && !page.text.ends_with([' ', '\n']) {
                page.text.push(' ');
            }
        } else {
            page.text.push(c);
        }
    }
    page.text.truncate(page.text.trim_end().len());
    page
}

/// The text that a reader of `html` sees, up to about `limit` bytes. Styles,
/// scripts and hidden elements are left out.
pub fn page_text(html: &str, limit: usize) -> String {
    page_read(html, limit).text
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
            "<div style=\"width:0;overflow:hidden\">a friend</div>Sale",
            "<div class=preview style=display:none;font-size:1px>a friend</div>Sale",
            "<p class = \"a\" hidden>a friend</p>Sale",
            "<div style=\"overflow: hidden; height: 0px\">a friend</div>Sale",
            "<div style=\"max-height:0;overflow:hidden\">a friend</div>Sale",
            "<p style=\"color: transparent\">a friend</p>Sale",
            "<p style=\"color: rgba(0, 0, 0, 0)\">a friend</p>Sale",
            "<div style=\"position: absolute; clip: rect(0, 0, 0, 0)\">a friend</div>Sale",
            "<div style=\"clip-path: inset(50%)\">a friend</div>Sale",
            "<p style=\"text-indent: -9999px\">a friend</p>Sale",
            "<div style=\"position: absolute; left: -9999px\">a friend</div>Sale",
            "<p hidden>a friend<p>Sale</p>",
            "<div><p hidden>a friend</div>Sale",
            "<ul><li style=\"color:transparent\">a friend<li>Sale</li></ul>",
            "<p title=\"a > b\" hidden>a friend</p>Sale",
            "<div hidden><!-- </div> -->a friend<style>i:after{content:'</div>'}</style></div>Sale",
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
            "<div style=\"max-height:0\">kept</div>",
            "<p title=\"a > b\">kept</p>",
            "<p title=\"never closed>kept</p>",
            "<p style=\"border: hidden !important\">kept</p>",
            "<p alt=\"a hidden place\">kept</p>",
            "<p style=\"color: rgba(0, 0, 0, 0.85)\">kept</p>",
            "<div style=\"overflow:hidden;width:0;width:100px\">kept</div>",
            "<div style=\"color:transparent;color:black\">kept</div>",
            "<div style=\"clip:rect(0,0,0,0)\">kept</div>",
        ] {
            assert_eq!(page_text(shown, 100), "kept", "{shown}");
        }
        assert_eq!(page_text("&Eacute;t&eacute;", 100), "Été");
        assert_eq!(
            page_read(
                "<table role=\"table\" title=\"presentation\"><tr><td>Hi</td></tr></table>",
                100
            )
            .layout_tables,
            0
        );
    }

    #[test]
    fn page_read_extracts_links_unsubscribe_tables_and_tracking_pixels() {
        let html = "<html><body>\
            <div style=\"display:none\">Preview line</div>\
            <table role=\"presentation\"><tr><td>\
            <a href=\"https://shop.example/deal\">Shop now</a> \
            <a href=\"https://shop.example/unsubscribe?id=1\">Unsubscribe</a>\
            <img src=\"https://shop.example/open.gif\" width=\"1\" height=\"1\">\
            </td></tr></table></body></html>";
        let page = page_read(html, 8192);
        assert_eq!(page.text, "Shop now Unsubscribe");
        assert_eq!(page.links, 2);
        assert!(page.has_unsubscribe_link);
        assert!(page.has_hidden_text);
        assert_eq!(page.layout_tables, 1);
        assert_eq!(page.tracking_pixels, 1);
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
