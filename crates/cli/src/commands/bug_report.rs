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
        let create_new = options.output.is_none();
        let path = options.output.clone().unwrap_or_else(default_report_path);
        write_report_file(&path, &report, create_new)?;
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
        emit_saved_status(
            &path,
            &options,
            &mut std::io::stdout(),
            &mut std::io::stderr(),
        )?;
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

fn write_report_file(path: &Path, report: &str, create_new: bool) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let mut open_options = std::fs::OpenOptions::new();
    open_options.write(true);
    if create_new {
        open_options.create_new(true);
    } else {
        open_options.create(true).truncate(true);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        open_options.mode(0o600);
    }
    let mut file = open_options.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    file.write_all(report.as_bytes())?;
    Ok(())
}

fn emit_saved_status(
    path: &Path,
    options: &BugReportOptions,
    out: &mut impl Write,
    err: &mut impl Write,
) -> std::io::Result<()> {
    let target: &mut dyn Write = if options.stdout { err } else { out };
    if options.no_sanitize {
        writeln!(
            target,
            "Bug report saved to {} (not sanitized)",
            path.display()
        )
    } else {
        writeln!(target, "Bug report saved to {}", path.display())
    }
}

fn default_report_path() -> PathBuf {
    let stamp = chrono::Utc::now().format("%Y-%m-%d");
    let id = uuid::Uuid::now_v7();
    std::env::temp_dir().join(format!("mxr-bug-report-{stamp}-{id}.md"))
}

#[cfg(test)]
mod tests {
    use super::{default_report_path, emit_saved_status, write_report_file, BugReportOptions};

    fn base_options() -> BugReportOptions {
        BugReportOptions {
            edit: false,
            stdout: false,
            clipboard: false,
            github: false,
            output: None,
            verbose: false,
            full_logs: false,
            no_sanitize: false,
            since: None,
        }
    }

    #[test]
    fn default_report_path_keeps_full_uuid_and_is_unique() {
        let first = default_report_path();
        let second = default_report_path();
        assert_ne!(first, second);

        let name = first
            .file_name()
            .and_then(|value| value.to_str())
            .expect("utf8 file name");
        let uuid_part = name
            .strip_prefix("mxr-bug-report-")
            .and_then(|rest| rest.strip_suffix(".md"))
            .and_then(|rest| rest.get(11..))
            .expect("date and uuid suffix");
        assert!(
            uuid::Uuid::parse_str(uuid_part).is_ok(),
            "expected full UUID in {name}, got {uuid_part}"
        );
    }

    #[test]
    fn write_report_file_sets_private_mode_and_enforces_create_new() {
        let dir = tempfile::tempdir().expect("tempdir");
        let default_path = dir.path().join("default.md");
        write_report_file(&default_path, "secret report", true).expect("create new report");
        assert_eq!(
            std::fs::read_to_string(&default_path).expect("read report"),
            "secret report"
        );

        let collision = write_report_file(&default_path, "overwrite", true);
        assert!(
            collision.is_err(),
            "create_new must reject existing default path"
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&default_path)
                .expect("metadata")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);

            let explicit_path = dir.path().join("explicit.md");
            std::fs::write(&explicit_path, "old").expect("seed existing file");
            std::fs::set_permissions(&explicit_path, std::fs::Permissions::from_mode(0o644))
                .expect("loosen mode");
            write_report_file(&explicit_path, "new report", false).expect("overwrite explicit");
            let explicit_mode = std::fs::metadata(&explicit_path)
                .expect("metadata")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(explicit_mode, 0o600);
            assert_eq!(
                std::fs::read_to_string(&explicit_path).expect("read explicit"),
                "new report"
            );
        }
    }

    #[test]
    fn saved_status_routes_to_stderr_when_stdout_is_set() {
        let path = std::path::Path::new("/tmp/report.md");

        let mut out = Vec::new();
        let mut err = Vec::new();
        let mut opts = base_options();
        opts.stdout = true;
        emit_saved_status(path, &opts, &mut out, &mut err).expect("emit status");
        assert!(
            out.is_empty(),
            "stdout must stay clean when --stdout is set"
        );
        assert_eq!(
            String::from_utf8(err).expect("utf8"),
            "Bug report saved to /tmp/report.md\n"
        );

        let mut out = Vec::new();
        let mut err = Vec::new();
        let mut opts = base_options();
        opts.no_sanitize = true;
        emit_saved_status(path, &opts, &mut out, &mut err).expect("emit status");
        assert!(err.is_empty());
        assert_eq!(
            String::from_utf8(out).expect("utf8"),
            "Bug report saved to /tmp/report.md (not sanitized)\n"
        );
    }
}
