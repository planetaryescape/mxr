//! Versioned sync cursor for the POP3 adapter.

use std::collections::BTreeSet;

use mxr_core::{MxrError, SyncCursor};
use serde::{Deserialize, Serialize};

/// Private versioned cursor encoding the set of POP3 UIDLs already synced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "v")]
pub enum Pop3Cursor {
    /// Schema version 1 tracking synced server UIDLs.
    #[serde(rename = "1")]
    V1 {
        /// UIDLs already downloaded and persisted by mxr.
        #[serde(default)]
        seen_uidls: BTreeSet<String>,
        /// UIDLs to delete from the server once their attachments are saved.
        #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
        pending_delete: BTreeSet<String>,
    },
}

impl Default for Pop3Cursor {
    fn default() -> Self {
        Self::V1 {
            seen_uidls: BTreeSet::new(),
            pending_delete: BTreeSet::new(),
        }
    }
}

impl Pop3Cursor {
    /// Construct a version 1 cursor from a set of seen UIDLs.
    pub const fn new(seen_uidls: BTreeSet<String>) -> Self {
        Self::V1 {
            seen_uidls,
            pending_delete: BTreeSet::new(),
        }
    }

    pub(crate) fn with_pending_delete(self, pending_delete: BTreeSet<String>) -> Self {
        let Self::V1 { seen_uidls, .. } = self;
        Self::V1 {
            seen_uidls,
            pending_delete,
        }
    }

    /// Borrow the set of already-seen UIDLs.
    pub const fn seen_uidls(&self) -> &BTreeSet<String> {
        match self {
            Self::V1 { seen_uidls, .. } => seen_uidls,
        }
    }

    pub(crate) const fn pending_delete(&self) -> &BTreeSet<String> {
        match self {
            Self::V1 { pending_delete, .. } => pending_delete,
        }
    }

    /// Encode this cursor as valid UTF-8 JSON inside a [`SyncCursor`].
    pub fn encode(&self) -> SyncCursor {
        let bytes = serde_json::to_vec(self)
            .unwrap_or_else(|_| b"{\"v\":\"1\",\"seen_uidls\":[]}".to_vec());
        SyncCursor::from_bytes(bytes)
    }

    /// Decode an opaque [`SyncCursor`]. An empty cursor yields an empty V1 cursor;
    /// corrupt or unknown versions return [`MxrError::SyncCursorExpired`].
    pub fn decode(cursor: &SyncCursor) -> Result<Self, MxrError> {
        if cursor.is_empty() {
            return Ok(Self::default());
        }
        let text =
            std::str::from_utf8(cursor.as_bytes()).map_err(|err| MxrError::SyncCursorExpired {
                reason: format!("POP3 sync cursor is not valid UTF-8: {err}"),
            })?;
        serde_json::from_str::<Self>(text).map_err(|err| MxrError::SyncCursorExpired {
            reason: format!("invalid or unsupported POP3 sync cursor: {err}"),
        })
    }

    /// One-line human-readable summary for daemon logs and status output.
    pub fn describe(&self) -> String {
        format!("v1 seen={}", self.seen_uidls().len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_cursor_decodes_to_empty_seen_set() {
        let decoded = Pop3Cursor::decode(&SyncCursor::empty()).expect("empty cursor decodes");
        assert_eq!(decoded, Pop3Cursor::default());
        assert!(decoded.seen_uidls().is_empty());
    }

    #[test]
    fn round_trips_seen_uidls() {
        let seen = BTreeSet::from(["uidl-a".to_string(), "uidl-b".to_string()]);
        let encoded = Pop3Cursor::new(seen.clone()).encode();
        let decoded = Pop3Cursor::decode(&encoded).expect("valid cursor decodes");
        assert_eq!(decoded.seen_uidls(), &seen);
        assert_eq!(decoded.describe(), "v1 seen=2");
    }

    #[test]
    fn rejects_corrupt_or_unknown_version_as_expired() {
        for raw in [
            b"not-json".as_slice(),
            b"{\"v\":\"99\",\"seen_uidls\":[]}".as_slice(),
            &[0xff, 0xfe],
        ] {
            let err = Pop3Cursor::decode(&SyncCursor::from_bytes(raw.to_vec()))
                .expect_err("invalid cursor must expire");
            assert!(matches!(err, MxrError::SyncCursorExpired { .. }));
        }
    }
}
