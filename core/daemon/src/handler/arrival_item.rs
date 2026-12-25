use mxr_protocol::{ArrivalBucketData, ArrivalItemData, ModeKindData};
use mxr_store::ArrivalRow;

pub(super) fn bucket_of(effective: &str) -> ArrivalBucketData {
    ArrivalBucketData::parse(effective).unwrap_or(ArrivalBucketData::Sorting)
}

fn chip(bucket: ArrivalBucketData, reason: Option<&str>, moved: bool) -> String {
    match bucket {
        ArrivalBucketData::Spam => "In Spam".to_string(),
        ArrivalBucketData::Trash => "In Trash".to_string(),
        ArrivalBucketData::ScreenedOut => "Screened out".to_string(),
        ArrivalBucketData::Sorting => "Still sorting".to_string(),
        _ => {
            let name = bucket.mode().map_or("", ModeKindData::name);
            let reason = if moved {
                Some("you moved this email")
            } else {
                reason
            };
            match reason {
                Some(reason) => format!("→ {name} · {reason}"),
                None => format!("→ {name}"),
            }
        }
    }
}

pub(super) fn item(row: ArrivalRow) -> ArrivalItemData {
    let bucket = bucket_of(&row.effective);
    let arrived_in = row
        .mode
        .as_deref()
        .map_or(ArrivalBucketData::Sorting, bucket_of);
    let reason = if row.moved {
        Some("you moved this email".to_string())
    } else {
        row.reason.clone()
    };
    ArrivalItemData {
        chip: chip(bucket, reason.as_deref(), row.moved),
        account_id: row.account_id,
        message_id: row.message_id,
        thread_id: row.thread_id,
        sender_email: row.sender_email,
        sender_name: row.from_name.filter(|name| !name.trim().is_empty()),
        subject: row.subject,
        date: row.date,
        first_seen_at: row.first_seen_at,
        arrived_in,
        bucket,
        reason,
        moved: row.moved,
        not_sure: row.not_sure.is_some(),
        unread: row.unread,
        also_todo: row.also_todo,
        also_archive: row.also_archive,
    }
}
