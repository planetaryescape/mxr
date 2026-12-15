//! Stateful shadow-oracle fuzz and concurrent mutation race conformance test cases.

use crate::cases::{find_by_msgid, CaseEnv};
use crate::fixtures::{make_simple_eml, MSG_MULTIPART_ATTACH, MSG_PLAIN_1};
use crate::mailbox::{normalize_message_id, MailboxFolder};
use crate::protocol::{DriverCapabilities, MessageSummary, MutationAction};

/// Dispatch a stateful fuzz profile conformance case by ID.
pub(crate) async fn run(
    case_id: &str,
    _caps: &DriverCapabilities,
    driver_cmd: &str,
) -> Option<Result<(), String>> {
    match case_id {
        "fuzz.stateful_multi_round_flag_and_move_convergence" => {
            Some(stateful_multi_round_flag_and_move_convergence(driver_cmd).await)
        }
        "fuzz.concurrent_flag_and_archive_race_no_loss" => {
            Some(concurrent_flag_and_archive_race_no_loss(driver_cmd).await)
        }
        _ => None,
    }
}

fn assert_folder_matches_oracle(
    client: &[MessageSummary],
    server: &MailboxFolder,
    stage: &str,
) -> Result<(), String> {
    if client.len() != server.messages.len() {
        return Err(format!(
            "{stage}: client count {} != server count {} (client={client:?})",
            client.len(),
            server.messages.len()
        ));
    }
    for s_msg in &server.messages {
        let Some(ref msgid) = s_msg.message_id else {
            continue;
        };
        let c_msg = find_by_msgid(client, msgid).ok_or_else(|| {
            format!("{stage}: client missing server message `{msgid}` (client={client:?})")
        })?;
        let server_seen = s_msg.flags.iter().any(|f| f.eq_ignore_ascii_case("\\Seen"));
        let server_flagged = s_msg
            .flags
            .iter()
            .any(|f| f.eq_ignore_ascii_case("\\Flagged"));
        if c_msg.is_unread != !server_seen {
            return Err(format!(
                "{stage}: `{msgid}` is_unread={} mismatches server \\Seen={server_seen}",
                c_msg.is_unread
            ));
        }
        if c_msg.is_starred != server_flagged {
            return Err(format!(
                "{stage}: `{msgid}` is_starred={} mismatches server \\Flagged={server_flagged}",
                c_msg.is_starred
            ));
        }
    }
    Ok(())
}

fn folder_has_msgid(folder: &MailboxFolder, target: &str) -> bool {
    let want = normalize_message_id(target);
    folder.messages.iter().any(|m| {
        m.message_id.as_deref().map(normalize_message_id).as_deref() == Some(want.as_str())
    })
}

