//! Terminal, JSON, JUnit XML, RFC traceability matrix, and multi-app Markdown formatters.

use crate::corpus::{Profile, RequirementLevel, TEST_CATALOG};
use crate::runner::{SuiteReport, TestOutcome};
use std::collections::BTreeMap;

/// Format one suite run as a plain-text terminal table.
pub fn format_text(report: &SuiteReport) -> String {
    let mut out = String::new();
    let ver = report
        .version
        .as_deref()
        .map(|v| format!(" ({v})"))
        .unwrap_or_default();
    out.push_str(&format!(
        "mail-conformance {} — {}{}\n",
        report.suite_version, report.app, ver
    ));
    out.push_str(&format!(
        "Result: {} passed, {} failed, {} skipped, {} xfail, {} xpass (total {})\n\n",
        report.passed, report.failed, report.skipped, report.xfailed, report.xpassed, report.total
    ));
    for r in &report.results {
        let badge = match r.outcome {
            TestOutcome::Pass => "PASS ",
            TestOutcome::Fail => "FAIL ",
            TestOutcome::Skip => "SKIP ",
            TestOutcome::Xfail => "XFAIL",
            TestOutcome::Xpass => "XPASS",
        };
        let neg = if r.negative { " NEG" } else { "" };
        out.push_str(&format!(
            "  [{badge}] {:<48} ({:>4} ms) [{:<13} {:<8}{neg}]\n",
            r.id,
            r.duration_ms,
            r.profile.as_str(),
            r.level.as_str()
        ));
        if let Some(ref detail) = r.detail {
            out.push_str(&format!("          {detail}\n"));
        }
        if let Some(ref issue) = r.xfail_issue {
            out.push_str(&format!("          xfail: {issue}\n"));
        }
    }
    out
}

/// Format one suite run as JUnit XML for CI dashboards.
pub fn format_junit(report: &SuiteReport) -> String {
    let mut out = String::new();
    out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    out.push_str(&format!(
        "<testsuite name=\"{}\" tests=\"{}\" failures=\"{}\" skipped=\"{}\">\n",
        xml_escape(&report.app),
        report.total,
        report.failed + report.xpassed,
        report.skipped + report.xfailed
    ));
    for r in &report.results {
        let secs = r.duration_ms as f64 / 1000.0;
        out.push_str(&format!(
            "  <testcase classname=\"{}\" name=\"{}\" time=\"{secs:.3}\"",
            xml_escape(r.profile.as_str()),
            xml_escape(&r.id)
        ));
        match r.outcome {
            TestOutcome::Pass => out.push_str(" />\n"),
            TestOutcome::Skip | TestOutcome::Xfail => {
                let msg = r.detail.as_deref().unwrap_or("skipped");
                out.push_str(&format!(
                    ">\n    <skipped message=\"{}\" />\n  </testcase>\n",
                    xml_escape(msg)
                ));
            }
            TestOutcome::Fail | TestOutcome::Xpass => {
                let msg = r.detail.as_deref().unwrap_or("failed");
                out.push_str(&format!(
                    ">\n    <failure message=\"{}\" />\n  </testcase>\n",
                    xml_escape(msg)
                ));
            }
        }
    }
    out.push_str("</testsuite>\n");
    out
}

/// Format the full RFC 2119 specification traceability matrix as Markdown.
pub fn format_spec_matrix_markdown() -> String {
    let mut out = String::new();
    let total = TEST_CATALOG.len();
    let negative_count = TEST_CATALOG.iter().filter(|t| t.negative).count();
    let must_count = TEST_CATALOG
        .iter()
        .filter(|t| matches!(t.level, RequirementLevel::Must | RequirementLevel::MustNot))
        .count();
    let should_count = TEST_CATALOG
        .iter()
        .filter(|t| t.level == RequirementLevel::Should)
        .count();

    out.push_str("# Email Client Conformance Specification Matrix\n\n");
    out.push_str(&format!(
        "Total tests: {total} ({must_count} MUST / MUST NOT, {should_count} SHOULD, {negative_count} negative/adversarial)\n\n"
    ));

    out.push_str("## Coverage by profile\n\n");
    out.push_str("| Profile | Total | MUST / MUST NOT | SHOULD | Negative |\n");
    out.push_str("|---|---:|---:|---:|---:|\n");
    for profile in Profile::ALL {
        let subset: Vec<_> = TEST_CATALOG
            .iter()
            .filter(|t| t.profile == *profile)
            .collect();
        if subset.is_empty() {
            continue;
        }
        let m = subset
            .iter()
            .filter(|t| matches!(t.level, RequirementLevel::Must | RequirementLevel::MustNot))
            .count();
        let s = subset
            .iter()
            .filter(|t| t.level == RequirementLevel::Should)
            .count();
        let n = subset.iter().filter(|t| t.negative).count();
        out.push_str(&format!(
            "| `{}` | {} | {} | {} | {} |\n",
            profile.as_str(),
            subset.len(),
            m,
            s,
            n
        ));
    }

    out.push_str("\n## Full test inventory\n\n");
    out.push_str("| ID | Profile | Level | Kind | Spec | Required capabilities | Description |\n");
    out.push_str("|---|---|---|---|---|---|---|\n");
    for tc in TEST_CATALOG {
        let kind = if tc.negative { "negative" } else { "positive" };
        out.push_str(&format!(
            "| `{}` | `{}` | `{}` | {} | {} | `{}` | {} |\n",
            tc.id,
            tc.profile.as_str(),
            tc.level.as_str(),
            kind,
            tc.spec_anchor,
            tc.required_capabilities.join(", "),
            tc.title
        ));
    }
    out
}

