use regex::Regex;
use std::sync::LazyLock;

static AMOUNT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:\b(?:R|ZAR|USD|GBP|EUR|KES|NGN|ZWL|US\$)\s?|[$£€¥₹])[0-9]{1,3}(?:[,\s]?[0-9]{3})*\.[0-9]{2}\b",
    )
    .expect("invariant: valid pattern")
});

static DOCUMENT_AMOUNT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[0-9]+(?:[, ][0-9]{3})*\.[0-9]{2}(?:\s+[a-z]{3})?$")
        .expect("invariant: valid pattern")
});

static MASKED_NUMBER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:\.\.\s?|\*{2,}\s?|\bx{2,}|\bending(?:\s+in)?\s+)[0-9]{3,}")
        .expect("invariant: valid pattern")
});

pub(crate) fn transaction_alert(subject: &str) -> bool {
    let subject = subject.trim_start();
    let lower = subject.to_ascii_lowercase();
    if ["re:", "fw:", "fwd:"]
        .iter()
        .any(|prefix| lower.starts_with(prefix))
    {
        return false;
    }
    AMOUNT.is_match(subject) && MASKED_NUMBER.is_match(subject)
}

const MONTHS: &[&str] = &[
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

fn names_a_date(value: &str) -> bool {
    let parts: Vec<_> = value
        .split(['-', '/', '.', ',', ' '])
        .filter(|part| !part.is_empty())
        .collect();
    let number = |part: &str, limit: u32| {
        part.len() <= 2 && part.parse::<u32>().is_ok_and(|n| (1..=limit).contains(&n))
    };
    let year = |part: &str| part.len() == 4 && part.parse::<u32>().is_ok();
    let month = |part: &str| {
        number(part, 12)
            || MONTHS
                .iter()
                .any(|name| *name == part || (part.len() == 3 && name.starts_with(part)))
    };
    match parts.as_slice() {
        [first, second, third] if year(first) => month(second) && number(third, 31),
        [first, second, third] if year(third) => {
            (month(first) && number(second, 31)) || (number(first, 31) && month(second))
        }
        _ => false,
    }
}

#[derive(Clone, Copy)]
enum DocumentField {
    Reference,
    IssueDate,
    Order,
    Amount,
}

const REFERENCE_LABEL: &[&str] = &[
    "invoice",
    "document",
    "number",
    "no",
    "reference",
    "ref",
    "id",
];
const ISSUE_DATE_LABEL: &[&str] = &[
    "date", "of", "issue", "issued", "invoice", "document", "billing",
];
const ORDER_LABEL: &[&str] = &[
    "web",
    "purchase",
    "sales",
    "order",
    "number",
    "no",
    "reference",
    "ref",
    "id",
];
const AMOUNT_LABEL: &[&str] = &["total", "amount", "due", "invoice", "billing", "balance"];

fn label_word(word: &str) -> bool {
    [REFERENCE_LABEL, ISSUE_DATE_LABEL, ORDER_LABEL, AMOUNT_LABEL]
        .iter()
        .any(|allowed| allowed.contains(&word))
}

fn document_field(label: &str) -> Option<DocumentField> {
    let words: Vec<_> = label
        .split(|c: char| !c.is_alphabetic())
        .filter(|w| !w.is_empty())
        .collect();
    let has = |word: &str| words.contains(&word);
    let only = |allowed: &[&str]| words.iter().all(|word| allowed.contains(word));
    let reference = has("number")
        || has("no")
        || has("reference")
        || has("ref")
        || has("id")
        || label.trim_end().ends_with('#');
    if (has("invoice") || has("document")) && reference && only(REFERENCE_LABEL) {
        Some(DocumentField::Reference)
    } else if has("date") && only(ISSUE_DATE_LABEL) {
        Some(DocumentField::IssueDate)
    } else if has("order") && reference && only(ORDER_LABEL) {
        Some(DocumentField::Order)
    } else if (has("total") || has("amount")) && only(AMOUNT_LABEL) {
        Some(DocumentField::Amount)
    } else {
        None
    }
}

fn document_value<'a>(line: &'a str, next: Option<&'a str>) -> Option<(DocumentField, &'a str)> {
    if let Some((label, value)) = line.split_once(':') {
        return Some((
            document_field(label)?,
            if value.trim().is_empty() {
                next?
            } else {
                value.trim()
            },
        ));
    }
    if let Some(field) = document_field(line) {
        return Some((field, next?));
    }
    let label_end = label_end(line);
    let label = &line[..label_end];
    label
        .char_indices()
        .rev()
        .filter(|(at, c)| c.is_whitespace() && !label[..*at].ends_with(char::is_whitespace))
        .find_map(|(index, _)| Some((document_field(&line[..index])?, line[index..].trim())))
}

const MAX_LABEL_WORDS: usize = 8;

fn label_end(line: &str) -> usize {
    let mut start = None;
    let mut words = 0;
    for (index, c) in line.char_indices().chain([(line.len(), ' ')]) {
        match (start, c.is_alphabetic()) {
            (None, true) => {
                if words == MAX_LABEL_WORDS {
                    return index;
                }
                start = Some(index);
            }
            (Some(word_start), false) => {
                if !label_word(&line[word_start..index]) {
                    return word_start;
                }
                words += 1;
                start = None;
            }
            _ => {}
        }
    }
    line.len()
}

pub(crate) fn billing_document(text: &str) -> bool {
    let mut reference = false;
    let mut date = false;
    let mut order = false;
    let mut amount = false;
    let lines: Vec<_> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    for (index, line) in lines.iter().enumerate() {
        let line = line.trim_matches('*');
        let Some((field, value)) = document_value(line, lines.get(index + 1).copied()) else {
            continue;
        };
        let value = value.trim_start_matches(['#', '*', ' ']);
        if value.is_empty() || value.len() > 80 || !value.chars().any(|c| c.is_ascii_digit()) {
            continue;
        }
        match field {
            DocumentField::Reference => reference = true,
            DocumentField::Order => order = true,
            DocumentField::IssueDate => {
                date |= names_a_date(value);
            }
            DocumentField::Amount => {
                amount |= DOCUMENT_AMOUNT.is_match(value) || AMOUNT.is_match(value);
            }
        }
    }
    let purchase_delivery = lines.iter().any(|line| {
        line.strip_prefix("thank you for your ")
            .is_some_and(|rest| {
                rest.split(|c: char| !c.is_alphabetic())
                    .take(3)
                    .any(|word| matches!(word, "purchase" | "order"))
            })
    });
    let document_delivery = [
        "billing document",
        "invoice is attached",
        "invoice is available",
        "please find attached",
    ]
    .iter()
    .any(|phrase| text.contains(phrase));
    reference && date && (order || amount) && (purchase_delivery || document_delivery)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn padding_in_a_label_is_read_once() {
        let padded = format!("invoice number{}ab12345", " ".repeat(200_000));
        assert!(document_value(&padded, None).is_none_or(|(_, value)| value == "ab12345"));
        assert!(document_value("invoice number   ab12345", None)
            .is_some_and(|(_, value)| value == "ab12345"));
    }

    #[test]
    fn a_date_is_a_date_in_the_usual_layouts() {
        for value in [
            "2026-10-18",
            "18/10/2026",
            "10/18/2026",
            "18.10.2026",
            "18 october 2026",
            "18 oct 2026",
            "october 18, 2026",
            "18-oct-2026",
        ] {
            assert!(names_a_date(value), "{value}");
        }
        for value in ["xy7788", "40/10/2026", "12.00", "2026-114", "18 socks 2026"] {
            assert!(!names_a_date(value), "{value}");
        }
    }
}
