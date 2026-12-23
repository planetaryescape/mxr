//! `CompactStore`: report what a rewrite of the database file reclaims, and
//! run it only when the disk has room for the temporary copy.

use super::{HandlerError, HandlerResult};
use crate::state::AppState;
use mxr_protocol::{ResponseData, StoreCompactionReport};
use std::path::{Path, PathBuf};

pub(super) async fn compact_store(state: &AppState, dry_run: bool) -> HandlerResult {
    let space = state.store.space().await?;
    let available_disk_bytes = available_disk_bytes(&AppState::data_dir())
        .map_err(|error| HandlerError::Message(format!("Cannot read free disk space: {error}")))?;
    let mut report = StoreCompactionReport {
        database_bytes: space.database_bytes(),
        reclaimable_bytes: space.reclaimable_bytes(),
        required_disk_bytes: space.rewrite_needs_bytes(),
        available_disk_bytes,
        incremental_vacuum: space.incremental_vacuum,
        compacted: false,
        database_bytes_after: None,
        elapsed_ms: None,
    };
    if dry_run || (space.incremental_vacuum && space.free_pages == 0) {
        return Ok(ResponseData::StoreCompaction { report });
    }
    check_room(report.required_disk_bytes, available_disk_bytes)?;
    let started = std::time::Instant::now();
    state.store.compact().await?;
    let after = state.store.space().await?;
    report.compacted = true;
    report.incremental_vacuum = after.incremental_vacuum;
    report.database_bytes_after = Some(after.database_bytes());
    report.elapsed_ms = Some(u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX));
    tracing::info!(
        before = report.database_bytes,
        after = after.database_bytes(),
        elapsed_ms = report.elapsed_ms,
        "compacted the database file"
    );
    Ok(ResponseData::StoreCompaction { report })
}

pub(super) fn check_room(required: u64, available: u64) -> Result<(), HandlerError> {
    if available < required {
        return Err(HandlerError::Message(format!(
            "Compaction needs {required} bytes free on the data disk and {available} are free; free some space and try again"
        )));
    }
    Ok(())
}

/// Free bytes on the disk that holds `dir`, measured at its nearest existing
/// ancestor so a profile whose folder is not created yet still answers.
pub(crate) fn available_disk_bytes(dir: &Path) -> nix::Result<u64> {
    let mut path = PathBuf::from(dir);
    while !path.exists() {
        if !path.pop() {
            break;
        }
    }
    let stat = nix::sys::statvfs::statvfs(&path)?;
    Ok(stat.blocks_available() as u64 * stat.fragment_size() as u64)
}