/// Format multiple app JSON reports into one side-by-side Markdown scorecard.
pub fn format_comparison_markdown(reports: &[SuiteReport]) -> String {
    let mut out = String::new();
    out.push_str("# Email Client Conformance Scorecard\n\n");
    out.push_str("| App | Pass | Fail | Skip | XFail | MUST Score | Overall (applicable) |\n");
    out.push_str("|---|---:|---:|---:|---:|---:|---:|\n");
    for rep in reports {
        let applicable = rep.passed + rep.failed + rep.xfailed + rep.xpassed;
        let pct = if applicable == 0 {
            0.0
        } else {
            (rep.passed as f64 / applicable as f64) * 100.0
        };
        let must_pass = rep
            .results
            .iter()
            .filter(|r| {
                matches!(r.level, RequirementLevel::Must | RequirementLevel::MustNot)
                    && r.outcome == TestOutcome::Pass
            })
            .count();
        let must_app = rep
            .results
            .iter()
            .filter(|r| {
                matches!(r.level, RequirementLevel::Must | RequirementLevel::MustNot)
                    && r.outcome != TestOutcome::Skip
            })
            .count();
        let must_pct = if must_app == 0 {
            0.0
        } else {
            (must_pass as f64 / must_app as f64) * 100.0
        };
        let label = match rep.version.as_deref() {
            Some(v) => format!("{} ({v})", rep.app),
            None => rep.app.clone(),
        };
        out.push_str(&format!(
            "| {label} | {} | {} | {} | {} | {must_pass}/{must_app} ({must_pct:.0}%) | {}/{applicable} ({pct:.0}%) |\n",
            rep.passed, rep.failed, rep.skipped, rep.xfailed, rep.passed
        ));
    }

    out.push_str("\n## Per-profile breakdown\n\n");
    out.push_str("| Profile |");
    for rep in reports {
        out.push_str(&format!(" {} |", rep.app));
    }
    out.push_str("\n|---|");
    for _ in reports {
        out.push_str("---:|");
    }
    out.push('\n');
    for profile in Profile::ALL {
        let has_any = TEST_CATALOG.iter().any(|t| t.profile == *profile);
        if !has_any {
            continue;
        }
        out.push_str(&format!("| `{}` |", profile.as_str()));
        for rep in reports {
            let p_pass = rep
                .results
                .iter()
                .filter(|r| r.profile == *profile && r.outcome == TestOutcome::Pass)
                .count();
            let p_app = rep
                .results
                .iter()
                .filter(|r| r.profile == *profile && r.outcome != TestOutcome::Skip)
                .count();
            if p_app == 0 {
                out.push_str(" SKIP |");
            } else {
                out.push_str(&format!(" {p_pass}/{p_app} |"));
            }
        }
        out.push('\n');
    }

    out.push_str("\n## Per-test matrix\n\n");
    out.push_str("| Test | Profile | Level | Spec |");
    for rep in reports {
        out.push_str(&format!(" {} |", rep.app));
    }
    out.push('\n');
    out.push_str("|---|---|---|---|");
    for _ in reports {
        out.push_str("---|");
    }
    out.push('\n');

    let mut lookup: Vec<BTreeMap<&str, TestOutcome>> = Vec::with_capacity(reports.len());
    for rep in reports {
        let mut map = BTreeMap::new();
        for r in &rep.results {
            map.insert(r.id.as_str(), r.outcome);
        }
        lookup.push(map);
    }

    for meta in TEST_CATALOG {
        out.push_str(&format!(
            "| `{}` | `{}` | `{}` | {} |",
            meta.id,
            meta.profile.as_str(),
            meta.level.as_str(),
            meta.spec_anchor
        ));
        for map in &lookup {
            let cell = match map.get(meta.id) {
                Some(TestOutcome::Pass) => "PASS",
                Some(TestOutcome::Fail) => "FAIL",
                Some(TestOutcome::Skip) => "SKIP",
                Some(TestOutcome::Xfail) => "XFAIL",
                Some(TestOutcome::Xpass) => "XPASS",
                None => "-",
            };
            out.push_str(&format!(" {cell} |"));
        }
        out.push('\n');
    }

    out
}

fn xml_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}
