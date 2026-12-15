//! What the headers of an email say about how it was sent.

/// Observations from an email's headers. Build it with [`Headers::parse`] or
/// [`Headers::read`], and keep it: reading headers costs more than judging.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Headers {
    /// The identifier in `List-Id`, in lower case.
    pub list_id: Option<String>,
    /// `List-Unsubscribe` holds a usable link or address.
    pub unsubscribe: bool,
    /// `Auto-Submitted` says that no person sent this.
    pub auto_generated: bool,
    /// `Precedence` is bulk, list or junk.
    pub bulk: bool,
    /// The email refers to an earlier one.
    pub is_reply: bool,
    /// The bulk-mail service that sent it.
    pub service: Option<&'static str>,
    /// The work tool that sent it, such as GitHub or Jira.
    pub notifier: Option<&'static str>,
    /// Sent as a campaign or a broadcast.
    pub campaign: bool,
    /// Sent on a service's stream for single notices.
    pub transactional_stream: bool,
    /// Offers one-click unsubscribe (RFC 8058).
    pub one_click_unsubscribe: bool,
    /// The list accepts posts.
    pub list_post: bool,
    /// Sent from an app that people write email in.
    pub personal_client: bool,
    /// An automatic reply, such as an away notice.
    pub auto_replied: bool,
    /// The return path is a bounce address made for this email.
    pub verp_return_path: bool,
    /// The receiving server says that the From address failed DMARC.
    pub sender_refuted: bool,
    /// `X-Mailer` / `User-Agent` contradicts the `Message-ID` provider.
    pub client_mismatch: bool,
}

impl Headers {
    /// No observations: the state of an email whose headers you do not have.
    pub const NONE: Self = Self {
        list_id: None,
        unsubscribe: false,
        auto_generated: false,
        bulk: false,
        is_reply: false,
        service: None,
        notifier: None,
        campaign: false,
        transactional_stream: false,
        one_click_unsubscribe: false,
        list_post: false,
        personal_client: false,
        auto_replied: false,
        verp_return_path: false,
        sender_refuted: false,
        client_mismatch: false,
    };

    /// Reads a raw header block. Text after the first empty line is ignored.
    pub fn parse(raw: &str) -> Self {
        Self::read(&header_values(raw))
    }

