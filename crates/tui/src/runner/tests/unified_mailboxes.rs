use super::*;
use crate::client::{unified_role_for, with_unified_system_counts};
use mxr_client::types::IpcErrorKind;
use mxr_client::{ops, Command, Mxr, Reply};

fn status() -> Reply {
    serde_json::from_value(serde_json::json!({"kind":"Status","uptime_secs":0,"accounts":[],"total_messages":1,"workspace_owner_supported":true,"archive_recovery_supported":true,"protocol_version":mxr_client::types::IPC_PROTOCOL_VERSION,"daemon_version":"test","daemon_build_id":"test"})).unwrap()
}

fn system_label(account_id: &AccountId, name: &str, unread: u32, total: u32) -> Label {
    Label {
        id: LabelId::from_scoped_provider_id(account_id, "test", name),
        account_id: account_id.clone(),
        name: name.into(),
        kind: LabelKind::System,
        color: None,
        provider_id: name.into(),
        unread_count: unread,
        total_count: total,
        role: None,
    }
}

fn serve_two_accounts(
    first: Label,
    second: Label,
    envelopes: [Envelope; 2],
    seen_roles: Arc<Mutex<Vec<Option<String>>>>,
) -> Mxr {
    let (mxr, mut daemon) = mxr_client::testing::daemon();
    tokio::spawn(async move {
        while let Some(call) = daemon.next_call().await {
            let reply = match call.command() {
                Command::GetStatus(_) => status(),
                Command::ListLabels(ops::ListLabels { all_accounts, .. }) => Reply::Labels {
                    labels: if *all_accounts {
                        vec![first.clone(), second.clone()]
                    } else {
                        vec![first.clone()]
                    },
                },
                Command::ListEnvelopes(ops::ListEnvelopes { label_role, .. }) => {
                    seen_roles.lock().unwrap().push(label_role.clone());
                    Reply::Envelopes {
                        envelopes: match label_role.as_deref() {
                            Some("inbox" | "all_mail") => envelopes.to_vec(),
                            _ => vec![envelopes[0].clone()],
                        },
                    }
                }
                _ => {
                    call.refuse("unexpected request", IpcErrorKind::Unsupported);
                    continue;
                }
            };
            call.reply(reply);
        }
    });
    mxr
}

#[tokio::test]
async fn app_load_lists_every_accounts_inbox_and_sums_the_counts() {
    let (first_account, second_account) = (AccountId::new(), AccountId::new());
    let first = system_label(&first_account, "INBOX", 3, 10);
    let second = system_label(&second_account, "INBOX", 4, 20);
    let envelopes = [
        TestEnvelopeBuilder::new()
            .account_id(first_account)
            .subject("first account".to_string())
            .build(),
        TestEnvelopeBuilder::new()
            .account_id(second_account)
            .subject("second account".to_string())
            .build(),
    ];
    let seen_roles = Arc::new(Mutex::new(Vec::new()));
    let mxr = serve_two_accounts(first.clone(), second, envelopes, seen_roles.clone());

    let mut app = App::new();
    app.load(&mxr).await.unwrap();

    let subjects = app
        .mailbox
        .envelopes
        .iter()
        .map(|e| e.subject.as_str())
        .collect::<Vec<_>>();
    assert_eq!(subjects, vec!["first account", "second account"]);
    assert_eq!(app.mailbox.active_label.as_ref(), Some(&first.id));
    let inbox = app
        .mailbox
        .labels
        .iter()
        .find(|label| label.name == "INBOX")
        .unwrap();
    assert_eq!((inbox.unread_count, inbox.total_count), (7, 30));
    assert!(seen_roles
        .lock()
        .unwrap()
        .contains(&Some("inbox".to_string())));
    assert_eq!(app.mailbox.all_envelopes.len(), 2);
}

#[test]
fn a_mailbox_only_another_account_has_gets_a_sidebar_entry_with_daemon_counts() {
    let (gmail, imap) = (AccountId::new(), AccountId::new());
    let mine = vec![
        system_label(&gmail, "INBOX", 3, 10),
        system_label(&gmail, "DRAFT", 0, 2),
    ];
    let mut sent = system_label(&imap, "SENT", 1, 8);
    sent.provider_id = "Sent Items".into();
    let all = vec![
        mine[0].clone(),
        mine[1].clone(),
        system_label(&imap, "INBOX", 4, 20),
        sent.clone(),
    ];
    let counts = vec![
        mxr_client::types::SystemMailboxCount {
            role: "inbox".into(),
            unread: 9,
            total: 99,
        },
        mxr_client::types::SystemMailboxCount {
            role: "sent".into(),
            unread: 2,
            total: 30,
        },
    ];
    let merged = with_unified_system_counts(mine, &all, &counts);
    let named = |name: &str| merged.iter().find(|l| l.name == name).unwrap();
    assert_eq!(merged.len(), 3, "INBOX, DRAFT and the IMAP SENT");
    assert_eq!(
        (named("INBOX").unread_count, named("INBOX").total_count),
        (9, 99)
    );
    assert_eq!(named("SENT").id, sent.id);
    assert_eq!(
        (named("SENT").unread_count, named("SENT").total_count),
        (2, 30)
    );
    assert_eq!(named("DRAFT").total_count, 2);
    assert_eq!(unified_role_for(&merged, &sent.id).as_deref(), Some("sent"));
}

#[tokio::test]
async fn app_load_sums_label_counts_when_the_daemon_has_no_mailbox_counts() {
    let (first_account, second_account) = (AccountId::new(), AccountId::new());
    let first = system_label(&first_account, "INBOX", 3, 10);
    let second = system_label(&second_account, "INBOX", 4, 20);
    let envelopes = [
        TestEnvelopeBuilder::new()
            .account_id(first_account)
            .subject("first account".to_string())
            .build(),
        TestEnvelopeBuilder::new()
            .account_id(second_account)
            .subject("second account".to_string())
            .build(),
    ];
    let seen_roles = Arc::new(Mutex::new(Vec::new()));
    let mxr = serve_two_accounts(first.clone(), second, envelopes, seen_roles);

    let mut app = App::new();
    app.load(&mxr).await.unwrap();

    let inbox = app
        .mailbox
        .labels
        .iter()
        .find(|label| label.name == "INBOX")
        .unwrap();
    assert_eq!((inbox.unread_count, inbox.total_count), (7, 30));
    assert_eq!(app.mailbox.envelopes.len(), 2);
}
