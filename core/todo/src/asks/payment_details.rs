use once_cell::sync::Lazy;
use regex::Regex;

const MAX_PAYMENT_DETAILS_CHARS: usize = 280;

static MASKED_VALUE: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(r"(?i)(?:x{4,}|\*{3,}|ending\s+in\s+[0-9]{2,4}|last\s+[0-9]\s+digits)")
});
static CODE_CHARS: Lazy<Regex> =
    Lazy::new(|| crate::bounded_regex(r"[0-9]{4,}|[A-Z]{2}[0-9]{2}[A-Z0-9]{8,}"));
static SWIFT_CODE: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(r"(?-u:\b)[A-Z]{4}[A-Z]{2}[A-Z0-9]{2}(?:[A-Z0-9]{3})?(?-u:\b)")
});
static BANK_SECTION_HEAD: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)^(?:(?:banking|bank|payment|eft|wire|bacs|transfer)\s+(?:details|information|info|instructions)(?-u:\b)|how\s+to\s+pay(?-u:\b)|pay(?:ments?)?\s+(?:in)?to(?-u:\b))",
    )
});

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Bank,
    AccountName,
    AccountNumber,
    SortCode,
    BranchCode,
    Iban,
    Swift,
    RoutingNumber,
    Bsb,
    AccountType,
    Reference,
}

impl Field {
    const fn label(self) -> &'static str {
        match self {
            Self::Bank => "Bank",
            Self::AccountName => "Account name",
            Self::AccountNumber => "Account",
            Self::SortCode => "Sort code",
            Self::BranchCode => "Branch code",
            Self::Iban => "IBAN",
            Self::Swift => "SWIFT/BIC",
            Self::RoutingNumber => "Routing",
            Self::Bsb => "BSB",
            Self::AccountType => "Type",
            Self::Reference => "Ref",
        }
    }

    const fn is_identifier(self) -> bool {
        matches!(
            self,
            Self::AccountNumber
                | Self::SortCode
                | Self::BranchCode
                | Self::Iban
                | Self::Swift
                | Self::RoutingNumber
                | Self::Bsb
        )
    }
}

pub fn extract_payment_details(text: &str) -> Option<String> {
    let mut fields: Vec<(Field, String)> = Vec::new();
    let mut in_bank_section = false;
    let mut non_matching_streak = 0usize;

    for raw_line in text.lines() {
        let cleaned = strip_line_decoration(raw_line);
        if cleaned.is_empty() {
            in_bank_section = false;
            non_matching_streak = 0;
            continue;
        }
        if BANK_SECTION_HEAD.is_match(&cleaned) {
            in_bank_section = true;
            non_matching_streak = 0;
            if let Some((_, tail)) = cleaned.split_once(':') {
                let tail = tail.trim();
                if !tail.is_empty() {
                    collect_segments(tail, true, &mut fields);
                }
            }
            continue;
        }
        let before = fields.len();
        collect_segments(&cleaned, in_bank_section, &mut fields);
        if fields.len() > before {
            in_bank_section = true;
            non_matching_streak = 0;
        } else if in_bank_section {
            non_matching_streak += 1;
            if non_matching_streak >= 2 {
                in_bank_section = false;
            }
        }
    }

    let has_strong_identifier = fields.iter().any(|(field, _)| field.is_identifier());
    if !has_strong_identifier {
        return None;
    }

    let has_non_account_bank_cue = fields.iter().any(|(field, _)| {
        matches!(
            field,
            Field::Bank
                | Field::AccountName
                | Field::SortCode
                | Field::BranchCode
                | Field::Iban
                | Field::Swift
                | Field::RoutingNumber
                | Field::Bsb
                | Field::AccountType
        )
    });
    if !has_non_account_bank_cue {
        return None;
    }

    let mut out = String::new();
    for (field, value) in &fields {
        let part = format!("{}: {value}", field.label());
        if !out.is_empty() {
            if out.chars().count() + 3 + part.chars().count() > MAX_PAYMENT_DETAILS_CHARS {
                break;
            }
            out.push_str(" · ");
        }
        out.push_str(&part);
    }
    if out.chars().count() > MAX_PAYMENT_DETAILS_CHARS {
        let end = out
            .char_indices()
            .nth(MAX_PAYMENT_DETAILS_CHARS)
            .map_or(out.len(), |(idx, _)| idx);
        out.truncate(end);
        out = out.trim_end().to_string();
    }
    (!out.is_empty()).then_some(out)
}