    /// Reads headers that are already split and unfolded, in any case.
    pub fn read(values: &[(String, String)]) -> Self {
        let mut headers = Self::NONE;
        let mut non_gmail_mailer = false;
        let mut gmail_mid = false;
        for (name, value) in values {
            let name = name.to_ascii_lowercase();
            let lower = value.to_ascii_lowercase();
            if let Some((_, service)) = SERVICE_HEADERS.iter().find(|(header, _)| *header == name) {
                if headers.service.is_none() || name.as_str() != "feedback-id" {
                    headers.service = Some(service);
                }
            }
            if let Some((_, notifier)) = NOTIFIER_PREFIXES
                .iter()
                .find(|(prefix, _)| name.starts_with(*prefix))
            {
                headers.notifier = Some(notifier);
            }
            headers.campaign |= CAMPAIGN_HEADERS.contains(&name.as_str());
            match name.as_str() {
                "x-pm-message-stream" => {
                    headers.campaign |= marks_campaign(&lower);
                    headers.transactional_stream |=
                        lower.trim() == "outbound" || lower.contains("transactional");
                }
                "feedback-id" => {
                    headers.campaign |= marks_campaign(&lower);
                    headers.transactional_stream |= lower.contains("transactional");
                }
                "list-unsubscribe-post" => {
                    headers.one_click_unsubscribe |= lower.contains("one-click");
                }
                "list-post" => headers.list_post |= lower.contains("mailto:"),
                "list-id" => {
                    headers.list_id = normalize_list_id(value).or(headers.list_id);
                    headers.campaign |= CAMPAIGN_LIST_DOMAINS
                        .iter()
                        .any(|domain| lower.contains(domain));
                }
                "x-mailer" | "user-agent" => {
                    headers.campaign |= CAMPAIGN_MAILERS.iter().any(|m| lower.contains(m));
                    let personal = PERSONAL_MAILERS.iter().any(|m| lower.contains(m));
                    headers.personal_client |= personal;
                    non_gmail_mailer |= personal;
                }
                "message-id" => {
                    headers.personal_client |= personal_message_id(value);
                    gmail_mid |=
                        lower.contains("@mail.gmail.com>") || lower.contains("@mx.google.com>");
                }
                "auto-submitted" => {
                    let keyword = lower.split([';', ' ', '\t']).next().unwrap_or_default();
                    headers.auto_generated |= matches!(keyword, "auto-generated" | "auto-replied");
                    headers.auto_replied |= lower.trim_start().starts_with("auto-replied");
                }
                "precedence" => {
                    headers.bulk |= matches!(lower.as_str(), "bulk" | "list" | "junk");
                }
                "in-reply-to" | "references" => headers.is_reply |= has_reply_reference(value),
                "list-unsubscribe" => headers.unsubscribe |= offers_an_exit(value),
                "x-autoreply" | "x-autorespond" => headers.auto_replied = true,
                "return-path" => headers.verp_return_path |= has_verp(value),
                "authentication-results" | "arc-authentication-results" => {
                    headers.sender_refuted |= lower.contains("dmarc=fail");
                }
                _ => {}
            }
        }
        if non_gmail_mailer && gmail_mid {
            headers.client_mismatch = true;
            headers.personal_client = false;
        }
        headers
    }
}

impl Default for Headers {
    fn default() -> Self {
        Self::NONE
    }
}

/// Splits a raw header block into names and values. Names come back in lower
/// case, folded lines are joined, and reading stops at the first empty line.
pub fn header_values(raw: &str) -> Vec<(String, String)> {
    let mut fields: Vec<(String, String)> = Vec::new();
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    for line in normalized.lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            break;
        }
        if line.starts_with([' ', '\t']) {
            if let Some((_, value)) = fields.last_mut() {
                value.push(' ');
                value.push_str(line.trim());
            }
        } else if let Some((name, value)) = line.split_once(':') {
            fields.push((name.trim().to_ascii_lowercase(), value.trim().to_string()));
        }
    }
    fields
}

/// List-Id is an identifier inside angle brackets, not an email address.
pub fn normalize_list_id(value: &str) -> Option<String> {
    let value = value.trim();
    let id = match value.split_once('<') {
        Some((_, rest)) => rest.split_once('>')?.0,
        None => value,
    };
    (!id.is_empty()
        && !id.chars().any(char::is_whitespace)
        && !id.contains(['<', '>'])
        && id.contains('.'))
    .then(|| id.to_ascii_lowercase())
}

/// Positive syntax evidence of an RFC message-id, not just a nonempty field.
pub fn has_reply_reference(value: &str) -> bool {
    value.split('<').skip(1).any(|part| {
        part.split_once('>').is_some_and(|(id, _)| {
            id.split_once('@')
                .is_some_and(|(left, right)| !left.is_empty() && !right.is_empty())
                && !id.chars().any(char::is_whitespace)
                && !id.contains(['<', '>'])
        })
    })
}

fn offers_an_exit(value: &str) -> bool {
    value.split('<').skip(1).any(|part| {
        part.split_once('>').is_some_and(|(uri, _)| {
            let uri = uri.trim().to_ascii_lowercase();
            ["https://", "http://", "mailto:"].iter().any(|scheme| {
                uri.strip_prefix(*scheme)
                    .is_some_and(|rest| !rest.is_empty() && !rest.chars().any(char::is_whitespace))
            })
        })
    })
}

