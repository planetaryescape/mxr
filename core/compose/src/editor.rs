use crate::frontmatter::ComposeError;
use std::path::Path;
use tokio::process::Command;

/// Resolve which editor to use.
/// Priority: $EDITOR -> $VISUAL -> config_editor -> vi
pub fn resolve_editor(config_editor: Option<&str>) -> String {
    std::env::var("EDITOR")
        .or_else(|_| std::env::var("VISUAL"))
        .unwrap_or_else(|_| {
            config_editor.map_or_else(|| "vi".to_string(), std::string::ToString::to_string)
        })
}

/// Spawn the editor and wait for it to exit.
/// `editor` may be a bare program (`vim`) or a shell command (`code --wait`,
/// `flatpak run org.gnome.gedit`); we split on whitespace honoring quotes.
/// For vim/neovim, positions cursor at the given line number.
pub async fn spawn_editor(
    editor: &str,
    file_path: &Path,
    cursor_line: Option<usize>,
) -> Result<bool, ComposeError> {
    let parts = shell_words::split(editor)
        .map_err(|e| ComposeError::EditorFailed(format!("invalid $EDITOR `{editor}`: {e}")))?;
    let (program, prefix_args) = parts
        .split_first()
        .ok_or_else(|| ComposeError::EditorFailed("$EDITOR is empty".into()))?;

    let program_lower = program.to_lowercase();
    let mut cmd = Command::new(program);
    for arg in prefix_args {
        cmd.arg(arg);
    }

    if let Some(line) = cursor_line {
        if program_lower.contains("vim") || program_lower == "vi" || program_lower.contains("nvim")
        {
            cmd.arg(format!("+{line}"));
        } else if program_lower.contains("hx") || program_lower.contains("helix") {
            cmd.arg(format!("{}:{line}", file_path.display()));
            let status = cmd
                .status()
                .await
                .map_err(|e| ComposeError::EditorFailed(e.to_string()))?;
            return Ok(status.success());
        }
    }

    cmd.arg(file_path);

    let status = cmd
        .status()
        .await
        .map_err(|e| ComposeError::EditorFailed(e.to_string()))?;

    Ok(status.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_editor_env_var() {
        let result = temp_env::with_var("EDITOR", Some("nvim"), || resolve_editor(None));

        assert_eq!(result, "nvim");
    }

    #[test]
    fn resolve_editor_falls_back_through_visual_config_and_vi() {
        let from_visual = temp_env::with_vars(
            [("EDITOR", None::<&str>), ("VISUAL", Some("helix"))],
            || resolve_editor(Some("nano")),
        );
        assert_eq!(from_visual, "helix");

        let from_config =
            temp_env::with_vars([("EDITOR", None::<&str>), ("VISUAL", None::<&str>)], || {
                resolve_editor(Some("nano"))
            });
        assert_eq!(from_config, "nano");

        let default_vi =
            temp_env::with_vars([("EDITOR", None::<&str>), ("VISUAL", None::<&str>)], || {
                resolve_editor(None)
            });
        assert_eq!(default_vi, "vi");
    }

    #[tokio::test]
    async fn spawn_editor_handles_shell_command_string() {
        let path = std::env::temp_dir().join("mxr-editor-shell-string.tmp");
        std::fs::write(&path, "x").expect("write temp file");
        let ok = spawn_editor("/usr/bin/true file", &path, None)
            .await
            .expect("spawn true");
        let _ = std::fs::remove_file(&path);
        assert!(ok);
    }

    #[tokio::test]
    async fn spawn_editor_rejects_empty_and_malformed_command_strings() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("draft.md");
        std::fs::write(&path, "body").expect("write draft");

        let empty_err = spawn_editor("   ", &path, None)
            .await
            .expect_err("empty editor must fail");
        assert!(empty_err.to_string().contains("$EDITOR is empty"));

        let quote_err = spawn_editor("vim 'unclosed", &path, None)
            .await
            .expect_err("unclosed quote must fail");
        assert!(quote_err.to_string().contains("invalid $EDITOR"));

        let missing_err = spawn_editor("/nonexistent/mxr-missing-editor-bin", &path, None)
            .await
            .expect_err("missing executable must fail");
        assert!(matches!(missing_err, ComposeError::EditorFailed(_)));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn spawn_editor_passes_cursor_line_for_vim_and_helix_and_reports_nonzero_exit() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("tempdir");
        let draft_path = dir.path().join("draft.md");
        std::fs::write(&draft_path, "body").expect("write draft");

        let args_log = dir.path().join("args.log");
        let script_body = format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"{}\"\nexit 0\n",
            args_log.display()
        );

        let fake_nvim = dir.path().join("fake-nvim");
        std::fs::write(&fake_nvim, &script_body).expect("write fake nvim");
        std::fs::set_permissions(&fake_nvim, std::fs::Permissions::from_mode(0o755))
            .expect("chmod fake nvim");

        let nvim_ok = spawn_editor(&fake_nvim.display().to_string(), &draft_path, Some(14))
            .await
            .expect("run fake nvim");
        assert!(nvim_ok);
        let nvim_args = std::fs::read_to_string(&args_log).expect("read nvim args");
        assert_eq!(nvim_args, format!("+14\n{}\n", draft_path.display()));

        let fake_helix = dir.path().join("fake-helix");
        std::fs::write(&fake_helix, &script_body).expect("write fake helix");
        std::fs::set_permissions(&fake_helix, std::fs::Permissions::from_mode(0o755))
            .expect("chmod fake helix");

        let helix_ok = spawn_editor(&fake_helix.display().to_string(), &draft_path, Some(22))
            .await
            .expect("run fake helix");
        assert!(helix_ok);
        let helix_args = std::fs::read_to_string(&args_log).expect("read helix args");
        assert_eq!(helix_args, format!("{}:22\n", draft_path.display()));

        let fake_fail = dir.path().join("fake-fail-editor");
        std::fs::write(&fake_fail, "#!/bin/sh\nexit 1\n").expect("write failing editor");
        std::fs::set_permissions(&fake_fail, std::fs::Permissions::from_mode(0o755))
            .expect("chmod failing editor");
        let failed = spawn_editor(&fake_fail.display().to_string(), &draft_path, None)
            .await
            .expect("nonzero exit returns Ok(false)");
        assert!(!failed);
    }
}
