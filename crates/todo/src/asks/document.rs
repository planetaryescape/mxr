use super::candidates::inside;
use mxr_core::asks::*;
use once_cell::sync::Lazy;
use regex::Regex;

macro_rules! pattern {
    ($name:ident, $pattern:literal) => {
        pub(super) static $name: Lazy<Regex> = Lazy::new(|| crate::bounded_regex($pattern));
    };
}
pattern!(
    COMPLETE,
    r"(?i)(?-u:\b)(?:payment (?:received|confirmed|successful|complete)|has been paid|already paid|nothing outstanding|nothing to pay|no arrears|not in arrears|we have since taken it|no (?:payment|amount) (?:is )?due|now resolved|successfully retried)(?-u:\b)"
);
pattern!(
    CREDIT,
    r"(?i)(?-u:\b)(?:credit note|refund|credit balance|in credit)(?-u:\b)"
);
pattern!(
    OFFER,
    r"(?i)(?-u:\b)(?:special offer|discount|sale|save [0-9]+%|why not|if you(?:'d| would) like|set up (?:a |your )?direct debit|register (?:for|with) (?:our|the) app)(?-u:\b)"
);
pattern!(
    AUTO,
    r"(?i)(?-u:\b)(?:will be (?:collected|taken|debited|charged)|we(?:'ll| will) collect|automatically (?:paid|collected)|autopay|scheduled (?:direct debit|payment|for automatic payment)|automatic payment (?:reminder|on)|direct debit (?:will|is scheduled))(?-u:\b)"
);
pattern!(
    FAILED_DIRECT,
    r"(?i)(?-u:\b)(?:(?:payment|payout) (?:has )?(?:failed|declined|was declined|was unsuccessful)|card (?:was )?declined|unpaid direct debit)(?-u:\b)"
);
pattern!(
    UPDATE_PAYMENT_DIRECT,
    r"(?i)(?-u:\b)update your (?:card|payment details|payment method|payment information|bank details|billing information|billing details)(?-u:\b)"
);
pattern!(
    UPDATE_PAYMENT_ADVICE,
    r"(?i)(?:^\s*to update your (?:card|payment details|payment method|payment information|bank details|billing information|billing details)|(?-u:\b)(?:how to update your (?:card|payment details|payment method|payment information|bank details|billing information|billing details)|(?:sign|log) in to your account to (?:review your payment or )?update your (?:card|payment details|payment method|payment information|bank details|billing)|always go directly|never click|avoid clicking|phishing|scam|fraud))(?-u:\b)"
);
pattern!(FAILED_OF_PREFIX, r"(?i)(?-u:\b)(?:payment|payout) of ");
pattern!(
    FAILED_OF_SUFFIX,
    r"(?i)^ (?:has )?(?:failed|declined|was declined|was unsuccessful)(?-u:\b)"
);
pattern!(
    PAST,
    r"(?i)(?-u:\b)(?:last month|previously|used to|had failed|was resolved)(?-u:\b)"
);
pattern!(
    BILL_DIRECT,
    r"(?i)(?-u:\b)(?:invoice|bill|arrears of|settle (?:the |your |this )?(?:current |outstanding )?(?:arrears|balance|account|amount)|amount (?:due|owed|outstanding)|(?:payment|balance) is (?:now )?(?:due|payable)|you owe|(?-u:\b)eft(?-u:\b)|send me your half|balance (?:due|outstanding)|payment (?:is )?(?:due|overdue)|minimum (?:monthly )?payment|please pay|pay (?:by|now)|past due)(?-u:\b)"
);
pattern!(BILL_OF_PREFIX, r"(?i)(?-u:\b)(?:payment|balance) of ");
pattern!(BILL_OF_SUFFIX, r"(?i)^ is (?:now )?(?:due|payable)(?-u:\b)");
pattern!(
    STATEMENT,
    r"(?i)(?-u:\b)(?:statement|minimum (?:monthly )?payment)(?-u:\b)"
);
pattern!(
    MINIMUM,
    r"(?i)(?-u:\b)minimum (?:monthly )?(?:payment|amount)(?-u:\b)"
);
pattern!(
    OVERDUE_BILL,
    r"(?i)(?-u:\b)(?:pay your bill by|your payment is overdue|payment is past due|(?:subscription|account).{0,40}will be deleted.{0,40}(?:receive (?:your )?payment|pay))(?-u:\b)"
);
pattern!(
    NOW,
    r"(?i)(?-u:\b)(?:(?:due|payable|pay|required|needed|owed)\s+now|now\s+(?:due|payable|overdue)|immediately|overdue|past due)(?-u:\b)"
);