const SERVICE_HEADERS: &[(&str, &str)] = &[
    ("x-sg-eid", "SendGrid"),
    ("x-ses-outgoing", "Amazon SES"),
    ("x-pm-message-id", "Postmark"),
    ("x-mailgun-sid", "Mailgun"),
    ("x-mailgun-sending-ip", "Mailgun"),
    ("x-mandrill-user", "Mandrill"),
    ("x-msys-api", "SparkPost"),
    ("x-mj-mid", "Mailjet"),
    ("x-mailjet-campaign", "Mailjet"),
    ("x-sib-id", "Brevo"),
    ("x-sfmc-stack", "Salesforce"),
    ("x-sfdc-user", "Salesforce"),
    ("x-hs-cid", "HubSpot"),
    ("x-hubspot-message-id", "HubSpot"),
    ("x-resend-id", "Resend"),
    ("feedback-id", "a sending service"),
];

const CAMPAIGN_HEADERS: &[&str] = &[
    "x-mc-user",
    "x-campaign",
    "x-campaign-id",
    "x-campaignid",
    "x-campaign-activity-id",
    "x-roving-id",
    "x-beehiiv-ids",
    "x-beehiiv-type",
    "x-newsletter",
    "x-kit-broadcast-id",
    "x-ghost-newsletter",
    "x-mailerlite-campaign",
    "x-cm-campaign",
];

const NOTIFIER_PREFIXES: &[(&str, &str)] = &[
    ("x-github-", "GitHub"),
    ("x-gitlab-", "GitLab"),
    ("x-jira-", "Jira"),
    ("x-atlassian-", "Atlassian"),
    ("x-phabricator-", "Phabricator"),
    ("x-gerrit-", "Gerrit"),
    ("x-bugzilla-", "Bugzilla"),
    ("x-linkedin-", "LinkedIn"),
    ("x-launchpad-", "Launchpad"),
    ("x-jenkins-", "Jenkins"),
];

const CAMPAIGN_MAILERS: &[&str] = &[
    "mailchimp",
    "mailerlite",
    "constant contact",
    "campaign monitor",
    "phplist",
    "acymailing",
    "beehiiv",
    "substack",
    "klaviyo",
    "newsletter",
    "sendy",
    "listmonk",
];

const CAMPAIGN_LIST_DOMAINS: &[&str] = &[
    "list-manage.com",
    "mcsv.net",
    "substack.com",
    "beehiiv.com",
    "buttondown.email",
    "ghost.io",
    "convertkit-mail.com",
    "kit-mail.com",
    "createsend.com",
];

const PERSONAL_MAILERS: &[&str] = &[
    "iphone mail",
    "ipad mail",
    "apple mail",
    "microsoft outlook",
    "outlook for",
    "thunderbird",
    "evolution",
    "k-9 mail",
    "kmail",
    "mutt",
    "airmail",
    "spark",
    "superhuman",
    "yahoomail",
    "yahoo mail",
    "android",
    "fastmail",
    "protonmail",
    "proton mail",
    "roundcube",
    "zoho mail",
];

const PERSONAL_MESSAGE_ID_DOMAINS: &[&str] = &[
    "mail.gmail.com",
    "icloud.com",
    "me.com",
    "mac.com",
    "mail.yahoo.com",
    "protonmail.com",
    "proton.me",
    "pm.me",
    "fastmail.com",
    "hey.com",
    "gmx.net",
];

const PERSONAL_MESSAGE_ID_SUFFIXES: &[&str] = &[
    ".prod.outlook.com",
    ".prod.exchangelabs.com",
    ".mail.yahoo.com",
];

fn message_id_domain(value: &str) -> Option<String> {
    let id = value.split('<').nth(1)?.split('>').next()?;
    Some(id.rsplit_once('@')?.1.trim().to_ascii_lowercase())
}

fn personal_message_id(value: &str) -> bool {
    message_id_domain(value).is_some_and(|domain| {
        PERSONAL_MESSAGE_ID_DOMAINS.contains(&domain.as_str())
            || PERSONAL_MESSAGE_ID_SUFFIXES
                .iter()
                .any(|suffix| domain.ends_with(suffix))
    })
}

