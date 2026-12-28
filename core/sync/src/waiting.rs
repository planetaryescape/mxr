use mxr_core::id::{LabelId, MessageId};
use mxr_core::types::{LabelChange, MessageFlags};
use mxr_core::{MailSyncProvider, MxrError};
use mxr_store::{ProviderPush, Store, SyncUpsert};
use std::collections::HashMap;

/// Changes made here that the mail server has not taken yet. What a sync
/// reports for those messages is laid under them, so the old state never
/// shows while the change waits.
pub(crate) struct WaitingChanges {
    by_message: HashMap<MessageId, ProviderPush>,
}

impl WaitingChanges {
    pub(crate) async fn load(
        store: &Store,
        provider: &dyn MailSyncProvider,
    ) -> Result<Self, MxrError> {
        let labels_are_here = provider.mutates_labels_in_place();
        let by_message = store
            .queued_pushes(provider.account_id(), u32::MAX)
            .await
            .map_err(|error| MxrError::Store(error.to_string()))?
            .into_iter()
            .map(|queued| {
                let mut push = queued.push;
                if !labels_are_here {
                    push.add.clear();
                    push.remove.clear();
                }
                (push.message_id.clone(), push)
            })
            .collect();
        Ok(Self { by_message })
    }

    pub(crate) fn lay_over_message(
        &self,
        stored_id: &MessageId,
        upsert: &mut SyncUpsert,
        label_ids: &HashMap<String, LabelId>,
    ) {
        let Some(push) = self.by_message.get(stored_id) else {
            return;
        };
        upsert.envelope.flags = flags_with(push, upsert.envelope.flags);
        let labels = &mut upsert.envelope.label_provider_ids;
        labels.retain(|label| !push.remove.contains(label));
        for label in &push.add {
            if !labels.contains(label) {
                labels.push(label.clone());
            }
        }
        let ids = |labels: &[String]| -> Vec<LabelId> {
            labels
                .iter()
                .filter_map(|label| label_ids.get(label).cloned())
                .collect()
        };
        let removed = ids(&push.remove);
        upsert.label_ids.retain(|id| !removed.contains(id));
        for id in ids(&push.add) {
            if !upsert.label_ids.contains(&id) {
                upsert.label_ids.push(id);
            }
        }
    }

    pub(crate) fn lay_over_flags(&self, message: &MessageId, flags: MessageFlags) -> MessageFlags {
        self.by_message
            .get(message)
            .map_or(flags, |push| flags_with(push, flags))
    }

    pub(crate) fn lay_over_labels(
        &self,
        message: &MessageId,
        mut change: LabelChange,
    ) -> LabelChange {
        if let Some(push) = self.by_message.get(message) {
            let keeps_read = push.read == Some(true);
            let keeps_unread = push.read == Some(false);
            change
                .added_labels
                .retain(|label| !push.remove.contains(label) && !(keeps_read && label == "UNREAD"));
            change
                .removed_labels
                .retain(|label| !push.add.contains(label) && !(keeps_unread && label == "UNREAD"));
        }
        change
    }
}

fn flags_with(push: &ProviderPush, mut flags: MessageFlags) -> MessageFlags {
    if let Some(read) = push.read {
        flags.set(MessageFlags::READ, read);
    }
    let names_star = |labels: &[String]| labels.iter().any(|label| label == "STARRED");
    if names_star(&push.add) {
        flags.insert(MessageFlags::STARRED);
    }
    if names_star(&push.remove) {
        flags.remove(MessageFlags::STARRED);
    }
    flags
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{make_empty_body, make_test_envelope};
    use mxr_core::id::AccountId;
    use mxr_core::types::MessageDirection;

    #[test]
    fn lay_over_message_flags_and_labels_preserves_waiting_add_remove_and_star_state() {
        let account_id = AccountId::new();
        let envelope = make_test_envelope(
            &account_id,
            "prov-1",
            vec!["INBOX".into(), "STARRED".into()],
        );
        let msg_id = envelope.id.clone();
        let inbox_id = LabelId::from_scoped_provider_id(&account_id, "gmail", "INBOX");
        let work_id = LabelId::from_scoped_provider_id(&account_id, "gmail", "WORK");
        let star_id = LabelId::from_scoped_provider_id(&account_id, "gmail", "STARRED");

        let mut label_ids = HashMap::new();
        label_ids.insert("INBOX".to_string(), inbox_id.clone());
        label_ids.insert("WORK".to_string(), work_id.clone());
        label_ids.insert("STARRED".to_string(), star_id.clone());

        let push = ProviderPush {
            message_id: msg_id.clone(),
            account_id: account_id.clone(),
            read: Some(true),
            add: vec!["WORK".into()],
            remove: vec!["INBOX".into(), "STARRED".into()],
            back_to: None,
        };
        let mut by_message = HashMap::new();
        by_message.insert(msg_id.clone(), push);
        let waiting = WaitingChanges { by_message };

        let mut upsert = SyncUpsert {
            body: make_empty_body(&msg_id),
            envelope,
            direction: MessageDirection::Inbound,
            label_ids: vec![inbox_id.clone(), star_id.clone()],
            arrival: Default::default(),
        };
        upsert.envelope.flags = MessageFlags::STARRED;

        waiting.lay_over_message(&msg_id, &mut upsert, &label_ids);
        assert!(upsert.envelope.flags.contains(MessageFlags::READ));
        assert!(!upsert.envelope.flags.contains(MessageFlags::STARRED));
        assert_eq!(upsert.envelope.label_provider_ids, vec!["WORK".to_string()]);
        assert_eq!(upsert.label_ids, vec![work_id.clone()]);

        let star_add_push = ProviderPush {
            message_id: msg_id.clone(),
            account_id,
            read: Some(false),
            add: vec!["STARRED".into()],
            remove: vec![],
            back_to: None,
        };
        let mut star_map = HashMap::new();
        star_map.insert(msg_id.clone(), star_add_push);
        let waiting_star = WaitingChanges {
            by_message: star_map,
        };
        let flags = waiting_star.lay_over_flags(&msg_id, MessageFlags::READ);
        assert!(!flags.contains(MessageFlags::READ));
        assert!(flags.contains(MessageFlags::STARRED));

        let filtered = waiting.lay_over_labels(
            &msg_id,
            LabelChange {
                provider_message_id: "prov-1".into(),
                added_labels: vec!["UNREAD".into(), "INBOX".into(), "OTHER".into()],
                removed_labels: vec!["WORK".into(), "OTHER2".into()],
            },
        );
        assert_eq!(filtered.added_labels, vec!["OTHER".to_string()]);
        assert_eq!(filtered.removed_labels, vec!["OTHER2".to_string()]);
    }
}
