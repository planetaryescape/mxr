use crate::config::ImapConfig;
use crate::error::ImapProviderError;
use crate::session::{GmailLabelStoreOp, GmailLabelToken, ImapSession, ImapSessionFactory, Result};
use crate::types::{
    FetchedMessage, FolderInfo, ImapCapabilities, MailboxInfo, NamespaceInfo, QresyncInfo,
};
use crate::ImapProvider;
use async_trait::async_trait;
use mxr_core::id::AccountId;
use mxr_core::provider::MailSyncProvider;
use mxr_core::{Mutation, MxrError};
use std::sync::{Arc, Mutex};

const NAMED: &str = "Received: by mx.example.com id 1\r\nMessage-ID: <invoice@example.com>\r\n\r\n";
const NAMELESS: &str = "Received: by mx.example.com id 2\r\nSubject: Invoice\r\n\r\n";

#[derive(Clone, Debug, PartialEq)]
struct Stored {
    folder: &'static str,
    uid: u32,
    header: String,
    size: u32,
    deleted: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Breaks {
    Never,
    AfterTheCopy,
    OnDelete,
}

struct Server {
    mail: Vec<Stored>,
    copies: usize,
    breaks: Breaks,
    searches_fail: bool,
}

type Shared = Arc<Mutex<Server>>;

struct Session {
    server: Shared,
    selected: String,
}

fn cut_off() -> ImapProviderError {
    ImapProviderError::Connection("connection reset by peer".into())
}

fn folder(name: &str) -> &'static str {
    ["INBOX", "Archive", "Trash"]
        .into_iter()
        .find(|known| *known == name)
        .expect("a folder this server has")
}

fn size_wanted(query: &str) -> Option<u32> {
    let above: u32 = query
        .split_once("LARGER ")?
        .1
        .split(' ')
        .next()?
        .parse()
        .ok()?;
    assert!(query.contains(&format!("SMALLER {}", above + 2)), "{query}");
    Some(above + 1)
}

