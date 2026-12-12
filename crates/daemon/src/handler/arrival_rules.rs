use super::{sender_context, HandlerError};
use crate::{loops::RuleMessage, state::AppState};
use mxr_rules::{Rule, RuleEngine};

pub(crate) async fn classify_pending(
    state: &AppState,
    account: &mxr_core::AccountId,
    ids: &[mxr_core::MessageId],
) -> Result<(), HandlerError> {
    let _change = state.sweep_gate.change([account]).await;
    let stored: Vec<Rule> = state
        .store
        .list_rules()
        .await?
        .iter()
        .map(|r| serde_json::from_value(mxr_store::row_to_rule_json(r)))
        .collect::<Result<_, _>>()?;
    let engine = RuleEngine::new(stored);
    let labels = state.store.list_labels_by_account(account).await?;
    let is_self = sender_context::self_matcher(state, account).await?;
    for id in ids {
        if !state.store.needs_rule_treatment(id).await? {
            continue;
        }
        let Some(envelope) = state.store.get_envelope(id).await? else {
            continue;
        };
        if &envelope.account_id != account
            || is_self(&envelope.from.email)
            || envelope.flags.intersects(
                mxr_core::MessageFlags::TRASH
                    | mxr_core::MessageFlags::SPAM
                    | mxr_core::MessageFlags::SENT,
            )
        {
            continue;
        }
        let label_ids = state.store.get_message_label_ids(id).await?;
        let visible: Vec<_> = labels
            .iter()
            .filter(|l| label_ids.contains(&l.id))
            .map(|l| l.provider_id.clone())
            .collect();
        if !visible.iter().any(|l| l == "INBOX")
            || visible.iter().any(|l| l == "TRASH" || l == "SPAM")
        {
            continue;
        }
        let message = RuleMessage::from_parts(envelope, None, visible);
        if let Some((rule, treatment)) = engine.treatment(&message, account) {
            state
                .store
                .set_rule_treatment(
                    id,
                    &rule.id.0,
                    &rule.updated_at.to_rfc3339(),
                    treatment.as_str(),
                    &rule.name,
                )
                .await?;
        }
    }
    Ok(())
}
