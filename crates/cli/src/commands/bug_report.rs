use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const GITHUB_ISSUE_URL: &str =
    "https://github.com/planetaryescape/mxr/issues/new?template=bug_report.yml";

const GITHUB_BODY_LIMIT: usize = 8_000;

const UNSANITIZED_WARNING: &str = "warning: this report is not sanitized. It may contain email addresses, names, subjects, message text and tokens. Read it before you share it.";

#[derive(Debug, Clone)]
pub struct BugReportOptions {
    pub edit: bool,
    pub stdout: bool,
    pub clipboard: bool,
    pub github: bool,
    pub output: Option<PathBuf>,
    pub verbose: bool,
    pub full_logs: bool,
    pub no_sanitize: bool,
    pub since: Option<String>,
}

pub async fn run(options: BugReportOptions, host: &dyn crate::DaemonHost) -> anyhow::Result<()> {
    warn_if_unsanitized(&options);
    let report = host.bug_report_markdown(&options).await?;

    if options.stdout {
        print!("{report}");
    }

    let output_path = if options.stdout
        && options.output.is_none()
        && !options.edit
        && !options.clipboard
        && !options.github
    {
        None
    } else {
        let path = options.output.clone().unwrap_or_else(default_report_path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, &report)?;
        Some(path)
    };

    if options.edit {
        let path = output_path
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("bug report path missing for --edit"))?;
        open_in_editor(path)?;
    }

    if options.clipboard {
        copy_to_clipboard(&report)?;
    }

    if options.github {
        let url = build_issue_url(&report);
        open_url(&url)?;
        if url == GITHUB_ISSUE_URL {
            if let Some(path) = output_path.as_ref() {
                eprintln!(
                    "Report saved to {} — paste it into the issue.",
                    path.display()
                );
            }
        }
    }

    if let Some(path) = output_path {
        if options.no_sanitize {
            println!("Bug report saved to {} (not sanitized)", path.display());
        } else {
            println!("Bug report saved to {}", path.display());
        }
    }

    Ok(())
}

/// Stderr only, so `--stdout` piping and scripts see the same bytes.
/// Never prompts or blocks: the user asked for the unsanitized report.
fn warn_if_unsanitized(options: &BugReportOptions) {
    if options.no_sanitize {
        eprintln!("{UNSANITIZED_WARNING}");
    }
}

fn resolve_editor(config: &mxr_config::MxrConfig) -> String {
    config
        .general
        .editor
        .clone()
        .or_else(|| std::env::var("EDITOR").ok())
        .unwrap_or_else(|| "vi".to_string())
}

fn open_in_editor(path: &Path) -> anyhow::Result<()> {
    let config = mxr_config::load_config().unwrap_or_default();
    let editor = resolve_editor(&config);
    let quoted = path.display().to_string().replace('\'', r"'\''");
    let status = Command::new("sh")
        .arg("-lc")
        .arg(format!("{editor} '{quoted}'"))
        .status()?;
    if status.success() {
        Ok(())
    } else {
        anyhow::bail!("editor exited with status {status}")
    }
}

fn copy_to_clipboard(text: &str) -> anyhow::Result<()> {
    for program in ["pbcopy", "wl-copy", "xclip"] {
        if which::which(program).is_err() {
            continue;
        }
        let mut command = Command::new(program);
        if program == "xclip" {
            command.args(["-selection", "clipboard"]);
        }
        let mut child = command.stdin(Stdio::piped()).spawn()?;
        if let Some(stdin) = child.stdin.as_mut() {
            stdin.write_all(text.as_bytes())?;
        }
        let status = child.wait()?;
        if status.success() {
            return Ok(());
        }
    }
    anyhow::bail!("no supported clipboard command found")
}

fn build_issue_url(report: &str) -> String {
    let mut url = url::Url::parse(GITHUB_ISSUE_URL).expect("valid base issue url");
    url.query_pairs_mut().append_pair("body", report);
    if url.as_str().len() > GITHUB_BODY_LIMIT {
        return GITHUB_ISSUE_URL.to_string();
    }
    url.to_string()
}

fn open_url(url: &str) -> anyhow::Result<()> {
    for program in ["open", "xdg-open"] {
        if which::which(program).is_err() {
            continue;
        }
        let status = Command::new(program).arg(url).status()?;
        if status.success() {
            return Ok(());
        }
    }
    anyhow::bail!("no supported browser opener found")
}

fn default_report_path() -> PathBuf {
    let stamp = chrono::Utc::now().format("%Y-%m-%d");
    let suffix = uuid::Uuid::now_v7().to_string();
    std::env::temp_dir().join(format!("mxr-bug-report-{stamp}-{}.md", &suffix[..8]))
}
