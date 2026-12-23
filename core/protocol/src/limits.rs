//! Names and caps both ends of the IPC contract must agree on.

/// Maximum number of search-resolved IDs to fan out across, no matter
/// what the user typed. Saves the operator from `--search '*'` typos
/// turning into 50k command invocations. Only applies to `--search`;
/// piped/positional IDs are passed through verbatim.
pub const SEARCH_HARD_CAP: u32 = 1000;

/// Progress operation the daemon reports while a compose-assist request runs.
pub const COMPOSE_ASSIST_PROGRESS_OPERATION: &str = "compose-assist";

/// Progress operation the daemon reports while `draft eval --set quick` runs.
pub const COMPOSE_EVAL_PROGRESS_OPERATION: &str = "draft-eval-quick";

/// How many recent `sync_log` rows per account the sync history summarises,
/// and how many a history prune always keeps.
pub const SYNC_HISTORY_WINDOW: u32 = 50;
