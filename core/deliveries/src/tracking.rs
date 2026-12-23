use crate::data::normalize_carrier;
use once_cell::sync::Lazy;
use regex::Regex;
use std::collections::HashSet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedTracking {
    pub number: String,
    pub carrier: String,
    pub tracking_url: Option<String>,
}

static CONTIGUOUS: Lazy<Regex> = Lazy::new(|| crate::bounded_regex(r"[0-9A-Za-z]{8,35}"));

static GROUPED: Lazy<Regex> =
    Lazy::new(|| crate::bounded_regex(r"(?:[0-9A-Za-z]{1,6}[ \-]){2,}[0-9A-Za-z]{1,6}"));

pub fn extract(text: &str) -> Vec<ValidatedTracking> {
    extract_with_carrier(text, None)
}

pub fn extract_with_carrier(text: &str, carrier_hint: Option<&str>) -> Vec<ValidatedTracking> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let candidates = CONTIGUOUS
        .find_iter(text)
        .chain(GROUPED.find_iter(text))
        .map(|m| m.as_str());
    for raw in candidates {
        let normalized = normalize_number(raw);
        if normalized.len() < 8
            || normalized.len() > 35
            || !normalized.chars().any(|c| c.is_ascii_digit())
            || !seen.insert(normalized.clone())
        {
            continue;
        }
        if let Some(vt) = validate_normalized(&normalized, carrier_hint) {
            out.push(vt);
        }
    }
    out
}

pub fn validate_single(raw: &str, carrier_hint: Option<&str>) -> Option<ValidatedTracking> {
    let normalized = normalize_number(raw);
    if normalized.len() < 8
        || normalized.len() > 35
        || !normalized.chars().any(|c| c.is_ascii_digit())
    {
        return None;
    }
    validate_normalized(&normalized, carrier_hint)
}

fn normalize_number(raw: &str) -> String {
    raw.chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_uppercase()
}

fn validate_normalized(normalized: &str, carrier_hint: Option<&str>) -> Option<ValidatedTracking> {
    if let Some(vt) = validate_carrier_format(normalized, carrier_hint) {
        return Some(vt);
    }
    if let Some(r) = tracking_numbers::track(normalized) {
        return Some(ValidatedTracking {
            number: r.tracking_number,
            carrier: normalize_carrier(&r.courier),
            tracking_url: non_empty(r.tracking_url),
        });
    }
    None
}

fn is_upper_or_digit(b: &u8) -> bool {
    b.is_ascii_uppercase() || b.is_ascii_digit()
}

fn s10_check_digit_ok(b: &[u8]) -> bool {
    const WEIGHTS: [u32; 8] = [8, 6, 4, 2, 3, 5, 9, 7];
    if b.len() != 13
        || !b[0].is_ascii_uppercase()
        || !b[1].is_ascii_uppercase()
        || !b[2..11].iter().all(u8::is_ascii_digit)
        || !b[11].is_ascii_uppercase()
        || !b[12].is_ascii_uppercase()
    {
        return false;
    }
    let sum: u32 = b[2..10]
        .iter()
        .zip(WEIGHTS)
        .map(|(&digit, w)| u32::from(digit - b'0') * w)
        .sum();
    let check = match 11 - (sum % 11) {
        10 => 0,
        11 => 5,
        n => n,
    };
    u32::from(b[10] - b'0') == check
}