pattern!(
    PERSONAL_PAYMENT,
    r"(?i)(?-u:\b)(?:could you|can you|please) (?:eft|pay|transfer|send me your half)(?-u:\b)"
);
pattern!(
    ON_SITE_PAYMENT,
    r"(?i)(?-u:\b)pay (?:at the (?:meter|door|gate|desk|counter|venue|till)|on (?:arrival|delivery|the day))(?-u:\b)"
);

pub(super) fn is_failed(text: &str) -> bool {
    FAILED_DIRECT.is_match(text)
        || (UPDATE_PAYMENT_DIRECT.is_match(text) && !UPDATE_PAYMENT_ADVICE.is_match(text))
        || crate::find_bounded_gap(text, &FAILED_OF_PREFIX, &FAILED_OF_SUFFIX, 1, 90, |ch| {
            !matches!(ch, '!' | '?' | '\n')
        })
        .is_some()
}

pub(super) fn is_bill(text: &str) -> bool {
    BILL_DIRECT.is_match(text)
        || crate::find_bounded_gap(text, &BILL_OF_PREFIX, &BILL_OF_SUFFIX, 1, 80, |ch| {
            !matches!(ch, '!' | '?' | '\n')
        })
        .is_some()
}

pub(super) fn read(
    text: &str,
    zone: usize,
    span: &AskSpan,
    facts: &AskFacts,
    reply_capable: bool,
) -> DocumentReading {
    let has = |regex: &Regex| regex.is_match(text);
    let (mut kind, mut status) = if has(&COMPLETE) {
        (DocumentKind::PaymentConfirmation, PaymentStatus::Complete)
    } else if has(&CREDIT) {
        (DocumentKind::Credit, PaymentStatus::Credit)
    } else if has(&OFFER) {
        (DocumentKind::Offer, PaymentStatus::None)
    } else if has(&AUTO) {
        (DocumentKind::AutomaticPayment, PaymentStatus::Automatic)
    } else if is_failed(text) {
        (
            DocumentKind::FailedPayment,
            if has(&PAST) {
                PaymentStatus::Complete
            } else {
                PaymentStatus::Failed
            },
        )
    } else if is_bill(text) {
        (
            if has(&STATEMENT) {
                DocumentKind::Statement
            } else {
                DocumentKind::Bill
            },
            if has(&NOW) {
                PaymentStatus::PastDue
            } else {
                PaymentStatus::Due
            },
        )
    } else {
        (DocumentKind::Other, PaymentStatus::None)
    };
    let amounts: Vec<_> = facts
        .amounts
        .iter()
        .filter(|a| inside(zone, span, a.zone, &a.span))
        .collect();
    if matches!(kind, DocumentKind::Bill | DocumentKind::Statement)
        && !amounts.is_empty()
        && amounts.iter().all(|a| a.minor <= 0)
    {
        kind = DocumentKind::Credit;
        status = PaymentStatus::Credit;
    }
    let unique_positive = amounts.first().is_some_and(|first| {
        first.minor > 0
            && amounts
                .iter()
                .all(|a| a.minor == first.minor && a.currency == first.currency)
    });
    let dates: Vec<_> = facts
        .dates
        .iter()
        .filter(|d| inside(zone, span, d.zone, &d.span))
        .collect();
    let has_date = dates
        .first()
        .is_some_and(|first| dates.iter().all(|d| d.at == first.at));
    let required_fields_present = match kind {
        DocumentKind::Bill => {
            (unique_positive && (has_date || has(&NOW)))
                || (has(&OVERDUE_BILL) && (has_date || has(&NOW)))
                || (reply_capable && has(&PERSONAL_PAYMENT) && !has(&ON_SITE_PAYMENT))
        }
        DocumentKind::Statement => unique_positive && has_date && has(&MINIMUM),
        DocumentKind::FailedPayment => status == PaymentStatus::Failed,
        _ => false,
    };
    DocumentReading {
        kind,
        status,
        required_fields_present,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_and_bill_enforce_gap_caps() {
        let ok_failed = format!("Payment of {} failed", "a".repeat(90));
        assert!(is_failed(&ok_failed));
        let over_failed = format!("Payment of {} failed", "a".repeat(91));
        assert!(!is_failed(&over_failed));
        assert!(!is_failed("Payment of £50! failed"));

        let ok_bill = format!("Balance of {} is due", "a".repeat(80));
        assert!(is_bill(&ok_bill));
        let over_bill = format!("Balance of {} is due", "a".repeat(81));
        assert!(!is_bill(&over_bill));
        assert!(!is_bill("Balance of £50\nis due"));
    }
}
