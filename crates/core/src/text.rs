//! Small text utilities shared across crates.

/// Truncate `s` to at most `max_bytes` bytes without panicking inside a
/// multi-byte UTF-8 character.
///
/// `String::truncate` asserts the cut lands on a char boundary, so using it
/// with a byte budget panics as soon as the budget falls inside an emoji or
/// accented character — email bodies hit this constantly. This walks the cut
/// back to the nearest boundary instead.
pub fn truncate_to_char_boundary(s: &mut String, max_bytes: usize) {
    if s.len() <= max_bytes {
        return;
    }
    let mut cut = max_bytes;
    while cut > 0 && !s.is_char_boundary(cut) {
        cut -= 1;
    }
    s.truncate(cut);
}

pub fn collapse_whitespace(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Curly quotes and apostrophes compare equal to straight ones; models
/// swap them freely. The mapping is one char for one char, so a match in
/// the folded text is the same span in the unfolded one.
pub fn fold_quotes(c: char) -> char {
    match c {
        '\u{2018}' | '\u{2019}' | '\u{201B}' | '\u{2032}' => '\'',
        '\u{201C}' | '\u{201D}' | '\u{201F}' | '\u{2033}' => '"',
        other => other,
    }
}

/// `phrase` as it is written in `text`, ignoring how whitespace is laid out,
/// curly versus straight quote marks, and letter case: the original slice,
/// or `None` when the text doesn't say it. Model output is only shown when
/// it passes this.
pub fn find_phrase_ignoring_case<'a>(text: &'a str, phrase: &str) -> Option<&'a str> {
    let fold = |c: char| fold_quotes(c.to_lowercase().next().unwrap_or(c));
    let wanted: Vec<char> = collapse_whitespace(phrase).chars().map(fold).collect();
    if wanted.is_empty() {
        return None;
    }
    find_normalized(text, &wanted, fold).map(|span| &text[span])
}

/// Model text found in `source`, as the source writes it (whitespace
/// collapsed for display), or `None` when it isn't there or is longer than
/// `max_chars`. Trailing punctuation the model added is ignored.
pub fn find_verbatim(source: &str, model_text: &str, max_chars: usize) -> Option<String> {
    let wanted = model_text.trim().trim_end_matches(['.', ',', ';', '!']);
    let slice = find_phrase_ignoring_case(source, wanted)?;
    let text = collapse_whitespace(slice);
    (text.chars().count() <= max_chars).then_some(text)
}

/// Byte range in `text` whose whitespace-collapsed, quote-folded form equals
/// `wanted` (already collapsed and folded).
pub fn find_normalized(
    text: &str,
    wanted: &[char],
    fold: impl Fn(char) -> char,
) -> Option<std::ops::Range<usize>> {
    let mut normalized: Vec<(char, usize, usize)> = Vec::new();
    for (index, c) in text.char_indices() {
        let end = index + c.len_utf8();
        if c.is_whitespace() {
            match normalized.last_mut() {
                Some((' ', _, last_end)) => *last_end = end,
                _ => normalized.push((' ', index, end)),
            }
        } else {
            normalized.push((fold(c), index, end));
        }
    }
    let start = normalized
        .windows(wanted.len())
        .position(|window| window.iter().map(|(c, _, _)| *c).eq(wanted.iter().copied()))?;
    let first = normalized[start];
    let last = normalized[start + wanted.len() - 1];
    Some(first.1..last.2)
}

/// Mail-controlled text made safe for a terminal line: C0 and C1 control
/// characters (escape sequences, carriage returns, newlines, tabs) become
/// spaces, so a subject cannot move the cursor or retitle the terminal, and
/// bidirectional overrides are dropped, so it cannot reorder what is shown
/// around it. Same character classes as the TUI's `strip_control_chars`,
/// but a one-line table cell keeps no line breaks either.
pub fn terminal_text(input: &str) -> std::borrow::Cow<'_, str> {
    let control = |c: char| matches!(c as u32, 0x00..=0x1F | 0x7F..=0x9F | 0x2028 | 0x2029);
    if input.chars().any(|c| control(c) || is_bidi_control(c)) {
        std::borrow::Cow::Owned(
            input
                .chars()
                .filter(|c| !is_bidi_control(*c))
                .map(|c| if control(c) { ' ' } else { c })
                .collect(),
        )
    } else {
        std::borrow::Cow::Borrowed(input)
    }
}

/// Marks and overrides that change the display order of the text around
/// them (the "Trojan Source" characters).
pub fn is_bidi_control(c: char) -> bool {
    matches!(
        c as u32,
        0x061C | 0x200E | 0x200F | 0x202A..=0x202E | 0x2066..=0x2069
    )
}

