use super::{HandlerError, HandlerResult};
use crate::state::AppState;
use mxr_core::types::{Address, Envelope, MessageBody};
use mxr_protocol::ResponseData;
use std::collections::HashSet;

pub(crate) async fn resolve_from_address(
    state: &AppState,
    account_id: &mxr_core::AccountId,
    requested: Option<&Address>,
) -> Result<Address, HandlerError> {
    let account = state.store.get_account(account_id).await?;
    let primary_email = account
        .as_ref()
        .map_or_else(|| "user@example.com".to_string(), |a| a.email.clone());
    let account_name = account.as_ref().map(|a| a.name.clone());

    let mut owned: Vec<String> = state
        .owned_addresses(account_id)
        .await?
        .iter()
        .map(str::to_string)
        .collect();
    if owned.is_empty() {
        owned.push(primary_email.clone());
    }

    resolve_owned_from(account_name.as_deref(), &primary_email, &owned, requested).map_err(
        |registered| {
            let requested_email = requested.map(|a| a.email.trim()).unwrap_or_default();
            HandlerError::InvalidRequest(format!(
                "invalid From address: {requested_email} is not a registered address for this account. \
                 Registered addresses: {}. Register it with `mxr accounts addresses add <account> {requested_email}`.",
                registered.join(", ")
            ))
        },
    )
}

pub(super) fn resolve_owned_from(
    account_name: Option<&str>,
    primary_email: &str,
    owned: &[String],
    requested: Option<&Address>,
) -> Result<Address, Vec<String>> {
    let Some(requested) = requested else {
        return Ok(Address {
            name: account_name.map(str::to_string),
            email: primary_email.to_string(),
        });
    };

    let key = requested.email.trim().to_ascii_lowercase();
    let canonical = owned
        .iter()
        .find(|owned| owned.trim().eq_ignore_ascii_case(&key));
    let Some(canonical) = canonical else {
        let mut seen = HashSet::new();
        let registered = owned
            .iter()
            .map(|email| email.trim().to_string())
            .filter(|email| !email.is_empty() && seen.insert(email.to_ascii_lowercase()))
            .collect::<Vec<_>>();
        return Err(registered);
    };

    let name = requested
        .name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .or_else(|| account_name.map(str::to_string));

    Ok(Address {
        name,
        email: canonical.trim().to_string(),
    })
}

pub(super) fn default_reply_from<'a>(
    owned: &[String],
    primary_email: &str,
    delivered_to: impl IntoIterator<Item = &'a str>,
    addressed_to: impl IntoIterator<Item = &'a str>,
) -> String {
    let owned_lower: HashSet<String> = owned
        .iter()
        .map(|email| email.trim().to_ascii_lowercase())
        .filter(|email| !email.is_empty())
        .collect();
    let canonical = |key: &str| -> Option<String> {
        owned
            .iter()
            .find(|owned| owned.trim().eq_ignore_ascii_case(key))
            .map(|owned| owned.trim().to_string())
    };

    for recipient in delivered_to {
        let key = recipient.trim().to_ascii_lowercase();
        if !key.is_empty() && owned_lower.contains(&key) {
            if let Some(owned) = canonical(&key) {
                return owned;
            }
        }
    }

    let mut distinct: Vec<String> = Vec::new();
    for recipient in addressed_to {
        let key = recipient.trim().to_ascii_lowercase();
        if key.is_empty() || !owned_lower.contains(&key) {
            continue;
        }
        if let Some(owned) = canonical(&key) {
            if !distinct
                .iter()
                .any(|seen| seen.eq_ignore_ascii_case(&owned))
            {
                distinct.push(owned);
            }
        }
    }
    match distinct.as_slice() {
        [only] => only.clone(),
        _ => primary_email.to_string(),
    }
}

pub(super) fn reply_from_default(
    owned: &[String],
    primary_email: &str,
    envelope: &Envelope,
    body: Option<&MessageBody>,
) -> String {
    let delivered_to = body
        .and_then(|body| body.metadata.raw_headers.as_deref())
        .map(mxr_mail_parse::delivered_to_addresses)
        .unwrap_or_default();
    let addressed_to: Vec<String> = envelope
        .to
        .iter()
        .chain(envelope.cc.iter())
        .map(|address| address.email.clone())
        .collect();
    default_reply_from(
        owned,
        primary_email,
        delivered_to.iter().map(String::as_str),
        addressed_to.iter().map(String::as_str),
    )
}

pub(super) async fn account_owned_addresses(
    state: &AppState,
    account_id: &mxr_core::AccountId,
) -> Result<(String, Vec<String>), sqlx::Error> {
    let owned = state.owned_addresses(account_id).await?;
    Ok((
        owned.primary().unwrap_or_default().to_string(),
        owned.iter().map(str::to_string).collect(),
    ))
}

pub(crate) async fn resolve_send_from(
    state: &AppState,
    account_id: &mxr_core::AccountId,
    from: Option<&Address>,
) -> HandlerResult {
    let address = resolve_from_address(state, account_id, from).await?;
    Ok(ResponseData::ResolvedSendFrom { from: address })
}
