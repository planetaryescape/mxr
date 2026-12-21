use crate::cli::{ConfigAction, OutputFormat};
use crate::output::resolve_format;

pub async fn run(action: Option<ConfigAction>, host: &dyn crate::DaemonHost) -> anyhow::Result<()> {
    match action.unwrap_or(ConfigAction::Show { format: None }) {
        ConfigAction::Show { format } => {
            let config = mxr_config::load_config().unwrap_or_default();
            match resolve_format(format) {
                OutputFormat::Json | OutputFormat::Jsonl => {
                    println!("{}", serde_json::to_string_pretty(&config)?);
                }
                _ => {
                    println!("{}", toml::to_string_pretty(&config)?);
                }
            }
        }
        ConfigAction::Path => {
            println!("{}", mxr_config::config_file_path().display());
        }
        ConfigAction::Edit => {
            let config_path = mxr_config::config_file_path();
            if !config_path.exists() {
                mxr_config::update_config(|_| Ok::<_, mxr_config::ConfigError>(()))?;
            }
            let editor = mxr_compose::editor::resolve_editor(None);
            let status = std::process::Command::new(&editor)
                .arg(&config_path)
                .status()
                .map_err(|e| anyhow::anyhow!("Failed to open editor '{editor}': {e}"))?;
            if !status.success() {
                anyhow::bail!("Editor exited with non-zero status");
            }
        }
        ConfigAction::Get { key } => {
            let config = mxr_config::load_config()?;
            let value = get_config_value(&config, &key)?;
            println!("{value}");
        }
        ConfigAction::Set {
            key,
            value,
            dry_run,
        } => {
            if dry_run {
                let mut preview = mxr_config::load_config()?;
                set_config_value(&mut preview, &key, &value, &|llm| {
                    host.check_llm_fallback(llm)
                })?;
                println!("Would set {key} = {value}");
                return Ok(());
            }
            mxr_config::update_config(|config| {
                set_config_value(config, &key, &value, &|llm| host.check_llm_fallback(llm))
            })?;
            println!("Set {key} = {value}");
            if key.starts_with("llm.") {
                apply_llm_change_to_running_daemon().await;
            }
        }
    }
    Ok(())
}

/// The daemon keeps `[llm]` in memory, so a change written to config.toml
/// reaches it only when told. Only a daemon already running is asked: a
/// stopped one reads the file when it starts, and a config command must not
/// start one. If the daemon can't apply it, say how to.
async fn apply_llm_change_to_running_daemon() {
    use mxr_protocol::{Request, Response};

    let Ok(mut client) = crate::ipc_client::IpcClient::connect_to(&mxr_config::socket_path()).await
    else {
        return;
    };
    match client.request(Request::ReloadLlmConfig).await {
        Ok(Response::Ok { .. }) => {
            println!("Applied to the running daemon.");
            if let Ok(Response::Ok {
                data: mxr_protocol::ResponseData::LlmStatus { snapshot },
            }) = client.request(Request::GetLlmStatus).await
            {
                if let Some(error) = snapshot.fallback_error {
                    println!("[llm.fallback] is not used: {error}");
                }
            }
        }
        Ok(Response::Error { message, .. }) => println!(
            "Saved, but the running daemon did not apply it ({message}). Restart the daemon to apply: mxr restart"
        ),
        Err(_) => println!(
            "Saved, but the running daemon did not answer. Restart the daemon to apply: mxr restart"
        ),
    }
}

