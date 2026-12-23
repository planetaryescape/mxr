use once_cell::sync::Lazy;
use regex::Regex;
use serde::{Deserialize, Serialize};
use url::Url;

pub const CONFIRMATION_NOTICE: &str =
    "Check every detail against the original email or attachment before you pay.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaymentSourceKind {
    EmailBody,
    AttachmentPdf,
    AttachmentText,
    AttachmentUnsupported,
}

impl PaymentSourceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::EmailBody => "email_body",
            Self::AttachmentPdf => "attachment_pdf",
            Self::AttachmentText => "attachment_text",
            Self::AttachmentUnsupported => "attachment_unsupported",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaymentSourcePage {
    pub page: Option<u32>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaymentSourceDoc {
    pub kind: PaymentSourceKind,
    pub label: String,
    pub filename: Option<String>,
    pub attachment_index: Option<u32>,
    pub pages: Vec<PaymentSourcePage>,
    pub unreadable_reason: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PaymentExtractInput {
    pub sender_display: Option<String>,
    pub sender_email: Option<String>,
    pub subject: Option<String>,
    pub todo_amount_display: Option<String>,
    pub todo_counterparty: Option<String>,
    pub todo_due_label: Option<String>,
    pub sources: Vec<PaymentSourceDoc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaymentFieldKind {
    Payee,
    BankName,
    AccountNumber,
    BranchCode,
    SortCode,
    RoutingNumber,
    Bsb,
    Iban,
    BicSwift,
    Reference,
    Amount,
    DueDate,
    PaymentUrl,
}

impl PaymentFieldKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Payee => "payee",
            Self::BankName => "bank_name",
            Self::AccountNumber => "account_number",
            Self::BranchCode => "branch_code",
            Self::SortCode => "sort_code",
            Self::RoutingNumber => "routing_number",
            Self::Bsb => "bsb",
            Self::Iban => "iban",
            Self::BicSwift => "bic_swift",
            Self::Reference => "reference",
            Self::Amount => "amount",
            Self::DueDate => "due_date",
            Self::PaymentUrl => "payment_url",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Payee => "Payee",
            Self::BankName => "Bank",
            Self::AccountNumber => "Account number",
            Self::BranchCode => "Branch code",
            Self::SortCode => "Sort code",
            Self::RoutingNumber => "Routing number",
            Self::Bsb => "BSB",
            Self::Iban => "IBAN",
            Self::BicSwift => "BIC / SWIFT",
            Self::Reference => "Payment reference",
            Self::Amount => "Amount",
            Self::DueDate => "Due date",
            Self::PaymentUrl => "Payment link",
        }
    }

    fn sort_rank(self) -> u8 {
        match self {
            Self::Amount => 0,
            Self::Reference => 1,
            Self::Payee => 2,
            Self::BankName => 3,
            Self::AccountNumber => 4,
            Self::SortCode => 5,
            Self::BranchCode => 6,
            Self::Bsb => 7,
            Self::RoutingNumber => 8,
            Self::Iban => 9,
            Self::BicSwift => 10,
            Self::DueDate => 11,
            Self::PaymentUrl => 12,
        }
    }

    fn conflict_sensitive(self) -> bool {
        matches!(
            self,
            Self::AccountNumber
                | Self::Iban
                | Self::SortCode
                | Self::BranchCode
                | Self::RoutingNumber
                | Self::Bsb
                | Self::Amount
                | Self::Reference
                | Self::Payee
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtractedPaymentField {
    pub kind: PaymentFieldKind,
    pub label: String,
    pub value: String,
    pub source_kind: String,
    pub source_label: String,
    pub attachment_index: Option<u32>,
    pub page: Option<u32>,
    pub quote: String,
    pub verified: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaymentSourceChecked {
    pub source_kind: String,
    pub label: String,
    pub attachment_index: Option<u32>,
    pub pages_checked: u32,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaymentDetailsExtraction {
    pub confirmation_notice: String,
    pub fields: Vec<ExtractedPaymentField>,
    pub warnings: Vec<String>,
    pub sources_checked: Vec<PaymentSourceChecked>,
    pub has_conflicts: bool,
    pub auto_collected_notice: bool,
}

#[derive(Debug, Clone)]
struct Candidate {
    kind: PaymentFieldKind,
    value: String,
    norm: String,
    priority: u8,
    source_kind: PaymentSourceKind,
    source_label: String,
    attachment_index: Option<u32>,
    page: Option<u32>,
    quote: String,
    verified: bool,
}

struct LineCtx<'a> {
    source_kind: PaymentSourceKind,
    source_label: &'a str,
    attachment_index: Option<u32>,
    page: Option<u32>,
}

static RE_IBAN: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\b([A-Z]{2}\d{2}(?:[\s-]?[A-Z0-9]){10,30})\b").expect("valid iban regex")
});

static RE_BIC: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)(?:\b(?:bic\s*/\s*swift|swift\s*/\s*bic|swift\s*code|bic\s*code|swift|bic)\b)\s*[:#\-]?\s*([A-Z]{6}[A-Z0-9]{2}(?:[A-Z0-9]{3})?)\b")
        .expect("valid bic regex")
});

static RE_SORT_CODE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)(?:\b(?:branch\s+)?sort[\s\-]?code\b|\bs/c\b)\s*[:#\-]?\s*(\d{2}[\s\-]?\d{2}[\s\-]?\d{2})\b")
        .expect("valid sort code regex")
});

static RE_BSB: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\bbsb(?:\s*(?:code|number|no\.?|#))?\b\s*[:#\-]?\s*(\d{3}[\s\-]?\d{3})\b")
        .expect("valid bsb regex")
});

static RE_ROUTING: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\b(?:(?:aba|ach|wire|bank|fedwire)\s+)?routing(?:\s*(?:number|no\.?|#))?\b\s*[:#\-]?\s*(\d{9})\b|\baba(?:\s*(?:number|no\.?|#))?\s*[:#\-]\s*(\d{9})\b")
        .expect("valid routing regex")
});

static RE_BRANCH_CODE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\b(?:universal\s+)?(?:branch\s*code|clearing\s*code|branch\s*(?:no\.?|number|#)|biller\s*code|transit\s*(?:number|no\.?|#))\b\s*[:#\-]?\s*(\d{3}\s\d{3}|\d{5,8})\b")
        .expect("valid branch code regex")
});

static RE_ACCOUNT_NUM: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\b(?:bank\s+account(?:\s*(?:number|no\.?|#))?|account\s*(?:number|no\.?|#)|acc(?:t)?\.?\s*(?:number|no\.?|#)|a/c\s*(?:number|no\.?|#)?|kontonummer|account\s*:)\s*[:#\-]?\s*([0-9][0-9\s\-]{5,19}[0-9])\b")
        .expect("valid account number regex")
});

static RE_MASKED_ACCOUNT: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)(?:\*{2,}|x{2,}|ending\s+in)\s*\d{3,6}").expect("valid masked account regex")
});

