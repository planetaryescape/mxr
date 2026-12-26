use crate::session::ImapSession;
use crate::types::FetchedMessage;
use crate::ImapProvider;
use mxr_core::MxrError;

pub(crate) const COPY_IDENTITY: &str = "(UID FLAGS RFC822.SIZE BODY.PEEK[HEADER])";

#[derive(PartialEq)]
struct Identity {
    header: Vec<u8>,
    size: u32,
    deleted: bool,
}

impl Identity {
    fn of(message: FetchedMessage) -> Option<Self> {
        Some(Self {
            header: message.header.filter(|header| !header.is_empty())?,
            size: message.size.filter(|size| *size > 0)?,
            deleted: message
                .flags
                .iter()
                .any(|flag| flag.eq_ignore_ascii_case("\\Deleted")),
        })
    }

    fn search(&self) -> String {
        let same_size = format!("LARGER {} SMALLER {}", self.size - 1, self.size + 1);
        let named = mail_parser::MessageParser::default()
            .parse(&self.header)
            .and_then(|parsed| parsed.message_id().map(str::to_string))
            .and_then(|id| crate::drafts::imap_quoted_search_value(&id).ok());
        match named {
            Some(id) => format!("OR HEADER Message-ID {id} ({same_size})"),
            None => same_size,
        }
    }
}

/// Copies one message of the selected `mailbox` into `target`, unless an
/// earlier try already did. A server without `MOVE` can lose the connection
/// between the copy and the delete, and the same change is then sent again.
///
/// A copy has the same header, byte for byte, and the same size. When that
/// cannot be told, nothing is copied.
pub(crate) async fn copy_once(
    session: &mut dyn ImapSession,
    mailbox: &str,
    uid: &str,
    target: &str,
) -> mxr_core::provider::Result<()> {
    let message = identity(session, mailbox, uid).await?;
    session.select(target).await.map_err(MxrError::from)?;
    let copied = holds_copy(session, target, &message).await?;
    session.select(mailbox).await.map_err(MxrError::from)?;
    if identity(session, mailbox, uid).await?.header != message.header {
        return Err(moved_on(mailbox, uid));
    }
    if copied {
        return Ok(());
    }
    session.uid_copy(uid, target).await.map_err(MxrError::from)
}

async fn identity(
    session: &mut dyn ImapSession,
    mailbox: &str,
    uid: &str,
) -> mxr_core::provider::Result<Identity> {
    let message = session
        .uid_fetch(uid, COPY_IDENTITY)
        .await
        .map_err(MxrError::from)?
        .into_iter()
        .find(|message| message.uid.to_string() == uid)
        .ok_or_else(|| moved_on(mailbox, uid))?;
    Identity::of(message).ok_or_else(|| unclear(mailbox))
}

async fn holds_copy(
    session: &mut dyn ImapSession,
    target: &str,
    message: &Identity,
) -> mxr_core::provider::Result<bool> {
    let mut found = session
        .uid_search(&message.search())
        .await
        .map_err(MxrError::from)?;
    if found.is_empty() {
        return Ok(false);
    }
    found.sort_unstable();
    let candidates = session
        .uid_fetch(&ImapProvider::uid_set_of(&found), COPY_IDENTITY)
        .await
        .map_err(MxrError::from)?;
    let mut copied = false;
    for candidate in candidates {
        let candidate = Identity::of(candidate).ok_or_else(|| unclear(target))?;
        if candidate.header != message.header || (candidate.deleted && !message.deleted) {
            continue;
        }
        if candidate.size != message.size {
            return Err(unclear(target));
        }
        copied = true;
    }
    Ok(copied)
}

fn moved_on(mailbox: &str, uid: &str) -> MxrError {
    MxrError::Conflict(format!("{mailbox}:{uid} is not in this folder any more"))
}

fn unclear(folder: &str) -> MxrError {
    MxrError::Refused(format!(
        "mxr could not tell whether this message is already in {folder}, so it did not copy it again"
    ))
}
