use once_cell::sync::Lazy;
use regex::Regex;

static SENT_FROM: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(r"(?i)^sent from (my )?(iphone|ipad|android|galaxy|samsung|outlook|mail)")
});

fn has_phone_pattern(line: &str) -> bool {
    for (idx, ch) in line.char_indices() {
        let digit_start = if ch == '+' {
            idx + 1
        } else if ch.is_numeric() {
            idx
        } else {
            continue;
        };
        let Some(first_digit) = line[digit_start..].chars().next() else {
            continue;
        };
        if !first_digit.is_numeric() {
            continue;
        }
        let tail_count = line[digit_start + first_digit.len_utf8()..]
            .chars()
            .take_while(|c| c.is_numeric() || c.is_whitespace() || matches!(c, '-' | '(' | ')'))
            .count();
        if tail_count >= 7 {
            return true;
        }
    }
    false
}

/// Strip the signature from plain text.
/// Returns (cleaned_text, extracted_signature).
pub fn strip(text: &str) -> (String, Option<String>) {
    let lines: Vec<&str> = text.lines().collect();

    // RFC 3676: "-- \n" delimiter (note trailing space)
    if let Some(pos) = lines.iter().position(|l| *l == "-- " || *l == "--") {
        let body = lines[..pos].join("\n");
        let sig = lines[pos + 1..].join("\n");
        return (body, Some(sig));
    }

    for i in (lines.len().saturating_sub(5)..lines.len()).rev() {
        if SENT_FROM.is_match(lines[i].trim()) {
            let body = lines[..i].join("\n");
            let sig = lines[i..].join("\n");
            return (body, Some(sig));
        }
    }

    let mut sig_start = None;
    let mut consecutive_short = 0;
    for i in (0..lines.len()).rev() {
        let line = lines[i].trim();
        if line.is_empty() {
            if consecutive_short >= 3 {
                sig_start = Some(i + 1);
                break;
            }
            consecutive_short = 0;
            continue;
        }
        let is_sig_line = line.len() < 60
            && (has_phone_pattern(line)
                || line.contains('@')
                || line.contains("http")
                || line.contains("www."));
        if is_sig_line {
            consecutive_short += 1;
        } else {
            break;
        }
    }

    if let Some(start) = sig_start {
        let body = lines[..start].join("\n");
        let sig = lines[start..].join("\n");
        return (body, Some(sig));
    }

    (text.to_string(), None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_rfc3676_signature() {
        let text = "Hello world\n\nThanks!\n-- \nJohn Doe\nAcme Corp";
        let (body, sig) = strip(text);
        assert_eq!(body, "Hello world\n\nThanks!");
        assert_eq!(
            sig.expect("signature delimiter should produce a signature"),
            "John Doe\nAcme Corp"
        );
    }

    #[test]
    fn no_signature_returns_original() {
        let text = "Just a normal message with no signature.";
        let (body, sig) = strip(text);
        assert_eq!(body, text);
        assert!(sig.is_none());
    }
}
