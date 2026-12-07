#![cfg_attr(
    test,
    expect(
        clippy::unwrap_used,
        reason = "tests unwrap fixture setup for direct failures"
    )
)]

use mxr_core::id::{AccountId, LabelId};
use mxr_core::types::{Label, LabelKind, Role};

/// Map IMAP folders to mxr labels using RFC 6154 SPECIAL-USE attributes.
pub fn map_folder_to_label(
    folder_name: &str,
    special_use: Option<&str>,
    account_id: &AccountId,
) -> Label {
    let special_use_lower = special_use.map(str::to_ascii_lowercase);
    let (name, kind, role) = match special_use_lower.as_deref() {
        Some("\\inbox") => ("INBOX".to_string(), LabelKind::System, Some(Role::Inbox)),
        Some("\\sent") => ("SENT".to_string(), LabelKind::System, Some(Role::Sent)),
        Some("\\drafts") => ("DRAFT".to_string(), LabelKind::System, Some(Role::Drafts)),
        Some("\\trash") => ("TRASH".to_string(), LabelKind::System, Some(Role::Trash)),
        Some("\\junk" | "\\spam") => ("SPAM".to_string(), LabelKind::System, Some(Role::Spam)),
        Some("\\archive") => (
            "ARCHIVE".to_string(),
            LabelKind::System,
            Some(Role::Archive),
        ),
        Some("\\all") => ("ALL".to_string(), LabelKind::System, Some(Role::AllMail)),
        Some("\\flagged") => (
            "STARRED".to_string(),
            LabelKind::System,
            Some(Role::Starred),
        ),
        _ if folder_name.eq_ignore_ascii_case("INBOX") => {
            ("INBOX".to_string(), LabelKind::System, Some(Role::Inbox))
        }
        _ => (folder_name.to_string(), LabelKind::Folder, None),
    };

    Label {
        id: LabelId::from_scoped_provider_id(account_id, "imap", &name),
        account_id: account_id.clone(),
        name,
        kind,
        color: None,
        provider_id: folder_name.to_string(),
        unread_count: 0,
        total_count: 0,
        role,
    }
}

/// Map Gmail IMAP folders to labels whose provider IDs match X-GM-LABELS.
pub fn map_gmail_folder_to_label(
    folder_name: &str,
    special_use: Option<&str>,
    account_id: &AccountId,
) -> Label {
    let mut label = map_folder_to_label(folder_name, special_use, account_id);
    if let Some(system_provider_id) = special_use.and_then(normalize_gmail_label_provider_id) {
        label.provider_id = system_provider_id.clone();
        label.id = LabelId::from_scoped_provider_id(account_id, "imap", &system_provider_id);
    } else if folder_name.eq_ignore_ascii_case("inbox") {
        label.provider_id = "INBOX".to_string();
        label.id = LabelId::from_scoped_provider_id(account_id, "imap", "INBOX");
    }
    label
}

/// Provider ID format for IMAP: "mailbox:uid" (e.g., "INBOX:12345")
pub fn format_provider_id(mailbox: &str, uid: u32) -> String {
    format!("{mailbox}:{uid}")
}

pub(crate) fn is_top_level_folder(mailbox: &str, delimiter: Option<&str>) -> bool {
    match delimiter.filter(|d| !d.is_empty()) {
        Some(delimiter) => !mailbox.contains(delimiter),
        None => !mailbox.contains(['/', '.']),
    }
}

pub(crate) fn folder_leaf_lower(mailbox: &str, delimiter: Option<&str>) -> String {
    let leaf = match delimiter.filter(|d| !d.is_empty()) {
        Some(delimiter) => mailbox.rsplit(delimiter).next().unwrap_or(mailbox),
        None => mailbox.rsplit(['/', '.']).next().unwrap_or(mailbox),
    };
    leaf.trim().to_ascii_lowercase()
}

pub(crate) fn is_archive_folder_alias(name: &str, delimiter: Option<&str>) -> bool {
    matches!(
        folder_leaf_lower(name, delimiter).as_str(),
        "archive" | "archives"
    )
}

pub(crate) fn is_trash_folder_alias(name: &str, delimiter: Option<&str>) -> bool {
    matches!(
        folder_leaf_lower(name, delimiter).as_str(),
        "trash" | "deleted" | "deleted items" | "deleted messages" | "bin"
    )
}

pub(crate) fn is_sent_folder_alias(name: &str, delimiter: Option<&str>) -> bool {
    matches!(
        folder_leaf_lower(name, delimiter).as_str(),
        "sent" | "sent items" | "sent mail" | "sent messages"
    )
}

