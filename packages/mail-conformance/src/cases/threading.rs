//! RFC 5256 and JWZ email threading conformance cases.

use crate::cases::{find_thread_for, thread_contains, CaseEnv};
use crate::fixtures::{
    build_cycle_and_self_reference, build_distinct_subject_references_chain,
    build_duplicate_message_ids, build_in_reply_to_vs_references_conflict,
    build_localized_subject_prefixes, build_phantom_root_late_arrival, build_phantom_root_siblings,
    build_subject_separation_and_headerless_reply, deliver_thread_fixtures,
};
use crate::mailbox::normalize_message_id;
use crate::protocol::{DriverCapabilities, ThreadView};

/// Dispatch a threading profile conformance test case.
pub(crate) async fn run(
    case_id: &str,
    _caps: &DriverCapabilities,
    driver_cmd: &str,
) -> Option<Result<(), String>> {
    match case_id {
        "threading.references_chain" => Some(case_references_chain(driver_cmd).await),
        "threading.out_of_order_and_missing_parent" => {
            Some(case_out_of_order_and_missing_parent(driver_cmd).await)
        }
        "threading.phantom_root_heals_on_late_arrival" => {
            Some(case_phantom_root_heals_on_late_arrival(driver_cmd).await)
        }
        "threading.cycle_and_self_reference" => {
            Some(case_cycle_and_self_reference(driver_cmd).await)
        }
        "threading.subject_separation_vs_fallback" => {
            Some(case_subject_separation_vs_fallback(driver_cmd).await)
        }
        "threading.localized_subject_prefixes" => {
            Some(case_localized_subject_prefixes(driver_cmd).await)
        }
        "threading.references_beats_conflicting_in_reply_to" => {
            Some(case_references_beats_conflicting_in_reply_to(driver_cmd).await)
        }
        "threading.duplicate_message_id_no_drop" => {
            Some(case_duplicate_message_id_no_drop(driver_cmd).await)
        }
        _ => None,
    }
}

fn position_in_thread(thread: &ThreadView, msgid: &str) -> Option<usize> {
    let want = normalize_message_id(msgid);
    thread
        .message_ids
        .iter()
        .position(|id| normalize_message_id(id) == want)
}