fn has_verp(value: &str) -> bool {
    let address = value.trim().trim_matches(['<', '>']).to_ascii_lowercase();
    let Some((local, domain)) = address.split_once('@') else {
        return false;
    };
    let bouncing = |part: &str| {
        part.split(['.', '-', '+', '_'])
            .any(|word| matches!(word, "bounce" | "bounces" | "bnc" | "em" | "returns"))
    };
    bouncing(local)
        || domain.split('.').any(bouncing)
        || domain.ends_with("amazonses.com")
        || local.contains('=')
}

fn marks_campaign(value: &str) -> bool {
    value
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|word| {
            matches!(
                word.to_ascii_lowercase().as_str(),
                "campaign" | "campaigns" | "broadcast" | "broadcasts" | "newsletter" | "marketing"
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(raw: &str) -> Headers {
        Headers::parse(raw)
    }

    #[test]
    fn a_sending_service_and_a_personal_client_are_told_apart() {
        let shop = read(
            "Return-Path: <0100-abc@eu-west-1.amazonses.com>\r\nFeedback-ID: 1.eu-west-1.x:AmazonSES\r\nX-SES-Outgoing: 2026.11.24\r\nMessage-ID: <0100@eu-west-1.amazonses.com>\r\n",
        );
        assert_eq!(shop.service, Some("Amazon SES"));
        assert!(shop.verp_return_path && !shop.personal_client);

        let friend =
            read("Return-Path: <maya@orbit.example>\r\nMessage-ID: <CAF+abc@mail.gmail.com>\r\n");
        assert!(friend.personal_client && friend.service.is_none());

        let phone = read("Message-ID: <1@orbit.example>\r\nX-Mailer: iPhone Mail (21F90)\r\n");
        assert!(phone.personal_client);
    }

    #[test]
    fn a_campaign_differs_from_a_transactional_stream() {
        for campaign in [
            "X-MC-User: abc\r\n",
            "X-PM-Message-Stream: broadcast\r\n",
            "List-Id: <abc.list-id.mcsv.net>\r\n",
            "Feedback-ID: 12:34:campaign:mailer\r\n",
        ] {
            assert!(read(campaign).campaign, "{campaign}");
        }
        let receipt = read("X-PM-Message-Stream: outbound\r\nX-PM-Message-Id: 1\r\n");
        assert!(receipt.transactional_stream && !receipt.campaign);
    }

    #[test]
    fn a_failed_sender_check_is_kept_and_a_pass_is_not_trusted() {
        assert!(
            read("Authentication-Results: mx.example; spf=pass; dmarc=fail (p=none)\r\n")
                .sender_refuted
        );
        assert_eq!(
            read("Authentication-Results: mx.example; dmarc=pass\r\n"),
            Headers::NONE
        );
    }

    #[test]
    fn notifiers_and_automatic_replies_name_themselves() {
        assert_eq!(
            read("X-GitHub-Reason: review_requested\r\n").notifier,
            Some("GitHub")
        );
        assert!(read("Auto-Submitted: auto-replied; owner=a\r\n").auto_replied);
        assert!(!read("Auto-Submitted: no\r\n").auto_replied);
    }

    #[test]
    fn folded_headers_are_joined_and_the_body_is_not_read() {
        let headers = read(
            "LiSt-Id: Example\r\n\t<Weekly.Example.org>\r\nAuto-Submitted: auto-generated\r\nPrecedence: bulk\r\n\r\nList-Unsubscribe: <https://ignored.example>",
        );
        assert_eq!(headers.list_id.as_deref(), Some("weekly.example.org"));
        assert!(headers.auto_generated && headers.bulk && !headers.unsubscribe);
        assert_eq!(normalize_list_id("Broken <"), None);
    }
}