fn strip_line_decoration(line: &str) -> String {
    let mut trimmed = line.trim();
    if trimmed.starts_with('|') && trimmed.ends_with('|') && trimmed.len() >= 2 {
        let inner = &trimmed[1..trimmed.len() - 1];
        if inner
            .chars()
            .all(|ch| matches!(ch, '-' | ':' | '|' | ' ' | '\t'))
        {
            return String::new();
        }
        let cells: Vec<String> = inner
            .split('|')
            .map(|cell| strip_markdown_emphasis(cell.trim()))
            .filter(|cell| !cell.is_empty())
            .collect();
        if cells.len() == 2 {
            return format!("{}: {}", cells[0].trim_end_matches(':'), cells[1]);
        }
        return cells.join(" · ");
    }
    trimmed = trimmed.trim_start_matches(['-', '*', '•', '·', ' ']);
    strip_markdown_emphasis(trimmed)
}

fn strip_markdown_emphasis(text: &str) -> String {
    text.replace("**", "").replace("__", "").trim().to_string()
}

fn collect_segments(line: &str, in_bank_section: bool, fields: &mut Vec<(Field, String)>) {
    let parts: Vec<(Field, String)> = line
        .split(['·', ';', '|', ','])
        .filter_map(|segment| parse_labeled_pair(segment.trim(), in_bank_section))
        .collect();
    if parts.len() >= 2 {
        for (field, value) in parts {
            push_field(fields, field, value);
        }
        return;
    }
    if let Some((field, value)) = parse_labeled_pair(line, in_bank_section) {
        push_field(fields, field, value);
        return;
    }
    for (field, value) in parts {
        push_field(fields, field, value);
    }
}

fn push_field(fields: &mut Vec<(Field, String)>, field: Field, value: String) {
    if fields.iter().any(|(existing, _)| *existing == field) {
        return;
    }
    fields.push((field, value));
}

fn parse_labeled_pair(segment: &str, in_bank_section: bool) -> Option<(Field, String)> {
    let (raw_label, raw_value) = split_label_value(segment)?;
    let field = classify_label(raw_label, in_bank_section)?;
    let value = clean_value(raw_value, field)?;
    Some((field, value))
}

fn split_label_value(segment: &str) -> Option<(&str, &str)> {
    if let Some((left, right)) = segment.split_once(':') {
        return Some((left.trim(), right.trim()));
    }
    let lower = segment.to_ascii_lowercase();
    for prefix in [
        "account number",
        "account no.",
        "account no",
        "acc number",
        "acc no.",
        "acc no",
        "sort code",
        "branch code",
        "routing number",
        "payment reference",
        "beneficiary reference",
        "deposit reference",
        "use reference",
        "account holder",
        "account name",
        "iban",
        "swift/bic",
        "swift",
        "bic",
        "bsb",
    ] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            if rest.starts_with([' ', '#', '-']) {
                let value = segment[prefix.len()..]
                    .trim_start_matches([' ', '#', '-', '.'])
                    .trim();
                if !value.is_empty() {
                    return Some((&segment[..prefix.len()], value));
                }
            }
        }
    }
    None
}

fn classify_label(label: &str, in_bank_section: bool) -> Option<Field> {
    let normalized = label
        .trim()
        .trim_end_matches(['.', '#'])
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();
    match normalized.as_str() {
        "bank" | "bank name" | "financial institution" => Some(Field::Bank),
        "account name" | "account holder" | "beneficiary" | "beneficiary name" | "payee"
        | "payee name" => Some(Field::AccountName),
        "account number"
        | "account no"
        | "acc no"
        | "acc number"
        | "acct no"
        | "acct number"
        | "bank account"
        | "bank account number" => Some(Field::AccountNumber),
        "account" if in_bank_section => Some(Field::AccountNumber),
        "sort code" | "sort-code" => Some(Field::SortCode),
        "branch code" | "universal branch code" | "branch" => Some(Field::BranchCode),
        "iban" => Some(Field::Iban),
        "swift" | "swift code" | "bic" | "bic code" | "swift/bic" | "bic/swift" => {
            Some(Field::Swift)
        }
        "routing number" | "routing no" | "aba" | "aba routing" | "aba routing number" => {
            Some(Field::RoutingNumber)
        }
        "bsb" | "bsb number" => Some(Field::Bsb),
        "account type" if in_bank_section => Some(Field::AccountType),
        "payment reference"
        | "beneficiary reference"
        | "deposit reference"
        | "use reference"
        | "transfer reference" => Some(Field::Reference),
        "reference" | "your reference" | "ref" if in_bank_section => Some(Field::Reference),
        _ => None,
    }
}