pub(crate) fn is_spam_folder_alias(name: &str, delimiter: Option<&str>) -> bool {
    matches!(
        folder_leaf_lower(name, delimiter).as_str(),
        "spam" | "junk" | "junk e-mail" | "junk email" | "bulk mail"
    )
}

pub(crate) fn is_draft_folder_alias(name: &str, delimiter: Option<&str>) -> bool {
    matches!(
        folder_leaf_lower(name, delimiter).as_str(),
        "drafts" | "draft"
    )
}

/// Normalize Gmail's X-GM-LABELS atoms to mxr provider label IDs.
/// Gmail returns system labels as IMAP atoms like `\\Inbox` and user labels
/// as their display names; mxr's label matching expects stable provider IDs
/// such as `INBOX`, `SENT`, `STARRED`, or the user label name.
pub fn normalize_gmail_label_provider_id(label: &str) -> Option<String> {
    let trimmed = label.trim().trim_matches('"');
    // Gmail returns SYSTEM labels as backslash atoms (`\Sent`) and USER labels
    // as their plain display names. Only match the backslash forms so a user
    let normalized = match trimmed.to_ascii_lowercase().as_str() {
        "\\inbox" => "INBOX".to_string(),
        "\\sent" => "SENT".to_string(),
        "\\draft" | "\\drafts" => "DRAFT".to_string(),
        "\\trash" => "TRASH".to_string(),
        "\\spam" | "\\junk" => "SPAM".to_string(),
        "\\flagged" | "\\starred" => "STARRED".to_string(),
        "\\all" | "\\allmail" => "ALL".to_string(),
        "" => return None,
        _ => trimmed.to_string(),
    };
    Some(normalized)
}

pub fn parse_provider_id(id: &str) -> Result<(String, u32), crate::error::ImapProviderError> {
    let (mailbox, uid_str) = id
        .rsplit_once(':')
        .ok_or_else(|| crate::error::ImapProviderError::InvalidProviderId(id.to_string()))?;
    let uid = uid_str
        .parse()
        .map_err(|_| crate::error::ImapProviderError::InvalidProviderId(id.to_string()))?;
    Ok((mailbox.to_string(), uid))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_to_label_maps_special_use() {
        let aid = AccountId::new();
        let label = map_folder_to_label("INBOX", Some("\\Inbox"), &aid);
        assert_eq!(label.name, "INBOX");
        assert_eq!(label.kind, LabelKind::System);

        let label = map_folder_to_label("Sent Messages", Some("\\Sent"), &aid);
        assert_eq!(label.name, "SENT");

        let label = map_folder_to_label("Junk", Some("\\Junk"), &aid);
        assert_eq!(label.name, "SPAM");

        let label = map_folder_to_label("Archive", Some("\\Archive"), &aid);
        assert_eq!(label.name, "ARCHIVE");

        let label = map_folder_to_label("All Mail", Some("\\All"), &aid);
        assert_eq!(label.name, "ALL");
    }

    #[test]
    fn same_imap_folder_is_distinct_across_accounts() {
        let first_account = AccountId::from_provider_id("imap", "first@example.com");
        let second_account = AccountId::from_provider_id("imap", "second@example.com");

        let first = map_folder_to_label("INBOX", Some("\\Inbox"), &first_account);
        let second = map_folder_to_label("INBOX", Some("\\Inbox"), &second_account);

        assert_eq!(first.provider_id, second.provider_id);
        assert_ne!(first.account_id, second.account_id);
        assert_ne!(first.id, second.id);
    }

    #[test]
    fn normalize_gmail_label_keeps_user_labels_that_look_like_system_words() {
        assert_eq!(
            normalize_gmail_label_provider_id("Junk"),
            Some("Junk".to_string())
        );
        assert_eq!(
            normalize_gmail_label_provider_id("All"),
            Some("All".to_string())
        );
        assert_eq!(
            normalize_gmail_label_provider_id("Flagged"),
            Some("Flagged".to_string())
        );
        assert_eq!(
            normalize_gmail_label_provider_id("\\Junk"),
            Some("SPAM".to_string())
        );
        assert_eq!(
            normalize_gmail_label_provider_id("\\Sent"),
            Some("SENT".to_string())
        );
    }

    #[test]
    fn provider_id_roundtrip() {
        let id = format_provider_id("INBOX", 12345);
        assert_eq!(id, "INBOX:12345");

        let (mailbox, uid) = parse_provider_id(&id).unwrap();
        assert_eq!(mailbox, "INBOX");
        assert_eq!(uid, 12345);
    }
}
