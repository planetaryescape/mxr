//! The daemon library as the CLI reaches it in-process. Most commands talk to
//! the daemon over IPC; these are the few that run the daemon itself or read
//! its store, logs and config directly, so `mxr-cli` never depends on the
//! `mxr` library. The `mxr` binary implements this trait over that library.

use crate::commands::bug_report::BugReportOptions;
use chrono::{DateTime, Utc};
use mxr_protocol::{
    AccountConfigData, AccountOperationResult, AccountSyncHistory, AccountSyncStatus,
    DoctorDataStats, DoctorFinding, DoctorFindingInputs,
};
use mxr_store::backup::BackupManifest;
use mxr_store::{Store, StoreRecordCounts};
use std::path::Path;

#[async_trait::async_trait]
pub trait DaemonHost: Send + Sync {
    /// Runs the daemon in this process until it shuts down
    /// (`mxr daemon --foreground`, and the process autostart spawns).
    async fn run_daemon(
        &self,
        bridge_disabled: bool,
        bridge_port: Option<u16>,
    ) -> anyhow::Result<()>;

    /// Serves one connection over stdin and stdout (`mxr daemon --stdio`).
    async fn run_stdio(&self) -> anyhow::Result<()>;

    /// The bug report body, built in this process as the daemon builds it.
    async fn bug_report_markdown(&self, options: &BugReportOptions) -> anyhow::Result<String>;

    /// Each account's recent sync history, read from `store`.
    async fn sync_history(&self, store: &Store) -> anyhow::Result<Vec<AccountSyncHistory>>;

    fn doctor_data_stats(&self, counts: StoreRecordCounts) -> DoctorDataStats;

    fn doctor_findings(&self, inputs: DoctorFindingInputs<'_>) -> Vec<DoctorFinding>;

    fn no_error_findings(&self, findings: &[DoctorFinding]) -> bool;

    fn latest_successful_sync_at(&self, sync_statuses: &[AccountSyncStatus]) -> Option<String>;

    /// The newest `limit` lines of the daemon log, optionally at one level.
    fn recent_log_lines(&self, limit: usize, level: Option<&str>) -> std::io::Result<Vec<String>>;

    /// Size of one file, zero when it is missing.
    fn file_size(&self, path: &Path) -> u64;

    /// Total size of a directory tree, zero when it is missing.
    fn dir_size(&self, path: &Path) -> u64;

    /// The history retention the config file at `config_path` sets now.
    fn history_retention_days_on_disk(&self, config_path: &Path) -> Option<u32>;

    /// Unix-seconds cutoff for history older than `retention_days`.
    fn history_cutoff(&self, now: DateTime<Utc>, retention_days: u32) -> i64;

    async fn backup_create(
        &self,
        source_data: &Path,
        source_config: Option<&Path>,
        output: &Path,
        dry_run: bool,
    ) -> anyhow::Result<BackupManifest>;

    async fn backup_inspect(&self, bundle: &Path) -> anyhow::Result<BackupManifest>;

    async fn backup_restore(
        &self,
        bundle: &Path,
        destination: &Path,
        dry_run: bool,
    ) -> anyhow::Result<BackupManifest>;

    /// Every account in the config file, read without a daemon.
    fn account_configs(&self) -> Result<Vec<AccountConfigData>, String>;

    /// Saves repaired credentials for `account` without a daemon.
    fn repair_account_config(&self, account: AccountConfigData) -> AccountOperationResult;

    /// Why `[llm.fallback]` in `config` cannot be used, if it cannot.
    fn check_llm_fallback(&self, config: &mxr_config::LlmConfig) -> Result<(), String>;

    /// An API key as stdin delivered it, trimmed, or why it is refused.
    fn clean_llm_key(&self, raw: &str) -> Result<String, String>;
}