async fn stateful_multi_round_flag_and_move_convergence(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res: Result<(), String> = async {
        let m1_id = "<fuzz-m1@conformance.test>";
        let m2_id = "<fuzz-m2@conformance.test>";
        let m3_id = "<fuzz-m3@conformance.test>";
        let m4_id = "<fuzz-m4@conformance.test>";
        let m5_id = "<fuzz-m5@conformance.test>";
        let m6_id = "<fuzz-m6@conformance.test>";

        let initial = [
            (
                "Alice <a1@example.org>",
                "Fuzz message 1",
                m1_id,
                "Tue, 15 Dec 2026 10:01:00 +0000",
                "15-Dec-2026 10:01:00 +0000",
                "Fuzz body 1",
            ),
            (
                "Bob <a2@example.org>",
                "Fuzz message 2",
                m2_id,
                "Tue, 15 Dec 2026 10:02:00 +0000",
                "15-Dec-2026 10:02:00 +0000",
                "Fuzz body 2",
            ),
            (
                "Carol <a3@example.org>",
                "Fuzz message 3",
                m3_id,
                "Tue, 15 Dec 2026 10:03:00 +0000",
                "15-Dec-2026 10:03:00 +0000",
                "Fuzz body 3",
            ),
            (
                "Dave <a4@example.org>",
                "Fuzz message 4",
                m4_id,
                "Tue, 15 Dec 2026 10:04:00 +0000",
                "15-Dec-2026 10:04:00 +0000",
                "Fuzz body 4",
            ),
        ];

        for (from, subj, mid, hdr_date, int_date, body) in initial {
            let raw = make_simple_eml(from, subj, mid, hdr_date, "", body);
            env.store.deliver("INBOX", raw, &[], int_date);
        }

        env.setup_default().await?;
        env.sync().await?;

        let round0 = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("initial list_messages failed: {e}"))?;
        let srv0 = env
            .store
            .folder_snapshot("INBOX")
            .ok_or_else(|| "missing server INBOX".to_string())?;
        assert_folder_matches_oracle(&round0, &srv0, "initial sync")?;

        let c_m1 = find_by_msgid(&round0, m1_id)
            .ok_or_else(|| "missing m1 after initial sync".to_string())?
            .id
            .clone();
        let c_m2 = find_by_msgid(&round0, m2_id)
            .ok_or_else(|| "missing m2 after initial sync".to_string())?
            .id
            .clone();

        env.driver
            .mutate(c_m1, MutationAction::MarkRead)
            .await
            .map_err(|e| format!("step 1 MarkRead m1 failed: {e}"))?;
        env.driver
            .mutate(c_m2, MutationAction::Star)
            .await
            .map_err(|e| format!("step 2 Star m2 failed: {e}"))?;

        let m5_raw = make_simple_eml(
            "Eve <a5@example.org>",
            "Fuzz message 5",
            m5_id,
            "Tue, 15 Dec 2026 10:05:00 +0000",
            "",
            "Fuzz body 5",
        );
        env.store
            .deliver("INBOX", m5_raw, &["\\Seen"], "15-Dec-2026 10:05:00 +0000");
        if !env
            .store
            .set_flags_by_message_id("INBOX", m3_id, &["\\Flagged"])
        {
            return Err("step 4 failed to set \\Flagged on m3 in server store".to_string());
        }

        env.sync().await?;

        let round1 = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("step 5 list_messages failed: {e}"))?;
        let srv1 = env
            .store
            .folder_snapshot("INBOX")
            .ok_or_else(|| "missing server INBOX at step 5".to_string())?;
        if round1.len() != 5 {
            return Err(format!(
                "step 5 expected 5 messages in INBOX, got {}: {round1:?}",
                round1.len()
            ));
        }
        assert_folder_matches_oracle(&round1, &srv1, "step 5")?;

        let c_m2_r1 = find_by_msgid(&round1, m2_id)
            .ok_or_else(|| "missing m2 at step 5".to_string())?
            .id
            .clone();
        env.driver
            .mutate(c_m2_r1, MutationAction::Archive)
            .await
            .map_err(|e| format!("step 6 Archive m2 failed: {e}"))?;

        if !env.store.expunge_by_message_id("INBOX", m4_id) {
            return Err("step 7 failed to expunge m4 in server store".to_string());
        }
        let m6_raw = make_simple_eml(
            "Frank <a6@example.org>",
            "Fuzz message 6",
            m6_id,
            "Tue, 15 Dec 2026 10:06:00 +0000",
            "",
            "Fuzz body 6",
        );
        env.store
            .deliver("INBOX", m6_raw, &[], "15-Dec-2026 10:06:00 +0000");

        env.sync().await?;

        let round2 = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("step 9 list_messages failed: {e}"))?;
        let srv2 = env
            .store
            .folder_snapshot("INBOX")
            .ok_or_else(|| "missing server INBOX at step 9".to_string())?;
        if round2.len() != 4 {
            return Err(format!(
                "step 9 expected 4 messages in INBOX, got {}: {round2:?}",
                round2.len()
            ));
        }
        assert_folder_matches_oracle(&round2, &srv2, "step 9")?;
        for expected in [m1_id, m3_id, m5_id, m6_id] {
            if find_by_msgid(&round2, expected).is_none() {
                return Err(format!(
                    "step 9 INBOX missing expected message {expected}: {round2:?}"
                ));
            }
        }

        let srv_archive = env
            .store
            .folder_snapshot("Archive")
            .ok_or_else(|| "missing server Archive folder at step 9".to_string())?;
        let archived_m2 = srv_archive
            .messages
            .iter()
            .find(|m| {
                m.message_id.as_deref().map(normalize_message_id).as_deref()
                    == Some(normalize_message_id(m2_id).as_str())
            })
            .ok_or_else(|| {
                format!(
                    "step 9 server Archive missing m2: {:?}",
                    srv_archive.messages
                )
            })?;
        if !archived_m2
            .flags
            .iter()
            .any(|f| f.eq_ignore_ascii_case("\\Flagged"))
        {
            return Err(format!(
                "step 9 archived m2 lost \\Flagged flag on server: {:?}",
                archived_m2.flags
            ));
        }
        if !env.store.find_message_by_id(m4_id).is_empty() {
            return Err("step 9 expunged m4 still present in server store".to_string());
        }

        let c_m1_r2 = find_by_msgid(&round2, m1_id)
            .ok_or_else(|| "missing m1 at step 10".to_string())?
            .id
            .clone();
        let c_m3_r2 = find_by_msgid(&round2, m3_id)
            .ok_or_else(|| "missing m3 at step 10".to_string())?
            .id
            .clone();

        env.driver
            .mutate(c_m1_r2, MutationAction::MarkUnread)
            .await
            .map_err(|e| format!("step 10 MarkUnread m1 failed: {e}"))?;
        env.driver
            .mutate(c_m3_r2, MutationAction::Trash)
            .await
            .map_err(|e| format!("step 10 Trash m3 failed: {e}"))?;

        if !env
            .store
            .set_flags_by_message_id("INBOX", m6_id, &["\\Seen"])
        {
            return Err("step 11 failed to mark m6 \\Seen in server store".to_string());
        }

        env.sync().await?;

        let final_inbox = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("step 12 list_messages failed: {e}"))?;
        let srv_final = env
            .store
            .folder_snapshot("INBOX")
            .ok_or_else(|| "missing server INBOX at step 12".to_string())?;
        if final_inbox.len() != 3 {
            return Err(format!(
                "step 12 expected 3 messages in INBOX, got {}: {final_inbox:?}",
                final_inbox.len()
            ));
        }
        assert_folder_matches_oracle(&final_inbox, &srv_final, "step 12")?;

        let f_m1 = find_by_msgid(&final_inbox, m1_id)
            .ok_or_else(|| format!("step 12 INBOX missing m1: {final_inbox:?}"))?;
        let f_m5 = find_by_msgid(&final_inbox, m5_id)
            .ok_or_else(|| format!("step 12 INBOX missing m5: {final_inbox:?}"))?;
        let f_m6 = find_by_msgid(&final_inbox, m6_id)
            .ok_or_else(|| format!("step 12 INBOX missing m6: {final_inbox:?}"))?;
        if !f_m1.is_unread || f_m5.is_unread || f_m6.is_unread {
            return Err(format!(
                "step 12 final unread states wrong (m1.unread={}, m5.unread={}, m6.unread={})",
                f_m1.is_unread, f_m5.is_unread, f_m6.is_unread
            ));
        }

        let srv_trash = env
            .store
            .folder_snapshot("Trash")
            .ok_or_else(|| "missing server Trash at step 12".to_string())?;
        if !folder_has_msgid(&srv_trash, m3_id) {
            return Err(format!(
                "step 12 server Trash missing m3: {:?}",
                srv_trash.messages
            ));
        }
        let srv_archive_final = env
            .store
            .folder_snapshot("Archive")
            .ok_or_else(|| "missing server Archive at step 12".to_string())?;
        if !folder_has_msgid(&srv_archive_final, m2_id) {
            return Err(format!(
                "step 12 server Archive missing m2: {:?}",
                srv_archive_final.messages
            ));
        }

        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn concurrent_flag_and_archive_race_no_loss(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res: Result<(), String> = async {
        env.store.deliver(
            "INBOX",
            MSG_PLAIN_1.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:00:00 +0000",
        );
        env.store.deliver(
            "INBOX",
            MSG_MULTIPART_ATTACH.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:30:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;
        let plain_id = find_by_msgid(&msgs, "<core-plain-1@conformance.test>")
            .ok_or_else(|| format!("missing <core-plain-1@conformance.test> in INBOX: {msgs:?}"))?
            .id
            .clone();

        env.driver
            .mutate(plain_id.clone(), MutationAction::MarkRead)
            .await
            .map_err(|e| format!("MarkRead failed: {e}"))?;
        env.driver
            .mutate(plain_id, MutationAction::Archive)
            .await
            .map_err(|e| format!("Archive failed: {e}"))?;
        env.sync().await?;

        let srv_inbox = env
            .store
            .folder_snapshot("INBOX")
            .ok_or_else(|| "missing server INBOX".to_string())?;
        if srv_inbox.messages.len() != 1
            || !folder_has_msgid(&srv_inbox, "<core-multi-1@conformance.test>")
        {
            return Err(format!(
                "expected server INBOX to contain only <core-multi-1@conformance.test>, got: {:?}",
                srv_inbox
                    .messages
                    .iter()
                    .map(|m| (&m.message_id, &m.flags))
                    .collect::<Vec<_>>()
            ));
        }

        let srv_archive = env
            .store
            .folder_snapshot("Archive")
            .ok_or_else(|| "missing server Archive".to_string())?;
        let archived = srv_archive
            .messages
            .iter()
            .find(|m| {
                m.message_id
                    .as_deref()
                    .map(normalize_message_id)
                    .as_deref()
                    == Some("core-plain-1@conformance.test")
            })
            .ok_or_else(|| {
                format!(
                    "expected server Archive to contain <core-plain-1@conformance.test>, got: {:?}",
                    srv_archive.messages
                )
            })?;
        if !archived
            .flags
            .iter()
            .any(|f| f.eq_ignore_ascii_case("\\Seen"))
        {
            return Err(format!(
                "archived <core-plain-1@conformance.test> lost \\Seen flag during back-to-back MarkRead + Archive: {:?}",
                archived.flags
            ));
        }

        Ok(())
    }
    .await;
    env.teardown().await;
    res
}