#[async_trait]
impl ImapSession for Session {
    async fn capabilities(&mut self) -> Result<ImapCapabilities> {
        Ok(ImapCapabilities {
            uidplus: true,
            ..Default::default()
        })
    }
    async fn enable(&mut self, _: &[&str]) -> Result<()> {
        Ok(())
    }
    async fn namespace(&mut self) -> Result<Option<NamespaceInfo>> {
        Ok(None)
    }
    async fn select(&mut self, mailbox: &str) -> Result<MailboxInfo> {
        self.selected = folder(mailbox).to_string();
        Ok(MailboxInfo {
            uid_validity: 1,
            uid_next: 100,
            exists: 1,
            highest_modseq: None,
        })
    }
    async fn select_qresync(&mut self, _: &str, _: u32, _: u64, _: &str) -> Result<QresyncInfo> {
        unimplemented!()
    }
    async fn uid_fetch(&mut self, uid_set: &str, _: &str) -> Result<Vec<FetchedMessage>> {
        let wanted: Vec<u32> = uid_set
            .split(',')
            .flat_map(|part| {
                let (from, to) = part.split_once(':').unwrap_or((part, part));
                from.parse::<u32>().unwrap()..=to.parse::<u32>().unwrap()
            })
            .collect();
        let server = self.server.lock().unwrap();
        Ok(server
            .mail
            .iter()
            .filter(|mail| mail.folder == self.selected && wanted.contains(&mail.uid))
            .map(|mail| FetchedMessage {
                uid: mail.uid,
                flags: if mail.deleted {
                    vec!["\\Deleted".into()]
                } else {
                    vec![]
                },
                envelope: None,
                body: None,
                header: Some(mail.header.clone().into_bytes()),
                size: Some(mail.size),
                internal_date: None,
                gmail_labels: vec![],
                gmail_msg_id: None,
                gmail_thread_id: None,
            })
            .collect())
    }
    async fn uid_search(&mut self, query: &str) -> Result<Vec<u32>> {
        let server = self.server.lock().unwrap();
        if server.searches_fail {
            return Err(ImapProviderError::Protocol("NO [CANNOT] search".into()));
        }
        let size = size_wanted(query);
        let id = query
            .split_once("HEADER Message-ID \"")
            .and_then(|(_, rest)| rest.split('"').next());
        Ok(server
            .mail
            .iter()
            .filter(|mail| mail.folder == self.selected)
            .filter(|mail| size == Some(mail.size) || id.is_some_and(|id| mail.header.contains(id)))
            .map(|mail| mail.uid)
            .collect())
    }
    async fn uid_store(&mut self, uid: &str, flags: &str) -> Result<()> {
        let mut server = self.server.lock().unwrap();
        if server.breaks == Breaks::OnDelete {
            return Err(cut_off());
        }
        if flags.contains("\\Deleted") {
            for mail in &mut server.mail {
                if mail.folder == self.selected && mail.uid.to_string() == uid {
                    mail.deleted = true;
                }
            }
        }
        Ok(())
    }
    async fn uid_store_gmail_labels(
        &mut self,
        _: &str,
        _: GmailLabelStoreOp,
        _: &[GmailLabelToken],
    ) -> Result<()> {
        unimplemented!()
    }
    async fn uid_copy(&mut self, uid: &str, mailbox: &str) -> Result<()> {
        let mut server = self.server.lock().unwrap();
        server.copies += 1;
        let copy = server
            .mail
            .iter()
            .find(|mail| mail.folder == self.selected && mail.uid.to_string() == uid)
            .cloned();
        if let Some(copy) = copy {
            let uid = 50 + u32::try_from(server.copies).unwrap();
            server.mail.push(Stored {
                folder: folder(mailbox),
                uid,
                ..copy
            });
        }
        if server.breaks == Breaks::AfterTheCopy {
            return Err(cut_off());
        }
        Ok(())
    }
    async fn uid_move(&mut self, _: &str, _: &str) -> Result<()> {
        unreachable!("this server has no MOVE")
    }
    async fn uid_append(&mut self, _: &str, _: &[&str], _: &[u8]) -> Result<Option<u32>> {
        unimplemented!()
    }
    async fn uid_expunge(&mut self, uid: &str) -> Result<()> {
        self.server.lock().unwrap().mail.retain(|mail| {
            !(mail.folder == self.selected && mail.uid.to_string() == uid && mail.deleted)
        });
        Ok(())
    }
    async fn expunge(&mut self) -> Result<()> {
        unreachable!("a bare EXPUNGE removes other mail")
    }
    async fn list_folders(&mut self) -> Result<Vec<FolderInfo>> {
        Ok([
            ("INBOX", None),
            ("Archive", Some("\\Archive")),
            ("Trash", Some("\\Trash")),
        ]
        .into_iter()
        .map(|(name, special_use)| FolderInfo {
            name: name.into(),
            special_use: special_use.map(str::to_string),
            ..Default::default()
        })
        .collect())
    }
    async fn create_mailbox(&mut self, _: &str) -> Result<()> {
        unimplemented!()
    }
    async fn rename_mailbox(&mut self, _: &str, _: &str) -> Result<()> {
        unimplemented!()
    }
    async fn delete_mailbox(&mut self, _: &str) -> Result<()> {
        unimplemented!()
    }
    async fn logout(&mut self) -> Result<()> {
        Ok(())
    }
}

struct Factory(Shared);

#[async_trait]
impl ImapSessionFactory for Factory {
    async fn create_session(&self) -> Result<Box<dyn ImapSession>> {
        Ok(Box::new(Session {
            server: self.0.clone(),
            selected: String::new(),
        }))
    }
}

fn server(mail: Vec<Stored>) -> Shared {
    Arc::new(Mutex::new(Server {
        mail,
        copies: 0,
        breaks: Breaks::Never,
        searches_fail: false,
    }))
}

fn mail(folder: &'static str, uid: u32, header: &str, size: u32) -> Stored {
    Stored {
        folder,
        uid,
        header: header.into(),
        size,
        deleted: false,
    }
}

fn archive() -> Mutation {
    Mutation::ModifyLabels {
        provider_message_id: "INBOX:7".into(),
        add: vec![],
        remove: vec!["INBOX".into()],
    }
}

