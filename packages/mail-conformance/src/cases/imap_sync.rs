//! IMAP sync, delta convergence, fault recovery, extension fallback, and mUTF-7 conformance cases.

use super::{contains_ascii_ci, find_by_msgid, find_thread_for, CaseEnv};
use crate::fixtures::core::{MSG_MULTIPART_ATTACH, MSG_PLAIN_1, MSG_RFC2047_UTF8};
use crate::mailbox::{
    decode_mutf7, normalize_message_id, ImapProfile, MailboxFolder, StoredMessage,
};
use crate::protocol::{DraftInput, DriverCapabilities, MessageSummary, MutationAction};
use crate::smtp_server::SmtpProfile;
use std::collections::BTreeSet;
use std::time::Duration;

const PLAIN_ID: &str = "<core-plain-1@conformance.test>";
const UTF8_ID: &str = "<core-utf8-1@conformance.test>";
const MULTI_ID: &str = "<core-multi-1@conformance.test>";

/// Execute one IMAP sync or recovery conformance case if `case_id` belongs to this module.
pub(crate) async fn run(
    case_id: &str,
    caps: &DriverCapabilities,
    driver_cmd: &str,
) -> Option<Result<(), String>> {
    match case_id {
        "sync.body_peek_preserves_unseen" => {
            Some(case_body_peek_preserves_unseen(driver_cmd).await)
        }
        "sync.delta_new_arrival" => Some(case_delta_new_arrival(driver_cmd).await),
        "sync.delta_remote_flag_and_expunge" => {
            Some(case_delta_remote_flag_and_expunge(driver_cmd).await)
        }
        "sync.expunge_clears_search_and_threads" => {
            Some(case_expunge_clears_search_and_threads(caps, driver_cmd).await)
        }
        "sync.uidvalidity_reset" => Some(case_uidvalidity_reset(driver_cmd).await),
        "sync.mid_sync_disconnect_recovery" => {
            Some(case_mid_sync_disconnect_recovery(driver_cmd).await)
        }
        "sync.partial_stream_truncation_recovery" => {
            Some(case_partial_stream_truncation_recovery(driver_cmd).await)
        }
        "sync.mid_session_expunge_msn_shift" => {
            Some(case_mid_session_expunge_msn_shift(driver_cmd).await)
        }
        "sync.condstore_nomodseq_fallback" => {
            Some(case_condstore_nomodseq_fallback(driver_cmd).await)
        }
        "sync.qresync_vanished_earlier" => Some(case_qresync_vanished_earlier(driver_cmd).await),
        "sync.idle_push_new_arrival" => Some(case_idle_push_new_arrival(driver_cmd).await),
        "sync.dot_delimiter_and_inbox_namespace" => {
            Some(case_dot_delimiter_and_inbox_namespace(driver_cmd).await)
        }
        "sync.sparse_uid_gaps" => Some(case_sparse_uid_gaps(driver_cmd).await),
        "sync.server_bye_and_alert_recovery" => {
            Some(case_server_bye_and_alert_recovery(driver_cmd).await)
        }
        "sync.overquota_permanent_failure_no_corrupt" => {
            Some(case_overquota_permanent_failure_no_corrupt(driver_cmd).await)
        }
        "sync.mutf7_non_ascii_and_ampersand_folders" => {
            Some(case_mutf7_non_ascii_and_ampersand_folders(driver_cmd).await)
        }
        _ => None,
    }
}

fn has_flag(msg: &StoredMessage, flag: &str) -> bool {
    msg.flags.iter().any(|f| f.eq_ignore_ascii_case(flag))
}

fn find_server_msg<'a>(folder: &'a MailboxFolder, target_id: &str) -> Option<&'a StoredMessage> {
    let want = normalize_message_id(target_id);
    folder.messages.iter().find(|m| {
        m.message_id.as_deref().map(normalize_message_id).as_deref() == Some(want.as_str())
    })
}