async fn case_references_chain(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        deliver_thread_fixtures(
            &env.store,
            "INBOX",
            &build_distinct_subject_references_chain(),
        );
        env.setup_default().await?;
        env.sync().await?;

        let threads = env
            .driver
            .list_threads()
            .await
            .map_err(|e| format!("list_threads failed: {e}"))?;
        let [thread] = threads.as_slice() else {
            return Err(format!(
                "expected exactly 1 thread for References chain, got {}: {threads:?}",
                threads.len()
            ));
        };
        for expected in [
            "<thr-chain-1@conformance.test>",
            "<thr-chain-2@conformance.test>",
            "<thr-chain-3@conformance.test>",
        ] {
            if !thread_contains(thread, expected) {
                return Err(format!(
                    "thread missing `{expected}`: {:?}",
                    thread.message_ids
                ));
            }
        }
        if thread.message_ids.len() != 3 {
            return Err(format!(
                "expected 3 messages in References chain thread, got {}: {:?}",
                thread.message_ids.len(),
                thread.message_ids
            ));
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_out_of_order_and_missing_parent(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        deliver_thread_fixtures(&env.store, "INBOX", &build_phantom_root_siblings());
        env.setup_default().await?;
        env.sync().await?;

        let threads = env
            .driver
            .list_threads()
            .await
            .map_err(|e| format!("list_threads failed: {e}"))?;
        let [thread] = threads.as_slice() else {
            return Err(format!(
                "expected exactly 1 phantom-root thread, got {}: {threads:?}",
                threads.len()
            ));
        };
        let pos_a = position_in_thread(thread, "<thr-phantom-child-a@conformance.test>")
            .ok_or_else(|| {
                format!(
                    "thread missing `<thr-phantom-child-a@conformance.test>`: {:?}",
                    thread.message_ids
                )
            })?;
        let pos_b = position_in_thread(thread, "<thr-phantom-child-b@conformance.test>")
            .ok_or_else(|| {
                format!(
                    "thread missing `<thr-phantom-child-b@conformance.test>`: {:?}",
                    thread.message_ids
                )
            })?;
        if pos_a >= pos_b {
            return Err(format!(
                "expected chronological ordering (`child-a` 08:10 before `child-b` 08:20), got: {:?}",
                thread.message_ids
            ));
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_phantom_root_heals_on_late_arrival(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        deliver_thread_fixtures(&env.store, "INBOX", &build_phantom_root_siblings());
        env.setup_default().await?;
        env.sync().await?;

        let initial_threads = env
            .driver
            .list_threads()
            .await
            .map_err(|e| format!("initial list_threads failed: {e}"))?;
        let [initial] = initial_threads.as_slice() else {
            return Err(format!(
                "expected 1 phantom-root thread before root arrival, got {}: {initial_threads:?}",
                initial_threads.len()
            ));
        };
        if !thread_contains(initial, "<thr-phantom-child-a@conformance.test>")
            || !thread_contains(initial, "<thr-phantom-child-b@conformance.test>")
            || initial.message_ids.len() != 2
        {
            return Err(format!(
                "expected 2 sibling messages before root arrival, got: {:?}",
                initial.message_ids
            ));
        }

        deliver_thread_fixtures(&env.store, "INBOX", &[build_phantom_root_late_arrival()]);
        env.sync().await?;

        let healed_threads = env
            .driver
            .list_threads()
            .await
            .map_err(|e| format!("post-healing list_threads failed: {e}"))?;
        let [healed] = healed_threads.as_slice() else {
            return Err(format!(
                "expected still exactly 1 thread after late root arrival, got {}: {healed_threads:?}",
                healed_threads.len()
            ));
        };
        for expected in [
            "<thr-phantom-root@conformance.test>",
            "<thr-phantom-child-a@conformance.test>",
            "<thr-phantom-child-b@conformance.test>",
        ] {
            if !thread_contains(healed, expected) {
                return Err(format!(
                    "healed thread missing `{expected}`: {:?}",
                    healed.message_ids
                ));
            }
        }
        if healed.message_ids.len() != 3 {
            return Err(format!(
                "expected 3 messages in healed thread, got {}: {:?}",
                healed.message_ids.len(),
                healed.message_ids
            ));
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_cycle_and_self_reference(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        deliver_thread_fixtures(&env.store, "INBOX", &build_cycle_and_self_reference());
        env.setup_default().await?;
        env.sync().await?;

        let threads = env
            .driver
            .list_threads()
            .await
            .map_err(|e| format!("list_threads failed: {e}"))?;

        let t_cyc_a = find_thread_for(&threads, "<thr-cyc-a@conformance.test>")
            .ok_or_else(|| "missing <thr-cyc-a@conformance.test> in threads".to_string())?;
        let t_cyc_b = find_thread_for(&threads, "<thr-cyc-b@conformance.test>")
            .ok_or_else(|| "missing <thr-cyc-b@conformance.test> in threads".to_string())?;
        let t_self = find_thread_for(&threads, "<thr-self-ref@conformance.test>")
            .ok_or_else(|| "missing <thr-self-ref@conformance.test> in threads".to_string())?;
        let t_c3_1 = find_thread_for(&threads, "<thr-cyc3-1@conformance.test>")
            .ok_or_else(|| "missing <thr-cyc3-1@conformance.test> in threads".to_string())?;
        let t_c3_2 = find_thread_for(&threads, "<thr-cyc3-2@conformance.test>")
            .ok_or_else(|| "missing <thr-cyc3-2@conformance.test> in threads".to_string())?;
        let t_c3_3 = find_thread_for(&threads, "<thr-cyc3-3@conformance.test>")
            .ok_or_else(|| "missing <thr-cyc3-3@conformance.test> in threads".to_string())?;

        if t_cyc_a.id != t_cyc_b.id {
            return Err(format!(
                "expected 2-node cycle A and B in same thread, got `{}` vs `{}`",
                t_cyc_a.id, t_cyc_b.id
            ));
        }
        if t_c3_1.id != t_c3_2.id || t_c3_2.id != t_c3_3.id {
            return Err(format!(
                "expected 3-node cycle messages in same thread, got `{}`, `{}`, `{}`",
                t_c3_1.id, t_c3_2.id, t_c3_3.id
            ));
        }
        if t_self.id == t_cyc_a.id || t_self.id == t_c3_1.id {
            return Err(format!(
                "self-referencing message merged into unrelated cyclic thread: {threads:?}"
            ));
        }
        if t_cyc_a.id == t_c3_1.id {
            return Err(format!(
                "2-node cycle and 3-node cycle merged into the same thread: {threads:?}"
            ));
        }
        let total: usize = threads.iter().map(|t| t.message_ids.len()).sum();
        if total != 6 {
            return Err(format!(
                "expected all 6 cyclic/self-ref messages present across threads, got {total}: {threads:?}"
            ));
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_subject_separation_vs_fallback(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        deliver_thread_fixtures(
            &env.store,
            "INBOX",
            &build_subject_separation_and_headerless_reply(),
        );
        env.setup_default().await?;
        env.sync().await?;

        let threads = env
            .driver
            .list_threads()
            .await
            .map_err(|e| format!("list_threads failed: {e}"))?;

        let t1a = find_thread_for(&threads, "<thr-sep-1a@conformance.test>")
            .ok_or_else(|| "missing <thr-sep-1a@conformance.test>".to_string())?;
        let t1b = find_thread_for(&threads, "<thr-sep-1b@conformance.test>")
            .ok_or_else(|| "missing <thr-sep-1b@conformance.test>".to_string())?;
        let t2a = find_thread_for(&threads, "<thr-sep-2a@conformance.test>")
            .ok_or_else(|| "missing <thr-sep-2a@conformance.test>".to_string())?;
        let t2b = find_thread_for(&threads, "<thr-sep-2b@conformance.test>")
            .ok_or_else(|| "missing <thr-sep-2b@conformance.test>".to_string())?;
        let t3_root = find_thread_for(&threads, "<thr-hdrless-root@conformance.test>")
            .ok_or_else(|| "missing <thr-hdrless-root@conformance.test>".to_string())?;
        let t3_reply = find_thread_for(&threads, "<thr-hdrless-reply@conformance.test>")
            .ok_or_else(|| "missing <thr-hdrless-reply@conformance.test>".to_string())?;

        if t1a.id != t1b.id {
            return Err(format!(
                "expected <thr-sep-1a> and <thr-sep-1b> in same thread, got `{}` vs `{}`",
                t1a.id, t1b.id
            ));
        }
        if t2a.id != t2b.id {
            return Err(format!(
                "expected <thr-sep-2a> and <thr-sep-2b> in same thread, got `{}` vs `{}`",
                t2a.id, t2b.id
            ));
        }
        if t1a.id == t2a.id {
            return Err(
                "header-distinct threads with identical Subject were erroneously merged"
                    .to_string(),
            );
        }
        if t3_root.id != t3_reply.id {
            return Err(format!(
                "expected headerless Re: reply to group with root, got `{}` vs `{}`",
                t3_root.id, t3_reply.id
            ));
        }
        if t3_root.id == t1a.id || t3_root.id == t2a.id {
            return Err(
                "headerless standup thread merged with unrelated status-update thread".to_string(),
            );
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_localized_subject_prefixes(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        deliver_thread_fixtures(&env.store, "INBOX", &build_localized_subject_prefixes());
        env.setup_default().await?;
        env.sync().await?;

        let threads = env
            .driver
            .list_threads()
            .await
            .map_err(|e| format!("list_threads failed: {e}"))?;
        let [thread] = threads.as_slice() else {
            return Err(format!(
                "expected exactly 1 thread for localized subject prefixes (AW:/SV:/Re[2]:), got {}: {threads:?}",
                threads.len()
            ));
        };
        for expected in [
            "<thr-loc-root@conformance.test>",
            "<thr-loc-aw@conformance.test>",
            "<thr-loc-sv@conformance.test>",
            "<thr-loc-re2@conformance.test>",
        ] {
            if !thread_contains(thread, expected) {
                return Err(format!(
                    "localized prefix thread missing `{expected}`: {:?}",
                    thread.message_ids
                ));
            }
        }
        if thread.message_ids.len() != 4 {
            return Err(format!(
                "expected 4 messages in localized prefix thread, got {}: {:?}",
                thread.message_ids.len(),
                thread.message_ids
            ));
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_references_beats_conflicting_in_reply_to(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        deliver_thread_fixtures(
            &env.store,
            "INBOX",
            &build_in_reply_to_vs_references_conflict(),
        );
        env.setup_default().await?;
        env.sync().await?;

        let threads = env
            .driver
            .list_threads()
            .await
            .map_err(|e| format!("list_threads failed: {e}"))?;

        let t_ref_root = find_thread_for(&threads, "<thr-conflict-ref-root@conformance.test>")
            .ok_or_else(|| "missing <thr-conflict-ref-root@conformance.test>".to_string())?;
        let t_irt_root = find_thread_for(&threads, "<thr-conflict-irt-root@conformance.test>")
            .ok_or_else(|| "missing <thr-conflict-irt-root@conformance.test>".to_string())?;
        let t_child = find_thread_for(&threads, "<thr-conflict-child@conformance.test>")
            .ok_or_else(|| "missing <thr-conflict-child@conformance.test>".to_string())?;

        if t_child.id != t_ref_root.id {
            return Err(format!(
                "expected <thr-conflict-child> in References root thread `{}`, got `{}`",
                t_ref_root.id, t_child.id
            ));
        }
        if t_child.id == t_irt_root.id {
            return Err(
                "<thr-conflict-child> erroneously grouped with conflicting In-Reply-To root"
                    .to_string(),
            );
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_duplicate_message_id_no_drop(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        deliver_thread_fixtures(&env.store, "INBOX", &build_duplicate_message_ids());
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;
        if msgs.len() != 3 {
            return Err(format!(
                "expected 3 messages in INBOX (duplicate Message-ID must not be dropped), got {}",
                msgs.len()
            ));
        }

        let threads = env
            .driver
            .list_threads()
            .await
            .map_err(|e| format!("list_threads failed: {e}"))?;
        if find_thread_for(&threads, "<thr-dup-child@conformance.test>").is_none() {
            return Err(format!(
                "expected `<thr-dup-child@conformance.test>` in threads, got: {threads:?}"
            ));
        }
        let total: usize = threads.iter().map(|t| t.message_ids.len()).sum();
        if total != 3 {
            return Err(format!(
                "expected all 3 messages preserved across threads, got {total}: {threads:?}"
            ));
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}
