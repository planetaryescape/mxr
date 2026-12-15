//! Conformance test runner, capability gating, and `xfail` manifest support.

use crate::cases::run_case;
use crate::corpus::{Profile, RequirementLevel, TestCaseMeta, TEST_CATALOG};
use crate::driver::DriverProcess;
use crate::protocol::DriverCapabilities;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Instant;

/// Execution outcome for one conformance test case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TestOutcome {
    Pass,
    Fail,
    Skip,
    Xfail,
    Xpass,
}

/// Result record for one executed conformance case.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TestResult {
    pub id: String,
    pub profile: Profile,
    pub title: String,
    pub spec_anchor: String,
    #[serde(default = "default_requirement_level")]
    pub level: RequirementLevel,
    #[serde(default)]
    pub negative: bool,
    pub outcome: TestOutcome,
    pub duration_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xfail_issue: Option<String>,
}

const fn default_requirement_level() -> RequirementLevel {
    RequirementLevel::Must
}

/// Complete report for one app run across selected profiles.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SuiteReport {
    pub app: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    pub suite_version: String,
    pub capabilities: DriverCapabilities,
    pub passed: usize,
    pub failed: usize,
    pub skipped: usize,
    pub xfailed: usize,
    pub xpassed: usize,
    pub total: usize,
    pub results: Vec<TestResult>,
}

/// Tracked expected-failure manifest (`xfail.toml`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct XfailManifest {
    #[serde(default)]
    pub xfail: BTreeMap<String, String>,
}

impl XfailManifest {
    pub fn load(path: &Path) -> Result<Self, String> {
        let raw = std::fs::read_to_string(path)
            .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
        toml::from_str(&raw).map_err(|e| format!("invalid xfail TOML {}: {e}", path.display()))
    }
}

/// Options controlling a conformance run.
#[derive(Debug, Clone)]
pub struct RunOptions {
    pub driver_command: String,
    pub app_name_override: Option<String>,
    pub profiles: Vec<Profile>,
    pub level_filter: Option<RequirementLevel>,
    pub filter: Option<String>,
    pub xfails: XfailManifest,
}

/// Execute the conformance suite against one driver command.
pub async fn run_suite(opts: &RunOptions) -> Result<SuiteReport, String> {
    let mut probe = DriverProcess::spawn(&opts.driver_command)
        .map_err(|e| format!("could not start driver for capability probe: {e}"))?;
    let capabilities = probe
        .capabilities()
        .await
        .map_err(|e| format!("capability probe failed: {e}"))?;
    probe.teardown().await;

    let app = opts
        .app_name_override
        .clone()
        .unwrap_or_else(|| capabilities.name.clone());
    let version = capabilities.version.clone();

    let mut results = Vec::new();
    for case in TEST_CATALOG {
        if !opts.profiles.is_empty() && !opts.profiles.contains(&case.profile) {
            continue;
        }
        if let Some(level) = opts.level_filter {
            if case.level != level {
                continue;
            }
        }
        if let Some(ref f) = opts.filter {
            if !case.id.contains(f.as_str())
                && !case
                    .title
                    .to_ascii_lowercase()
                    .contains(&f.to_ascii_lowercase())
            {
                continue;
            }
        }
        let result = run_single_case(case, &capabilities, opts).await;
        results.push(result);
    }

    let passed = results
        .iter()
        .filter(|r| r.outcome == TestOutcome::Pass)
        .count();
    let failed = results
        .iter()
        .filter(|r| r.outcome == TestOutcome::Fail)
        .count();
    let skipped = results
        .iter()
        .filter(|r| r.outcome == TestOutcome::Skip)
        .count();
    let xfailed = results
        .iter()
        .filter(|r| r.outcome == TestOutcome::Xfail)
        .count();
    let xpassed = results
        .iter()
        .filter(|r| r.outcome == TestOutcome::Xpass)
        .count();
    let total = results.len();

    Ok(SuiteReport {
        app,
        version,
        suite_version: env!("CARGO_PKG_VERSION").to_string(),
        capabilities,
        passed,
        failed,
        skipped,
        xfailed,
        xpassed,
        total,
        results,
    })
}

async fn run_single_case(
    meta: &TestCaseMeta,
    caps: &DriverCapabilities,
    opts: &RunOptions,
) -> TestResult {
    let missing: Vec<&str> = meta
        .required_capabilities
        .iter()
        .copied()
        .filter(|c| !caps.has(c))
        .collect();
    if !missing.is_empty() {
        return TestResult {
            id: meta.id.to_string(),
            profile: meta.profile,
            title: meta.title.to_string(),
            spec_anchor: meta.spec_anchor.to_string(),
            level: meta.level,
            negative: meta.negative,
            outcome: TestOutcome::Skip,
            duration_ms: 0,
            detail: Some(format!("missing capability: {}", missing.join(", "))),
            xfail_issue: None,
        };
    }

    let started = Instant::now();
    let exec = run_case(meta.id, caps, &opts.driver_command).await;
    let duration_ms = started.elapsed().as_millis() as u64;
    let xfail_issue = opts.xfails.xfail.get(meta.id).cloned();

    let (outcome, detail) = match exec {
        Ok(()) => {
            if xfail_issue.is_some() {
                (
                    TestOutcome::Xpass,
                    Some("unexpected pass: remove this entry from xfail manifest".to_string()),
                )
            } else {
                (TestOutcome::Pass, None)
            }
        }
        Err(err) => {
            if xfail_issue.is_some() {
                (TestOutcome::Xfail, Some(err))
            } else {
                (TestOutcome::Fail, Some(err))
            }
        }
    };

    TestResult {
        id: meta.id.to_string(),
        profile: meta.profile,
        title: meta.title.to_string(),
        spec_anchor: meta.spec_anchor.to_string(),
        level: meta.level,
        negative: meta.negative,
        outcome,
        duration_ms,
        detail,
        xfail_issue,
    }
}