static RE_BANK_NAME: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)(?:\b(?:bank\s*name|banking\s*institution|financial\s*institution|kreditinstitut|bank)\s*[:\-]\s*([^\r\n|;]+)|\bbank\s+([A-Z][A-Za-z0-9&.'\- ]{1,32}?)\s+(?:branch\s*code|sort[\s\-]?code|account\s*(?:number|no\.?|#)|iban|routing|bsb)\b)")
        .expect("valid bank name regex")
});

static RE_KNOWN_BANK_INLINE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\b(First National Bank|Standard Bank|ABSA Bank|Nedbank|Capitec Bank|Investec Bank|Discovery Bank|TymeBank|Barclays Bank|HSBC|Lloyds Bank|NatWest|Santander|Monzo|Starling Bank|Deutsche Bank|Commerzbank|BNP Paribas|ING Bank|ABN AMRO|Rabobank|PostFinance|JPMorgan Chase|Bank of America|Wells Fargo|Citibank|Commonwealth Bank|ANZ Bank|Westpac|National Australia Bank|Royal Bank of Canada|TD Bank)\b")
        .expect("valid known bank inline regex")
});

static RE_ENTITY_BEFORE_BANK: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\b([A-Z][A-Za-z0-9&.'\- ]{2,50}?\s+(?:\(PTY\)\s*LTD|PTY\s*LTD|LIMITED|LTD\.?|TRUST|LLP|LLC|INC\.?|GMBH|B\.V\.))\s+(?:First National Bank|Standard Bank|ABSA|Nedbank|Capitec|Investec|Barclays|HSBC|Lloyds|NatWest|Santander|Deutsche Bank|Commonwealth Bank)\b")
        .expect("valid entity before bank regex")
});

static RE_PAYEE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\b(?:account\s*(?:name|holder)|beneficiary(?:\s*name)?|payee(?:\s*name)?|payable\s+to|make\s+(?:cheques?|checks?|payments?)\s+payable\s+to|in\s+favou?r\s+of|kontoinhaber|empf(?:ä|ae)nger|titulaire(?:\s+du\s+compte)?|rekeninghouder|recipient\s*name)\s*[:\-]\s*([^\r\n|;]+)")
        .expect("valid payee regex")
});

static RE_REF_EXPLICIT: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\b(?:payment\s+ref(?:erence)?|beneficiary\s+ref(?:erence)?|eft\s+ref(?:erence)?|deposit\s+ref(?:erence)?|transfer\s+ref(?:erence)?|bank\s+ref(?:erence)?|levy\s+ref(?:erence)?|structured\s+ref(?:erence)?|customer\s+ref(?:erence)?(?:\s+number)?|crn|verwendungszweck|zahlungsreferenz|r(?:é|e)f(?:é|e)rence(?:\s+de\s+paiement)?|betalingskenmerk|account\s+ref(?:erence)?)\b(?:\s*(?:number|no\.?|#))?\s*[:\-]?\s*([^\r\n|;]+)")
        .expect("valid explicit reference regex")
});

static RE_REF_PROSE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)(?:\b(?:using|use|quote|with|enter|include)\s+(?:the\s+|your\s+)?(?:payment\s+|beneficiary\s+|eft\s+|account\s+)?ref(?:erence)?\s*(?:number|no\.?|#)?\s*[:\-]?\s*([A-Za-z0-9+][A-Za-z0-9\-_/.+]{2,32})|\b(?:quote|use|enter|include)\s+([A-Za-z0-9][A-Za-z0-9\-_/.]{2,32})\s+as\s+(?:your\s+|the\s+)?(?:payment\s+|beneficiary\s+|eft\s+)?ref(?:erence)?\b|\(\s*([A-Za-z0-9][A-Za-z0-9\-_/.]{2,32})\s*\)\s+as\s+(?:your\s+|the\s+)?(?:payment\s+|beneficiary\s+|eft\s+)?ref(?:erence)?\b)")
        .expect("valid prose reference regex")
});

static RE_REF_GENERIC: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\b(?:your\s+ref(?:erence)?|ref(?:erence)?(?:\s*(?:number|no\.?|#))?|memo)\s*[:\-]\s*([^\r\n|;]+)")
        .expect("valid generic reference regex")
});

static RE_REF_INVOICE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\b(?:invoice\s*(?:number|no\.?|#|ref(?:erence)?)|rechnungsnummer|statement\s*(?:number|no\.?|#))\s*[:\-]?\s*([A-Za-z0-9][A-Za-z0-9\-_/.]{2,28})")
        .expect("valid invoice reference regex")
});

static RE_AMOUNT_LABELLED: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\b(?:total\s+amount\s+due|amount\s+due|balance\s+due|total\s+due|amount\s+payable|total\s+payable|total\s+to\s+pay|totaal\s+te\s+betalen|te\s+betalen|montant\s+(?:à\s+payer|total)|payment\s+amount|invoice\s+total|grand\s+total|amount\s+owing|please\s+(?:pay|settle|transfer)|gesamtsumme|gesamtbetrag|rechnungsbetrag|betrag|total)\b(?:\s+(?:on|by|before)\s+[0-9A-Za-z./\-]{4,20})?[^0-9£€$A-Za-z]{0,12}(?:(ZAR|GBP|EUR|USD|AUD|CAD|CHF|NZD|R|£|€|\$)\s*([0-9]{1,3}(?:[,.\u{00A0}\u{202F} ][0-9]{3})+(?:[.,][0-9]{1,2})?|[0-9]+(?:[.,][0-9]{1,2})?)\b|\b([0-9]{1,3}(?:[,.\u{00A0}\u{202F} ][0-9]{3})+(?:[.,][0-9]{1,2})?|[0-9]+(?:[.,][0-9]{1,2})?)\s*(ZAR|GBP|EUR|USD|AUD|CAD|CHF|NZD|£|€|\$))")
        .expect("valid amount regex")
});

static RE_DUE_DATE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\b(?:due\s+date|payment\s+due(?:\s+(?:on|by|date))?|(?:pay|settle)\s+(?:[^\r\n]{0,28}\s+)?(?:by|before|on)|due\s+(?:by|on)|f(?:ä|ae)llig\s+am|zahlbar\s+bis|vervaldatum|betaaldatum|date\s+d['’]?(?:é|e)ch(?:é|e)ance)\b\s*[:\-]?\s*(\d{4}-\d{2}-\d{2}|\d{1,2}[./-]\d{1,2}[./-]\d{2,4}|\d{1,2}\s+(?:Jan(?:uary)?|Feb(?:ruary)?|Mar(?:ch)?|Apr(?:il)?|May|Jun(?:e)?|Jul(?:y)?|Aug(?:ust)?|Sep(?:t(?:ember)?)?|Oct(?:ober)?|Nov(?:ember)?|Dec(?:ember)?)\s+\d{2,4}|(?:Jan(?:uary)?|Feb(?:ruary)?|Mar(?:ch)?|Apr(?:il)?|May|Jun(?:e)?|Jul(?:y)?|Aug(?:ust)?|Sep(?:t(?:ember)?)?|Oct(?:ober)?|Nov(?:ember)?|Dec(?:ember)?)\s+\d{1,2},?\s+\d{2,4})")
        .expect("valid due date regex")
});

