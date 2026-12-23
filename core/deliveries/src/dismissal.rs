use crate::data::is_meal_domain;
use crate::DetectInput;
use mxr_store::DeliveryDismissalProfile;

pub const BIT_UNSUBSCRIBE: u64 = 1 << 0;
pub const BIT_TRACKING: u64 = 1 << 1;
pub const BIT_ORDER: u64 = 1 << 2;
pub const BIT_SCHEMA: u64 = 1 << 3;
pub const BIT_LINK_HEAVY: u64 = 1 << 4;
pub const BIT_SHORT_BODY: u64 = 1 << 5;
pub const BIT_MEAL_DOMAIN: u64 = 1 << 6;

pub fn normalize_subject_template(subject: &str) -> String {
    let mut s = subject.trim();
    loop {
        let lower = s.to_ascii_lowercase();
        if lower.starts_with("re:") || lower.starts_with("fw:") {
            s = s[3..].trim_start();
        } else if lower.starts_with("fwd:") {
            s = s[4..].trim_start();
        } else {
            break;
        }
    }
    let mut out = String::with_capacity(s.len());
    let mut in_token = false;
    let mut token = String::new();
    let flush = |tok: &mut String, out: &mut String| {
        if tok.is_empty() {
            return;
        }
        let has_digit = tok.bytes().any(|b| b.is_ascii_digit());
        if !out.is_empty() {
            out.push(' ');
        }
        if has_digit {
            out.push('#');
        } else {
            out.push_str(&tok.to_lowercase());
        }
        tok.clear();
    };
    for c in s.chars() {
        if c.is_alphanumeric() || c == '-' || c == '_' {
            token.push(c);
            in_token = true;
        } else if in_token {
            flush(&mut token, &mut out);
            in_token = false;
        }
    }
    flush(&mut token, &mut out);
    out
}

pub fn shape_bits(
    input: &DetectInput<'_>,
    has_tracking: bool,
    has_order: bool,
    has_schema: bool,
) -> u64 {
    let mut bits = 0u64;
    if input.has_unsubscribe {
        bits |= BIT_UNSUBSCRIBE;
    }
    if has_tracking {
        bits |= BIT_TRACKING;
    }
    if has_order {
        bits |= BIT_ORDER;
    }
    if has_schema {
        bits |= BIT_SCHEMA;
    }
    if input.link_count >= 15 {
        bits |= BIT_LINK_HEAVY;
    }
    if input.body_word_count < 120 {
        bits |= BIT_SHORT_BODY;
    }
    if is_meal_domain(input.from_domain) {
        bits |= BIT_MEAL_DOMAIN;
    }
    bits
}

pub fn matches_dismissal(
    profiles: &[DeliveryDismissalProfile],
    sender_email: &str,
    subject_template: &str,
    bits: u64,
) -> bool {
    let candidate_has_tracking = (bits & BIT_TRACKING) != 0;
    let candidate_has_schema = (bits & BIT_SCHEMA) != 0;
    profiles.iter().any(|profile| {
        if !profile.sender_email.eq_ignore_ascii_case(sender_email) {
            return false;
        }
        let dismissed_had_tracking = (profile.shape_bits & BIT_TRACKING) != 0;
        let dismissed_had_schema = (profile.shape_bits & BIT_SCHEMA) != 0;
        if candidate_has_tracking && !dismissed_had_tracking {
            return false;
        }
        if candidate_has_schema && !dismissed_had_schema {
            return false;
        }
        templates_similar(&profile.subject_template, subject_template)
    })
}

fn templates_similar(a: &str, b: &str) -> bool {
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a == b {
        return true;
    }
    let wa: Vec<&str> = a.split_whitespace().collect();
    let wb: Vec<&str> = b.split_whitespace().collect();
    if wa.len() < 3 || wb.len() < 3 {
        return false;
    }
    let prefix = wa.iter().zip(wb.iter()).take_while(|(x, y)| x == y).count();
    prefix * 4 >= wa.len().max(wb.len()) * 3
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use mxr_core::id::AccountId;

    #[test]
    fn subject_template_collapses_order_numbers_and_reply_prefixes() {
        assert_eq!(
            normalize_subject_template("Re: Order #48210 confirmed"),
            "order # confirmed"
        );
        assert_eq!(
            normalize_subject_template("Order #99104 confirmed"),
            "order # confirmed"
        );
    }

    #[test]
    fn dismissal_suppresses_matching_template_without_blocking_tracked_parcels() {
        let profile = DeliveryDismissalProfile {
            id: "d1".into(),
            account_id: AccountId::new(),
            delivery_id: None,
            sender_email: "orders@shop.example".into(),
            sender_domain: "shop.example".into(),
            subject_template: "your digital receipt #".into(),
            shape_bits: BIT_ORDER,
            created_at: Utc::now(),
        };
        assert!(matches_dismissal(
            std::slice::from_ref(&profile),
            "orders@shop.example",
            "your digital receipt #",
            BIT_ORDER,
        ));
        assert!(!matches_dismissal(
            std::slice::from_ref(&profile),
            "orders@shop.example",
            "your digital receipt #",
            BIT_ORDER | BIT_TRACKING,
        ));
        assert!(!matches_dismissal(
            &[profile],
            "orders@shop.example",
            "your parcel has shipped",
            BIT_ORDER,
        ));
    }
}