fn clean_value(raw: &str, field: Field) -> Option<String> {
    let collapsed = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed.trim_matches(['"', '\'', '.', ',', ';']).trim();
    if trimmed.is_empty() || trimmed.chars().count() > 80 {
        return None;
    }
    if MASKED_VALUE.is_match(trimmed) {
        return None;
    }
    if trimmed.contains("http://") || trimmed.contains("https://") {
        return None;
    }
    match field {
        Field::Iban => {
            let compact: String = trimmed
                .chars()
                .filter(|ch| !ch.is_whitespace())
                .collect::<String>()
                .to_ascii_uppercase();
            if compact.len() < 15
                || compact.len() > 34
                || !compact.bytes().take(2).all(|b| b.is_ascii_alphabetic())
                || !compact.bytes().skip(2).take(2).all(|b| b.is_ascii_digit())
                || !compact.bytes().all(|b| b.is_ascii_alphanumeric())
            {
                return None;
            }
            Some(trimmed.to_string())
        }
        Field::Swift => {
            let upper = trimmed.to_ascii_uppercase();
            SWIFT_CODE.is_match(&upper).then(|| trimmed.to_string())
        }
        Field::AccountNumber
        | Field::SortCode
        | Field::BranchCode
        | Field::RoutingNumber
        | Field::Bsb => {
            let digits = trimmed.chars().filter(char::is_ascii_digit).count();
            if digits < 4 || !CODE_CHARS.is_match(&trimmed.replace(['-', ' '], "")) {
                return None;
            }
            Some(trimmed.to_string())
        }
        Field::Bank | Field::AccountName | Field::AccountType | Field::Reference => {
            Some(trimmed.to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_south_african_eft_details_from_invoice_markdown() {
        let invoice = "\
Invoice INV-4402
Total due: R 2,372.15
Due date: 25 December 2026

| **Bank** | First National Bank |
| **Account Name** | Bergsig Body Corporate |
| **Account Number** | 6200123456 |
| **Branch Code** | 250655 |
| **Payment Reference** | UNIT-14B |";
        let details = extract_payment_details(invoice).expect("extracted ZA EFT details");
        assert!(details.contains("Bank: First National Bank"), "{details}");
        assert!(
            details.contains("Account name: Bergsig Body Corporate"),
            "{details}"
        );
        assert!(details.contains("Account: 6200123456"), "{details}");
        assert!(details.contains("Branch code: 250655"), "{details}");
        assert!(details.contains("Ref: UNIT-14B"), "{details}");
    }

    #[test]
    fn extracts_uk_bacs_and_iban_details() {
        let text = "Payment details:\nSort code: 20-30-40, Account number: 12345678\nIBAN: GB29 NWBK 6016 1331 9268 19\nBIC: NWBKGB2L";
        let details = extract_payment_details(text).expect("extracted UK BACS and IBAN details");
        assert!(details.contains("Sort code: 20-30-40"), "{details}");
        assert!(details.contains("Account: 12345678"), "{details}");
        assert!(
            details.contains("IBAN: GB29 NWBK 6016 1331 9268 19"),
            "{details}"
        );
        assert!(details.contains("SWIFT/BIC: NWBKGB2L"), "{details}");
    }

    #[test]
    fn ignores_masked_cards_and_plain_account_numbers_without_bank_context() {
        assert!(extract_payment_details("Card ending in 4242\nAccount number: ****1234").is_none());
        assert!(extract_payment_details(
            "Account number: 88219402\nThank you for contacting support."
        )
        .is_none());
    }
}