static RE_URL: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"https?://[^\s<>()"'\]]+"#).expect("valid url regex"));

static RE_AUTO_COLLECT: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\b(?:collected\s+automatically(?:\s+by\s+direct\s+debit)?|taken\s+automatically\s+by\s+direct\s+debit|will\s+be\s+debited\s+automatically|automatically\s+charged\s+to\s+your|do\s+not\s+(?:make\s+a\s+)?(?:manual\s+)?pay|no\s+action\s+(?:is\s+)?(?:needed|required).*direct\s+debit|direct\s+debit.*no\s+action\s+(?:is\s+)?(?:needed|required)|auto[\s\-]?pay\s+is\s+(?:enabled|active|scheduled)|paid\s+in\s+full|payment\s+has\s+already\s+been\s+received)\b")
        .expect("valid auto collect regex")
});

static RE_BEC_BANK_CHANGE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\b(?:(?:our|my|the)\s+bank(?:ing)?\s+(?:details|account)\s+(?:have|has)\s+changed|changed\s+(?:our|my)\s+bank(?:ing)?\s+(?:details|account)|updated\s+(?:our|my)\s+bank(?:ing)?\s+(?:details|account)|use\s+this\s+new\s+bank\s+account|pay\s+into\s+(?:our|this)\s+new\s+account|new\s+bank\s+account\s+instead|disregard\s+(?:our\s+)?previous\s+bank)\b")
        .expect("valid bec bank change regex")
});

static RE_INLINE_STOP: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)(?:\s{2,}|\s*[·•|]\s*|\s+\b(?:total(?:\s+amount)?\s+(?:due|payable)|amount\s+(?:due|payable|owing)|balance\s+due|payment\s+(?:due|ref(?:erence)?|amount)|beneficiary(?:\s+(?:name|ref(?:erence)?))?|eft\s+ref(?:erence)?|branch\s+code|sort[\s\-]?code|routing\s+(?:number|no\.?|#)|bsb\s+(?:code|number)|account\s+(?:number|no\.?|#|name|holder|type|ref(?:erence)?)|acc\.?\s*no|iban|bic\s*code|swift\s*code|due\s+date|bank\s+name|payable\s+to)\b\s*[:#\-]?|\s+\b(?:branch|routing|bsb|account|bic|swift|ref(?:erence)?|amount|bank|payee|invoice|tel|phone|vat|reg(?:\s+no)?)\s*[:#\-])")
        .expect("valid inline stop regex")
});

static RE_PAYMENT_URL_CONTEXT: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?i)\b(?:pay|payment|invoice|billing|statement|checkout|portal|settle|remit|online)\b",
    )
    .expect("valid payment url context regex")
});

static RE_NON_PAYMENT_URL: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)(?:unsubscribe|optout|opt-out|privacy|terms|cookie|youtube\.com|youtu\.be|twitter\.com|x\.com|facebook\.com|instagram\.com|linkedin\.com|mailto:|\.png$|\.jpg$|\.jpeg$|\.gif$|\.svg$)")
        .expect("valid non-payment url regex")
});

const SHORTENER_HOSTS: &[&str] = &[
    "bit.ly",
    "tinyurl.com",
    "t.co",
    "goo.gl",
    "ow.ly",
    "is.gd",
    "buff.ly",
    "rebrand.ly",
    "rb.gy",
    "shorturl.at",
    "cutt.ly",
    "tiny.cc",
];

const KNOWN_PAYMENT_HOSTS: &[&str] = &[
    "stripe.com",
    "gocardless.com",
    "paypal.com",
    "wise.com",
    "xero.com",
    "intuit.com",
    "quickbooks.com",
    "payfast.co.za",
    "peachpayments.com",
    "snapscan.co.za",
    "ozow.com",
    "yoco.com",
    "square.site",
    "squareup.com",
    "chargebee.com",
    "paddle.com",
    "bill.com",
    "gov.uk",
];

const NON_BANK_WORDS: &[&str] = &[
    "transfer",
    "details",
    "account",
    "statement",
    "card",
    "payment",
    "payments",
    "holidays",
    "holiday",
    "wire",
    "eft",
    "bacs",
    "sepa",
];

const REF_STOPWORDS: &[&str] = &[
    "the",
    "your",
    "this",
    "that",
    "attached",
    "below",
    "above",
    "number",
    "no",
    "code",
    "is",
    "as",
    "for",
    "please",
    "required",
    "when",
    "making",
    "payment",
    "details",
    "provided",
    "shown",
    "listed",
    "supplied",
    "indicated",
    "specified",
    "given",
    "stated",
    "printed",
    "quoted",
    "found",
    "included",
    "must",
    "will",
    "should",
];