/// Sanitize a mail-controlled attachment filename to a single safe filename
/// free of path separators, parent traversals, NUL/control bytes, and BiDi
/// override characters. Falls back to `fallback` if nothing usable remains.
pub fn sanitize_attachment_filename(raw: &str, fallback: &str) -> String {
    let stripped: String = raw
        .chars()
        .filter(|&c| {
            !matches!(c as u32, 0x00..=0x1F | 0x7F..=0x9F | 0x2028 | 0x2029) && !is_bidi_control(c)
        })
        .collect();
    let Some(segment) = stripped.split(['/', '\\']).rfind(|part| !part.is_empty()) else {
        return fallback.to_string();
    };
    let trimmed = segment.trim();
    if trimmed.is_empty() || matches!(trimmed, "." | "..") {
        return fallback.to_string();
    }
    let mut clean = trimmed.to_string();
    while clean.contains("..") {
        clean = clean.replace("..", ".");
    }
    let final_name = clean.trim();
    if final_name.is_empty() || final_name == "." {
        return fallback.to_string();
    }
    final_name.to_string()
}

pub fn normalize_message_id_header(value: &str) -> String {
    const HEADER_WHITESPACE: [char; 4] = [' ', '\t', '\r', '\n'];
    value
        .trim_matches(HEADER_WHITESPACE)
        .trim_start_matches('<')
        .trim_end_matches('>')
        .trim_matches(HEADER_WHITESPACE)
        .to_ascii_lowercase()
}

pub fn normalize_optional_message_id_header(value: Option<&str>) -> Option<String> {
    let normalized = normalize_message_id_header(value?);
    (!normalized.is_empty()).then_some(normalized)
}

#[cfg(test)]
mod tests {
    use super::{
        is_bidi_control, normalize_message_id_header, normalize_optional_message_id_header,
        sanitize_attachment_filename, terminal_text, truncate_to_char_boundary,
    };

    #[test]
    fn backs_off_mid_codepoint_cut() {
        let mut s = "aaéé".to_string();
        truncate_to_char_boundary(&mut s, 3);
        assert_eq!(s, "aa");

        let base = "x🦀y".to_string();
        for budget in 0..=base.len() {
            let mut s = base.clone();
            truncate_to_char_boundary(&mut s, budget);
            assert!(s.len() <= budget);
            assert!(base.starts_with(&s));
        }
    }

    #[test]
    fn identifies_bidi_control_characters() {
        for code in [
            0x061Cu32, 0x200E, 0x200F, 0x202A, 0x202B, 0x202C, 0x202D, 0x202E, 0x2066, 0x2067,
            0x2068, 0x2069,
        ] {
            let ch = char::from_u32(code).expect("valid scalar");
            assert!(is_bidi_control(ch), "U+{code:04X} must be bidi control");
        }
        for ch in ['a', ' ', '\n', 'é', '🦀', '\u{200D}'] {
            assert!(!is_bidi_control(ch), "{ch:?} must not be bidi control");
        }
        assert_eq!(terminal_text("pay\u{202e}xat\u{2066}!").as_ref(), "payxat!");
    }

    #[test]
    fn normalizes_message_id_headers_consistently() {
        assert_eq!(
            normalize_message_id_header("  <Foo.Bar@Example.COM> \r\n"),
            "foo.bar@example.com"
        );
        assert_eq!(
            normalize_message_id_header("<< Nested@Host.Example >>"),
            "nested@host.example"
        );
        assert_eq!(normalize_message_id_header("   <>  "), "");
        assert_eq!(normalize_optional_message_id_header(None), None);
        assert_eq!(normalize_optional_message_id_header(Some("  <>  ")), None);
        assert_eq!(
            normalize_optional_message_id_header(Some(" <Msg-1@Example.ORG> ")),
            Some("msg-1@example.org".to_string())
        );
    }

    #[test]
    fn sanitizes_attachment_filenames() {
        assert_eq!(
            sanitize_attachment_filename("../../.bashrc", "attachment-0"),
            ".bashrc"
        );
        assert_eq!(
            sanitize_attachment_filename(r"..\..\evil.bat", "attachment-1"),
            "evil.bat"
        );
        assert_eq!(
            sanitize_attachment_filename("/tmp/pwn", "attachment-2"),
            "pwn"
        );
        assert_eq!(
            sanitize_attachment_filename("safe.txt\0.exe", "attachment-3"),
            "safe.txt.exe"
        );
        assert_eq!(
            sanitize_attachment_filename("invoice_\u{202e}fdp.exe", "attachment-4"),
            "invoice_fdp.exe"
        );
        assert_eq!(
            sanitize_attachment_filename("..", "attachment-5"),
            "attachment-5"
        );
        assert_eq!(
            sanitize_attachment_filename("...", "attachment-5"),
            "attachment-5"
        );
        assert_eq!(
            sanitize_attachment_filename("", "attachment-6"),
            "attachment-6"
        );
        assert_eq!(
            sanitize_attachment_filename("résumé_2026_日本語.pdf", "attachment-7"),
            "résumé_2026_日本語.pdf"
        );
    }
}
