use mxr_core::id::*;
use mxr_core::types::*;
use mxr_sdk::types::SystemMailboxCount;
use mxr_sdk::{ops, Error, Mxr};

pub(crate) fn all_mail_role() -> Option<String> {
    Role::AllMail.system_mailbox_wire_name().map(str::to_string)
}

pub(crate) fn unified_role_for(labels: &[Label], label_id: &LabelId) -> Option<String> {
    labels
        .iter()
        .find(|label| &label.id == label_id)?
        .system_mailbox_role()
        .and_then(Role::system_mailbox_wire_name)
        .map(str::to_string)
}

pub(crate) fn sidebar_labels_across_accounts(
    labels: Vec<Label>,
    all: Option<&[Label]>,
    counts: &[SystemMailboxCount],
) -> Vec<Label> {
    let Some(all) = all else {
        return labels;
    };
    let mut merged = with_unified_system_counts(labels, all, counts);
    merged.retain(|label| label.kind == LabelKind::System);
    merged.extend(
        all.iter()
            .filter(|label| label.kind != LabelKind::System)
            .cloned(),
    );
    merged
}

pub(crate) fn with_unified_system_counts(
    mut labels: Vec<Label>,
    all: &[Label],
    counts: &[SystemMailboxCount],
) -> Vec<Label> {
    let mut sums: std::collections::HashMap<Role, (u32, u32)> = std::collections::HashMap::new();
    for count in counts {
        if let Some(role) = Role::from_system_mailbox_wire_name(&count.role) {
            sums.insert(role, (count.unread, count.total));
        }
    }
    if sums.is_empty() {
        for label in all {
            if let Some(role) = label.system_mailbox_role() {
                let entry = sums.entry(role).or_default();
                entry.0 += label.unread_count;
                entry.1 += label.total_count;
            }
        }
    }
    let mut have: std::collections::HashSet<Role> = labels
        .iter()
        .filter_map(Label::system_mailbox_role)
        .collect();
    for label in all {
        if let Some(role) = label.system_mailbox_role() {
            if have.insert(role) {
                labels.push(label.clone());
            }
        }
    }
    for label in &mut labels {
        if let Some((unread, total)) = label
            .system_mailbox_role()
            .and_then(|role| sums.get(&role).copied())
        {
            label.unread_count = unread;
            label.total_count = total;
        }
    }
    labels
}

pub(crate) async fn load_labels(mxr: &Mxr) -> Result<Vec<Label>, Error> {
    let (labels, all, counts) = tokio::join!(
        mxr.call(ops::ListLabels::new()),
        mxr.call(ops::ListLabels::new().all_accounts(true)),
        mxr.call(ops::SystemMailboxCounts::new()),
    );
    let labels = labels?;
    let Ok(all) = all else {
        return Ok(labels);
    };
    let counts = counts.unwrap_or_default();
    Ok(sidebar_labels_across_accounts(labels, Some(&all), &counts))
}