fn imap_command_verb(line: &str) -> Option<String> {
    let mut parts = line.split_whitespace();
    let _tag = parts.next()?;
    let verb = parts.next()?;
    Some(verb.to_ascii_uppercase())
}

fn assert_exact_message_ids(
    msgs: &[MessageSummary],
    expected: &[&str],
    context: &str,
) -> Result<(), String> {
    if msgs.len() != expected.len() {
        return Err(format!(
            "{context}: expected {} messages, got {}",
            expected.len(),
            msgs.len()
        ));
    }
    let mut seen = BTreeSet::new();
    for msg in msgs {
        let Some(ref raw_id) = msg.message_id else {
            return Err(format!(
                "{context}: message `{}` is missing Message-ID",
                msg.id
            ));
        };
        let norm = normalize_message_id(raw_id);
        if !seen.insert(norm.clone()) {
            return Err(format!("{context}: duplicate Message-ID `{norm}`"));
        }
    }
    let want: BTreeSet<String> = expected.iter().copied().map(normalize_message_id).collect();
    if seen != want {
        return Err(format!(
            "{context}: Message-ID set mismatch: expected {want:?}, got {seen:?}"
        ));
    }
    Ok(())
}

async fn case_body_peek_preserves_unseen(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        env.store.deliver(
            "INBOX",
            MSG_PLAIN_1.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:00:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;
        let plain = find_by_msgid(&msgs, PLAIN_ID)
            .ok_or_else(|| format!("missing `{PLAIN_ID}` in INBOX"))?;
        let _detail = env
            .driver
            .read_message(plain.id.clone())
            .await
            .map_err(|e| format!("read_message failed: {e}"))?;

        let inbox = env
            .store
            .folder_snapshot("INBOX")
            .ok_or_else(|| "missing server INBOX snapshot".to_string())?;
        let server_msg = find_server_msg(&inbox, PLAIN_ID)
            .ok_or_else(|| format!("missing `{PLAIN_ID}` on server INBOX"))?;
        if has_flag(server_msg, "\\Seen") {
            return Err(format!(
                "server INBOX message `{PLAIN_ID}` gained \\Seen flag after sync/read: {:?}",
                server_msg.flags
            ));
        }
        for cmd in env.store.command_log() {
            let upper = cmd.to_ascii_uppercase();
            if upper.contains("FETCH") && upper.contains("BODY[") {
                return Err(format!(
                    "driver issued non-peek BODY[] FETCH command on wire: {cmd}"
                ));
            }
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_delta_new_arrival(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        env.store.deliver(
            "INBOX",
            MSG_PLAIN_1.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:00:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let first = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("initial list_messages failed: {e}"))?;
        assert_exact_message_ids(&first, &[PLAIN_ID], "initial sync")?;

        env.store.clear_command_log();
        env.store.deliver(
            "INBOX",
            MSG_RFC2047_UTF8.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:15:00 +0000",
        );
        env.sync().await?;

        let second = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("delta list_messages failed: {e}"))?;
        assert_exact_message_ids(&second, &[PLAIN_ID, UTF8_ID], "delta new arrival")?;
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_delta_remote_flag_and_expunge(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        env.store.deliver(
            "INBOX",
            MSG_PLAIN_1.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:00:00 +0000",
        );
        env.store.deliver(
            "INBOX",
            MSG_RFC2047_UTF8.as_bytes().to_vec(),
            &["\\Seen"],
            "15-Dec-2026 09:15:00 +0000",
        );
        env.store.deliver(
            "INBOX",
            MSG_MULTIPART_ATTACH.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:30:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let before = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("initial list_messages failed: {e}"))?;
        assert_exact_message_ids(&before, &[PLAIN_ID, UTF8_ID, MULTI_ID], "initial sync")?;

        if !env
            .store
            .set_flags_by_message_id("INBOX", PLAIN_ID, &["\\Seen", "\\Flagged"])
        {
            return Err(format!("failed to update server flags on `{PLAIN_ID}`"));
        }
        if !env.store.set_flags_by_message_id("INBOX", UTF8_ID, &[]) {
            return Err(format!("failed to clear server flags on `{UTF8_ID}`"));
        }
        if !env.store.expunge_by_message_id("INBOX", MULTI_ID) {
            return Err(format!("failed to expunge `{MULTI_ID}` on server"));
        }

        env.sync().await?;

        let after = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("post-mutation list_messages failed: {e}"))?;
        assert_exact_message_ids(&after, &[PLAIN_ID, UTF8_ID], "post remote flag and expunge")?;

        let plain = find_by_msgid(&after, PLAIN_ID)
            .ok_or_else(|| format!("missing `{PLAIN_ID}` after sync"))?;
        if plain.is_unread || !plain.is_starred {
            return Err(format!(
                "expected `{PLAIN_ID}` to be read and starred, got unread={} starred={}",
                plain.is_unread, plain.is_starred
            ));
        }

        let utf8 = find_by_msgid(&after, UTF8_ID)
            .ok_or_else(|| format!("missing `{UTF8_ID}` after sync"))?;
        if !utf8.is_unread {
            return Err(format!(
                "expected `{UTF8_ID}` to become unread after remote \\Seen removal"
            ));
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_expunge_clears_search_and_threads(
    caps: &DriverCapabilities,
    driver_cmd: &str,
) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        env.store.deliver(
            "INBOX",
            MSG_PLAIN_1.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:00:00 +0000",
        );
        env.store.deliver(
            "INBOX",
            MSG_RFC2047_UTF8.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:15:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let before_hits = env
            .driver
            .search("budget".to_string())
            .await
            .map_err(|e| format!("initial search failed: {e}"))?;
        if find_by_msgid(&before_hits, PLAIN_ID).is_none() {
            return Err(format!(
                "search(\"budget\") did not find `{PLAIN_ID}` before expunge"
            ));
        }

        if !env.store.expunge_by_message_id("INBOX", PLAIN_ID) {
            return Err(format!("failed to expunge `{PLAIN_ID}` on server"));
        }
        env.sync().await?;

        let after_msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("post-expunge list_messages failed: {e}"))?;
        assert_exact_message_ids(&after_msgs, &[UTF8_ID], "post-expunge INBOX")?;

        let after_hits = env
            .driver
            .search("budget".to_string())
            .await
            .map_err(|e| format!("post-expunge search failed: {e}"))?;
        if find_by_msgid(&after_hits, PLAIN_ID).is_some() {
            return Err(format!(
                "expunged message `{PLAIN_ID}` still appears in search(\"budget\")"
            ));
        }

        if caps.threading {
            let threads = env
                .driver
                .list_threads()
                .await
                .map_err(|e| format!("list_threads failed: {e}"))?;
            if find_thread_for(&threads, PLAIN_ID).is_some() {
                return Err(format!(
                    "expunged message `{PLAIN_ID}` still appears in list_threads()"
                ));
            }
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_uidvalidity_reset(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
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

        let before = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("initial list_messages failed: {e}"))?;
        assert_exact_message_ids(&before, &[PLAIN_ID, MULTI_ID], "before UIDVALIDITY bump")?;

        if env.store.bump_uidvalidity("INBOX").is_none() {
            return Err("failed to bump UIDVALIDITY on server INBOX".to_string());
        }
        env.sync().await?;

        let after = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("post-UIDVALIDITY list_messages failed: {e}"))?;
        assert_exact_message_ids(&after, &[PLAIN_ID, MULTI_ID], "after UIDVALIDITY bump")?;

        let plain = find_by_msgid(&after, PLAIN_ID)
            .ok_or_else(|| format!("missing `{PLAIN_ID}` after UIDVALIDITY reset"))?;
        env.driver
            .mutate(plain.id.clone(), MutationAction::MarkRead)
            .await
            .map_err(|e| format!("MarkRead mutation failed after UIDVALIDITY reset: {e}"))?;
        env.sync().await?;

        let inbox = env
            .store
            .folder_snapshot("INBOX")
            .ok_or_else(|| "missing server INBOX snapshot".to_string())?;
        let server_plain = find_server_msg(&inbox, PLAIN_ID)
            .ok_or_else(|| format!("missing `{PLAIN_ID}` on server INBOX"))?;
        if server_plain.uid != 500 {
            return Err(format!(
                "expected renumbered UID 500 for `{PLAIN_ID}`, got {}",
                server_plain.uid
            ));
        }
        if !has_flag(server_plain, "\\Seen") {
            return Err(format!(
                "MarkRead after UIDVALIDITY reset did not set \\Seen on server UID {}",
                server_plain.uid
            ));
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_mid_sync_disconnect_recovery(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        env.store.deliver(
            "INBOX",
            MSG_PLAIN_1.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:00:00 +0000",
        );
        env.store.deliver(
            "INBOX",
            MSG_RFC2047_UTF8.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:15:00 +0000",
        );
        env.store.deliver(
            "INBOX",
            MSG_MULTIPART_ATTACH.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:30:00 +0000",
        );
        env.store.faults().arm_disconnect_on_fetch(1);
        env.setup_default().await?;

        if env.sync().await.is_err() {
            env.sync().await?;
        }

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed after disconnect recovery: {e}"))?;
        assert_exact_message_ids(
            &msgs,
            &[PLAIN_ID, UTF8_ID, MULTI_ID],
            "mid-sync disconnect recovery",
        )?;
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_partial_stream_truncation_recovery(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        env.store.deliver(
            "INBOX",
            MSG_PLAIN_1.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:00:00 +0000",
        );
        env.store.deliver(
            "INBOX",
            MSG_RFC2047_UTF8.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:15:00 +0000",
        );
        env.store.deliver(
            "INBOX",
            MSG_MULTIPART_ATTACH.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:30:00 +0000",
        );
        env.store.faults().arm_partial_fetch_truncation(48);
        env.setup_default().await?;

        if env.sync().await.is_err() {
            env.sync().await?;
        }

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed after truncation recovery: {e}"))?;
        assert_exact_message_ids(
            &msgs,
            &[PLAIN_ID, UTF8_ID, MULTI_ID],
            "partial stream truncation recovery",
        )?;

        let multi = find_by_msgid(&msgs, MULTI_ID)
            .ok_or_else(|| format!("missing `{MULTI_ID}` after recovery"))?;
        let detail = env
            .driver
            .read_message(multi.id.clone())
            .await
            .map_err(|e| format!("read_message failed for `{MULTI_ID}`: {e}"))?;
        let has_invoice = detail.body_text.contains("2026-42")
            || detail
                .body_html
                .as_deref()
                .is_some_and(|h| h.contains("2026-42"));
        if !has_invoice {
            return Err(format!(
                "body of `{MULTI_ID}` did not contain `2026-42` after truncation recovery: text={:?}",
                detail.body_text
            ));
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_mid_session_expunge_msn_shift(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        env.store.deliver(
            "INBOX",
            MSG_PLAIN_1.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:00:00 +0000",
        );
        env.store.deliver(
            "INBOX",
            MSG_RFC2047_UTF8.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:15:00 +0000",
        );
        env.store.deliver(
            "INBOX",
            MSG_MULTIPART_ATTACH.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:30:00 +0000",
        );
        env.store.faults().arm_expunge_during_fetch_once();
        env.setup_default().await?;

        if env.sync().await.is_err() {
            env.sync().await?;
        }
        env.sync().await?;

        if !env.store.faults().expunge_during_fetch_fired() {
            return Err(
                "server did not emit mid-FETCH EXPUNGE during sync (scenario unexercised)"
                    .to_string(),
            );
        }

        let server_inbox = env
            .store
            .folder_snapshot("INBOX")
            .ok_or_else(|| "missing server INBOX snapshot".to_string())?;
        let expected_refs = [UTF8_ID, MULTI_ID];

        let client_msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed after mid-session expunge: {e}"))?;
        assert_exact_message_ids(
            &client_msgs,
            &expected_refs,
            "mid-session expunge convergence",
        )?;

        if server_inbox.messages.len() != 2 || find_by_msgid(&client_msgs, PLAIN_ID).is_some() {
            return Err(format!(
                "expunged message `{PLAIN_ID}` still present after mid-session expunge"
            ));
        }

        let multi = find_by_msgid(&client_msgs, MULTI_ID)
            .ok_or_else(|| format!("missing `{MULTI_ID}` after mid-session expunge"))?;
        let utf8 = find_by_msgid(&client_msgs, UTF8_ID)
            .ok_or_else(|| format!("missing `{UTF8_ID}` after mid-session expunge"))?;
        if !contains_ascii_ci(&multi.subject, "2026-42") {
            return Err(format!(
                "possible swapped headers on `{MULTI_ID}`: subject={:?}",
                multi.subject
            ));
        }
        if contains_ascii_ci(&utf8.subject, "2026-42") {
            return Err(format!(
                "swapped headers detected on `{UTF8_ID}`: subject={:?}",
                utf8.subject
            ));
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_condstore_nomodseq_fallback(driver_cmd: &str) -> Result<(), String> {
    let mut nomodseq_folders = BTreeSet::new();
    nomodseq_folders.insert("INBOX".to_string());
    let profile = ImapProfile {
        nomodseq_folders,
        ..ImapProfile::default()
    };
    let mut env = CaseEnv::start_custom(
        driver_cmd,
        profile,
        SmtpProfile::default(),
        false,
        false,
        false,
        false,
    )
    .await?;
    let res = async {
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

        let before = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("initial list_messages failed: {e}"))?;
        assert_exact_message_ids(&before, &[PLAIN_ID, MULTI_ID], "NOMODSEQ initial sync")?;

        if !env
            .store
            .set_flags_by_message_id("INBOX", PLAIN_ID, &["\\Seen"])
        {
            return Err(format!("failed to set \\Seen on server for `{PLAIN_ID}`"));
        }
        env.sync().await?;

        let after = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("post-flag list_messages failed: {e}"))?;
        let plain = find_by_msgid(&after, PLAIN_ID)
            .ok_or_else(|| format!("missing `{PLAIN_ID}` after NOMODSEQ sync"))?;
        if plain.is_unread {
            return Err(format!(
                "expected `{PLAIN_ID}` to be marked read under NOMODSEQ fallback"
            ));
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_qresync_vanished_earlier(driver_cmd: &str) -> Result<(), String> {
    let profile = ImapProfile {
        enable_qresync: true,
        enable_condstore: true,
        ..ImapProfile::default()
    };
    let mut env = CaseEnv::start_custom(
        driver_cmd,
        profile,
        SmtpProfile::default(),
        false,
        false,
        false,
        false,
    )
    .await?;
    let res = async {
        env.store.deliver(
            "INBOX",
            MSG_PLAIN_1.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:00:00 +0000",
        );
        env.store.deliver(
            "INBOX",
            MSG_RFC2047_UTF8.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:15:00 +0000",
        );
        env.store.deliver(
            "INBOX",
            MSG_MULTIPART_ATTACH.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:30:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let before = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("initial list_messages failed: {e}"))?;
        assert_exact_message_ids(
            &before,
            &[PLAIN_ID, UTF8_ID, MULTI_ID],
            "QRESYNC initial sync",
        )?;

        if !env.store.expunge_by_message_id("INBOX", UTF8_ID) {
            return Err(format!("failed to expunge `{UTF8_ID}` on server"));
        }
        env.sync().await?;

        let after = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("post-vanished list_messages failed: {e}"))?;
        assert_exact_message_ids(&after, &[PLAIN_ID, MULTI_ID], "QRESYNC VANISHED (EARLIER)")?;
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_idle_push_new_arrival(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        env.store.deliver(
            "INBOX",
            MSG_PLAIN_1.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:00:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let before = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("initial list_messages failed: {e}"))?;
        assert_exact_message_ids(&before, &[PLAIN_ID], "before IDLE push")?;

        let store = env.store.clone();
        let pusher = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(150)).await;
            store.deliver(
                "INBOX",
                MSG_RFC2047_UTF8.as_bytes().to_vec(),
                &[],
                "15-Dec-2026 09:15:00 +0000",
            );
        });

        let idle_res = env
            .driver
            .idle_check(3000)
            .await
            .map_err(|e| format!("idle_check failed: {e}"));
        let _ = pusher.await;
        idle_res?;

        let after = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("post-IDLE list_messages failed: {e}"))?;
        assert_exact_message_ids(&after, &[PLAIN_ID, UTF8_ID], "after IDLE push")?;

        let saw_idle = env
            .store
            .command_log()
            .iter()
            .any(|cmd| imap_command_verb(cmd).as_deref() == Some("IDLE"));
        if !saw_idle {
            return Err("IMAP server command log did not record an IDLE command".to_string());
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_dot_delimiter_and_inbox_namespace(driver_cmd: &str) -> Result<(), String> {
    let profile = ImapProfile {
        delimiter: ".".to_string(),
        namespace_prefix: "INBOX.".to_string(),
        ..ImapProfile::default()
    };
    let mut env = CaseEnv::start_custom(
        driver_cmd,
        profile,
        SmtpProfile::default(),
        false,
        false,
        false,
        false,
    )
    .await?;
    let res = async {
        env.store.deliver(
            "INBOX",
            MSG_PLAIN_1.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:00:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;
        let plain = find_by_msgid(&msgs, PLAIN_ID)
            .ok_or_else(|| format!("missing `{PLAIN_ID}` in INBOX"))?;

        env.driver
            .mutate(plain.id.clone(), MutationAction::Archive)
            .await
            .map_err(|e| format!("Archive mutation failed: {e}"))?;
        env.sync().await?;

        let server_inbox = env
            .store
            .folder_snapshot("INBOX")
            .ok_or_else(|| "missing server INBOX snapshot".to_string())?;
        if !server_inbox.messages.is_empty() {
            return Err(format!(
                "expected server INBOX to be empty after Archive, found {} messages",
                server_inbox.messages.len()
            ));
        }

        let server_archive = env
            .store
            .folder_snapshot("INBOX.Archive")
            .ok_or_else(|| "missing server `INBOX.Archive` snapshot".to_string())?;
        if find_server_msg(&server_archive, PLAIN_ID).is_none() {
            return Err(format!(
                "expected `{PLAIN_ID}` inside server `INBOX.Archive`, found {} messages",
                server_archive.messages.len()
            ));
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_sparse_uid_gaps(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        env.store.deliver_with_uid(
            "INBOX",
            5,
            MSG_PLAIN_1.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:00:00 +0000",
        );
        env.store.deliver_with_uid(
            "INBOX",
            1042,
            MSG_RFC2047_UTF8.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:15:00 +0000",
        );
        env.store.deliver_with_uid(
            "INBOX",
            999_999,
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
            .map_err(|e| format!("list_messages failed for sparse UIDs: {e}"))?;
        assert_exact_message_ids(&msgs, &[PLAIN_ID, UTF8_ID, MULTI_ID], "sparse UID gaps")?;
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_server_bye_and_alert_recovery(driver_cmd: &str) -> Result<(), String> {
    let profile = ImapProfile {
        send_alert_on_select: Some("Maintenance window tonight".to_string()),
        ..ImapProfile::default()
    };
    let mut env = CaseEnv::start_custom(
        driver_cmd,
        profile,
        SmtpProfile::default(),
        false,
        false,
        false,
        false,
    )
    .await?;
    let res = async {
        env.store.deliver(
            "INBOX",
            MSG_PLAIN_1.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:00:00 +0000",
        );
        env.store.faults().arm_bye_on_select_once();
        env.setup_default().await?;

        if env.sync().await.is_err() {
            env.sync().await?;
        }

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed after BYE/ALERT recovery: {e}"))?;
        assert_exact_message_ids(&msgs, &[PLAIN_ID], "BYE and ALERT recovery")?;
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_overquota_permanent_failure_no_corrupt(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        env.store.deliver(
            "INBOX",
            MSG_PLAIN_1.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:00:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let before = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("initial list_messages failed: {e}"))?;
        assert_exact_message_ids(&before, &[PLAIN_ID], "before OVERQUOTA")?;

        env.store.faults().arm_overquota_once();
        let draft = DraftInput {
            to: vec!["alice@example.org".to_string()],
            cc: Vec::new(),
            bcc: Vec::new(),
            subject: "Overquota draft".to_string(),
            body: "Payload that triggers NO [OVERQUOTA].".to_string(),
            attachments: Vec::new(),
        };
        let surfaced = match env.driver.save_draft(draft).await {
            Err(_) => true,
            Ok(_) => env.sync().await.is_err(),
        };
        if !surfaced {
            return Err(
                "driver silently succeeded despite server NO [OVERQUOTA] rejection".to_string(),
            );
        }

        env.sync().await?;
        let after = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("post-OVERQUOTA list_messages failed: {e}"))?;
        assert_exact_message_ids(&after, &[PLAIN_ID], "post-OVERQUOTA inbox integrity")?;
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_mutf7_non_ascii_and_ampersand_folders(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        env.setup_default().await?;
        env.sync().await?;

        env.driver
            .create_folder("R&D".to_string())
            .await
            .map_err(|e| format!("create_folder(\"R&D\") failed: {e}"))?;

        let folders_after_rd = env.store.list_folders();
        if !folders_after_rd
            .iter()
            .any(|f| decode_mutf7(&f.name) == "R&D")
        {
            return Err("server folder list missing decoded `R&D` folder".to_string());
        }
        let saw_wire_rd = env.store.command_log().iter().any(|c| c.contains("R&-D"));
        if !saw_wire_rd {
            return Err(
                "IMAP command log did not encode literal `&` in `R&D` as `R&-D`".to_string(),
            );
        }

        env.driver
            .create_folder("Café".to_string())
            .await
            .map_err(|e| format!("create_folder(\"Café\") failed: {e}"))?;

        let folders_after_cafe = env.store.list_folders();
        let has_server_cafe = folders_after_cafe
            .iter()
            .any(|f| decode_mutf7(&f.name) == "Café" && (f.name == "Caf&AOk-" || f.name == "Café"));
        if !has_server_cafe {
            return Err("server folder list missing decoded `Café` folder".to_string());
        }

        let driver_folders = env
            .driver
            .list_folders()
            .await
            .map_err(|e| format!("driver list_folders failed: {e}"))?;
        if !driver_folders.iter().any(|f| f.name == "R&D") {
            return Err(format!(
                "driver list_folders did not return decoded `R&D`: {:?}",
                driver_folders
                    .iter()
                    .map(|f| f.name.as_str())
                    .collect::<Vec<_>>()
            ));
        }
        if !driver_folders.iter().any(|f| f.name == "Café") {
            return Err(format!(
                "driver list_folders did not return decoded `Café`: {:?}",
                driver_folders
                    .iter()
                    .map(|f| f.name.as_str())
                    .collect::<Vec<_>>()
            ));
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}
