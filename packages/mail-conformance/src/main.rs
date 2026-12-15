//! CLI entry point for `mail-conformance`.

use clap::{Parser, Subcommand, ValueEnum};
use mail_conformance::corpus::{Profile, TEST_CATALOG};
use mail_conformance::report::{format_comparison_markdown, format_junit, format_text};
use mail_conformance::runner::{run_suite, RunOptions, SuiteReport, XfailManifest};
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Debug, Parser)]
#[command(
    name = "mail-conformance",
    version,
    about = "Black-box, cross-app email client conformance suite"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum OutputFormat {
    Text,
    Json,
    Junit,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Run the conformance suite against an email client driver command.
    Run {
        /// Shell command that launches the JSON-over-stdio driver executable.
        #[arg(long)]
        driver: String,
        /// Override the application name shown in reports.
        #[arg(long)]
        name: Option<String>,
        /// Conformance profiles to run (core, threading, sync-recovery, compose-send, search, safety).
        #[arg(long = "profile")]
        profiles: Vec<String>,
        /// Substring filter on test ID or title.
        #[arg(long)]
        filter: Option<String>,
        /// Optional TOML manifest listing expected failures (`[xfail]`).
        #[arg(long)]
        xfail: Option<PathBuf>,
        /// Output format written to stdout or `--out`.
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
        /// Optional path to write the formatted report.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Combine two or more JSON suite reports into one Markdown comparison scorecard.
    Compare {
        /// JSON report files produced by `mail-conformance run --format json`.
        reports: Vec<PathBuf>,
        /// Optional path to write the Markdown scorecard.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// List all conformance tests, profiles, spec anchors, and required capabilities.
    List,
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.command {
        Commands::List => {
            for case in TEST_CATALOG {
                println!(
                    "{:<44} [{:<13}] ({}) caps={}",
                    case.id,
                    case.profile.as_str(),
                    case.spec_anchor,
                    case.required_capabilities.join(",")
                );
            }
            ExitCode::SUCCESS
        }
        Commands::Compare { reports, out } => {
            if reports.is_empty() {
                eprintln!("error: provide at least one JSON report file");
                return ExitCode::from(2);
            }
            let mut parsed = Vec::with_capacity(reports.len());
            for path in &reports {
                let raw = match std::fs::read_to_string(path) {
                    Ok(r) => r,
                    Err(e) => {
                        eprintln!("error: failed to read {}: {e}", path.display());
                        return ExitCode::from(2);
                    }
                };
                match serde_json::from_str::<SuiteReport>(&raw) {
                    Ok(rep) => parsed.push(rep),
                    Err(e) => {
                        eprintln!("error: invalid JSON report {}: {e}", path.display());
                        return ExitCode::from(2);
                    }
                }
            }
            let md = format_comparison_markdown(&parsed);
            if let Some(path) = out {
                if let Err(e) = std::fs::write(&path, &md) {
                    eprintln!("error: failed to write {}: {e}", path.display());
                    return ExitCode::from(2);
                }
            } else {
                print!("{md}");
            }
            ExitCode::SUCCESS
        }
        Commands::Run {
            driver,
            name,
            profiles,
            filter,
            xfail,
            format,
            out,
        } => {
            let mut parsed_profiles = Vec::new();
            for raw in &profiles {
                match Profile::parse(raw) {
                    Some(p) => parsed_profiles.push(p),
                    None => {
                        eprintln!("error: unknown profile `{raw}`");
                        return ExitCode::from(2);
                    }
                }
            }
            let xfails = match xfail {
                Some(ref p) => match XfailManifest::load(p) {
                    Ok(m) => m,
                    Err(e) => {
                        eprintln!("error: {e}");
                        return ExitCode::from(2);
                    }
                },
                None => XfailManifest::default(),
            };
            let report = match run_suite(&RunOptions {
                driver_command: driver,
                app_name_override: name,
                profiles: parsed_profiles,
                filter,
                xfails,
            })
            .await
            {
                Ok(r) => r,
                Err(e) => {
                    eprintln!("error: {e}");
                    return ExitCode::from(2);
                }
            };
            let rendered = match format {
                OutputFormat::Text => format_text(&report),
                OutputFormat::Json => match serde_json::to_string_pretty(&report) {
                    Ok(j) => format!("{j}\n"),
                    Err(e) => {
                        eprintln!("error: JSON serialization failed: {e}");
                        return ExitCode::from(2);
                    }
                },
                OutputFormat::Junit => format_junit(&report),
            };
            if let Some(path) = out {
                if let Err(e) = std::fs::write(&path, &rendered) {
                    eprintln!("error: failed to write {}: {e}", path.display());
                    return ExitCode::from(2);
                }
            } else {
                print!("{rendered}");
            }
            if report.failed > 0 || report.xpassed > 0 {
                ExitCode::from(1)
            } else {
                ExitCode::SUCCESS
            }
        }
    }
}