fn get_config_value(config: &mxr_config::MxrConfig, key: &str) -> anyhow::Result<String> {
    match key {
        "general.editor" => Ok(config
            .general
            .editor
            .clone()
            .unwrap_or_else(|| "(not set)".into())),
        "general.default_account" => Ok(config
            .general
            .default_account
            .clone()
            .unwrap_or_else(|| "(not set)".into())),
        "general.sync_interval" => Ok(config.general.sync_interval.to_string()),
        "general.hook_timeout" => Ok(config.general.hook_timeout.to_string()),
        "general.attachment_dir" => Ok(config.general.attachment_dir.display().to_string()),
        "general.auto_download_attachments" => {
            Ok(config.general.auto_download_attachments.to_string())
        }
        "render.html_command" => Ok(config
            .render
            .html_command
            .clone()
            .unwrap_or_else(|| "(not set)".into())),
        "render.reader_mode" => Ok(config.render.reader_mode.to_string()),
        "render.show_reader_stats" => Ok(config.render.show_reader_stats.to_string()),
        "render.html_remote_content" => Ok(config.render.html_remote_content.to_string()),
        "search.default_sort" => Ok(format!("{:?}", config.search.default_sort).to_lowercase()),
        "search.max_results" => Ok(config.search.max_results.to_string()),
        "search.semantic.enabled" => Ok(config.search.semantic.enabled.to_string()),
        "llm.enabled" => Ok(config.llm.enabled.to_string()),
        "llm.base_url" => Ok(config.llm.base_url.clone()),
        "llm.model" => Ok(config.llm.model.clone()),
        "llm.compose.model" => Ok(config.llm.compose.as_ref().and_then(|compose| compose.model.clone()).unwrap_or_else(|| "(inherits llm.model)".into())),
        "llm.models" => Ok(toml::Value::try_from(config.llm.assistant_model_ids())?.to_string()),
        "llm.api_key_env" => Ok(config.llm.api_key_env.clone()),
        "llm.context_window" => Ok(config.llm.context_window.to_string()),
        "llm.request_timeout_secs" => Ok(config.llm.request_timeout_secs.to_string()),
        "llm.allow_cloud_relationship_data" => {
            Ok(config.llm.allow_cloud_relationship_data.to_string())
        }
        "llm.fallback.model" => Ok(config
            .llm
            .fallback
            .as_ref()
            .map_or_else(|| "(no fallback)".into(), |fallback| fallback.model.clone())),
        "snooze.enabled" => Ok(config.snooze.enabled.to_string()),
        "snooze.morning_hour" => Ok(config.snooze.morning_hour.to_string()),
        "snooze.evening_hour" => Ok(config.snooze.evening_hour.to_string()),
        "snooze.weekend_day" => Ok(config.snooze.weekend_day.clone()),
        "snooze.weekend_hour" => Ok(config.snooze.weekend_hour.to_string()),
        "modes.enabled" => Ok(config.modes.enabled.to_string()),
        "modes.archive_on_last_done" => Ok(config.modes.archive_on_last_done.to_string()),
        "messages.enabled" => Ok(config.messages.enabled.to_string()),
        "todos.enabled" | "todo.enabled" => Ok(config.todo.enabled.to_string()),
        "notices.enabled" | "updates.enabled" => Ok(config.updates.enabled.to_string()),
        "newsletters.enabled" | "reading.enabled" => Ok(config.reading.enabled.to_string()),
        "records.enabled" => Ok(config.records.enabled.to_string()),
        "deliveries.enabled" => Ok(config.deliveries.enabled.to_string()),
        "reminders.enabled" => Ok(config.reminders.enabled.to_string()),
        "screener.enabled" => Ok(config.screener.enabled.to_string()),
        "relationships.enabled" => Ok(config.relationships.enabled.to_string()),
        "assistant.enabled" => Ok(config.assistant.enabled.to_string()),
        "humanizer.enabled" => Ok(config.humanizer.enabled.to_string()),
        "safety.enabled" => Ok(config.safety.enabled.to_string()),
        "activity.enabled" => Ok(config.activity.enabled.to_string()),
        "logging.level" => Ok(config.logging.level.clone()),
        "logging.max_size_mb" => Ok(config.logging.max_size_mb.to_string()),
        "logging.max_files" => Ok(config.logging.max_files.to_string()),
        "logging.stderr" => Ok(config.logging.stderr.to_string()),
        "logging.event_retention_days" => Ok(config.logging.event_retention_days.to_string()),
        "appearance.theme" => Ok(config.appearance.theme.clone()),
        key if mxr_config::RETIRED_CONFIG_KEYS.contains(&key) => anyhow::bail!(retired_key_message(key)),
        _ => anyhow::bail!("Unknown config key: {key}\n\nAvailable keys:\n  general.editor, general.default_account, general.sync_interval, general.hook_timeout, general.attachment_dir, general.auto_download_attachments\n  render.html_command, render.reader_mode, render.show_reader_stats, render.html_remote_content\n  search.default_sort, search.max_results, search.semantic.enabled\n  llm.enabled, llm.base_url, llm.model, llm.compose.model, llm.models, llm.api_key_env, llm.context_window, llm.request_timeout_secs, llm.allow_cloud_relationship_data, llm.fallback.model\n  snooze.enabled, snooze.morning_hour, snooze.evening_hour, snooze.weekend_day, snooze.weekend_hour\n  modes.enabled, modes.archive_on_last_done, messages.enabled, todos.enabled, notices.enabled, newsletters.enabled, records.enabled\n  deliveries.enabled, reminders.enabled, screener.enabled, relationships.enabled, assistant.enabled, humanizer.enabled, safety.enabled, activity.enabled\n  logging.level, logging.max_size_mb, logging.max_files, logging.stderr, logging.event_retention_days\n  appearance.theme"),
    }
}

