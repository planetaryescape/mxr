//! The `mxr` library behind the CLI's [`DaemonHost`]: the binary links both
//! crates, so neither has to depend on the other.

use mxr_cli::commands::bug_report::BugReportOptions;
use mxr_cli::DaemonHost;
use mxr_protocol::{
    AccountConfigData, AccountOperationResult, AccountSyncHistory, AccountSyncStatus,
    DoctorDataStats, DoctorFinding, DoctorFindingInputs,
};
use mxr_store::backup::BackupManifest;
use mxr_store::{Store, StoreRecordCounts};
use std::path::Path;

pub struct LibraryHost;

#[async_trait::async_trait]
impl DaemonHost for LibraryHost {
    async fn run_daemon(
        &self,
        bridge_disabled: bool,
        bridge_port: Option<u16>,
    ) -> anyhow::Result<()> {
        mxr::server::run_daemon_with_overrides(mxr::server::BridgeOverrides {
            disabled: bridge_disabled,
            port: bridge_port,
        })
        .await
    }

    async fn run_stdio(&self) -> anyhow::Result<()> {
        mxr::server::run_stdio().await
    }

    async fn bug_report_markdown(&self, options: &BugReportOptions) -> anyhow::Result<String> {
        mxr::bug_report::generate_report_markdown(&mxr::bug_report::BugReportOptions {
            edit: options.edit,
            stdout: options.stdout,
            clipboard: options.clipboard,
            github: options.github,
            output: options.output.clone(),
            verbose: options.verbose,
            full_logs: options.full_logs,
            no_sanitize: options.no_sanitize,
            since: options.since.clone(),
        })
        .await
    }

    async fn sync_history(&self, store: &Store) -> anyhow::Result<Vec<AccountSyncHistory>> {
        Ok(mxr::sync_history::collect(store).await?)
    }

    fn doctor_data_stats(&self, counts: StoreRecordCounts) -> DoctorDataStats {
        mxr::handler::doctor_data_stats(counts)
    }

    fn doctor_findings(&self, inputs: DoctorFindingInputs<'_>) -> Vec<DoctorFinding> {
        mxr::handler::build_doctor_findings(inputs)
    }

    fn no_error_findings(&self, findings: &[DoctorFinding]) -> bool {
        mxr::handler::no_error_findings(findings)
    }

    fn latest_successful_sync_at(&self, sync_statuses: &[AccountSyncStatus]) -> Option<String> {
        mxr::handler::latest_successful_sync_at(sync_statuses)
    }

    fn recent_log_lines(&self, limit: usize, level: Option<&str>) -> std::io::Result<Vec<String>> {
        mxr::handler::recent_log_lines_sync(limit, level)
    }

    fn file_size(&self, path: &Path) -> u64 {
        mxr::handler::file_size_sync(path)
    }

    fn dir_size(&self, path: &Path) -> u64 {
        mxr::handler::dir_size_sync(path)
    }

    fn history_retention_days_on_disk(&self, config_path: &Path) -> Option<u32> {
        mxr::loops::retention_days_on_disk(config_path)
    }

    fn history_cutoff(&self, now: chrono::DateTime<chrono::Utc>, retention_days: u32) -> i64 {
        mxr::loops::history_cutoff(now, retention_days)
    }

    async fn backup_create(
        &self,
        source_data: &Path,
        source_config: Option<&Path>,
        output: &Path,
        dry_run: bool,
    ) -> anyhow::Result<BackupManifest> {
        mxr::backup::create(source_data, source_config, output, dry_run).await
    }

    async fn backup_inspect(&self, bundle: &Path) -> anyhow::Result<BackupManifest> {
        mxr::backup::inspect(bundle).await
    }

    async fn backup_restore(
        &self,
        bundle: &Path,
        destination: &Path,
        dry_run: bool,
    ) -> anyhow::Result<BackupManifest> {
        mxr::backup::restore(bundle, destination, dry_run).await
    }

    fn account_configs(&self) -> Result<Vec<AccountConfigData>, String> {
        mxr::handler::list_account_configs()
    }

    fn repair_account_config(&self, account: AccountConfigData) -> AccountOperationResult {
        mxr::handler::repair_account_config(account)
    }

    fn check_llm_fallback(&self, config: &mxr_config::LlmConfig) -> Result<(), String> {
        mxr::state::llm_fallback(config).map(|_| ())
    }

    fn clean_llm_key(&self, raw: &str) -> Result<String, String> {
        mxr::llm_keys::clean_key(raw)
    }
}