fn validate_carrier_format(
    normalized: &str,
    carrier_hint: Option<&str>,
) -> Option<ValidatedTracking> {
    let b = normalized.as_bytes();
    if s10_check_digit_ok(b) {
        let carrier = match &b[11..13] {
            b"GB" => "royal_mail",
            b"DE" => "deutsche_post",
            b"FR" => "la_poste",
            b"NL" => "postnl",
            b"BE" => "bpost",
            b"ES" => "correos",
            b"IT" => "poste_italiane",
            b"CH" => "swiss_post",
            b"AU" => "auspost",
            b"CA" => "canada_post",
            b"JP" => "japan_post",
            _ => "",
        };
        if !carrier.is_empty() {
            return Some(ValidatedTracking {
                number: normalized.to_string(),
                carrier: carrier.to_string(),
                tracking_url: None,
            });
        }
    }
    if b.len() == 16
        && matches!(b[0], b'H' | b'T')
        && b[1..6].iter().all(is_upper_or_digit)
        && b[6..].iter().all(u8::is_ascii_digit)
    {
        return Some(ValidatedTracking {
            number: normalized.to_string(),
            carrier: "evri".to_string(),
            tracking_url: Some(format!("https://www.evri.com/track/parcel/{normalized}")),
        });
    }
    if (18..=20).contains(&b.len())
        && b.starts_with(b"JD00")
        && b[4..].iter().all(u8::is_ascii_digit)
    {
        return Some(ValidatedTracking {
            number: normalized.to_string(),
            carrier: "yodel".to_string(),
            tracking_url: None,
        });
    }
    if (12..=15).contains(&b.len())
        && matches!(&b[..3], b"TBA" | b"TBC" | b"TBM")
        && b[3..].iter().all(u8::is_ascii_digit)
    {
        return Some(ValidatedTracking {
            number: normalized.to_string(),
            carrier: "amazon".to_string(),
            tracking_url: None,
        });
    }
    if b.len() == 18 && b.starts_with(b"YT") && b[2..].iter().all(u8::is_ascii_digit) {
        return Some(ValidatedTracking {
            number: normalized.to_string(),
            carrier: "yunexpress".to_string(),
            tracking_url: None,
        });
    }
    if (16..=20).contains(&b.len()) && b.starts_with(b"LP") && b[2..].iter().all(u8::is_ascii_digit)
    {
        return Some(ValidatedTracking {
            number: normalized.to_string(),
            carrier: "cainiao".to_string(),
            tracking_url: None,
        });
    }
    if (13..=19).contains(&b.len()) && b.starts_with(b"4PX") && b[3..].iter().all(is_upper_or_digit)
    {
        return Some(ValidatedTracking {
            number: normalized.to_string(),
            carrier: "4px".to_string(),
            tracking_url: None,
        });
    }
    if b.len() == 14
        && (b.starts_with(b"1550") || b.starts_with(b"1597"))
        && b.iter().all(u8::is_ascii_digit)
    {
        return Some(ValidatedTracking {
            number: normalized.to_string(),
            carrier: "dpd".to_string(),
            tracking_url: None,
        });
    }
    if let Some(hint) = carrier_hint {
        let code = normalize_carrier(hint);
        if code == "dpd" && (10..=14).contains(&b.len()) && b.iter().all(u8::is_ascii_digit) {
            return Some(ValidatedTracking {
                number: normalized.to_string(),
                carrier: "dpd".to_string(),
                tracking_url: None,
            });
        }
    }
    None
}

fn non_empty(s: String) -> Option<String> {
    if s.trim().is_empty() {
        None
    } else {
        Some(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_real_ups_and_usps_numbers() {
        let text = "Your UPS tracking is 1Z5R89390357567127 and USPS \
                    9400111899560438600329 — thanks!";
        let found = extract(text);
        let carriers: Vec<&str> = found.iter().map(|t| t.carrier.as_str()).collect();
        assert!(carriers.contains(&"ups"), "ups not found in {found:?}");
        assert!(carriers.contains(&"usps"), "usps not found in {found:?}");
    }

    #[test]
    fn validates_uk_and_international_formats() {
        let evri = validate_single("H00A1B1234567890", None).expect("evri valid");
        assert_eq!(evri.carrier, "evri");
        let dpd_long = validate_single("1550 1797 031 176", None).expect("dpd 14-digit valid");
        assert_eq!(dpd_long.carrier, "dpd");
        let dpd_short = validate_single("6582717946", Some("DPD")).expect("dpd 10-digit valid");
        assert_eq!(dpd_short.carrier, "dpd");
        assert!(validate_single("6582717940", None).is_none());
        let rm = validate_single("AB123456785GB", None).expect("s10 check digit valid");
        assert_eq!(rm.carrier, "royal_mail");
        assert!(validate_single("AB123456789GB", None).is_none());
    }

    #[test]
    fn rejects_invalid_checksum_tracking() {
        let valid_flipped = "ref 1Z5R89390357567128 here";
        assert!(
            extract(valid_flipped).is_empty(),
            "{:?}",
            extract(valid_flipped)
        );
        assert!(extract("just some words, no numbers").is_empty());
    }
}