fn set_config_value(
    config: &mut mxr_config::MxrConfig,
    key: &str,
    value: &str,
    check_llm_fallback: &dyn Fn(&mxr_config::LlmConfig) -> Result<(), String>,
) -> anyhow::Result<()> {
    match key {
        "general.editor" => config.general.editor = Some(value.to_string()),
        "general.default_account" => config.general.default_account = Some(value.to_string()),
        "general.sync_interval" => {
            config.general.sync_interval = value
                .parse()
                .map_err(|_| anyhow::anyhow!("Invalid integer: {value}"))?;
        }
        "general.hook_timeout" => {
            config.general.hook_timeout = value
                .parse()
                .map_err(|_| anyhow::anyhow!("Invalid integer: {value}"))?;
        }
        "general.attachment_dir" => {
            config.general.attachment_dir = std::path::PathBuf::from(value);
        }
        "general.auto_download_attachments" => {
            config.general.auto_download_attachments = parse_bool(value)?;
        }
        "render.html_command" => config.render.html_command = Some(value.to_string()),
        "render.reader_mode" => {
            config.render.reader_mode = parse_bool(value)?;
        }
        "render.show_reader_stats" => {
            config.render.show_reader_stats = parse_bool(value)?;
        }
        "render.html_remote_content" => {
            config.render.html_remote_content = parse_bool(value)?;
        }
        "search.max_results" => {
            config.search.max_results = value
                .parse()
                .map_err(|_| anyhow::anyhow!("Invalid integer: {value}"))?;
        }
        "search.semantic.enabled" => {
            config.search.semantic.enabled = parse_bool(value)?;
        }
        "llm.enabled" => {
            config.llm.enabled = parse_bool(value)?;
        }
        "llm.base_url" => config.llm.base_url = value.to_string(),
        "llm.model" => config.llm.model = value.to_string(),
        "llm.compose.model" => {
            let models = config.llm.assistant_model_ids();
            if !value.trim().is_empty() && !models.iter().any(|model| model == value.trim()) {
                anyhow::bail!(
                    "llm.compose.model must be one of llm.models: {}",
                    models.join(", ")
                );
            }
            let compose = config.llm.compose.get_or_insert_with(Default::default);
            compose.model = (!value.trim().is_empty()).then(|| value.trim().to_string());
        }
        "llm.models" => {
            config.llm.models = value.parse::<toml::Value>()?.as_array().ok_or_else(|| anyhow::anyhow!("llm.models must be a TOML array of model ids"))?.iter().map(|value| value.as_str().map(str::to_string).ok_or_else(|| anyhow::anyhow!("llm.models must contain only strings"))).collect::<anyhow::Result<Vec<_>>>()?;
            if let Some(model) = config
                .llm
                .compose
                .as_ref()
                .and_then(|compose| compose.model.as_deref())
            {
                if !config
                    .llm
                    .assistant_model_ids()
                    .iter()
                    .any(|choice| choice == model)
                {
                    anyhow::bail!(
                        "llm.models must keep the compose default `{model}` or clear it first with `mxr config set llm.compose.model ''`"
                    );
                }
            }
        }
        "llm.api_key_env" => config.llm.api_key_env = value.to_string(),
        "llm.context_window" => {
            config.llm.context_window = value
                .parse()
                .map_err(|_| anyhow::anyhow!("Invalid integer: {value}"))?;
        }
        "llm.request_timeout_secs" => {
            config.llm.request_timeout_secs = value
                .parse()
                .map_err(|_| anyhow::anyhow!("Invalid integer: {value}"))?;
        }
        "llm.allow_cloud_relationship_data" => {
            config.llm.allow_cloud_relationship_data = parse_bool(value)?;
        }
        "llm.fallback.model" => {
            if value.trim().is_empty() {
                if let Some(fallback) = config.llm.fallback.as_mut() {
                    if fallback.endpoints.is_empty() {
                        config.llm.fallback = None;
                    } else {
                        fallback.model.clear();
                    }
                }
            } else {
                let fallback = config.llm.fallback.get_or_insert_with(Default::default);
                fallback.model = value.trim().to_string();
                check_llm_fallback(&config.llm).map_err(|error| anyhow::anyhow!(error))?;
            }
        }
        "snooze.enabled" => {
            config.snooze.enabled = parse_bool(value)?;
        }
        "snooze.morning_hour" => {
            config.snooze.morning_hour = value
                .parse()
                .map_err(|_| anyhow::anyhow!("Invalid integer: {value}"))?;
        }
        "snooze.evening_hour" => {
            config.snooze.evening_hour = value
                .parse()
                .map_err(|_| anyhow::anyhow!("Invalid integer: {value}"))?;
        }
        "snooze.weekend_day" => config.snooze.weekend_day = value.to_string(),
        "snooze.weekend_hour" => {
            config.snooze.weekend_hour = value
                .parse()
                .map_err(|_| anyhow::anyhow!("Invalid integer: {value}"))?;
        }
        "modes.enabled" => {
            config.modes.enabled = parse_bool(value)?;
        }
        "modes.archive_on_last_done" => {
            config.modes.archive_on_last_done = parse_bool(value)?;
        }
        "messages.enabled" => {
            config.messages.enabled = parse_bool(value)?;
        }
        "todos.enabled" | "todo.enabled" => {
            config.todo.enabled = parse_bool(value)?;
        }
        "notices.enabled" | "updates.enabled" => {
            config.updates.enabled = parse_bool(value)?;
        }
        "newsletters.enabled" | "reading.enabled" => {
            config.reading.enabled = parse_bool(value)?;
        }
        "records.enabled" => {
            config.records.enabled = parse_bool(value)?;
        }
        "deliveries.enabled" => {
            config.deliveries.enabled = parse_bool(value)?;
        }
        "reminders.enabled" => {
            config.reminders.enabled = parse_bool(value)?;
        }
        "screener.enabled" => {
            config.screener.enabled = parse_bool(value)?;
        }
        "relationships.enabled" => {
            config.relationships.enabled = parse_bool(value)?;
        }
        "assistant.enabled" => {
            config.assistant.enabled = parse_bool(value)?;
        }
        "humanizer.enabled" => {
            config.humanizer.enabled = parse_bool(value)?;
        }
        "safety.enabled" => {
            config.safety.enabled = parse_bool(value)?;
        }
        "activity.enabled" => {
            config.activity.enabled = parse_bool(value)?;
        }
        "logging.level" => config.logging.level = value.to_string(),
        "logging.max_size_mb" => {
            config.logging.max_size_mb = value
                .parse()
                .map_err(|_| anyhow::anyhow!("Invalid integer: {value}"))?;
        }
        "logging.max_files" => {
            config.logging.max_files = value
                .parse()
                .map_err(|_| anyhow::anyhow!("Invalid integer: {value}"))?;
        }
        "logging.stderr" => {
            config.logging.stderr = parse_bool(value)?;
        }
        "logging.event_retention_days" => {
            config.logging.event_retention_days = value
                .parse()
                .map_err(|_| anyhow::anyhow!("Invalid integer: {value}"))?;
        }
        "appearance.theme" => config.appearance.theme = value.to_string(),
        key if mxr_config::RETIRED_CONFIG_KEYS.contains(&key) => anyhow::bail!(retired_key_message(key)),
        _ => anyhow::bail!("Unknown or read-only config key: {key}\n\nRun 'mxr config get <key>' to see available keys."),
    }
    Ok(())
}

