//! Versioned sync cursor for the JMAP provider.

use mxr_core::{MxrError, SyncCursor};
use serde::{Deserialize, Serialize};

/// Private versioned cursor serialised as UTF-8 JSON inside [`SyncCursor`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "v")]
pub enum JmapCursor {
    /// Version 1 cursor carrying the last observed JMAP `Email` state token
    /// and optional backfill pagination state.
    #[serde(rename = "1")]
    V1 {
        email_state: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        backfill_position: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        backfill_anchor_state: Option<String>,
    },
}

impl JmapCursor {
    /// Construct a delta-ready cursor anchored at `email_state`.
    pub fn delta(email_state: impl Into<String>) -> Self {
        Self::V1 {
            email_state: email_state.into(),
            backfill_position: None,
            backfill_anchor_state: None,
        }
    }

    /// Construct a mid-backfill cursor positioned at `position` while keeping
    /// the anchor state captured on page 0.
    pub fn backfill(
        email_state: impl Into<String>,
        position: u32,
        anchor_state: Option<String>,
    ) -> Self {
        Self::V1 {
            email_state: email_state.into(),
            backfill_position: Some(position),
            backfill_anchor_state: anchor_state,
        }
    }

    /// Encode this cursor as opaque UTF-8 JSON bytes.
    pub fn encode(&self) -> SyncCursor {
        let bytes = serde_json::to_vec(self).expect("JmapCursor serialises infallibly");
        SyncCursor::from_bytes(bytes)
    }

    /// Decode an opaque cursor supplied by the daemon.
    ///
    /// Returns `Ok(None)` for an empty cursor (initial sync), `Ok(Some(_))`
    /// for a valid V1 cursor, and `Err(MxrError::SyncCursorExpired)` for any
    /// corrupt, empty-state, or unrecognised payload.
    pub fn decode(raw: &SyncCursor) -> Result<Option<Self>, MxrError> {
        if raw.is_empty() {
            return Ok(None);
        }
        let parsed: Self =
            serde_json::from_slice(raw.as_bytes()).map_err(|err| MxrError::SyncCursorExpired {
                reason: format!(
                    "JMAP cursor is invalid or unrecognised ({} bytes): {err}",
                    raw.as_bytes().len()
                ),
            })?;
        let Self::V1 { email_state, .. } = &parsed;
        if email_state.trim().is_empty() {
            return Err(MxrError::SyncCursorExpired {
                reason: "JMAP cursor carries an empty email_state".to_string(),
            });
        }
        Ok(Some(parsed))
    }

    /// True while walking initial backfill pages.
    pub fn is_backfill(&self) -> bool {
        let Self::V1 {
            backfill_position, ..
        } = self;
        backfill_position.is_some()
    }

    /// Short human-readable summary for logs and `mxr doctor`.
    pub fn describe(&self) -> String {
        let Self::V1 {
            email_state,
            backfill_position,
            ..
        } = self;
        match backfill_position {
            Some(pos) => format!("jmap_backfill state={email_state} pos={pos}"),
            None => format!("jmap state={email_state}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_cursor_decodes_to_none() {
        let decoded = JmapCursor::decode(&SyncCursor::empty()).unwrap();
        assert!(decoded.is_none());
    }

    #[test]
    fn delta_and_backfill_cursors_round_trip() {
        let delta = JmapCursor::delta("state-42");
        let encoded = delta.encode();
        assert!(!delta.is_backfill());
        assert_eq!(JmapCursor::decode(&encoded).unwrap(), Some(delta));

        let backfill = JmapCursor::backfill("state-42", 100, Some("state-40".to_string()));
        let encoded_backfill = backfill.encode();
        assert!(backfill.is_backfill());
        assert_eq!(
            JmapCursor::decode(&encoded_backfill).unwrap(),
            Some(backfill)
        );
    }

    #[test]
    fn corrupt_or_empty_state_cursor_returns_sync_cursor_expired() {
        let garbage = SyncCursor::from_bytes(b"not-valid-json".to_vec());
        assert!(matches!(
            JmapCursor::decode(&garbage).unwrap_err(),
            MxrError::SyncCursorExpired { .. }
        ));

        let empty_state = SyncCursor::from_bytes(br#"{"v":"1","email_state":""}"#.to_vec());
        assert!(matches!(
            JmapCursor::decode(&empty_state).unwrap_err(),
            MxrError::SyncCursorExpired { .. }
        ));

        let unknown_version = SyncCursor::from_bytes(br#"{"v":"99","email_state":"s1"}"#.to_vec());
        assert!(matches!(
            JmapCursor::decode(&unknown_version).unwrap_err(),
            MxrError::SyncCursorExpired { .. }
        ));
    }
}
