//! Private cursor schema for the IMAP adapter.
//!
//! mxr's MSP-aligned `SyncCursor` is opaque bytes (see
//! `core/core/src/types.rs`). The IMAP adapter wraps its per-mailbox
//! `(uid_validity, uid_next, highest_modseq)` triples plus the negotiated
//! CONDSTORE/QRESYNC/MOVE/UIDPLUS capability set in this versioned JSON
//! envelope.
//!
//! Wire shape:
//!
//! ```text
//! {"v":"1","mailboxes":[{...}],"capabilities":{...}}
//! ```
//!
//! Pre-Phase-B installs persisted cursors as the old `SyncCursor::Imap`
//! tagged-enum shape. [`ImapCursor::decode`] accepts both for one release
//! so existing users don't see a forced full resync after upgrade. The
//! old shape also kept scalar `uid_validity` / `uid_next` fields outside
//! `mailboxes` (a backward-compat hack from before per-folder cursors);
//! the legacy decoder reconstructs a singleton INBOX entry when
//! `mailboxes` is empty, preserving the existing migration behaviour
//! that previously lived in the `sync_messages` dispatch.

use std::collections::BTreeMap;

use mxr_core::types::{ImapCapabilityState, ImapMailboxCursor};
use mxr_core::{MxrError, SyncCursor};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "v")]
pub(crate) enum ImapCursor {
    #[serde(rename = "1")]
    V1(ImapCursorV1),
    /// Written only while a generic (non-Gmail) newest-first initial backfill
    /// is in progress. An older binary only knows `"1"`, fails to decode this,
    /// and takes the `SyncCursorExpired` full-resync path. Decoding it as a
    /// v1 cursor instead would delta-sync upward from the newest page and
    /// never fetch the older mail.
    #[serde(rename = "2")]
    V2(ImapCursorV2),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct ImapCursorV2 {
    #[serde(default)]
    pub(crate) capabilities: Option<ImapCapabilityState>,
    /// Folders fully fetched; each is already a normal delta cursor.
    pub(crate) completed: Vec<ImapMailboxCursor>,
    /// Folders still to fetch. The first entry is the one in progress.
    pub(crate) pending: Vec<ImapFolderBackfill>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) folder_delta: BTreeMap<String, FolderDeltaCursor>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct ImapFolderBackfill {
    pub(crate) mailbox: String,
    /// SELECT-time state captured when this folder's backfill began. Its
    /// `uid_next` is the frozen horizon: mail above it is left to the first
    /// delta sync. `None` until the folder's first page.
    pub(crate) started: Option<ImapMailboxCursor>,
    /// Highest UID not yet fetched; the walk goes downward. 0 means done.
    pub(crate) next_high: u32,
    /// Lowest UID that failed to parse so far. At completion the folder's
    /// `uid_next` is floored to it so the first delta re-fetches it.
    #[serde(default)]
    pub(crate) min_failed_uid: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct ImapCursorV1 {
    pub(crate) mailboxes: Vec<ImapMailboxCursor>,
    #[serde(default)]
    pub(crate) capabilities: Option<ImapCapabilityState>,
    #[serde(default)]
    pub(crate) backfill: Option<ImapBackfillCursor>,
    /// Gmail All Mail's walk over stored mail that changed, while it needs
    /// more than one page. An older release ignores it and keeps the
    /// mailbox's saved MODSEQ, which the walk leaves alone until it ends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) gmail_changes: Option<GmailChangesCursor>,
    /// Stored Gmail All Mail UIDs that changed but failed to parse. Each
    /// delta fetches them again until they parse or leave All Mail.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) gmail_retry_uids: Vec<u32>,
    /// What the last Gmail All Mail search listed below the saved UIDNEXT,
    /// so the next delta can tell whether any of that mail has left since.
    /// Without it, as from an older release, a delta lists every gap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) gmail_listed: Option<GmailListedCursor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) gmail_new_mail: Option<NewMailBurstCursor>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) folder_delta: BTreeMap<String, FolderDeltaCursor>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct NewMailBurstCursor {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) target_modseq: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct FolderDeltaCursor {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) changes: Option<GmailChangesCursor>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) retry_uids: Vec<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) new_mail: Option<NewMailBurstCursor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) flag_refresh_next_uid: Option<u32>,
}

impl FolderDeltaCursor {
    pub(crate) fn is_empty(&self) -> bool {
        self.changes.is_none()
            && self.retry_uids.is_empty()
            && self.new_mail.is_none()
            && self.flag_refresh_next_uid.is_none()
    }

    pub(crate) fn has_more(&self) -> bool {
        self.changes.is_some() || self.new_mail.is_some()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct GmailChangesCursor {
    /// The MODSEQ saved before the walk began: it fetches mail changed since.
    pub(crate) since: u64,
    /// HIGHESTMODSEQ when the walk began, saved once the walk ends.
    pub(crate) until: u64,
    /// Lowest stored UID the walk has not reached.
    pub(crate) next_uid: u32,
    /// Highest stored UID when the walk began.
    pub(crate) end_uid: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct GmailListedCursor {
    /// Lowest UID the search listed.
    pub(crate) lowest: u32,
    /// The UID that delta diffed below: the saved UIDNEXT, or, when it listed
    /// as many removed UIDs as a delta may, the UID after the last one.
    pub(crate) below: u32,
    /// How many UIDs from `lowest` up to `below` the search listed.
    pub(crate) count: u32,
}

/// What a Gmail delta carries over from the one before.
#[derive(Debug, Clone, Default)]
pub(crate) struct GmailDeltaState {
    pub(crate) changes: Option<GmailChangesCursor>,
    pub(crate) retry_uids: Vec<u32>,
    pub(crate) listed: Option<GmailListedCursor>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct ImapBackfillCursor {
    pub(crate) mailbox: ImapMailboxCursor,
    pub(crate) next_uid: u32,
    pub(crate) end_uid: u32,
    #[serde(default)]
    pub(crate) gmail_all_mail: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) min_failed_uid: Option<u32>,
}

impl ImapCursor {
    pub(crate) fn new(
        mailboxes: Vec<ImapMailboxCursor>,
        capabilities: Option<ImapCapabilityState>,
    ) -> Self {
        Self::V1(ImapCursorV1 {
            mailboxes,
            capabilities,
            backfill: None,
            gmail_changes: None,
            gmail_retry_uids: Vec::new(),
            gmail_listed: None,
            gmail_new_mail: None,
            folder_delta: BTreeMap::new(),
        })
    }

    pub(crate) fn new_gmail_delta(
        mailbox: ImapMailboxCursor,
        capabilities: Option<ImapCapabilityState>,
        gmail_changes: Option<GmailChangesCursor>,
        gmail_retry_uids: Vec<u32>,
        gmail_listed: Option<GmailListedCursor>,
    ) -> Self {
        Self::V1(ImapCursorV1 {
            mailboxes: vec![mailbox],
            capabilities,
            backfill: None,
            gmail_changes,
            gmail_retry_uids,
            gmail_listed,
            gmail_new_mail: None,
            folder_delta: BTreeMap::new(),
        })
    }

    pub(crate) fn with_gmail_new_mail(mut self, burst: Option<NewMailBurstCursor>) -> Self {
        if let Self::V1(v) = &mut self {
            v.gmail_new_mail = burst;
        }
        self
    }

    pub(crate) fn with_folder_delta(
        mut self,
        folder_delta: BTreeMap<String, FolderDeltaCursor>,
    ) -> Self {
        match &mut self {
            Self::V1(v) => v.folder_delta = folder_delta,
            Self::V2(v) => v.folder_delta = folder_delta,
        }
        self
    }

    pub(crate) fn encode(&self) -> SyncCursor {
        let bytes = serde_json::to_vec(self).expect("ImapCursor serialises infallibly");
        SyncCursor::from_bytes(bytes)
    }

    /// Decode an opaque cursor handed to us by the daemon. Returns:
    /// - `Ok(None)` for empty bytes or the legacy `"Initial"` string.
    /// - `Ok(Some(cursor))` for a v1 envelope or a recognised legacy
    ///   `{"Imap": {...}}` shape.
    /// - `Err(MxrError::SyncCursorExpired)` for any unrecognised payload
    ///   — the daemon clears state and runs a full sync via the
    ///   Phase A.2 recovery path.
    pub(crate) fn decode(raw: &SyncCursor) -> Result<Option<Self>, MxrError> {
        if raw.is_empty() {
            return Ok(None);
        }

        if let Ok(cursor) = serde_json::from_slice::<Self>(raw.as_bytes()) {
            return Ok(Some(cursor));
        }

        match decode_legacy(raw.as_bytes()) {
            Some(LegacyOutcome::Initial) => {
                tracing::info!("migrated legacy IMAP cursor (Initial) to empty bytes");
                Ok(None)
            }
            Some(LegacyOutcome::Cursor(legacy)) => {
                tracing::info!(
                    mailboxes = legacy.mailboxes.len(),
                    "migrated legacy IMAP cursor to v1 envelope"
                );
                Ok(Some(legacy.into_v1()))
            }
            None => Err(MxrError::SyncCursorExpired {
                reason: format!(
                    "IMAP cursor format unrecognised ({} bytes)",
                    raw.as_bytes().len()
                ),
            }),
        }
    }

    pub(crate) fn new_backfill(
        mailbox: ImapMailboxCursor,
        next_uid: u32,
        end_uid: u32,
        gmail_all_mail: bool,
        min_failed_uid: Option<u32>,
        capabilities: Option<ImapCapabilityState>,
    ) -> Self {
        Self::V1(ImapCursorV1 {
            mailboxes: vec![mailbox.clone()],
            capabilities,
            backfill: Some(ImapBackfillCursor {
                mailbox,
                next_uid,
                end_uid,
                gmail_all_mail,
                min_failed_uid,
            }),
            gmail_changes: None,
            gmail_retry_uids: Vec::new(),
            gmail_listed: None,
            gmail_new_mail: None,
            folder_delta: BTreeMap::new(),
        })
    }

    pub(crate) fn new_generic_backfill(
        completed: Vec<ImapMailboxCursor>,
        pending: Vec<ImapFolderBackfill>,
        capabilities: Option<ImapCapabilityState>,
    ) -> Self {
        Self::V2(ImapCursorV2 {
            capabilities,
            completed,
            pending,
            folder_delta: BTreeMap::new(),
        })
    }

    pub(crate) fn into_mailboxes(self) -> Vec<ImapMailboxCursor> {
        match self {
            Self::V1(v) => v.mailboxes,
            Self::V2(v) => v.completed,
        }
    }

    pub(crate) fn backfill(&self) -> Option<&ImapBackfillCursor> {
        match self {
            Self::V1(v) => v.backfill.as_ref(),
            Self::V2(_) => None,
        }
    }

    /// The Gmail walk in progress, if any, the UIDs to fetch again, and what
    /// the last All Mail search listed.
    pub(crate) fn gmail_delta_state(&self) -> GmailDeltaState {
        match self {
            Self::V1(v) => GmailDeltaState {
                changes: v.gmail_changes,
                retry_uids: v.gmail_retry_uids.clone(),
                listed: v.gmail_listed,
            },
            Self::V2(_) => GmailDeltaState::default(),
        }
    }

    pub(crate) fn gmail_new_mail(&self) -> Option<NewMailBurstCursor> {
        match self {
            Self::V1(v) => v.gmail_new_mail,
            Self::V2(_) => None,
        }
    }

    pub(crate) fn folder_delta(&self) -> BTreeMap<String, FolderDeltaCursor> {
        match self {
            Self::V1(v) => v.folder_delta.clone(),
            Self::V2(v) => v.folder_delta.clone(),
        }
    }

    pub(crate) fn into_generic_backfill(self) -> Option<ImapCursorV2> {
        match self {
            Self::V1(_) => None,
            Self::V2(v) => Some(v),
        }
    }

    pub(crate) fn describe(&self) -> String {
        let v = match self {
            Self::V1(v) => v,
            Self::V2(v) => {
                return format!(
                    "imap generic_backfill completed={} pending={}",
                    v.completed.len(),
                    v.pending.len()
                );
            }
        };
        let fallback = v
            .mailboxes
            .iter()
            .find(|m| m.mailbox.eq_ignore_ascii_case("INBOX"))
            .or_else(|| v.mailboxes.first());
        let (uid_validity, uid_next) = fallback.map_or((0, 0), |m| (m.uid_validity, m.uid_next));
        let suffix = v.backfill.as_ref().map_or_else(String::new, |backfill| {
            format!(
                " backfill_mailbox={} next_uid={} end_uid={}",
                backfill.mailbox.mailbox, backfill.next_uid, backfill.end_uid
            )
        });
        format!(
            "imap uid_validity={uid_validity} uid_next={uid_next} mailboxes={}{}",
            v.mailboxes.len(),
            suffix
        )
    }
}

enum LegacyOutcome {
    Initial,
    Cursor(LegacyImap),
}

#[derive(Deserialize)]
enum LegacyImapWrapper {
    Imap(LegacyImap),
}

#[derive(Deserialize)]
struct LegacyImap {
    uid_validity: u32,
    uid_next: u32,
    #[serde(default)]
    mailboxes: Vec<ImapMailboxCursor>,
    #[serde(default)]
    capabilities: Option<ImapCapabilityState>,
}

impl LegacyImap {
    fn into_v1(mut self) -> ImapCursor {
        if self.mailboxes.is_empty() {
            self.mailboxes.push(ImapMailboxCursor {
                mailbox: "INBOX".to_string(),
                uid_validity: self.uid_validity,
                uid_next: self.uid_next,
                highest_modseq: None,
            });
        }
        ImapCursor::new(self.mailboxes, self.capabilities)
    }
}

fn decode_legacy(bytes: &[u8]) -> Option<LegacyOutcome> {
    if let Ok(s) = serde_json::from_slice::<String>(bytes) {
        if s == "Initial" {
            return Some(LegacyOutcome::Initial);
        }
        return None;
    }
    serde_json::from_slice::<LegacyImapWrapper>(bytes)
        .ok()
        .map(|LegacyImapWrapper::Imap(legacy)| LegacyOutcome::Cursor(legacy))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_mailbox() -> ImapMailboxCursor {
        ImapMailboxCursor {
            mailbox: "INBOX".to_string(),
            uid_validity: 1,
            uid_next: 100,
            highest_modseq: Some(42),
        }
    }

    #[test]
    fn legacy_imap_tagged_without_mailboxes_synthesises_inbox() {
        let legacy =
            SyncCursor::from_bytes(br#"{"Imap":{"uid_validity":7,"uid_next":999}}"#.to_vec());
        let decoded = ImapCursor::decode(&legacy).unwrap().unwrap();
        let mailboxes = decoded.into_mailboxes();
        assert_eq!(mailboxes.len(), 1);
        assert_eq!(mailboxes[0].mailbox, "INBOX");
        assert_eq!(mailboxes[0].uid_validity, 7);
        assert_eq!(mailboxes[0].uid_next, 999);
    }

    #[test]
    fn unrecognised_payload_surfaces_expired() {
        let garbage = SyncCursor::from_bytes(b"not json at all".to_vec());
        let err = ImapCursor::decode(&garbage).unwrap_err();
        assert!(matches!(err, MxrError::SyncCursorExpired { .. }));
    }

    #[derive(Deserialize)]
    #[serde(tag = "v")]
    enum PreviousReleaseCursor {
        #[serde(rename = "1")]
        V1(ImapCursorV1),
    }

    fn previous_release_decode(bytes: &[u8]) -> Option<usize> {
        match serde_json::from_slice::<PreviousReleaseCursor>(bytes) {
            Ok(PreviousReleaseCursor::V1(v)) => Some(v.mailboxes.len()),
            Err(_) => None,
        }
    }

    fn in_progress_backfill() -> ImapCursor {
        ImapCursor::new_generic_backfill(
            vec![sample_mailbox()],
            vec![ImapFolderBackfill {
                mailbox: "Archive".into(),
                started: Some(sample_mailbox()),
                next_high: 50,
                min_failed_uid: Some(7),
            }],
            None,
        )
    }

    #[test]
    fn in_progress_backfill_is_undecodable_by_the_previous_release() {
        let encoded = in_progress_backfill().encode();
        assert_eq!(previous_release_decode(encoded.as_bytes()), None);
        assert!(decode_legacy(encoded.as_bytes()).is_none());
    }

    #[test]
    fn v1_fixtures_still_decode_as_before() {
        let completed = SyncCursor::from_bytes(
            br#"{"v":"1","mailboxes":[{"mailbox":"INBOX","uid_validity":1,"uid_next":100,"highest_modseq":null}]}"#.to_vec(),
        );
        assert_eq!(previous_release_decode(completed.as_bytes()), Some(1));
        let decoded = ImapCursor::decode(&completed).unwrap().unwrap();
        assert!(decoded.backfill().is_none());
        assert!(decoded.clone().into_generic_backfill().is_none());
        assert_eq!(decoded.into_mailboxes()[0].uid_next, 100);

        let gmail_backfill = SyncCursor::from_bytes(
            br#"{"v":"1","mailboxes":[{"mailbox":"All Mail","uid_validity":1,"uid_next":900,"highest_modseq":null}],"backfill":{"mailbox":{"mailbox":"All Mail","uid_validity":1,"uid_next":900,"highest_modseq":null},"next_uid":501,"end_uid":899,"gmail_all_mail":true}}"#.to_vec(),
        );
        let decoded = ImapCursor::decode(&gmail_backfill).unwrap().unwrap();
        let backfill = decoded.backfill().expect("gmail backfill kept");
        assert!(backfill.gmail_all_mail);
        assert_eq!(backfill.next_uid, 501);
    }

    #[test]
    fn v1_delta_pagination_state_round_trips_and_stays_safe_for_older_decoders() {
        let mut folder_delta = BTreeMap::new();
        folder_delta.insert(
            "INBOX".to_string(),
            FolderDeltaCursor {
                changes: Some(GmailChangesCursor {
                    since: 42,
                    until: 99,
                    next_uid: 501,
                    end_uid: 900,
                }),
                retry_uids: vec![17],
                new_mail: Some(NewMailBurstCursor {
                    target_modseq: Some(99),
                }),
                flag_refresh_next_uid: Some(501),
            },
        );
        let cursor = ImapCursor::new(vec![sample_mailbox()], None)
            .with_folder_delta(folder_delta.clone())
            .with_gmail_new_mail(Some(NewMailBurstCursor {
                target_modseq: Some(77),
            }));
        let encoded = cursor.encode();

        assert_eq!(previous_release_decode(encoded.as_bytes()), Some(1));
        let decoded = ImapCursor::decode(&encoded).unwrap().unwrap();
        assert_eq!(decoded.folder_delta(), folder_delta);
        assert_eq!(
            decoded.gmail_new_mail(),
            Some(NewMailBurstCursor {
                target_modseq: Some(77),
            })
        );
        let mailboxes = decoded.into_mailboxes();
        assert_eq!(mailboxes[0].uid_next, 100);
        assert_eq!(mailboxes[0].highest_modseq, Some(42));
    }

    #[test]
    fn empty_initial_and_legacy_multi_mailbox_cursors_decode_accurately() {
        assert!(ImapCursor::decode(&SyncCursor::empty())
            .expect("empty cursor")
            .is_none());

        let initial = SyncCursor::from_bytes(br#""Initial""#.to_vec());
        assert!(ImapCursor::decode(&initial)
            .expect("legacy initial")
            .is_none());

        let unknown = SyncCursor::from_bytes(br#""Unknown""#.to_vec());
        assert!(matches!(
            ImapCursor::decode(&unknown),
            Err(MxrError::SyncCursorExpired { .. })
        ));

        let legacy_multi = SyncCursor::from_bytes(
            br#"{"Imap":{"uid_validity":1,"uid_next":10,"mailboxes":[{"mailbox":"Archive","uid_validity":2,"uid_next":200,"highest_modseq":9}]}}"#
                .to_vec(),
        );
        let decoded = ImapCursor::decode(&legacy_multi)
            .expect("legacy multi")
            .expect("some cursor");
        assert_eq!(
            decoded.describe(),
            "imap uid_validity=2 uid_next=200 mailboxes=1"
        );
        let mailboxes = decoded.into_mailboxes();
        assert_eq!(mailboxes.len(), 1);
        assert_eq!(mailboxes[0].mailbox, "Archive");
    }

    #[test]
    fn v1_and_v2_accessors_folder_delta_helpers_and_describe_cover_all_variants() {
        let empty_delta = FolderDeltaCursor::default();
        assert!(empty_delta.is_empty());
        assert!(!empty_delta.has_more());

        let active_delta = FolderDeltaCursor {
            changes: Some(GmailChangesCursor {
                since: 10,
                until: 20,
                next_uid: 1,
                end_uid: 50,
            }),
            retry_uids: vec![5],
            new_mail: None,
            flag_refresh_next_uid: None,
        };
        assert!(!active_delta.is_empty());
        assert!(active_delta.has_more());

        let gmail_delta = ImapCursor::new_gmail_delta(
            sample_mailbox(),
            None,
            active_delta.changes,
            vec![5, 9],
            Some(GmailListedCursor {
                lowest: 1,
                below: 100,
                count: 10,
            }),
        );
        let state = gmail_delta.gmail_delta_state();
        assert_eq!(state.retry_uids, vec![5, 9]);
        assert_eq!(state.listed.map(|l| l.count), Some(10));
        assert_eq!(
            gmail_delta.describe(),
            "imap uid_validity=1 uid_next=100 mailboxes=1"
        );

        let backfill = ImapCursor::new_backfill(sample_mailbox(), 10, 90, true, Some(12), None);
        assert_eq!(
            backfill.describe(),
            "imap uid_validity=1 uid_next=100 mailboxes=1 backfill_mailbox=INBOX next_uid=10 end_uid=90"
        );

        let mut folder_delta = BTreeMap::new();
        folder_delta.insert("INBOX".to_string(), active_delta);
        let v2 = in_progress_backfill()
            .with_folder_delta(folder_delta.clone())
            .with_gmail_new_mail(Some(NewMailBurstCursor {
                target_modseq: Some(1),
            }));
        assert!(v2.backfill().is_none());
        assert!(v2.gmail_new_mail().is_none());
        assert!(v2.gmail_delta_state().changes.is_none());
        assert_eq!(v2.folder_delta(), folder_delta);
        assert_eq!(v2.describe(), "imap generic_backfill completed=1 pending=1");
        assert_eq!(v2.clone().into_mailboxes().len(), 1);
        let inner = v2
            .into_generic_backfill()
            .expect("v2 unwraps to generic backfill");
        assert_eq!(inner.pending.len(), 1);

        let empty_v1 = ImapCursor::new(Vec::new(), None);
        assert_eq!(
            empty_v1.describe(),
            "imap uid_validity=0 uid_next=0 mailboxes=0"
        );
    }
}