pub fn extract(input: &PaymentExtractInput) -> PaymentDetailsExtraction {
    let mut candidates: Vec<Candidate> = Vec::new();
    let mut sources_checked: Vec<PaymentSourceChecked> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut auto_collected = false;
    let mut bec_bank_change = false;

    for doc in &input.sources {
        if doc.kind == PaymentSourceKind::AttachmentUnsupported {
            sources_checked.push(PaymentSourceChecked {
                source_kind: doc.kind.as_str().to_string(),
                label: doc.label.clone(),
                attachment_index: doc.attachment_index,
                pages_checked: 0,
                status: "unsupported_format".to_string(),
            });
            warnings.push(format!(
                "Attachment {} is not a PDF or text file. Open it directly to check if it contains payment details.",
                doc.label
            ));
            continue;
        }
        if let Some(reason) = &doc.unreadable_reason {
            sources_checked.push(PaymentSourceChecked {
                source_kind: doc.kind.as_str().to_string(),
                label: doc.label.clone(),
                attachment_index: doc.attachment_index,
                pages_checked: 0,
                status: "unreadable".to_string(),
            });
            warnings.push(format!(
                "Could not read {} ({reason}). Open the file directly to check payment details.",
                doc.label
            ));
            continue;
        }

        let non_empty_pages: u32 = doc
            .pages
            .iter()
            .filter(|p| !p.text.trim().is_empty())
            .count() as u32;

        if doc.kind == PaymentSourceKind::AttachmentPdf && non_empty_pages == 0 {
            sources_checked.push(PaymentSourceChecked {
                source_kind: doc.kind.as_str().to_string(),
                label: doc.label.clone(),
                attachment_index: doc.attachment_index,
                pages_checked: doc.pages.len() as u32,
                status: "scanned_or_empty".to_string(),
            });
            warnings.push(format!(
                "No readable text found in {} (it may be scanned or image-only). Open the PDF directly to check payment details.",
                doc.label
            ));
            continue;
        }

        sources_checked.push(PaymentSourceChecked {
            source_kind: doc.kind.as_str().to_string(),
            label: doc.label.clone(),
            attachment_index: doc.attachment_index,
            pages_checked: non_empty_pages.max(u32::from(!doc.pages.is_empty())),
            status: "checked".to_string(),
        });

        for page in &doc.pages {
            if RE_AUTO_COLLECT.is_match(&page.text) {
                auto_collected = true;
            }
            if RE_BEC_BANK_CHANGE.is_match(&page.text) {
                bec_bank_change = true;
            }
            let source_label = match (&doc.filename, page.page) {
                (Some(name), Some(num)) => format!("{name} · page {num}"),
                (Some(name), None) => name.clone(),
                (None, Some(num)) => format!("{} · page {num}", doc.label),
                (None, None) => doc.label.clone(),
            };
            let ctx = LineCtx {
                source_kind: doc.kind,
                source_label: &source_label,
                attachment_index: doc.attachment_index,
                page: page.page,
            };
            extract_from_page(
                &page.text,
                &ctx,
                input.sender_email.as_deref(),
                &mut candidates,
                &mut warnings,
            );
        }
    }

    if bec_bank_change {
        warnings.push(
            "Security warning: this email claims changed bank details. Verify the new account through a trusted phone number or known channel before paying."
                .to_string(),
        );
    }

    if auto_collected {
        warnings.push(
            "This email mentions automatic collection (Direct Debit, auto-pay, or already paid). Confirm a manual payment is needed before transferring money."
                .to_string(),
        );
    }

    let (mut fields, mut has_conflicts, conflict_warnings) = reconcile_candidates(candidates);
    warnings.extend(conflict_warnings);

    if let Some((todo_disp, todo_norm)) = input
        .todo_amount_display
        .as_deref()
        .and_then(parse_display_amount)
    {
        let mut mismatch_msg: Option<String> = None;
        for f in &mut fields {
            if f.kind != PaymentFieldKind::Amount {
                continue;
            }
            if let Some((_, field_norm)) = parse_display_amount(&f.value) {
                if field_norm != todo_norm {
                    f.verified = false;
                    has_conflicts = true;
                    mismatch_msg = Some(format!(
                        "Extracted amount ({}) differs from the to-do amount ({}). Confirm the right total in the original email or attachment before paying.",
                        f.value, todo_disp
                    ));
                }
            }
        }
        if let Some(msg) = mismatch_msg {
            if !warnings.contains(&msg) {
                warnings.push(msg);
            }
        }
    }

    if bec_bank_change {
        for f in &mut fields {
            if matches!(
                f.kind,
                PaymentFieldKind::AccountNumber
                    | PaymentFieldKind::Iban
                    | PaymentFieldKind::SortCode
                    | PaymentFieldKind::BranchCode
                    | PaymentFieldKind::RoutingNumber
                    | PaymentFieldKind::Bsb
                    | PaymentFieldKind::Payee
            ) {
                f.verified = false;
            }
        }
    }

    let sender_domain = input
        .sender_email
        .as_deref()
        .and_then(registrable_domain_from_email);

    for field in &mut fields {
        if field.kind != PaymentFieldKind::PaymentUrl {
            continue;
        }
        if let Ok(parsed) = Url::parse(&field.value) {
            if let Some(host) = parsed.host_str() {
                let host_lower = host.to_ascii_lowercase();
                let link_domain = registrable_domain(&host_lower);
                if host_lower.split('.').any(|lbl| lbl.starts_with("xn--")) {
                    field.verified = false;
                    warnings.push(format!(
                        "Payment link uses an internationalized domain ({host}). Check carefully for lookalike spoofing before paying."
                    ));
                }
                if SHORTENER_HOSTS.iter().any(|h| *h == link_domain) {
                    field.verified = false;
                    warnings.push(format!(
                        "Payment link uses a shortened URL ({host}) that hides the final destination. Confirm where it leads before paying."
                    ));
                } else if let Some(sd) = sender_domain.as_deref() {
                    if link_domain != sd {
                        if KNOWN_PAYMENT_HOSTS.iter().any(|h| *h == link_domain) {
                            warnings.push(format!(
                                "Payment link uses hosted provider {host} (sender domain is {sd}). Check the payee name on the payment page."
                            ));
                        } else {
                            warnings.push(format!(
                                "Payment link domain {host} does not match sender domain {sd}. Confirm the URL before paying."
                            ));
                        }
                    }
                }
            }
        }
    }

    if fields.is_empty() && warnings.is_empty() {
        warnings.push(
            "No bank details, payment reference, or payment link found in the email or readable attachments."
                .to_string(),
        );
    }

    PaymentDetailsExtraction {
        confirmation_notice: CONFIRMATION_NOTICE.to_string(),
        fields,
        warnings,
        sources_checked,
        has_conflicts,
        auto_collected_notice: auto_collected,
    }
}

fn split_pipe_cells(line: &str) -> Vec<&str> {
    line.split('|')
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .collect()
}

fn extract_from_page(
    text: &str,
    ctx: &LineCtx<'_>,
    sender_email: Option<&str>,
    out: &mut Vec<Candidate>,
    warnings: &mut Vec<String>,
) {
    let raw_lines: Vec<&str> = text.lines().collect();
    let mut idx = 0;
    while idx < raw_lines.len() {
        let raw = raw_lines[idx].trim();
        if raw.is_empty() || is_markdown_separator(raw) {
            idx += 1;
            continue;
        }

        if raw.contains('|') {
            let headers = split_pipe_cells(raw);
            let next_is_sep = raw_lines
                .get(idx + 1)
                .is_some_and(|l| is_markdown_separator(l.trim()));
            if next_is_sep && headers.len() >= 2 {
                let is_horizontal_payment_table = headers.len() >= 3
                    || headers.iter().filter(|h| is_standalone_label(h)).count() >= 2;
                if is_horizontal_payment_table {
                    let mut r = idx + 2;
                    while r < raw_lines.len() {
                        let row_raw = raw_lines[r].trim();
                        if !row_raw.contains('|') || is_markdown_separator(row_raw) {
                            break;
                        }
                        let row_cells = split_pipe_cells(row_raw);
                        for (col_ix, hdr) in headers.iter().enumerate() {
                            if let Some(val) = row_cells.get(col_ix) {
                                let pair = format!("{}: {val}", hdr.trim_end_matches(':'));
                                let quote = compact_quote(&format!("{hdr}: {val}"));
                                extract_from_line(&pair, &quote, ctx, sender_email, out, warnings);
                            }
                        }
                        r += 1;
                    }
                    idx = r;
                    continue;
                }
                idx += 2;
                continue;
            }
            if headers.len() >= 2 {
                let mut c = 0;
                while c + 1 < headers.len() {
                    let pair = format!("{}: {}", headers[c].trim_end_matches(':'), headers[c + 1]);
                    extract_from_line(&pair, raw, ctx, sender_email, out, warnings);
                    c += 2;
                }
                extract_from_line(raw, raw, ctx, sender_email, out, warnings);
                idx += 1;
                continue;
            }
        }

        if is_standalone_label(raw) {
            if let Some(next_raw) = raw_lines
                .get(idx + 1)
                .map(|l| l.trim())
                .filter(|l| !l.is_empty())
            {
                let joined = format!("{}: {next_raw}", raw.trim_end_matches(':'));
                let quote = compact_quote(&format!("{raw} {next_raw}"));
                extract_from_line(&joined, &quote, ctx, sender_email, out, warnings);
            }
        }

        extract_from_line(raw, raw, ctx, sender_email, out, warnings);
        idx += 1;
    }
}