fn trash() -> Mutation {
    Mutation::Trash {
        provider_message_id: "INBOX:7".into(),
    }
}

async fn send_after_a_restart(server: &Shared, mutation: &Mutation) -> mxr_core::Result<()> {
    let config = ImapConfig::new(
        "imap.example.com".into(),
        993,
        "user".into(),
        "test/imap".into(),
        true,
        true,
    );
    ImapProvider::with_session_factory(AccountId::new(), config, Box::new(Factory(server.clone())))
        .apply_mutation("mut-1", mutation)
        .await
}

fn uids(server: &Shared, folder: &str) -> Vec<u32> {
    let server = server.lock().unwrap();
    server
        .mail
        .iter()
        .filter(|mail| mail.folder == folder)
        .map(|mail| mail.uid)
        .collect()
}

#[tokio::test]
async fn a_retry_never_makes_a_second_copy() {
    for header in [NAMED, NAMELESS] {
        for breaks in [Breaks::AfterTheCopy, Breaks::OnDelete] {
            for (mutation, target) in [(archive(), "Archive"), (trash(), "Trash")] {
                let server = server(vec![mail("INBOX", 7, header, 700)]);
                server.lock().unwrap().breaks = breaks;
                send_after_a_restart(&server, &mutation)
                    .await
                    .expect_err("the connection breaks");
                assert_eq!(uids(&server, "INBOX"), [7], "nothing was deleted yet");
                for _ in 0..3 {
                    if !uids(&server, "INBOX").is_empty() {
                        let _ = send_after_a_restart(&server, &mutation).await;
                    }
                    assert_eq!(uids(&server, target).len(), 1, "{header}");
                }

                server.lock().unwrap().breaks = Breaks::Never;
                if !uids(&server, "INBOX").is_empty() {
                    send_after_a_restart(&server, &mutation).await.unwrap();
                }
                assert_eq!(uids(&server, target).len(), 1, "{header}");
                assert!(uids(&server, "INBOX").is_empty());
            }
        }
    }
}

#[tokio::test]
async fn another_message_with_the_same_message_id_or_size_is_not_a_copy() {
    let same_id = NAMED.replace("id 1", "id 9");
    let same_size = NAMELESS.replace("Invoice", "Holiday");
    for (header, other) in [(NAMED, same_id), (NAMELESS, same_size)] {
        let server = server(vec![
            mail("INBOX", 7, header, 700),
            mail("Archive", 3, &other, 700),
        ]);
        send_after_a_restart(&server, &archive()).await.unwrap();
        assert_eq!(uids(&server, "Archive"), [3, 51], "the message was kept");
        assert!(uids(&server, "INBOX").is_empty());
    }
}

#[tokio::test]
async fn a_copy_the_person_deleted_since_does_not_stand_in_for_the_message() {
    let mut deleted = mail("Archive", 3, NAMED, 700);
    deleted.deleted = true;
    let server = server(vec![mail("INBOX", 7, NAMED, 700), deleted]);
    send_after_a_restart(&server, &archive()).await.unwrap();
    assert_eq!(uids(&server, "Archive"), [3, 51]);
}

#[tokio::test]
async fn mxr_does_not_copy_when_it_cannot_tell_whether_a_copy_exists() {
    let unclear = server(vec![
        mail("INBOX", 7, NAMED, 700),
        mail("Archive", 3, NAMED, 640),
    ]);
    let error = send_after_a_restart(&unclear, &archive())
        .await
        .unwrap_err();
    assert!(matches!(error, MxrError::Refused(_)), "{error:?}");
    assert!(error.to_string().contains("Archive"), "{error}");

    let silent = server(vec![mail("INBOX", 7, NAMELESS, 700)]);
    silent.lock().unwrap().searches_fail = true;
    send_after_a_restart(&silent, &archive()).await.unwrap_err();

    for server in [unclear, silent] {
        assert_eq!(server.lock().unwrap().copies, 0);
        assert_eq!(
            uids(&server, "INBOX"),
            [7],
            "the message stays where it was"
        );
    }
}
