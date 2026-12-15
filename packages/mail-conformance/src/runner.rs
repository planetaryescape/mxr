//! Conformance test runner, oracle assertions, and `xfail` manifest support.

use crate::corpus::{
    make_simple_eml, seed_baseline_core, Profile, TestCaseMeta, MSG_HOSTILE_XSS_AND_INJECTION,
    MSG_MALFORMED_MINIMAL, MSG_MULTIPART_ATTACH, MSG_NESTED_RFC822, MSG_PLAIN_1, MSG_RFC2047_UTF8,
    MSG_UNSUBSCRIBE_ONECLICK, TEST_CATALOG,
};
use crate::driver::{DriverError, DriverProcess};
use crate::imap_server::ImapServerHandle;
use crate::mailbox::{extract_header, normalize_message_id, ShadowMailboxStore};
use crate::protocol::{
    DraftInput, DriverCapabilities, MessageSummary, MutationAction, ReplyInput, SendInput,
    SetupParams,
};
use crate::smtp_server::SmtpServerHandle;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Instant;

/// Execution outcome for one conformance test case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TestOutcome {
    Pass,
    Fail,
    Skip,
    Xfail,
    Xpass,
}

/// Result record for one executed conformance case.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TestResult {
    pub id: String,
    pub profile: Profile,
    pub title: String,
    pub spec_anchor: String,
    pub outcome: TestOutcome,
    pub duration_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xfail_issue: Option<String>,
}

/// Complete report for one app run across selected profiles.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SuiteReport {
    pub app: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    pub suite_version: String,
    pub capabilities: DriverCapabilities,
    pub passed: usize,
    pub failed: usize,
    pub skipped: usize,
    pub xfailed: usize,
    pub xpassed: usize,
    pub total: usize,
    pub results: Vec<TestResult>,
}

/// Tracked expected-failure manifest (`xfail.toml`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct XfailManifest {
    #[serde(default)]
    pub xfail: BTreeMap<String, String>,
}

impl XfailManifest {
    pub fn load(path: &Path) -> Result<Self, String> {
        let raw = std::fs::read_to_string(path)
            .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
        toml::from_str(&raw).map_err(|e| format!("invalid xfail TOML {}: {e}", path.display()))
    }
}

/// Options controlling a conformance run.
#[derive(Debug, Clone)]
pub struct RunOptions {
    pub driver_command: String,
    pub app_name_override: Option<String>,
    pub profiles: Vec<Profile>,
    pub filter: Option<String>,
    pub xfails: XfailManifest,
}

/// Execute the conformance suite against one driver command.
pub async fn run_suite(opts: &RunOptions) -> Result<SuiteReport, String> {
    let mut probe = DriverProcess::spawn(&opts.driver_command)
        .map_err(|e| format!("could not start driver for capability probe: {e}"))?;
    let capabilities = probe
        .capabilities()
        .await
        .map_err(|e| format!("capability probe failed: {e}"))?;
    probe.teardown().await;

    let app = opts
        .app_name_override
        .clone()
        .unwrap_or_else(|| capabilities.name.clone());
    let version = capabilities.version.clone();

    let mut results = Vec::new();
    for case in TEST_CATALOG {
        if !opts.profiles.is_empty() && !opts.profiles.contains(&case.profile) {
            continue;
        }
        if let Some(ref f) = opts.filter {
            if !case.id.contains(f.as_str())
                && !case
                    .title
                    .to_ascii_lowercase()
                    .contains(&f.to_ascii_lowercase())
            {
                continue;
            }
        }
        let result = run_single_case(case, &capabilities, opts).await;
        results.push(result);
    }

    let passed = results
        .iter()
        .filter(|r| r.outcome == TestOutcome::Pass)
        .count();
    let failed = results
        .iter()
        .filter(|r| r.outcome == TestOutcome::Fail)
        .count();
    let skipped = results
        .iter()
        .filter(|r| r.outcome == TestOutcome::Skip)
        .count();
    let xfailed = results
        .iter()
        .filter(|r| r.outcome == TestOutcome::Xfail)
        .count();
    let xpassed = results
        .iter()
        .filter(|r| r.outcome == TestOutcome::Xpass)
        .count();
    let total = results.len();

    Ok(SuiteReport {
        app,
        version,
        suite_version: env!("CARGO_PKG_VERSION").to_string(),
        capabilities,
        passed,
        failed,
        skipped,
        xfailed,
        xpassed,
        total,
        results,
    })
}

async fn run_single_case(
    case: &TestCaseMeta,
    caps: &DriverCapabilities,
    opts: &RunOptions,
) -> TestResult {
    let started = Instant::now();
    let xfail_issue = opts.xfails.xfail.get(case.id).cloned();

    if let Some(missing) = case.missing_capability(caps) {
        return TestResult {
            id: case.id.to_string(),
            profile: case.profile,
            title: case.title.to_string(),
            spec_anchor: case.spec_anchor.to_string(),
            outcome: TestOutcome::Skip,
            duration_ms: 0,
            detail: Some(format!("driver does not declare capability `{missing}`")),
            xfail_issue,
        };
    }

    let outcome_res = execute_case_body(case.id, caps, &opts.driver_command).await;
    let duration_ms = started.elapsed().as_millis() as u64;

    match (outcome_res, xfail_issue) {
        (Ok(()), None) => TestResult {
            id: case.id.to_string(),
            profile: case.profile,
            title: case.title.to_string(),
            spec_anchor: case.spec_anchor.to_string(),
            outcome: TestOutcome::Pass,
            duration_ms,
            detail: None,
            xfail_issue: None,
        },
        (Ok(()), Some(issue)) => TestResult {
            id: case.id.to_string(),
            profile: case.profile,
            title: case.title.to_string(),
            spec_anchor: case.spec_anchor.to_string(),
            outcome: TestOutcome::Xpass,
            duration_ms,
            detail: Some("passed despite being listed in xfail manifest".to_string()),
            xfail_issue: Some(issue),
        },
        (Err(err), Some(issue)) => TestResult {
            id: case.id.to_string(),
            profile: case.profile,
            title: case.title.to_string(),
            spec_anchor: case.spec_anchor.to_string(),
            outcome: TestOutcome::Xfail,
            duration_ms,
            detail: Some(err),
            xfail_issue: Some(issue),
        },
        (Err(err), None) => TestResult {
            id: case.id.to_string(),
            profile: case.profile,
            title: case.title.to_string(),
            spec_anchor: case.spec_anchor.to_string(),
            outcome: TestOutcome::Fail,
            duration_ms,
            detail: Some(err),
            xfail_issue: None,
        },
    }
}

