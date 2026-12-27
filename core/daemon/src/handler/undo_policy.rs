pub(super) const UNDO_WINDOW_SECS: i64 = 60;

/// A job writes one undo entry per chunk, and an undo of the job reverses them
/// one after another. Each entry must outlive the chunks after it and the undo
/// itself, so the client's own window decides when an undo may start.
pub(super) const JOB_UNDO_WINDOW_SECS: i64 = 15 * 60;
