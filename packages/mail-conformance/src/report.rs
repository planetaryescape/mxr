//! Terminal, JSON, JUnit XML, and multi-app Markdown scorecard formatters.

use crate::corpus::TEST_CATALOG;
use crate::runner::{SuiteReport, TestOutcome};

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
        out.push_str(&format!(
            "  [{badge}] {:<44} ({:>4} ms) [{}]\n",
            r.id,
            r.duration_ms,
            r.profile.as_str()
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

/// Format multiple app JSON reports into one side-by-side Markdown scorecard.
pub fn format_comparison_markdown(reports: &[SuiteReport]) -> String {
    let mut out = String::new();
    out.push_str("# Email Client Conformance Scorecard\n\n");
    out.push_str("| App | Pass | Fail | Skip | XFail | Score (applicable) |\n");
    out.push_str("|---|---:|---:|---:|---:|---:|\n");
    for rep in reports {
        let applicable = rep.passed + rep.failed + rep.xfailed + rep.xpassed;
        let pct = if applicable == 0 {
            0.0
        } else {
            (rep.passed as f64 / applicable as f64) * 100.0
        };
        let label = match &rep.version {
            Some(v) => format!("{} ({})", rep.app, v),
            None => rep.app.clone(),
        };
        out.push_str(&format!(
            "| {label} | {} | {} | {} | {} | {}/{} ({pct:.0}%) |\n",
            rep.passed, rep.failed, rep.skipped, rep.xfailed, rep.passed, applicable
        ));
    }

    out.push_str("\n## Per-test matrix\n\n");
    out.push_str("| Test | Profile | Spec |");
    for rep in reports {
        out.push_str(&format!(" {} |", rep.app));
    }
    out.push('\n');
    out.push_str("|---|---|---|");
    for _ in reports {
        out.push_str("---|");
    }
    out.push('\n');

    for case in TEST_CATALOG {
        out.push_str(&format!(
            "| `{}` | `{}` | {} |",
            case.id,
            case.profile.as_str(),
            case.spec_anchor
        ));
        for rep in reports {
            let cell = rep
                .results
                .iter()
                .find(|r| r.id == case.id)
                .map(|r| match r.outcome {
                    TestOutcome::Pass => "PASS",
                    TestOutcome::Fail => "FAIL",
                    TestOutcome::Skip => "SKIP",
                    TestOutcome::Xfail => "XFAIL",
                    TestOutcome::Xpass => "XPASS",
                })
                .unwrap_or("-");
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