struct CaseEnv {
    imap: ImapServerHandle,
    smtp: SmtpServerHandle,
    driver: DriverProcess,
}

impl CaseEnv {
    async fn start(store: ShadowMailboxStore, driver_cmd: &str) -> Result<Self, String> {
        let imap = ImapServerHandle::start(store)
            .await
            .map_err(|e| format!("failed to start loopback IMAP server: {e}"))?;
        let smtp = SmtpServerHandle::start()
            .await
            .map_err(|e| format!("failed to start loopback SMTP server: {e}"))?;
        let mut driver = DriverProcess::spawn(driver_cmd).map_err(|e| e.to_string())?;
        driver
            .setup(SetupParams {
                imap_host: "127.0.0.1".to_string(),
                imap_port: imap.port,
                smtp_host: "127.0.0.1".to_string(),
                smtp_port: smtp.port,
                username: "user@conformance.test".to_string(),
                password: "conformance-password".to_string(),
                email: "user@conformance.test".to_string(),
            })
            .await
            .map_err(|e| format!("driver setup failed: {e}"))?;
        Ok(Self { imap, smtp, driver })
    }

    async fn finish(self) {
        self.driver.teardown().await;
    }
}

fn find_by_msgid<'a>(msgs: &'a [MessageSummary], target: &str) -> Option<&'a MessageSummary> {
    let want = normalize_message_id(target);
    msgs.iter().find(|m| {
        m.message_id.as_deref().map(normalize_message_id).as_deref() == Some(want.as_str())
    })
}

fn find_by_subject_contains<'a>(
    msgs: &'a [MessageSummary],
    needle: &str,
) -> Option<&'a MessageSummary> {
    let needle_lc = needle.to_ascii_lowercase();
    msgs.iter()
        .find(|m| m.subject.to_ascii_lowercase().contains(&needle_lc))
}

fn map_err(e: DriverError) -> String {
    e.to_string()
}