fn retired_key_message(key: &str) -> String {
    format!("`{key}` was retired and no longer does anything; remove it from config.toml")
}

fn parse_bool(value: &str) -> anyhow::Result<bool> {
    match value {
        "true" | "1" | "yes" | "on" => Ok(true),
        "false" | "0" | "no" | "off" => Ok(false),
        _ => anyhow::bail!("Invalid boolean: {value} (expected true/false)"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sets_automatic_attachment_downloads() {
        let key = "general.auto_download_attachments";
        let mut config = mxr_config::MxrConfig::default();
        assert_eq!(get_config_value(&config, key).expect("default"), "false");

        set_config_value(&mut config, key, "true", &|_| Ok(())).expect("set");

        assert_eq!(get_config_value(&config, key).expect("set value"), "true");
        assert!(set_config_value(&mut config, key, "sometimes", &|_| Ok(())).is_err());
    }

    #[test]
    fn sets_llm_config_values() {
        let mut config = mxr_config::MxrConfig::default();

        set_config_value(&mut config, "llm.enabled", "true", &|_| Ok(())).expect("set llm.enabled");
        set_config_value(
            &mut config,
            "llm.base_url",
            "http://127.0.0.1:8000/v1",
            &|_| Ok(()),
        )
        .expect("set llm.base_url");
        set_config_value(
            &mut config,
            "llm.model",
            "Qwen3.6-35B-A3B-MLX-8bit",
            &|_| Ok(()),
        )
        .expect("set llm.model");
        set_config_value(&mut config, "llm.context_window", "80000", &|_| Ok(()))
            .expect("set llm.context_window");
        set_config_value(&mut config, "llm.request_timeout_secs", "30", &|_| Ok(()))
            .expect("set llm.request_timeout_secs");
        set_config_value(
            &mut config,
            "llm.allow_cloud_relationship_data",
            "true",
            &|_| Ok(()),
        )
        .expect("set llm.allow_cloud_relationship_data");

        assert!(config.llm.enabled);
        assert_eq!(config.llm.base_url, "http://127.0.0.1:8000/v1");
        assert_eq!(config.llm.model, "Qwen3.6-35B-A3B-MLX-8bit");
        assert_eq!(config.llm.context_window, 80_000);
        assert_eq!(config.llm.request_timeout_secs, 30);
        assert!(config.llm.allow_cloud_relationship_data);
    }

    #[test]
    fn fallback_model_is_checked_and_an_empty_value_turns_it_off() {
        let mut config = mxr_config::MxrConfig::default();
        assert_eq!(
            get_config_value(&config, "llm.fallback.model").unwrap(),
            "(no fallback)"
        );
        set_config_value(&mut config, "llm.fallback.model", " gpt-6-luna ", &|_| {
            Ok(())
        })
        .unwrap();
        assert_eq!(
            config.llm.fallback.as_ref().map(|f| f.model.as_str()),
            Some("gpt-6-luna")
        );
        let error = set_config_value(&mut config, "llm.fallback.model", "gemma4:latest", &|_| {
            Err("refused by the daemon's check".to_string())
        })
        .unwrap_err()
        .to_string();
        assert!(error.contains("refused by the daemon's check"), "{error}");
        set_config_value(&mut config, "llm.fallback.model", "", &|_| {
            Err("an empty value is never checked".to_string())
        })
        .unwrap();
        assert!(config.llm.fallback.is_none());
    }

    #[test]
    fn gets_and_sets_all_workflow_module_flags() {
        let mut config = mxr_config::MxrConfig::default();
        let keys = [
            "modes.enabled",
            "modes.archive_on_last_done",
            "messages.enabled",
            "todos.enabled",
            "todo.enabled",
            "notices.enabled",
            "updates.enabled",
            "newsletters.enabled",
            "reading.enabled",
            "records.enabled",
            "deliveries.enabled",
            "snooze.enabled",
            "reminders.enabled",
            "screener.enabled",
            "relationships.enabled",
            "assistant.enabled",
            "humanizer.enabled",
            "safety.enabled",
            "activity.enabled",
        ];

        for key in keys {
            assert_eq!(get_config_value(&config, key).unwrap(), "true", "{key}");
            set_config_value(&mut config, key, "false", &|_| Ok(())).unwrap();
            assert_eq!(get_config_value(&config, key).unwrap(), "false", "{key}");
            set_config_value(&mut config, key, "true", &|_| Ok(())).unwrap();
            assert_eq!(get_config_value(&config, key).unwrap(), "true", "{key}");
        }
    }
}
