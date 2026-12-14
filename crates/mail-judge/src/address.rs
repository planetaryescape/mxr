//! What an email address says about who is behind it.

/// A sending purpose that an address names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum AddressHint {
    /// `alerts@shop.example`
    NotifyingName,
    /// `info@notifications.shop.example`
    NotifyingDomain,
    /// `newsletter@shop.example`
    NewsletterName,
    /// `info@news.shop.example`
    NewsletterDomain,
    /// `no-reply@shop.example`
    NoReply,
}

const NOTIFYING_LOCAL_PARTS: &[&str] = &[
    "notifications",
    "notification",
    "notify",
    "alerts",
    "alert",
    "automated",
    "mailer-daemon",
    "postmaster",
    "bounce",
    "receipts",
    "receipt",
    "shipment",
    "tracking",
    "verify",
    "verification",
    "security",
    "incontact",
    "transaction",
    "statement",
];

const NEWSLETTER_LOCAL_PARTS: &[&str] = &["newsletter", "digest"];

const NO_REPLY_LOCAL_PARTS: &[&str] = &[
    "noreply",
    "no-reply",
    "no_reply",
    "donotreply",
    "do-not-reply",
    "do_not_reply",
];

const ROLE_LOCAL_PARTS: &[&str] = &[
    "billing",
    "invoice",
    "forex",
    "fx",
    "team",
    "hello",
    "hi",
    "hey",
    "info",
    "support",
    "help",
    "helpdesk",
    "contact",
    "contactus",
    "service",
    "services",
    "customerservice",
    "customercare",
    "care",
    "admin",
    "account",
    "accounts",
    "marketing",
    "sales",
    "order",
    "orders",
    "payment",
    "payments",
    "members",
    "membership",
    "community",
    "welcome",
    "updates",
    "news",
    "office",
    "enquiries",
    "inquiries",
    "feedback",
    "developer",
    "store",
    "shop",
    "bookings",
    "booking",
    "reservations",
    "rewards",
    "offers",
    "events",
    "founders",
    "comms",
    "communications",
    "people",
    "hr",
    "facilities",
    "tips",
    "deals",
    "reminders",
    "maintenance",
    "committee",
    "fees",
    "exams",
    "legal",
    "press",
    "editor",
    "editors",
    "podcast",
    "subscriptions",
    "subscription",
    "renewals",
    "returns",
    "delivery",
    "deliveries",
    "tickets",
    "jobs",
    "careers",
    "reception",
    "post",
    "mail",
    "forum",
    "service",
    "kundenservice",
    "kontakt",
    "contacto",
    "contato",
    "bonjour",
    "hola",
    "hallo",
    "soporte",
    "suporte",
    "klantenservice",
    "rechnung",
    "buchung",
    "pedidos",
    "commande",
    "commandes",
];

const NOTIFYING_DOMAIN_LABELS: &[&str] = &[
    "alerts",
    "alert",
    "notifications",
    "notification",
    "notify",
    "bounce",
    "bounces",
    "mailer",
];

const NEWSLETTER_DOMAIN_LABELS: &[&str] = &["newsletter", "news", "updates", "marketing"];

/// The purpose that `email` names, if it names one.
pub fn address_hint(email: &str) -> Option<AddressHint> {
    let email = email.trim().to_ascii_lowercase();
    let (local, domain) = email.split_once('@').unwrap_or((email.as_str(), ""));
    let local_has = |parts: &[&str]| !local.is_empty() && parts.iter().any(|p| local.contains(p));
    let labels: Vec<&str> = domain.split('.').collect();
    let subdomains = &labels[..labels.len().saturating_sub(2)];
    let subdomain_in = |set: &[&str]| subdomains.iter().any(|label| set.contains(label));
    if local_has(NOTIFYING_LOCAL_PARTS) {
        Some(AddressHint::NotifyingName)
    } else if local_has(NEWSLETTER_LOCAL_PARTS) {
        Some(AddressHint::NewsletterName)
    } else if subdomain_in(NOTIFYING_DOMAIN_LABELS) {
        Some(AddressHint::NotifyingDomain)
    } else if subdomain_in(NEWSLETTER_DOMAIN_LABELS) {
        Some(AddressHint::NewsletterDomain)
    } else if local_has(NO_REPLY_LOCAL_PARTS) {
        Some(AddressHint::NoReply)
    } else {
        None
    }
}

/// True for an address that takes no replies.
pub fn no_reply_address(email: &str) -> bool {
    let lower = email.to_ascii_lowercase();
    let local = lower.split('@').next().unwrap_or_default();
    NO_REPLY_LOCAL_PARTS.iter().any(|part| local.contains(part))
}

/// True for an address that a job or a team owns, such as `support@`.
pub fn role_address(email: &str) -> bool {
    let email = email.trim().to_ascii_lowercase();
    let local = email
        .split_once('@')
        .map_or(email.as_str(), |(local, _)| local);
    let local = local.split('+').next().unwrap_or(local);
    let first_word = local.split(['.', '-', '_']).next().unwrap_or(local);
    ROLE_LOCAL_PARTS.contains(&local) || ROLE_LOCAL_PARTS.contains(&first_word)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_names_its_purpose() {
        for (email, hint) in [
            ("alerts@shop.example", Some(AddressHint::NotifyingName)),
            (
                "info@notifications.shop.example",
                Some(AddressHint::NotifyingDomain),
            ),
            ("digest@shop.example", Some(AddressHint::NewsletterName)),
            (
                "maya@news.shop.example",
                Some(AddressHint::NewsletterDomain),
            ),
            ("no-reply@shop.example", Some(AddressHint::NoReply)),
            ("maya@orbit.example", None),
        ] {
            assert_eq!(address_hint(email), hint, "{email}");
        }
        assert!(role_address("support+uk@app.example") && role_address("Team-UK@app.example"));
        assert!(!role_address("maya@orbit.example"));
    }
}