fn extract_from_line(
    line: &str,
    quote_src: &str,
    ctx: &LineCtx<'_>,
    sender_email: Option<&str>,
    out: &mut Vec<Candidate>,
    warnings: &mut Vec<String>,
) {
    let quote = compact_quote(quote_src);

    for cap in RE_IBAN.captures_iter(line) {
        if let Some(m) = cap.get(1) {
            let raw_iban = m.as_str();
            if let Some((formatted, norm)) = validate_and_format_iban(raw_iban) {
                push_candidate(
                    out,
                    PaymentFieldKind::Iban,
                    formatted,
                    norm,
                    3,
                    ctx,
                    &quote,
                    true,
                );
            }
        }
    }

    for cap in RE_BIC.captures_iter(line) {
        if let Some(m) = cap.get(1) {
            let code = m.as_str().trim().to_ascii_uppercase();
            if valid_bic(&code) {
                push_candidate(
                    out,
                    PaymentFieldKind::BicSwift,
                    code.clone(),
                    code,
                    3,
                    ctx,
                    &quote,
                    true,
                );
            }
        }
    }

    for cap in RE_SORT_CODE.captures_iter(line) {
        if let Some(m) = cap.get(1) {
            let digits = only_digits(m.as_str());
            if digits.len() == 6 {
                let formatted = format!("{}-{}-{}", &digits[0..2], &digits[2..4], &digits[4..6]);
                push_candidate(
                    out,
                    PaymentFieldKind::SortCode,
                    formatted,
                    digits,
                    3,
                    ctx,
                    &quote,
                    true,
                );
            }
        }
    }

    for cap in RE_BSB.captures_iter(line) {
        if let Some(m) = cap.get(1) {
            let digits = only_digits(m.as_str());
            if digits.len() == 6 {
                let formatted = format!("{}-{}", &digits[0..3], &digits[3..6]);
                push_candidate(
                    out,
                    PaymentFieldKind::Bsb,
                    formatted,
                    digits,
                    3,
                    ctx,
                    &quote,
                    true,
                );
            }
        }
    }

    for cap in RE_ROUTING.captures_iter(line) {
        if let Some(m) = cap.get(1).or_else(|| cap.get(2)) {
            let digits = only_digits(m.as_str());
            if digits.len() == 9 {
                let valid_aba = aba_checksum_ok(&digits);
                push_candidate(
                    out,
                    PaymentFieldKind::RoutingNumber,
                    digits.clone(),
                    digits,
                    3,
                    ctx,
                    &quote,
                    valid_aba,
                );
            }
        }
    }

    for cap in RE_BRANCH_CODE.captures_iter(line) {
        if let Some(m) = cap.get(1) {
            let digits = only_digits(m.as_str());
            if (5..=8).contains(&digits.len()) {
                push_candidate(
                    out,
                    PaymentFieldKind::BranchCode,
                    digits.clone(),
                    digits,
                    3,
                    ctx,
                    &quote,
                    true,
                );
            }
        }
    }

    if !RE_MASKED_ACCOUNT.is_match(line) && !looks_like_non_bank_id_line(line) {
        for cap in RE_ACCOUNT_NUM.captures_iter(line) {
            if let Some(m) = cap.get(1) {
                let raw_val = m.as_str().trim();
                let digits = only_digits(raw_val);
                if (6..=18).contains(&digits.len()) && !looks_like_date_or_phone(raw_val, line) {
                    push_candidate(
                        out,
                        PaymentFieldKind::AccountNumber,
                        digits.clone(),
                        digits,
                        3,
                        ctx,
                        &quote,
                        true,
                    );
                }
            }
        }
    }

    let mut matched_bank_name = false;
    for cap in RE_BANK_NAME.captures_iter(line) {
        if let Some(m) = cap.get(1).or_else(|| cap.get(2)) {
            if let Some(val) = clean_text_value(m.as_str(), 64) {
                let lower = val.to_ascii_lowercase();
                if !NON_BANK_WORDS.contains(&lower.as_str())
                    && !lower.starts_with("transfer")
                    && !lower.starts_with("details")
                    && !lower.starts_with("account")
                    && val.chars().any(char::is_alphabetic)
                {
                    push_candidate(
                        out,
                        PaymentFieldKind::BankName,
                        val.clone(),
                        lower,
                        2,
                        ctx,
                        &quote,
                        true,
                    );
                    matched_bank_name = true;
                }
            }
        }
    }
    if !matched_bank_name
        && (RE_ACCOUNT_NUM.is_match(line)
            || RE_BRANCH_CODE.is_match(line)
            || RE_SORT_CODE.is_match(line)
            || RE_IBAN.is_match(line))
    {
        if let Some(cap) = RE_KNOWN_BANK_INLINE.captures(line) {
            if let Some(m) = cap.get(1) {
                let bank_val = collapse_ws(m.as_str());
                let lower = bank_val.to_ascii_lowercase();
                push_candidate(
                    out,
                    PaymentFieldKind::BankName,
                    bank_val,
                    lower,
                    2,
                    ctx,
                    &quote,
                    true,
                );
            }
        }
        if let Some(cap) = RE_ENTITY_BEFORE_BANK.captures(line) {
            if let Some(m) = cap.get(1) {
                if let Some(payee_val) = clean_text_value(m.as_str(), 80) {
                    let lower = payee_val.to_ascii_lowercase();
                    push_candidate(
                        out,
                        PaymentFieldKind::Payee,
                        payee_val,
                        lower,
                        1,
                        ctx,
                        &quote,
                        true,
                    );
                }
            }
        }
    }

    for cap in RE_PAYEE.captures_iter(line) {
        if let Some(m) = cap.get(1) {
            if let Some(val) = clean_text_value(m.as_str(), 80) {
                let lower = val.to_ascii_lowercase();
                if val.chars().any(char::is_alphabetic)
                    && !lower.starts_with("number")
                    && !lower.starts_with("details")
                    && !lower.starts_with("type")
                {
                    push_candidate(
                        out,
                        PaymentFieldKind::Payee,
                        val.clone(),
                        lower,
                        2,
                        ctx,
                        &quote,
                        true,
                    );
                }
            }
        }
    }

    let mut matched_explicit_ref = false;
    for cap in RE_REF_EXPLICIT.captures_iter(line) {
        if let Some(m) = cap.get(1) {
            if let Some(val) = clean_reference_value(m.as_str()) {
                let norm = norm_ref(&val);
                push_candidate(
                    out,
                    PaymentFieldKind::Reference,
                    val,
                    norm,
                    4,
                    ctx,
                    &quote,
                    true,
                );
                matched_explicit_ref = true;
            }
        }
    }
    if !matched_explicit_ref {
        for cap in RE_REF_PROSE.captures_iter(line) {
            if let Some(m) = cap.get(1).or_else(|| cap.get(2)).or_else(|| cap.get(3)) {
                if let Some(val) = clean_reference_value(m.as_str()) {
                    let norm = norm_ref(&val);
                    push_candidate(
                        out,
                        PaymentFieldKind::Reference,
                        val,
                        norm,
                        3,
                        ctx,
                        &quote,
                        true,
                    );
                    matched_explicit_ref = true;
                }
            }
        }
    }
    if !matched_explicit_ref {
        for cap in RE_REF_GENERIC.captures_iter(line) {
            if let Some(m) = cap.get(1) {
                if let Some(val) = clean_reference_value(m.as_str()) {
                    let norm = norm_ref(&val);
                    push_candidate(
                        out,
                        PaymentFieldKind::Reference,
                        val,
                        norm,
                        2,
                        ctx,
                        &quote,
                        true,
                    );
                    matched_explicit_ref = true;
                }
            }
        }
    }
    if !matched_explicit_ref {
        for cap in RE_REF_INVOICE.captures_iter(line) {
            if let Some(m) = cap.get(1) {
                if let Some(val) = clean_reference_value(m.as_str()) {
                    let norm = norm_ref(&val);
                    push_candidate(
                        out,
                        PaymentFieldKind::Reference,
                        val,
                        norm,
                        1,
                        ctx,
                        &quote,
                        false,
                    );
                }
            }
        }
    }

    for cap in RE_AMOUNT_LABELLED.captures_iter(line) {
        let (cur_raw, num_raw) = if let (Some(c), Some(n)) = (cap.get(1), cap.get(2)) {
            (c.as_str(), n.as_str())
        } else if let (Some(n), Some(c)) = (cap.get(3), cap.get(4)) {
            (c.as_str(), n.as_str())
        } else {
            continue;
        };
        if let Some((display, norm)) = normalise_currency_amount(cur_raw, num_raw) {
            let is_primary_total = {
                let low = line.to_ascii_lowercase();
                low.contains("total amount due")
                    || low.contains("amount due")
                    || low.contains("total due")
                    || low.contains("balance due")
                    || low.contains("amount payable")
                    || low.contains("total payable")
                    || low.contains("please pay")
                    || low.contains("please settle")
                    || low.contains("grand total")
                    || low.contains("invoice total")
            };
            push_candidate(
                out,
                PaymentFieldKind::Amount,
                display,
                norm,
                if is_primary_total { 3 } else { 1 },
                ctx,
                &quote,
                true,
            );
        }
    }

    for cap in RE_DUE_DATE.captures_iter(line) {
        if let Some(m) = cap.get(1) {
            let val = m.as_str().trim().trim_end_matches('.').to_string();
            let norm = val.to_ascii_lowercase();
            push_candidate(
                out,
                PaymentFieldKind::DueDate,
                val,
                norm,
                2,
                ctx,
                &quote,
                true,
            );
        }
    }

    for m in RE_URL.find_iter(line) {
        let raw_url = m.as_str().trim_end_matches(['.', ',', ';', ')', ']', '>']);
        if RE_NON_PAYMENT_URL.is_match(raw_url) {
            continue;
        }
        let Ok(parsed) = Url::parse(raw_url) else {
            continue;
        };
        let Some(host) = parsed.host_str() else {
            continue;
        };
        let host_domain = registrable_domain(host);
        let is_known_processor = KNOWN_PAYMENT_HOSTS.iter().any(|h| *h == host_domain);
        let has_pay_context =
            RE_PAYMENT_URL_CONTEXT.is_match(line) || RE_PAYMENT_URL_CONTEXT.is_match(parsed.path());
        if !has_pay_context && !is_known_processor {
            continue;
        }
        if parsed.scheme() == "http" {
            let warn = format!(
                "Skipped an insecure HTTP payment link ({host}). Never enter payment details on an unencrypted http:// page."
            );
            if !warnings.contains(&warn) {
                warnings.push(warn);
            }
            continue;
        }
        if parsed.scheme() != "https" {
            continue;
        }
        let sender_match = sender_email
            .and_then(registrable_domain_from_email)
            .is_some_and(|sd| sd == host_domain);
        push_candidate(
            out,
            PaymentFieldKind::PaymentUrl,
            raw_url.to_string(),
            raw_url.to_ascii_lowercase(),
            if sender_match || is_known_processor {
                3
            } else {
                2
            },
            ctx,
            &quote,
            sender_match,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn push_candidate(
    out: &mut Vec<Candidate>,
    kind: PaymentFieldKind,
    value: String,
    norm: String,
    priority: u8,
    ctx: &LineCtx<'_>,
    quote: &str,
    verified: bool,
) {
    out.push(Candidate {
        kind,
        value,
        norm,
        priority,
        source_kind: ctx.source_kind,
        source_label: ctx.source_label.to_string(),
        attachment_index: ctx.attachment_index,
        page: ctx.page,
        quote: quote.to_string(),
        verified,
    });
}

fn reconcile_candidates(
    candidates: Vec<Candidate>,
) -> (Vec<ExtractedPaymentField>, bool, Vec<String>) {
    let mut by_kind: Vec<(PaymentFieldKind, Vec<Candidate>)> = Vec::new();
    for cand in candidates {
        if let Some((_, list)) = by_kind.iter_mut().find(|(k, _)| *k == cand.kind) {
            list.push(cand);
        } else {
            by_kind.push((cand.kind, vec![cand]));
        }
    }
    by_kind.sort_by_key(|(k, _)| k.sort_rank());

    let mut fields: Vec<ExtractedPaymentField> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut has_conflicts = false;

    for (kind, mut list) in by_kind {
        let max_prio = list.iter().map(|c| c.priority).max().unwrap_or(0);
        if kind == PaymentFieldKind::Reference || kind == PaymentFieldKind::Amount {
            let high: Vec<Candidate> = list
                .iter()
                .filter(|c| c.priority == max_prio)
                .cloned()
                .collect();
            if !high.is_empty() {
                list = high;
            }
        }

        let mut deduped: Vec<Candidate> = Vec::new();
        for cand in list {
            if let Some(existing) = deduped.iter_mut().find(|e| e.norm == cand.norm) {
                let prefer_new = (cand.source_kind == PaymentSourceKind::AttachmentPdf
                    && existing.source_kind != PaymentSourceKind::AttachmentPdf)
                    || cand.priority > existing.priority;
                if prefer_new {
                    *existing = cand;
                }
            } else {
                deduped.push(cand);
            }
        }

        if kind.conflict_sensitive() && deduped.len() > 1 {
            has_conflicts = true;
            let first = &deduped[0];
            let second = &deduped[1];
            warnings.push(format!(
                "Conflicting {} values found: {} ({}) vs {} ({}). Confirm with the payee before paying.",
                kind.label().to_ascii_lowercase(),
                first.value,
                first.source_label,
                second.value,
                second.source_label
            ));
            for cand in deduped {
                fields.push(to_field(cand, false));
            }
        } else if let Some(best) = deduped.into_iter().next() {
            let verified = best.verified;
            fields.push(to_field(best, verified));
        }
    }

    (fields, has_conflicts, warnings)
}

fn to_field(c: Candidate, verified: bool) -> ExtractedPaymentField {
    ExtractedPaymentField {
        kind: c.kind,
        label: c.kind.label().to_string(),
        value: c.value,
        source_kind: c.source_kind.as_str().to_string(),
        source_label: c.source_label,
        attachment_index: c.attachment_index,
        page: c.page,
        quote: c.quote,
        verified,
    }
}

fn is_markdown_separator(line: &str) -> bool {
    let trimmed = line.trim();
    !trimmed.is_empty()
        && trimmed
            .chars()
            .all(|c| matches!(c, '|' | '-' | ':' | ' ' | '\t'))
}

fn is_standalone_label(line: &str) -> bool {
    let clean = line
        .trim()
        .trim_end_matches(':')
        .trim()
        .to_ascii_lowercase();
    matches!(
        clean.as_str(),
        "bank"
            | "bank name"
            | "account name"
            | "account holder"
            | "beneficiary"
            | "beneficiary name"
            | "payee"
            | "account number"
            | "account no"
            | "account no."
            | "acc no"
            | "branch code"
            | "universal branch code"
            | "sort code"
            | "routing number"
            | "aba routing"
            | "bsb"
            | "iban"
            | "bic"
            | "bic code"
            | "swift"
            | "swift code"
            | "bic/swift"
            | "swift/bic"
            | "reference"
            | "payment reference"
            | "payment ref"
            | "beneficiary reference"
            | "eft reference"
            | "account reference"
            | "verwendungszweck"
            | "amount due"
            | "total due"
            | "total amount due"
            | "balance due"
            | "due date"
            | "payment due"
    )
}

fn looks_like_non_bank_id_line(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    let has_bank_cue = lower.contains("account number")
        || lower.contains("account no")
        || lower.contains("acc no")
        || lower.contains("acct no")
        || lower.contains("a/c")
        || lower.contains("bank account")
        || lower.contains("kontonummer");
    if has_bank_cue {
        return false;
    }
    lower.contains("vat")
        || lower.contains("company reg")
        || lower.contains("registration no")
        || lower.contains("phone")
        || lower.contains("tel:")
        || lower.contains("fax")
        || lower.contains("order #")
        || lower.contains("tracking")
}

fn looks_like_date_or_phone(raw_val: &str, line: &str) -> bool {
    let trimmed = raw_val.trim();
    if trimmed.starts_with("00") && trimmed.len() >= 11 {
        return true;
    }
    let low = line.to_ascii_lowercase();
    if (low.contains("tel") || low.contains("phone") || low.contains("call "))
        && !low.contains("account")
        && !low.contains("acc")
        && !low.contains("a/c")
    {
        return true;
    }
    false
}

fn clean_text_value(raw: &str, max_len: usize) -> Option<String> {
    let mut slice = raw.trim();
    if let Some(m) = RE_INLINE_STOP.find(slice) {
        slice = &slice[..m.start()];
    }
    let mut cleaned = slice
        .trim()
        .trim_matches(['*', '_', '"', '\'', ',', ';'])
        .trim();
    let keep_dot = [
        "inc.", "ltd.", "co.", "pty.", "corp.", "llc.", "llp.", "b.v.", "n.v.", "s.a.", "a.g.",
    ]
    .iter()
    .any(|sfx| cleaned.to_ascii_lowercase().ends_with(sfx));
    if !keep_dot {
        cleaned = cleaned.trim_end_matches('.').trim();
    }
    if cleaned.len() < 2 || cleaned.len() > max_len {
        return None;
    }
    Some(collapse_ws(cleaned))
}

fn clean_reference_value(raw: &str) -> Option<String> {
    let mut slice = raw.trim();
    if let Some(m) = RE_INLINE_STOP.find(slice) {
        slice = &slice[..m.start()];
    }
    for stop in [
        " when ", " to ", " before ", " by ", " for ", " on ", " so ", " and ", " in ", " please",
        " (",
    ] {
        if let Some(pos) = slice.to_ascii_lowercase().find(stop) {
            slice = &slice[..pos];
        }
    }
    let cleaned = slice
        .trim()
        .trim_matches(['*', '_', '"', '\'', ',', ';', ':', '.'])
        .trim();
    if cleaned.len() < 2 || cleaned.len() > 36 {
        return None;
    }
    let lower = cleaned.to_ascii_lowercase();
    if REF_STOPWORDS.contains(&lower.as_str()) {
        return None;
    }
    if !cleaned.chars().any(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    if cleaned.split_whitespace().count() > 4 {
        return None;
    }
    Some(collapse_ws(cleaned))
}

fn norm_ref(val: &str) -> String {
    val.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

fn only_digits(s: &str) -> String {
    s.chars().filter(char::is_ascii_digit).collect()
}

fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn compact_quote(s: &str) -> String {
    let collapsed = collapse_ws(s);
    if collapsed.chars().count() <= 220 {
        return collapsed;
    }
    let mut out: String = collapsed.chars().take(217).collect();
    out.push_str("...");
    out
}

fn valid_bic(code: &str) -> bool {
    if code.len() != 8 && code.len() != 11 {
        return false;
    }
    let bytes = code.as_bytes();
    bytes[0..6].iter().all(u8::is_ascii_uppercase)
        && bytes[6..].iter().all(u8::is_ascii_alphanumeric)
}

fn iban_expected_len(country: &str) -> Option<usize> {
    match country {
        "AL" => Some(28),
        "AD" => Some(24),
        "AT" => Some(20),
        "BE" => Some(16),
        "BG" => Some(22),
        "CH" => Some(21),
        "CY" => Some(28),
        "CZ" => Some(24),
        "DE" => Some(22),
        "DK" => Some(18),
        "EE" => Some(20),
        "ES" => Some(24),
        "FI" => Some(18),
        "FR" => Some(27),
        "GB" => Some(22),
        "GR" => Some(27),
        "HR" => Some(21),
        "HU" => Some(28),
        "IE" => Some(22),
        "IS" => Some(26),
        "IT" => Some(27),
        "LI" => Some(21),
        "LT" => Some(20),
        "LU" => Some(20),
        "LV" => Some(21),
        "MT" => Some(31),
        "NL" => Some(18),
        "NO" => Some(15),
        "PL" => Some(28),
        "PT" => Some(25),
        "RO" => Some(24),
        "SE" => Some(24),
        "SI" => Some(19),
        "SK" => Some(24),
        _ => None,
    }
}

fn validate_and_format_iban(raw: &str) -> Option<(String, String)> {
    let compact: String = raw
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if compact.len() < 15 || compact.len() > 34 {
        return None;
    }
    let country = &compact[0..2];
    if let Some(expected) = iban_expected_len(country) {
        if compact.len() != expected {
            return None;
        }
    }
    if !compact.as_bytes()[0..2].iter().all(u8::is_ascii_uppercase)
        || !compact.as_bytes()[2..4].iter().all(u8::is_ascii_digit)
    {
        return None;
    }
    let rearranged = format!("{}{}", &compact[4..], &compact[0..4]);
    let mut rem: u32 = 0;
    for ch in rearranged.chars() {
        if ch.is_ascii_digit() {
            rem = (rem * 10 + (ch as u32 - '0' as u32)) % 97;
        } else if ch.is_ascii_uppercase() {
            let val = ch as u32 - 'A' as u32 + 10;
            rem = (rem * 10 + val / 10) % 97;
            rem = (rem * 10 + val % 10) % 97;
        } else {
            return None;
        }
    }
    if rem != 1 {
        return None;
    }
    let formatted = compact
        .as_bytes()
        .chunks(4)
        .map(|chunk| std::str::from_utf8(chunk).unwrap_or(""))
        .collect::<Vec<_>>()
        .join(" ");
    Some((formatted, compact))
}

fn aba_checksum_ok(digits: &str) -> bool {
    if digits.len() != 9 {
        return false;
    }
    let d: Vec<u32> = digits.bytes().map(|b| u32::from(b - b'0')).collect();
    let sum = 3 * (d[0] + d[3] + d[6]) + 7 * (d[1] + d[4] + d[7]) + (d[2] + d[5] + d[8]);
    sum.is_multiple_of(10)
}

fn normalise_currency_amount(currency_raw: &str, number_raw: &str) -> Option<(String, String)> {
    let cur = match currency_raw.trim().to_ascii_uppercase().as_str() {
        "R" | "ZAR" => "ZAR",
        "£" | "GBP" => "GBP",
        "€" | "EUR" => "EUR",
        "$" | "USD" => "USD",
        "AUD" => "AUD",
        "CAD" => "CAD",
        "CHF" => "CHF",
        "NZD" => "NZD",
        _ => return None,
    };
    let clean_num: String = number_raw.chars().filter(|c| !c.is_whitespace()).collect();
    let minor = parse_amount_minor(&clean_num)?;
    if minor <= 0 {
        return None;
    }
    let whole = minor / 100;
    let cents = minor % 100;
    let whole_str = format_thousands(whole);
    let display = match cur {
        "GBP" => format!("£{whole_str}.{cents:02}"),
        "EUR" => format!("€{whole_str}.{cents:02}"),
        "USD" => format!("${whole_str}.{cents:02}"),
        other => format!("{other} {whole_str}.{cents:02}"),
    };
    let norm = format!("{cur}:{minor}");
    Some((display, norm))
}

fn parse_display_amount(raw: &str) -> Option<(String, String)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    for prefix in [
        "ZAR", "GBP", "EUR", "USD", "AUD", "CAD", "CHF", "NZD", "R", "£", "€", "$",
    ] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            let rest_trimmed = rest.trim();
            if rest_trimmed
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_digit())
            {
                return normalise_currency_amount(prefix, rest_trimmed);
            }
        }
    }
    None
}

fn parse_amount_minor(s: &str) -> Option<i64> {
    let last_dot = s.rfind('.');
    let last_comma = s.rfind(',');
    let (whole_part, frac_part) = match (last_dot, last_comma) {
        (Some(d), Some(c)) if c > d => (&s[..c], Some(&s[c + 1..])),
        (Some(d), Some(_)) => (&s[..d], Some(&s[d + 1..])),
        (Some(d), None) if (1..=2).contains(&(s.len() - d - 1)) => (&s[..d], Some(&s[d + 1..])),
        (None, Some(c)) if (1..=2).contains(&(s.len() - c - 1)) => (&s[..c], Some(&s[c + 1..])),
        _ => (s, None),
    };
    let whole_digits = only_digits(whole_part);
    if whole_digits.is_empty() {
        return None;
    }
    let whole: i64 = whole_digits.parse().ok()?;
    let cents: i64 = match frac_part {
        Some(f) if f.len() == 2 && f.chars().all(|c| c.is_ascii_digit()) => f.parse().ok()?,
        Some(f) if f.len() == 1 && f.chars().all(|c| c.is_ascii_digit()) => {
            f.parse::<i64>().ok()? * 10
        }
        Some(_) => return None,
        None => 0,
    };
    whole.checked_mul(100)?.checked_add(cents)
}

fn format_thousands(mut n: i64) -> String {
    if n == 0 {
        return "0".to_string();
    }
    let mut groups = Vec::new();
    while n > 0 {
        let g = n % 1000;
        n /= 1000;
        if n > 0 {
            groups.push(format!("{g:03}"));
        } else {
            groups.push(g.to_string());
        }
    }
    groups.reverse();
    groups.join(",")
}

fn registrable_domain(host: &str) -> String {
    let lower = host.trim().trim_end_matches('.').to_ascii_lowercase();
    psl::domain_str(&lower).map(str::to_string).unwrap_or(lower)
}

fn registrable_domain_from_email(email: &str) -> Option<String> {
    let domain = email.rsplit('@').next()?.trim();
    if domain.is_empty() {
        return None;
    }
    Some(registrable_domain(domain))
}
