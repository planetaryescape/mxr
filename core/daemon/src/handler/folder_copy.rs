use crate::state::AppState;
use mxr_core::id::{AccountId, MessageId};

pub(super) async fn copy_in(
    state: &AppState,
    account_id: &AccountId,
    message_id: &MessageId,
    current: &str,
    labels: &[String],
) -> Result<String, sqlx::Error> {
    if labels.is_empty() || is_in(current, labels) {
        return Ok(current.to_string());
    }
    let stored = state
        .store
        .list_message_provider_ids(account_id, message_id)
        .await?;
    Ok(stored
        .iter()
        .find(|id| is_in(id, labels))
        .map(String::as_str)
        .or_else(|| is_archive(current, labels).then_some(current))
        .or_else(|| {
            stored
                .iter()
                .find(|id| is_archive(id, labels))
                .map(String::as_str)
        })
        .unwrap_or(current)
        .to_string())
}

fn is_in(provider_id: &str, labels: &[String]) -> bool {
    let Some((mailbox, _)) = provider_id.rsplit_once(':') else {
        return false;
    };
    labels.iter().any(|label| {
        if label.eq_ignore_ascii_case("INBOX") {
            mailbox.eq_ignore_ascii_case("INBOX")
        } else {
            mailbox == label
        }
    })
}

fn is_archive(provider_id: &str, labels: &[String]) -> bool {
    let Some((mailbox, _)) = provider_id.rsplit_once(':') else {
        return false;
    };
    if !labels
        .iter()
        .any(|label| label.eq_ignore_ascii_case("ARCHIVE"))
    {
        return false;
    }
    let leaf = mailbox.rsplit(['/', '.']).next().unwrap_or(mailbox).trim();
    ["archive", "archives"]
        .iter()
        .any(|name| leaf.eq_ignore_ascii_case(name))
}
