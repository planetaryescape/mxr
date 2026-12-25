use super::mailbox_accounts::scoped_cached_accounts;
use super::modes::is_early;
use super::HandlerResult;
use crate::state::AppState;
use chrono::{Local, Utc};
use mxr_core::id::AccountId;
use mxr_protocol::{
    mode_guide, rail_copy, ModeKindData, RailData, RailEntryData, RailLinkData, RailStatusData,
    ResponseData,
};

const fn early_note(mode: ModeKindData) -> Option<&'static str> {
    match mode {
        ModeKindData::Todo
        | ModeKindData::Messages
        | ModeKindData::Updates
        | ModeKindData::Reading
        | ModeKindData::Archive => None,
    }
}

fn mode_entry(mode: ModeKindData, count: Option<u32>) -> RailEntryData {
    RailEntryData {
        id: mode.id().to_string(),
        name: mode.name().to_string(),
        key: mode.key().to_string(),
        group: "modes".to_string(),
        count,
        badge: None,
        status: if is_early(mode) {
            RailStatusData::Early
        } else {
            RailStatusData::Built
        },
        early_note: early_note(mode).map(str::to_string),
        header: mode_guide(mode.id()).map(|guide| guide.header.to_string()),
        quiet: None,
    }
}

pub(super) async fn get_rail(state: &AppState, account_id: Option<&AccountId>) -> HandlerResult {
    let now = Utc::now();
    let accounts = scoped_cached_accounts(state, account_id).await?;
    let (snapshot, quiet) =
        super::now::rail_snapshot(state, account_id, &accounts, now, &Local).await?;
    let count = |n: usize| Some(super::display_count::count(n));
    let work = Some(snapshot.badge());
    let mut entries = vec![RailEntryData {
        id: "now".to_string(),
        name: "Now".to_string(),
        key: "g h".to_string(),
        group: "home".to_string(),
        count: work,
        badge: work,
        status: RailStatusData::Built,
        early_note: None,
        header: mode_guide("now").map(|guide| guide.header.to_string()),
        quiet: None,
    }];
    entries.extend([
        RailEntryData {
            quiet: Some(quiet),
            ..mode_entry(ModeKindData::Messages, Some(snapshot.your_turn_total()))
        },
        mode_entry(ModeKindData::Todo, count(snapshot.due_now.len())),
        mode_entry(
            ModeKindData::Updates,
            Some(snapshot.digest.message_count + snapshot.digest.since.message_count),
        ),
        mode_entry(ModeKindData::Reading, None),
        mode_entry(ModeKindData::Archive, None),
    ]);
    entries.push(RailEntryData {
        id: "inbox".to_string(),
        name: "Inbox".to_string(),
        key: "g i".to_string(),
        group: "lens".to_string(),
        count: None,
        badge: None,
        status: RailStatusData::Built,
        early_note: None,
        header: Some(rail_copy::INBOX_HEADER.to_string()),
        quiet: None,
    });
    let link = |id: &str, name: &str, key: Option<&str>, note: Option<&str>| RailLinkData {
        id: id.to_string(),
        name: name.to_string(),
        key: key.map(str::to_string),
        note: note.map(str::to_string),
        count: None,
        account_id: None,
    };
    let more = vec![
        RailLinkData {
            count: Some(snapshot.screener),
            account_id: snapshot.screener_account.clone(),
            ..link(
                "screener",
                "Screener",
                Some("g S"),
                Some("Every sender you've decided on. A new sender is asked about on their row."),
            )
        },
        link("snoozed", "Snoozed", None, None),
        link("invites", "Invites", Some("g v"), None),
        link("deliveries", "Deliveries", None, None),
        link("subscriptions", "Subscriptions", None, None),
        link("drafts", "Drafts", Some("g d"), None),
        link("sent", "Sent", Some("g t"), None),
        link("starred", "Starred", Some("g s"), None),
        link("all_mail", "All mail", Some("g a"), None),
    ];
    Ok(ResponseData::Rail {
        rail: RailData {
            generated_at: now,
            entries,
            more,
            waiting_threads: Some(snapshot.waiting_threads.clone()),
        },
    })
}
