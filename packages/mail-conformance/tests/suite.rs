use mail_conformance::corpus::TEST_CATALOG;
use mail_conformance::imap_server::ImapServerHandle;
use mail_conformance::mailbox::ShadowMailboxStore;
use mail_conformance::report::{format_comparison_markdown, format_junit, format_text};
use mail_conformance::runner::{run_suite, RunOptions, TestOutcome, XfailManifest};
use mail_conformance::smtp_server::SmtpServerHandle;
use std::path::PathBuf;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;

#[tokio::test]
async fn imap_server_supports_condstore_and_uidvalidity_bump() {
    let store = ShadowMailboxStore::new();
    let uid = store
        .deliver(
            "INBOX",
            b"From: a@example.org\r\nSubject: Ping\r\nMessage-ID: <m1@test>\r\n\r\nHello\r\n"
                .to_vec(),
            &[],
            "15-Dec-2026 09:00:00 +0000",
        )
        .expect("deliver message");
    assert_eq!(uid, 1);

    let imap = ImapServerHandle::start(store.clone())
        .await
        .expect("start imap");
    let stream = TcpStream::connect(("127.0.0.1", imap.port))
        .await
        .expect("connect imap");
    let (read_half, mut writer) = stream.into_split();
    let mut reader = BufReader::new(read_half);

    let mut line = String::new();
    reader.read_line(&mut line).await.expect("greeting");
    assert!(line.contains("CONDSTORE"));

    writer
        .write_all(b"A1 LOGIN alice secret\r\n")
        .await
        .expect("login");
    writer.flush().await.expect("flush");
    line.clear();
    reader.read_line(&mut line).await.expect("login ok");
    assert!(line.starts_with("A1 OK"));

    writer
        .write_all(b"A2 SELECT INBOX\r\n")
        .await
        .expect("select");
    writer.flush().await.expect("flush");
    let mut select_out = String::new();
    loop {
        line.clear();
        reader.read_line(&mut line).await.expect("select line");
        select_out.push_str(&line);
        if line.starts_with("A2 OK") {
            break;
        }
    }
    assert!(select_out.contains("HIGHESTMODSEQ 2"));
    assert!(select_out.contains("UIDVALIDITY 1001"));

    assert!(store.set_flags_by_message_id("INBOX", "<m1@test>", &["\\Seen", "\\Flagged"]));
    writer
        .write_all(b"A3 UID FETCH 1:1 (UID FLAGS) (CHANGEDSINCE 2)\r\n")
        .await
        .expect("changed since");
    writer.flush().await.expect("flush");
    let mut fetch_out = String::new();
    loop {
        line.clear();
        reader.read_line(&mut line).await.expect("fetch line");
        fetch_out.push_str(&line);
        if line.starts_with("A3 OK") {
            break;
        }
    }
    assert!(fetch_out.contains("\\Flagged"));
    assert!(fetch_out.contains("MODSEQ (3)"));

    let new_validity = store.bump_uidvalidity("INBOX").expect("bump uidvalidity");
    assert_eq!(new_validity, 1101);
}

#[tokio::test]
async fn smtp_server_captures_wire_transaction_and_unstuffs_dots() {
    let smtp = SmtpServerHandle::start().await.expect("start smtp");
    let stream = TcpStream::connect(("127.0.0.1", smtp.port))
        .await
        .expect("connect smtp");
    let (read_half, mut writer) = stream.into_split();
    let mut reader = BufReader::new(read_half);

    let mut line = String::new();
    reader.read_line(&mut line).await.expect("banner");
    assert!(line.starts_with("220"));

    writer.write_all(b"EHLO localhost\r\n").await.expect("ehlo");
    writer.flush().await.expect("flush ehlo");
    loop {
        line.clear();
        reader.read_line(&mut line).await.expect("ehlo resp");
        if line.starts_with("250 ") {
            break;
        }
    }

    writer
        .write_all(b"MAIL FROM:<sender@test>\r\nRCPT TO:<rcpt@test>\r\nDATA\r\n")
        .await
        .expect("envelope");
    writer.flush().await.expect("flush envelope");
    for _ in 0..3 {
        line.clear();
        reader.read_line(&mut line).await.expect("envelope resp");
    }
    assert!(line.starts_with("354"));

    writer
        .write_all(b"Subject: Test\r\n\r\n..dotline\r\n.\r\nQUIT\r\n")
        .await
        .expect("data");
    writer.flush().await.expect("flush data");
    line.clear();
    reader.read_line(&mut line).await.expect("data resp");
    assert!(line.starts_with("250"));

    let txns = smtp.transmissions();
    assert_eq!(txns.len(), 1);
    assert_eq!(txns[0].mail_from, "sender@test");
    assert_eq!(txns[0].rcpt_to, vec!["rcpt@test".to_string()]);
    assert!(txns[0].raw_text().contains("\r\n.dotline\r\n"));
}

#[tokio::test]
async fn python_reference_driver_passes_full_suite_and_renders_reports() {
    let driver_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("drivers")
        .join("python-reference-driver.py");
    let cmd = format!("python3 {}", driver_path.display());

    let report = run_suite(&RunOptions {
        driver_command: cmd,
        app_name_override: None,
        profiles: Vec::new(),
        filter: None,
        xfails: XfailManifest::default(),
    })
    .await
    .expect("run full conformance suite");

    assert_eq!(report.total, TEST_CATALOG.len());
    assert_eq!(report.passed, TEST_CATALOG.len());
    assert_eq!(report.failed, 0);
    assert_eq!(report.skipped, 0);
    assert_eq!(report.xfailed, 0);
    assert_eq!(report.xpassed, 0);
    assert!(report
        .results
        .iter()
        .all(|r| r.outcome == TestOutcome::Pass));

    let text = format_text(&report);
    assert!(text.contains("python-reference"));
    assert!(text.contains("24 passed, 0 failed"));

    let json = serde_json::to_string_pretty(&report).expect("json report");
    assert!(json.contains("\"passed\": 24"));

    let junit = format_junit(&report);
    assert!(junit.contains("<testsuite name=\"python-reference\""));
    assert!(junit.contains("failures=\"0\""));

    let md = format_comparison_markdown(&[report]);
    assert!(md.contains("python-reference"));
    assert!(md.contains("PASS"));
}