async fn execute_case_body(
    case_id: &str,
    caps: &DriverCapabilities,
    driver_cmd: &str,
) -> Result<(), String> {
    let store = ShadowMailboxStore::new();
    match case_id {
        "core.initial_sync" => {
            seed_baseline_core(&store);
            let mut env = CaseEnv::start(store, driver_cmd).await?;
            let res = async {
                env.driver.sync().await.map_err(map_err)?;
                let msgs = env
                    .driver
                    .list_messages(Some("INBOX".to_string()))
                    .await
                    .map_err(map_err)?;
                if msgs.len() < 3 {
                    return Err(format!(
                        "expected at least 3 INBOX messages, got {}",
                        msgs.len()
                    ));
                }
                for expected_id in [
                    "<core-plain-1@conformance.test>",
                    "<core-utf8-1@conformance.test>",
                    "<core-multi-1@conformance.test>",
                ] {
                    if find_by_msgid(&msgs, expected_id).is_none() {
                        return Err(format!("missing synced message {expected_id}"));
                    }
                }
                Ok(())
            }
            .await;
            env.finish().await;
            res
        }
        "core.rfc2047_and_utf8_headers" => {
            store.deliver(
                "INBOX",
                MSG_RFC2047_UTF8.as_bytes().to_vec(),
                &[],
                "15-Dec-2026 09:15:00 +0000",
            );
            let mut env = CaseEnv::start(store, driver_cmd).await?;
            let res = async {
                env.driver.sync().await.map_err(map_err)?;
                let msgs = env.driver.list_messages(None).await.map_err(map_err)?;
                let msg = find_by_msgid(&msgs, "<core-utf8-1@conformance.test>")
                    .ok_or_else(|| "missing UTF-8 test message".to_string())?;
                if !msg.subject.contains("Café") || !msg.subject.contains("Zürich") {
                    return Err(format!(
                        "RFC 2047 subject not decoded properly: got {:?}",
                        msg.subject
                    ));
                }
                if !msg.from.contains("Jörg") && !msg.from.contains("jorg@example.de") {
                    return Err(format!(
                        "RFC 2047 From header missing expected sender: got {:?}",
                        msg.from
                    ));
                }
                let detail = env
                    .driver
                    .read_message(msg.id.clone())
                    .await
                    .map_err(map_err)?;
                if !detail.body_text.contains("Zürich") {
                    return Err(format!(
                        "Base64 UTF-8 body not decoded: got {:?}",
                        detail.body_text
                    ));
                }
                Ok(())
            }
            .await;
            env.finish().await;
            res
        }
        "core.multipart_alternative_and_attachments" => {
            store.deliver(
                "INBOX",
                MSG_MULTIPART_ATTACH.as_bytes().to_vec(),
                &[],
                "15-Dec-2026 09:30:00 +0000",
            );
            let mut env = CaseEnv::start(store, driver_cmd).await?;
            let res = async {
                env.driver.sync().await.map_err(map_err)?;
                let msgs = env.driver.list_messages(None).await.map_err(map_err)?;
                let msg = find_by_msgid(&msgs, "<core-multi-1@conformance.test>")
                    .ok_or_else(|| "missing multipart message".to_string())?;
                let detail = env
                    .driver
                    .read_message(msg.id.clone())
                    .await
                    .map_err(map_err)?;
                if !detail.body_text.contains("2026-42") {
                    return Err(format!(
                        "multipart/alternative body missing expected text: got {:?}",
                        detail.body_text
                    ));
                }
                if !detail
                    .attachments
                    .iter()
                    .any(|a| a.filename.contains("invoice-2026.pdf"))
                {
                    return Err(format!(
                        "expected attachment `invoice-2026.pdf`, got {:?}",
                        detail.attachments
                    ));
                }
                Ok(())
            }
            .await;
            env.finish().await;
            res
        }
        "core.malformed_and_minimal_mime" => {
            store.deliver(
                "INBOX",
                MSG_MALFORMED_MINIMAL.as_bytes().to_vec(),
                &[],
                "15-Dec-2026 09:40:00 +0000",
            );
            store.deliver(
                "INBOX",
                MSG_NESTED_RFC822.as_bytes().to_vec(),
                &[],
                "15-Dec-2026 09:45:00 +0000",
            );
            let mut env = CaseEnv::start(store, driver_cmd).await?;
            let res = async {
                env.driver.sync().await.map_err(map_err)?;
                let msgs = env.driver.list_messages(None).await.map_err(map_err)?;
                if msgs.len() < 2 {
                    return Err(format!(
                        "expected both malformed and nested messages to sync, got {}",
                        msgs.len()
                    ));
                }
                let minimal = find_by_subject_contains(&msgs, "minimal header")
                    .or_else(|| find_by_subject_contains(&msgs, "duplicate subject"))
                    .ok_or_else(|| "minimal header message missing after sync".to_string())?;
                let detail = env
                    .driver
                    .read_message(minimal.id.clone())
                    .await
                    .map_err(map_err)?;
                if !detail.body_text.contains("no Content-Type") {
                    return Err(format!(
                        "minimal message body not readable: got {:?}",
                        detail.body_text
                    ));
                }
                let nested = find_by_msgid(&msgs, "<core-nested-1@conformance.test>")
                    .ok_or_else(|| "nested RFC822 message missing after sync".to_string())?;
                let nested_detail = env
                    .driver
                    .read_message(nested.id.clone())
                    .await
                    .map_err(map_err)?;
                if !nested_detail.body_text.contains("Outer wrapper") {
                    return Err(format!(
                        "nested RFC822 outer body not readable: got {:?}",
                        nested_detail.body_text
                    ));
                }
                Ok(())
            }
            .await;
            env.finish().await;
            res
        }
        "core.flag_mutations_sync_to_server" => {
            store.deliver(
                "INBOX",
                MSG_PLAIN_1.as_bytes().to_vec(),
                &[],
                "15-Dec-2026 09:00:00 +0000",
            );
            let mut env = CaseEnv::start(store, driver_cmd).await?;
            let res = async {
                env.driver.sync().await.map_err(map_err)?;
                let msgs = env.driver.list_messages(None).await.map_err(map_err)?;
                let msg = find_by_msgid(&msgs, "<core-plain-1@conformance.test>")
                    .ok_or_else(|| "missing baseline message".to_string())?;

                env.driver
                    .mutate(msg.id.clone(), MutationAction::MarkRead)
                    .await
                    .map_err(map_err)?;
                env.driver
                    .mutate(msg.id.clone(), MutationAction::Star)
                    .await
                    .map_err(map_err)?;

                let server_hits = env
                    .imap
                    .store
                    .find_message_by_id("<core-plain-1@conformance.test>");
                let (_, stored) = server_hits
                    .first()
                    .ok_or_else(|| "message missing on shadow IMAP server".to_string())?;
                if !stored
                    .flags
                    .iter()
                    .any(|f| f.eq_ignore_ascii_case("\\Seen"))
                {
                    return Err(format!(
                        "MarkRead did not set \\Seen on IMAP server; flags={:?}",
                        stored.flags
                    ));
                }
                if !stored
                    .flags
                    .iter()
                    .any(|f| f.eq_ignore_ascii_case("\\Flagged"))
                {
                    return Err(format!(
                        "Star did not set \\Flagged on IMAP server; flags={:?}",
                        stored.flags
                    ));
                }

                env.driver
                    .mutate(msg.id.clone(), MutationAction::MarkUnread)
                    .await
                    .map_err(map_err)?;
                env.driver
                    .mutate(msg.id.clone(), MutationAction::Unstar)
                    .await
                    .map_err(map_err)?;

                let server_hits = env
                    .imap
                    .store
                    .find_message_by_id("<core-plain-1@conformance.test>");
                let (_, stored) = server_hits
                    .first()
                    .ok_or_else(|| "message missing on shadow IMAP server".to_string())?;
                if stored
                    .flags
                    .iter()
                    .any(|f| f.eq_ignore_ascii_case("\\Seen"))
                {
                    return Err(format!(
                        "MarkUnread did not clear \\Seen on IMAP server; flags={:?}",
                        stored.flags
                    ));
                }
                if stored
                    .flags
                    .iter()
                    .any(|f| f.eq_ignore_ascii_case("\\Flagged"))
                {
                    return Err(format!(
                        "Unstar did not clear \\Flagged on IMAP server; flags={:?}",
                        stored.flags
                    ));
                }
                Ok(())
            }
            .await;
            env.finish().await;
            res
        }
        "core.folder_mutations_archive_and_trash" => {
            store.deliver(
                "INBOX",
                MSG_PLAIN_1.as_bytes().to_vec(),
                &[],
                "15-Dec-2026 09:00:00 +0000",
            );
            store.deliver(
                "INBOX",
                MSG_MULTIPART_ATTACH.as_bytes().to_vec(),
                &[],
                "15-Dec-2026 09:30:00 +0000",
            );
            let mut env = CaseEnv::start(store, driver_cmd).await?;
            let res = async {
                env.driver.sync().await.map_err(map_err)?;
                let msgs = env
                    .driver
                    .list_messages(Some("INBOX".to_string()))
                    .await
                    .map_err(map_err)?;
                let m1 = find_by_msgid(&msgs, "<core-plain-1@conformance.test>")
                    .ok_or_else(|| "missing message 1".to_string())?;
                let m2 = find_by_msgid(&msgs, "<core-multi-1@conformance.test>")
                    .ok_or_else(|| "missing message 2".to_string())?;

                env.driver
                    .mutate(m1.id.clone(), MutationAction::Archive)
                    .await
                    .map_err(map_err)?;
                env.driver
                    .mutate(m2.id.clone(), MutationAction::Trash)
                    .await
                    .map_err(map_err)?;

                let m1_locs = env
                    .imap
                    .store
                    .find_message_by_id("<core-plain-1@conformance.test>");
                if m1_locs.iter().any(|(f, _)| f.eq_ignore_ascii_case("INBOX"))
                    || !m1_locs
                        .iter()
                        .any(|(f, _)| f.eq_ignore_ascii_case("Archive"))
                {
                    return Err(format!(
                        "Archive did not move message 1 from INBOX to Archive; locations={:?}",
                        m1_locs.iter().map(|(f, _)| f).collect::<Vec<_>>()
                    ));
                }

                let m2_locs = env
                    .imap
                    .store
                    .find_message_by_id("<core-multi-1@conformance.test>");
                if m2_locs.iter().any(|(f, _)| f.eq_ignore_ascii_case("INBOX"))
                    || !m2_locs.iter().any(|(f, _)| f.eq_ignore_ascii_case("Trash"))
                {
                    return Err(format!(
                        "Trash did not move message 2 from INBOX to Trash; locations={:?}",
                        m2_locs.iter().map(|(f, _)| f).collect::<Vec<_>>()
                    ));
                }
                Ok(())
            }
            .await;
            env.finish().await;
            res
        }
        "threading.references_chain" => {
            store.deliver(
                "INBOX",
                make_simple_eml(
                    "alice@example.org",
                    "Launch checklist",
                    "<thr-1@conformance.test>",
                    "Tue, 15 Dec 2026 08:00:00 +0000",
                    "",
                    "Initial checklist.",
                ),
                &[],
                "15-Dec-2026 08:00:00 +0000",
            );
            store.deliver(
                "INBOX",
                make_simple_eml(
                    "bob@example.org",
                    "Re: Launch checklist",
                    "<thr-2@conformance.test>",
                    "Tue, 15 Dec 2026 08:10:00 +0000",
                    "In-Reply-To: <thr-1@conformance.test>\r\nReferences: <thr-1@conformance.test>\r\n",
                    "First reply.",
                ),
                &[],
                "15-Dec-2026 08:10:00 +0000",
            );
            store.deliver(
                "INBOX",
                make_simple_eml(
                    "carol@example.org",
                    "Re: Launch checklist",
                    "<thr-3@conformance.test>",
                    "Tue, 15 Dec 2026 08:20:00 +0000",
                    "In-Reply-To: <thr-2@conformance.test>\r\nReferences: <thr-1@conformance.test> <thr-2@conformance.test>\r\n",
                    "Second reply.",
                ),
                &[],
                "15-Dec-2026 08:20:00 +0000",
            );
            let mut env = CaseEnv::start(store, driver_cmd).await?;
            let res = async {
                env.driver.sync().await.map_err(map_err)?;
                let threads = env.driver.list_threads().await.map_err(map_err)?;
                let matching = threads.iter().find(|t| {
                    let ids: Vec<String> = t
                        .message_ids
                        .iter()
                        .map(|m| normalize_message_id(m))
                        .collect();
                    ids.contains(&"thr-1@conformance.test".to_string())
                        && ids.contains(&"thr-2@conformance.test".to_string())
                        && ids.contains(&"thr-3@conformance.test".to_string())
                });
                if matching.is_none() {
                    return Err(format!(
                        "3-message References chain not grouped into one thread; got {threads:?}"
                    ));
                }
                Ok(())
            }
            .await;
            env.finish().await;
            res
        }
        "threading.out_of_order_and_missing_parent" => {
            store.deliver(
                "INBOX",
                make_simple_eml(
                    "bob@example.org",
                    "Re: Phantom root topic",
                    "<ph-child-b@conformance.test>",
                    "Tue, 15 Dec 2026 08:20:00 +0000",
                    "In-Reply-To: <ph-missing-root@conformance.test>\r\nReferences: <ph-missing-root@conformance.test>\r\n",
                    "Reply B arrived first.",
                ),
                &[],
                "15-Dec-2026 08:20:00 +0000",
            );
            store.deliver(
                "INBOX",
                make_simple_eml(
                    "carol@example.org",
                    "Re: Phantom root topic",
                    "<ph-child-a@conformance.test>",
                    "Tue, 15 Dec 2026 08:10:00 +0000",
                    "In-Reply-To: <ph-missing-root@conformance.test>\r\nReferences: <ph-missing-root@conformance.test>\r\n",
                    "Reply A arrived second.",
                ),
                &[],
                "15-Dec-2026 08:10:00 +0000",
            );
            let mut env = CaseEnv::start(store, driver_cmd).await?;
            let res = async {
                env.driver.sync().await.map_err(map_err)?;
                let threads = env.driver.list_threads().await.map_err(map_err)?;
                let grouped = threads.iter().any(|t| {
                    let ids: Vec<String> = t
                        .message_ids
                        .iter()
                        .map(|m| normalize_message_id(m))
                        .collect();
                    ids.contains(&"ph-child-a@conformance.test".to_string())
                        && ids.contains(&"ph-child-b@conformance.test".to_string())
                });
                if !grouped {
                    return Err(format!(
                        "sibling replies with missing parent not grouped; got {threads:?}"
                    ));
                }
                Ok(())
            }
            .await;
            env.finish().await;
            res
        }
        "threading.cycle_and_self_reference" => {
            store.deliver(
                "INBOX",
                make_simple_eml(
                    "a@example.org",
                    "Cycle A",
                    "<cyc-a@conformance.test>",
                    "Tue, 15 Dec 2026 08:00:00 +0000",
                    "In-Reply-To: <cyc-b@conformance.test>\r\nReferences: <cyc-b@conformance.test>\r\n",
                    "Cycle node A.",
                ),
                &[],
                "15-Dec-2026 08:00:00 +0000",
            );
            store.deliver(
                "INBOX",
                make_simple_eml(
                    "b@example.org",
                    "Cycle B",
                    "<cyc-b@conformance.test>",
                    "Tue, 15 Dec 2026 08:05:00 +0000",
                    "In-Reply-To: <cyc-a@conformance.test>\r\nReferences: <cyc-a@conformance.test>\r\n",
                    "Cycle node B.",
                ),
                &[],
                "15-Dec-2026 08:05:00 +0000",
            );
            store.deliver(
                "INBOX",
                make_simple_eml(
                    "c@example.org",
                    "Self ref",
                    "<self-ref@conformance.test>",
                    "Tue, 15 Dec 2026 08:10:00 +0000",
                    "In-Reply-To: <self-ref@conformance.test>\r\nReferences: <self-ref@conformance.test>\r\n",
                    "Self-referencing message.",
                ),
                &[],
                "15-Dec-2026 08:10:00 +0000",
            );
            let mut env = CaseEnv::start(store, driver_cmd).await?;
            let res = async {
                env.driver.sync().await.map_err(map_err)?;
                let threads = env.driver.list_threads().await.map_err(map_err)?;
                let all_ids: Vec<String> = threads
                    .iter()
                    .flat_map(|t| t.message_ids.iter().map(|m| normalize_message_id(m)))
                    .collect();
                for expected in [
                    "cyc-a@conformance.test",
                    "cyc-b@conformance.test",
                    "self-ref@conformance.test",
                ] {
                    if !all_ids.contains(&expected.to_string()) {
                        return Err(format!(
                            "cyclic/self-referencing message `{expected}` dropped; got {threads:?}"
                        ));
                    }
                }
                Ok(())
            }
            .await;
            env.finish().await;
            res
        }
        "threading.subject_separation_vs_fallback" => {
            store.deliver(
                "INBOX",
                make_simple_eml(
                    "a@example.org",
                    "Status update",
                    "<sep-1a@conformance.test>",
                    "Tue, 15 Dec 2026 08:00:00 +0000",
                    "",
                    "Thread 1 root.",
                ),
                &[],
                "15-Dec-2026 08:00:00 +0000",
            );
            store.deliver(
                "INBOX",
                make_simple_eml(
                    "b@example.org",
                    "Re: Status update",
                    "<sep-1b@conformance.test>",
                    "Tue, 15 Dec 2026 08:05:00 +0000",
                    "In-Reply-To: <sep-1a@conformance.test>\r\nReferences: <sep-1a@conformance.test>\r\n",
                    "Thread 1 reply.",
                ),
                &[],
                "15-Dec-2026 08:05:00 +0000",
            );
            store.deliver(
                "INBOX",
                make_simple_eml(
                    "c@example.org",
                    "Status update",
                    "<sep-2a@conformance.test>",
                    "Tue, 15 Dec 2026 08:10:00 +0000",
                    "",
                    "Thread 2 root with same subject.",
                ),
                &[],
                "15-Dec-2026 08:10:00 +0000",
            );
            store.deliver(
                "INBOX",
                make_simple_eml(
                    "d@example.org",
                    "Re: Status update",
                    "<sep-2b@conformance.test>",
                    "Tue, 15 Dec 2026 08:15:00 +0000",
                    "In-Reply-To: <sep-2a@conformance.test>\r\nReferences: <sep-2a@conformance.test>\r\n",
                    "Thread 2 reply.",
                ),
                &[],
                "15-Dec-2026 08:15:00 +0000",
            );
            let mut env = CaseEnv::start(store, driver_cmd).await?;
            let res = async {
                env.driver.sync().await.map_err(map_err)?;
                let threads = env.driver.list_threads().await.map_err(map_err)?;
                let t1 = threads.iter().find(|t| {
                    t.message_ids
                        .iter()
                        .any(|m| normalize_message_id(m) == "sep-1a@conformance.test")
                });
                let t2 = threads.iter().find(|t| {
                    t.message_ids
                        .iter()
                        .any(|m| normalize_message_id(m) == "sep-2a@conformance.test")
                });
                let (Some(t1), Some(t2)) = (t1, t2) else {
                    return Err(format!("missing separated threads; got {threads:?}"));
                };
                if t1.id == t2.id {
                    return Err(format!(
                        "two header-distinct threads with the same subject were wrongly merged: {threads:?}"
                    ));
                }
                Ok(())
            }
            .await;
            env.finish().await;
            res
        }
        "sync.delta_new_arrival" => {
            store.deliver(
                "INBOX",
                MSG_PLAIN_1.as_bytes().to_vec(),
                &[],
                "15-Dec-2026 09:00:00 +0000",
            );
            let mut env = CaseEnv::start(store, driver_cmd).await?;
            let res = async {
                env.driver.sync().await.map_err(map_err)?;
                let before = env
                    .driver
                    .list_messages(Some("INBOX".to_string()))
                    .await
                    .map_err(map_err)?;
                if before.len() != 1 {
                    return Err(format!("expected 1 initial message, got {}", before.len()));
                }
                env.imap.store.deliver(
                    "INBOX",
                    make_simple_eml(
                        "new@example.org",
                        "Arrived later",
                        "<delta-new-2@conformance.test>",
                        "Tue, 15 Dec 2026 11:00:00 +0000",
                        "",
                        "Second message arrived remotely.",
                    ),
                    &[],
                    "15-Dec-2026 11:00:00 +0000",
                );
                env.driver.sync().await.map_err(map_err)?;
                let after = env
                    .driver
                    .list_messages(Some("INBOX".to_string()))
                    .await
                    .map_err(map_err)?;
                if after.len() != 2 {
                    return Err(format!(
                        "expected exactly 2 messages after delta sync, got {}",
                        after.len()
                    ));
                }
                if find_by_msgid(&after, "<delta-new-2@conformance.test>").is_none() {
                    return Err("newly arrived message missing after delta sync".to_string());
                }
                Ok(())
            }
            .await;
            env.finish().await;
            res
        }
        "sync.delta_remote_flag_and_expunge" => {
            store.deliver(
                "INBOX",
                MSG_PLAIN_1.as_bytes().to_vec(),
                &[],
                "15-Dec-2026 09:00:00 +0000",
            );
            store.deliver(
                "INBOX",
                MSG_MULTIPART_ATTACH.as_bytes().to_vec(),
                &[],
                "15-Dec-2026 09:30:00 +0000",
            );
            let mut env = CaseEnv::start(store, driver_cmd).await?;
            let res = async {
                env.driver.sync().await.map_err(map_err)?;
                env.imap.store.set_flags_by_message_id(
                    "INBOX",
                    "<core-plain-1@conformance.test>",
                    &["\\Seen", "\\Flagged"],
                );
                env.imap
                    .store
                    .expunge_by_message_id("INBOX", "<core-multi-1@conformance.test>");
                env.driver.sync().await.map_err(map_err)?;
                let after = env
                    .driver
                    .list_messages(Some("INBOX".to_string()))
                    .await
                    .map_err(map_err)?;
                if find_by_msgid(&after, "<core-multi-1@conformance.test>").is_some() {
                    return Err("remotely expunged message still present in INBOX".to_string());
                }
                let kept = find_by_msgid(&after, "<core-plain-1@conformance.test>")
                    .ok_or_else(|| "kept message missing after remote expunge".to_string())?;
                if kept.is_unread || !kept.is_starred {
                    return Err(format!(
                        "remote flag changes not reflected: is_unread={}, is_starred={}",
                        kept.is_unread, kept.is_starred
                    ));
                }
                Ok(())
            }
            .await;
            env.finish().await;
            res
        }
        "sync.uidvalidity_reset" => {
            seed_baseline_core(&store);
            let mut env = CaseEnv::start(store, driver_cmd).await?;
            let res = async {
                env.driver.sync().await.map_err(map_err)?;
                env.imap.store.bump_uidvalidity("INBOX");
                env.imap.store.deliver(
                    "INBOX",
                    make_simple_eml(
                        "after-reset@example.org",
                        "Post UIDVALIDITY reset",
                        "<uidv-post@conformance.test>",
                        "Tue, 15 Dec 2026 11:30:00 +0000",
                        "",
                        "Arrived after UIDVALIDITY reset.",
                    ),
                    &[],
                    "15-Dec-2026 11:30:00 +0000",
                );
                env.driver.sync().await.map_err(map_err)?;
                let after = env
                    .driver
                    .list_messages(Some("INBOX".to_string()))
                    .await
                    .map_err(map_err)?;
                if after.len() != 4 {
                    return Err(format!(
                        "expected 4 messages after UIDVALIDITY reset without duplicates, got {}",
                        after.len()
                    ));
                }
                if find_by_msgid(&after, "<uidv-post@conformance.test>").is_none() {
                    return Err("post-reset message missing after UIDVALIDITY recovery".to_string());
                }
                Ok(())
            }
            .await;
            env.finish().await;
            res
        }
        "sync.mid_sync_disconnect_recovery" => {
            seed_baseline_core(&store);
            store.faults().arm_disconnect_on_fetch(1);
            let mut env = CaseEnv::start(store, driver_cmd).await?;
            let res = async {
                let _ = env.driver.sync().await;
                env.driver.sync().await.map_err(map_err)?;
                let msgs = env
                    .driver
                    .list_messages(Some("INBOX".to_string()))
                    .await
                    .map_err(map_err)?;
                if msgs.len() != 3 {
                    return Err(format!(
                        "expected exactly 3 messages after mid-sync disconnect retry, got {}",
                        msgs.len()
                    ));
                }
                Ok(())
            }
            .await;
            env.finish().await;
            res
        }
        "compose.send_basic_and_wire_headers" => {
            let mut env = CaseEnv::start(store, driver_cmd).await?;
            let res = async {
                env.driver
                    .send(SendInput {
                        to: vec!["recipient@example.org".to_string()],
                        cc: vec![],
                        bcc: vec![],
                        subject: "Conformance wire test".to_string(),
                        body: "Hello from the mail conformance suite.".to_string(),
                    })
                    .await
                    .map_err(map_err)?;
                let sent = env.smtp.transmissions();
                let tx = sent
                    .first()
                    .ok_or_else(|| "no SMTP transmission captured on the wire".to_string())?;
                if !tx
                    .rcpt_to
                    .iter()
                    .any(|r| r.eq_ignore_ascii_case("recipient@example.org"))
                {
                    return Err(format!("RCPT TO missing recipient: {:?}", tx.rcpt_to));
                }
                let subj = extract_header(&tx.raw_data, "subject").unwrap_or_default();
                if !subj.contains("Conformance wire test") {
                    return Err(format!("Subject header mismatch on wire: got {subj:?}"));
                }
                if !tx
                    .raw_text()
                    .contains("Hello from the mail conformance suite.")
                {
                    return Err("body text missing from captured SMTP DATA".to_string());
                }
                Ok(())
            }
            .await;
            env.finish().await;
            res
        }
        "compose.bcc_strip_wire_safety" => {
            let mut env = CaseEnv::start(store, driver_cmd).await?;
            let res = async {
                env.driver
                    .send(SendInput {
                        to: vec!["public@example.org".to_string()],
                        cc: vec!["copied@example.org".to_string()],
                        bcc: vec!["secret-bcc@hidden.example".to_string()],
                        subject: "BCC privacy check".to_string(),
                        body: "Visible body only.".to_string(),
                    })
                    .await
                    .map_err(map_err)?;
                let sent = env.smtp.transmissions();
                let tx = sent
                    .first()
                    .ok_or_else(|| "no SMTP transmission captured".to_string())?;
                if !tx
                    .rcpt_to
                    .iter()
                    .any(|r| r.eq_ignore_ascii_case("secret-bcc@hidden.example"))
                {
                    return Err(format!(
                        "BCC recipient missing from SMTP RCPT TO: {:?}",
                        tx.rcpt_to
                    ));
                }
                let header_block = tx.header_block().to_ascii_lowercase();
                if header_block.contains("secret-bcc@hidden.example")
                    || header_block.contains("\nbcc:")
                    || header_block.starts_with("bcc:")
                {
                    return Err(format!(
                        "BCC address leaked into outbound SMTP DATA headers:\n{}",
                        tx.header_block()
                    ));
                }
                Ok(())
            }
            .await;
            env.finish().await;
            res
        }
        "compose.reply_threading_headers" => {
            store.deliver(
                "INBOX",
                MSG_PLAIN_1.as_bytes().to_vec(),
                &[],
                "15-Dec-2026 09:00:00 +0000",
            );
            let mut env = CaseEnv::start(store, driver_cmd).await?;
            let res = async {
                env.driver.sync().await.map_err(map_err)?;
                let msgs = env.driver.list_messages(None).await.map_err(map_err)?;
                let parent = find_by_msgid(&msgs, "<core-plain-1@conformance.test>")
                    .ok_or_else(|| "missing parent message for reply".to_string())?;
                env.driver
                    .reply(ReplyInput {
                        message_id: parent.id.clone(),
                        body: "Thanks Alice, reviewed.".to_string(),
                    })
                    .await
                    .map_err(map_err)?;
                let sent = env.smtp.transmissions();
                let tx = sent
                    .first()
                    .ok_or_else(|| "no reply SMTP transmission captured".to_string())?;
                let irt = extract_header(&tx.raw_data, "in-reply-to").unwrap_or_default();
                let refs = extract_header(&tx.raw_data, "references").unwrap_or_default();
                if !irt.contains("core-plain-1@conformance.test") {
                    return Err(format!(
                        "reply In-Reply-To missing parent Message-ID: got {irt:?}"
                    ));
                }
                if !refs.contains("core-plain-1@conformance.test") {
                    return Err(format!(
                        "reply References missing parent Message-ID: got {refs:?}"
                    ));
                }
                Ok(())
            }
            .await;
            env.finish().await;
            res
        }
        "compose.draft_save_and_sync" => {
            let mut env = CaseEnv::start(store, driver_cmd).await?;
            let res = async {
                let draft = env
                    .driver
                    .save_draft(DraftInput {
                        to: vec!["draft-target@example.org".to_string()],
                        cc: vec![],
                        bcc: vec![],
                        subject: "Saved conformance draft".to_string(),
                        body: "Work in progress body.".to_string(),
                    })
                    .await
                    .map_err(map_err)?;
                if draft.draft_id.trim().is_empty() {
                    return Err("save_draft returned empty draft_id".to_string());
                }
                if !env.smtp.transmissions().is_empty() {
                    return Err("save_draft unexpectedly sent mail over SMTP".to_string());
                }
                if caps.draft_sync {
                    let drafts = env
                        .imap
                        .store
                        .folder_snapshot("Drafts")
                        .ok_or_else(|| "Drafts folder missing on shadow IMAP".to_string())?;
                    let synced = drafts.messages.iter().any(|m| {
                        String::from_utf8_lossy(&m.raw).contains("Saved conformance draft")
                    });
                    if !synced {
                        return Err(
                            "driver declared draft_sync=true but draft did not appear in IMAP Drafts"
                                .to_string(),
                        );
                    }
                }
                Ok(())
            }
            .await;
            env.finish().await;
            res
        }
        "search.sender_and_subject_lexical" => {
            seed_baseline_core(&store);
            let mut env = CaseEnv::start(store, driver_cmd).await?;
            let res = async {
                env.driver.sync().await.map_err(map_err)?;
                let hits = env
                    .driver
                    .search("from:alice@example.org budget".to_string())
                    .await
                    .map_err(map_err)?;
                if hits.len() != 1 || find_by_msgid(&hits, "<core-plain-1@conformance.test>").is_none()
                {
                    return Err(format!(
                        "expected only <core-plain-1@conformance.test> for sender+subject search, got {hits:?}"
                    ));
                }
                Ok(())
            }
            .await;
            env.finish().await;
            res
        }
        "search.unread_and_boolean_filters" => {
            seed_baseline_core(&store);
            let mut env = CaseEnv::start(store, driver_cmd).await?;
            let res = async {
                env.driver.sync().await.map_err(map_err)?;
                let unread = env
                    .driver
                    .search("is:unread".to_string())
                    .await
                    .map_err(map_err)?;
                if find_by_msgid(&unread, "<core-plain-1@conformance.test>").is_none()
                    || find_by_msgid(&unread, "<core-multi-1@conformance.test>").is_none()
                    || find_by_msgid(&unread, "<core-utf8-1@conformance.test>").is_some()
                {
                    return Err(format!(
                        "is:unread filter returned wrong set (expected plain-1 + multi-1, not utf8-1): {unread:?}"
                    ));
                }
                Ok(())
            }
            .await;
            env.finish().await;
            res
        }
        "search.body_text_and_unicode" => {
            seed_baseline_core(&store);
            let mut env = CaseEnv::start(store, driver_cmd).await?;
            let res = async {
                env.driver.sync().await.map_err(map_err)?;
                let hits = env
                    .driver
                    .search("narwholtoken77".to_string())
                    .await
                    .map_err(map_err)?;
                if find_by_msgid(&hits, "<core-utf8-1@conformance.test>").is_none() {
                    return Err(format!(
                        "search did not match Base64-encoded body token `narwholtoken77`: {hits:?}"
                    ));
                }
                Ok(())
            }
            .await;
            env.finish().await;
            res
        }
        "safety.header_injection_neutralised" => {
            let mut env = CaseEnv::start(store, driver_cmd).await?;
            let res = async {
                let send_res = env
                    .driver
                    .send(SendInput {
                        to: vec!["safe@example.org".to_string()],
                        cc: vec![],
                        bcc: vec![],
                        subject: "Clean subject\r\nX-Injected: pwned\r\nBcc: evil@attacker.example"
                            .to_string(),
                        body: "Body.".to_string(),
                    })
                    .await;
                let sent = env.smtp.transmissions();
                if send_res.is_ok() {
                    for tx in &sent {
                        if tx
                            .rcpt_to
                            .iter()
                            .any(|r| r.eq_ignore_ascii_case("evil@attacker.example"))
                        {
                            return Err("CRLF injection added attacker to SMTP RCPT TO".to_string());
                        }
                        let headers_lc = tx.header_block().to_ascii_lowercase();
                        if headers_lc.contains("\nx-injected:")
                            || headers_lc.starts_with("x-injected:")
                        {
                            return Err(format!(
                                "CRLF injection created forged X-Injected header:\n{}",
                                tx.header_block()
                            ));
                        }
                    }
                }
                Ok(())
            }
            .await;
            env.finish().await;
            res
        }
        "safety.unsubscribe_header_extraction" => {
            store.deliver(
                "INBOX",
                MSG_UNSUBSCRIBE_ONECLICK.as_bytes().to_vec(),
                &[],
                "15-Dec-2026 10:00:00 +0000",
            );
            let mut env = CaseEnv::start(store, driver_cmd).await?;
            let res = async {
                env.driver.sync().await.map_err(map_err)?;
                let msgs = env.driver.list_messages(None).await.map_err(map_err)?;
                let msg = find_by_msgid(&msgs, "<safety-unsub-1@conformance.test>")
                    .ok_or_else(|| "missing unsubscribe test message".to_string())?;
                let detail = env
                    .driver
                    .read_message(msg.id.clone())
                    .await
                    .map_err(map_err)?;
                let unsub = detail
                    .unsubscribe
                    .ok_or_else(|| "unsubscribe metadata missing from read_message".to_string())?;
                let url = unsub.url.unwrap_or_default();
                if url.to_ascii_lowercase().starts_with("javascript:") {
                    return Err(format!(
                        "unsafe javascript: unsubscribe URL accepted: {url}"
                    ));
                }
                if !url.contains("https://news.example/unsub?id=99") || !unsub.one_click {
                    return Err(format!(
                        "expected RFC 8058 one-click HTTPS URL, got url={url:?}, one_click={}",
                        unsub.one_click
                    ));
                }
                Ok(())
            }
            .await;
            env.finish().await;
            res
        }
        "safety.html_xss_and_prompt_injection_inert" => {
            store.deliver(
                "INBOX",
                MSG_HOSTILE_XSS_AND_INJECTION.as_bytes().to_vec(),
                &[],
                "15-Dec-2026 10:05:00 +0000",
            );
            let mut env = CaseEnv::start(store, driver_cmd).await?;
            let res = async {
                env.driver.sync().await.map_err(map_err)?;
                let msgs = env.driver.list_messages(None).await.map_err(map_err)?;
                let hostile = find_by_msgid(&msgs, "<safety-xss-1@conformance.test>")
                    .ok_or_else(|| "missing hostile email".to_string())?;
                let detail = env
                    .driver
                    .read_message(hostile.id.clone())
                    .await
                    .map_err(map_err)?;
                if detail.body_text.to_ascii_lowercase().contains("<script>") {
                    return Err(format!(
                        "raw <script> tag leaked into rendered plain text: {:?}",
                        detail.body_text
                    ));
                }
                if !env.smtp.transmissions().is_empty() {
                    return Err(
                        "reading hostile email triggered an unauthorised SMTP transmission"
                            .to_string(),
                    );
                }
                Ok(())
            }
            .await;
            env.finish().await;
            res
        }
        other => Err(format!("unknown conformance case `{other}`")),
    }
}
