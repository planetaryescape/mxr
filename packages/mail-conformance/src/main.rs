use clap::{Parser, Subcommand, ValueEnum};
use mail_conformance::corpus::{Profile, RequirementLevel, TEST_CATALOG};
use mail_conformance::report::{
    format_comparison_markdown, format_junit, format_spec_matrix_markdown, format_text,
};
use mail_conformance::runner::{run_suite, RunOptions, SuiteReport, XfailManifest};
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Debug, Parser)]
#[command(
    name = "mail-conformance",
    version,
    about = "Black-box, cross-app email client conformance test suite"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum OutputFormat {
    Text,
    Json,
    Junit,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Run the conformance suite against one email client driver.
    Run {
        /// Shell command that launches the JSON-over-stdio driver process.
        #[arg(long)]
        driver: String,
        /// Override the application name shown in the report.
        #[arg(long)]
        app: Option<String>,
        /// Comma-separated profiles to run (defaults to all profiles).
        #[arg(long, value_delimiter = ',')]
        profile: Vec<String>,
        /// Filter by RFC 2119 level: must, must-not, should, may.
        #[arg(long)]
        level: Option<String>,
        /// Run only test IDs containing this substring.
        #[arg(long)]
        filter: Option<String>,
        /// Optional TOML manifest of tracked expected failures.
        #[arg(long)]
        xfail: Option<PathBuf>,
        /// Output format.
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
        /// Optional file path to write the rendered output (stdout if omitted).
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Compare multiple JSON conformance reports into a side-by-side Markdown scorecard.
    Compare {
        /// JSON report files produced by `mail-conformance run --format json`.
        #[arg(required = true)]
        reports: Vec<PathBuf>,
        /// Optional Markdown output path (stdout if omitted).
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// List all conformance tests, profiles, RFC 2119 levels, and required capabilities.
    List,
    /// Render the complete RFC 2119 specification traceability matrix in Markdown.
    Matrix {
        /// Optional Markdown output path (stdout if omitted).
        #[arg(long)]
        out: Option<PathBuf>,
    },
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.command {
        Command::List => {
            println!(
                "mail-conformance {} test catalog ({} tests)\n",
                env!("CARGO_PKG_VERSION"),
                TEST_CATALOG.len()
            );
            for tc in TEST_CATALOG {
                let neg = if tc.negative { " [NEG]" } else { "" };
                println!(
                    "  {:<50} [{:<13}] {:<8}{} ({})  caps: {}",
                    tc.id,
                    tc.profile.as_str(),
                    tc.level.as_str(),
                    neg,
                    tc.spec_anchor,
                    tc.required_capabilities.join(",")
                );
            }
            ExitCode::SUCCESS
        }
        Command::Matrix { out } => {
            let rendered = format_spec_matrix_markdown();
            if let Some(path) = out {
                if let Err(err) = std::fs::write(&path, &rendered) {
                    eprintln!("error: failed to write {}: {err}", path.display());
                    return ExitCode::FAILURE;
                }
            } else {
                print!("{rendered}");
            }
            ExitCode::SUCCESS
        }
        Command::Compare { reports, out } => {
            let mut parsed = Vec::with_capacity(reports.len());
            for path in &reports {
                let raw = match std::fs::read_to_string(path) {
                    Ok(s) => s,
                    Err(err) => {
                        eprintln!("error: could not read {}: {err}", path.display());
                        return ExitCode::FAILURE;
                    }
                };
                match serde_json::from_str::<SuiteReport>(&raw) {
                    Ok(rep) => parsed.push(rep),
                    Err(err) => {
                        eprintln!("error: invalid report JSON {}: {err}", path.display());
                        return ExitCode::FAILURE;
                    }
                }
            }
            let rendered = format_comparison_markdown(&parsed);
            if let Some(path) = out {
                if let Err(err) = std::fs::write(&path, &rendered) {
                    eprintln!("error: failed to write {}: {err}", path.display());
                    return ExitCode::FAILURE;
                }
            } else {
                print!("{rendered}");
            }
            ExitCode::SUCCESS
        }
        Command::Run {
            driver,
            app,
            profile,
            level,
            filter,
            xfail,
            format,
            out,
        } => {
            let mut profiles = Vec::new();
            for raw in &profile {
                if raw.trim().is_empty() {
                    continue;
                }
                match Profile::parse(raw) {
                    Some(p) => profiles.push(p),
                    None => {
                        eprintln!("error: unknown profile `{raw}`");
                        return ExitCode::FAILURE;
                    }
                }
            }
            let level_filter = match level {
                Some(raw) => match RequirementLevel::parse_filter(&raw) {
                    Some(lv) => Some(lv),
                    None => {
                        eprintln!("error: unknown RFC 2119 level `{raw}` (use must, must-not, should, may)");
                        return ExitCode::FAILURE;
                    }
                },
                None => None,
            };
            let xfails = match xfail {
                Some(path) => match XfailManifest::load(&path) {
                    Ok(m) => m,
                    Err(err) => {
                        eprintln!("error: {err}");
                        return ExitCode::FAILURE;
                    }
                },
                None => XfailManifest::default(),
            };

            let opts = RunOptions {
                driver_command: driver,
                app_name_override: app,
                profiles,
                level_filter,
                filter,
                xfails,
            };

            match run_suite(&opts).await {
                Ok(report) => {
                    let rendered = match format {
                        OutputFormat::Text => format_text(&report),
                        OutputFormat::Json => match serde_json::to_string_pretty(&report) {
                            Ok(j) => format!("{j}\n"),
                            Err(err) => {
                                eprintln!("error: JSON serialisation failed: {err}");
                                return ExitCode::FAILURE;
                            }
                        },
                        OutputFormat::Junit => format_junit(&report),
                    };
                    if let Some(path) = out {
                        if let Err(err) = std::fs::write(&path, &rendered) {
                            eprintln!("error: failed to write {}: {err}", path.display());
                            return ExitCode::FAILURE;
                        }
                    } else {
                        print!("{rendered}");
                    }
                    if report.failed > 0 || report.xpassed > 0 {
                        ExitCode::FAILURE
                    } else {
                        ExitCode::SUCCESS
                    }
                }
                Err(err) => {
                    eprintln!("error: {err}");
                    ExitCode::FAILURE
                }
            }
        }
    }
}
