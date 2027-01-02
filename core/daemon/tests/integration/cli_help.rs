use assert_cmd::Command;
use clap::{CommandFactory, Parser, ValueEnum};
use mxr_cli::cli::{Cli, PlaceArg, SenderKindArg};
use std::collections::BTreeMap;

#[test]
fn curated_reference_examples_parse_without_executing_commands() {
    #[derive(serde::Deserialize)]
    struct Examples {
        examples: Vec<String>,
    }
    let entries: BTreeMap<String, Examples> = serde_json::from_str(include_str!(
        "../../../../site/scripts/cli-reference-examples.json"
    ))
    .expect("curated reference examples");
    assert_eq!(
        entries.len(),
        25,
        "keep the selected command-page scope explicit"
    );
    for (command, entry) in entries {
        assert!(!entry.examples.is_empty(), "mxr {command} needs an example");
        for example in entry.examples {
            let args = shell_words::split(&example).expect("shell words in example");
            assert_eq!(args.first().map(String::as_str), Some("mxr"), "{example}");
            assert_eq!(args.get(1), Some(&command), "{example}");
            let parsed = Cli::try_parse_from(args).map(|_| ());
            assert!(
                parsed.is_ok(),
                "reference example does not parse: {example}\n{parsed:?}"
            );
        }
    }
}

#[test]
fn direct_queries_accept_the_same_options_and_defer_help_and_errors() {
    for command in [
        "search subject:deployment --limit 3 --sort date --format ids",
        "count invoice --group-by from --format json",
        "count invoice --quiet",
        "search invoice --triage --sort date",
        "search invoice --bogus",
        "search --help",
        "count --help",
        "count",
    ] {
        let args = shell_words::split(command).expect("query");
        let full =
            Cli::try_parse_from(std::iter::once("mxr").chain(args.iter().map(String::as_str)));
        assert_eq!(
            mxr_cli::query::parse(&args).is_some(),
            full.is_ok(),
            "{command}"
        );
    }
    assert!(mxr_cli::query::parse(&["status".to_owned()]).is_none());
}

#[test]
fn the_old_and_new_mode_names_run_the_same_command() {
    for (old, new) in [
        ("todo list --expired", "todos list --expired"),
        ("todo microsoft status", "todos microsoft status"),
        ("updates let-go --dry-run", "notices let-go --dry-run"),
        ("updates --expired", "notices --expired"),
        ("reading later --add ITEM", "newsletters later --add ITEM"),
        ("reading export --markdown", "newsletters export --markdown"),
    ] {
        assert!(command_path(new).is_some(), "{new}");
        assert_eq!(command_path(old), command_path(new));
    }
    for (old, new) in [("reading", "newsletters"), ("paper-trail", "notices")] {
        assert_eq!(canonical::<PlaceArg>(old).as_deref(), Some(new));
        assert_eq!(canonical::<PlaceArg>(new).as_deref(), Some(new));
        assert_eq!(canonical::<SenderKindArg>(old).as_deref(), Some(new));
        assert_eq!(canonical::<SenderKindArg>(new).as_deref(), Some(new));
    }
    for mode in ["todo", "todos", "updates", "notices"] {
        assert!(
            Cli::try_parse_from([
                "mxr",
                "modes",
                "seen",
                mode,
                "row",
                "--account",
                "a1",
                "--revision",
                "r1"
            ])
            .is_ok(),
            "{mode}"
        );
    }
}

fn command_path(line: &str) -> Option<Vec<String>> {
    let words = std::iter::once("mxr").chain(line.split(' '));
    let matches = Cli::command().try_get_matches_from(words).ok()?;
    let mut path = Vec::new();
    let mut at = &matches;
    while let Some((name, inner)) = at.subcommand() {
        path.push(name.to_owned());
        at = inner;
    }
    Some(path)
}

fn canonical<T: ValueEnum>(name: &str) -> Option<String> {
    let value = T::from_str(name, false).ok()?.to_possible_value()?;
    Some(value.get_name().to_owned())
}

fn assert_help_snapshot(name: &str, args: &[&str]) {
    let output = Command::cargo_bin("mxr")
        .expect("mxr binary")
        .args(args)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let stdout = String::from_utf8(output).expect("utf8 help output");
    let stdout = normalize_help_output(&stdout);
    insta::assert_snapshot!(name, stdout);
}

fn normalize_help_output(stdout: &str) -> String {
    let mut normalized = stdout
        .lines()
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n");

    if stdout.ends_with('\n') {
        normalized.push('\n');
    }

    normalized
}

#[test]
fn cli_help_snapshots_cover_all_commands() {
    for (name, args) in help_cases() {
        assert_help_snapshot(name, args);
    }
}

fn help_cases() -> &'static [(&'static str, &'static [&'static str])] {
    &[
        ("cli_help_root", &["--help"]),
        ("cli_help_connect", &["connect", "--help"]),
        ("cli_help_serve", &["serve", "--help"]),
        ("cli_help_serve_setup", &["serve", "setup", "--help"]),
        ("cli_help_serve_start", &["serve", "start", "--help"]),
        ("cli_help_serve_stop", &["serve", "stop", "--help"]),
        ("cli_help_serve_status", &["serve", "status", "--help"]),
        ("cli_help_serve_pair", &["serve", "pair", "--help"]),
        (
            "cli_help_serve_pair_list",
            &["serve", "pair", "list", "--help"],
        ),
        (
            "cli_help_serve_pair_approve",
            &["serve", "pair", "approve", "--help"],
        ),
        ("cli_help_serve_link", &["serve", "link", "--help"]),
        ("cli_help_serve_approve", &["serve", "approve", "--help"]),
        ("cli_help_serve_reject", &["serve", "reject", "--help"]),
        ("cli_help_serve_devices", &["serve", "devices", "--help"]),
        (
            "cli_help_serve_devices_remove",
            &["serve", "devices", "remove", "--help"],
        ),
        (
            "cli_help_serve_devices_grant",
            &["serve", "devices", "grant", "--help"],
        ),
        ("cli_help_serve_key", &["serve", "key", "--help"]),
        (
            "cli_help_serve_key_create",
            &["serve", "key", "create", "--help"],
        ),
        (
            "cli_help_serve_key_list",
            &["serve", "key", "list", "--help"],
        ),
        (
            "cli_help_serve_key_revoke",
            &["serve", "key", "revoke", "--help"],
        ),
        ("cli_help_search", &["search", "--help"]),
        ("cli_help_triage", &["triage", "--help"]),
        ("cli_help_daemon", &["daemon", "--help"]),
        ("cli_help_daemon_stop", &["daemon", "stop", "--help"]),
        (
            "cli_help_daemon_dial_stdio",
            &["daemon", "dial-stdio", "--help"],
        ),
        ("cli_help_restart", &["restart", "--help"]),
        ("cli_help_count", &["count", "--help"]),
        ("cli_help_cat", &["cat", "--help"]),
        ("cli_help_thread", &["thread", "--help"]),
        ("cli_help_thread_preview", &["thread-preview", "--help"]),
        ("cli_help_compose", &["compose", "--help"]),
        ("cli_help_compose_models", &["compose", "models", "--help"]),
        ("cli_help_compose_assist", &["compose", "assist", "--help"]),
        ("cli_help_compose_apply", &["compose", "apply", "--help"]),
        ("cli_help_export", &["export", "--help"]),
        ("cli_help_headers", &["headers", "--help"]),
        ("cli_help_sync", &["sync", "--help"]),
        ("cli_help_saved", &["saved", "--help"]),
        ("cli_help_saved_list", &["saved", "list", "--help"]),
        ("cli_help_saved_add", &["saved", "add", "--help"]),
        ("cli_help_saved_delete", &["saved", "delete", "--help"]),
        ("cli_help_saved_run", &["saved", "run", "--help"]),
        ("cli_help_semantic", &["semantic", "--help"]),
        (
            "cli_help_semantic_status",
            &["semantic", "status", "--help"],
        ),
        (
            "cli_help_semantic_enable",
            &["semantic", "enable", "--help"],
        ),
        (
            "cli_help_semantic_disable",
            &["semantic", "disable", "--help"],
        ),
        (
            "cli_help_semantic_reindex",
            &["semantic", "reindex", "--help"],
        ),
        (
            "cli_help_semantic_profile",
            &["semantic", "profile", "--help"],
        ),
        (
            "cli_help_semantic_profile_list",
            &["semantic", "profile", "list", "--help"],
        ),
        (
            "cli_help_semantic_profile_install",
            &["semantic", "profile", "install", "--help"],
        ),
        (
            "cli_help_semantic_profile_use",
            &["semantic", "profile", "use", "--help"],
        ),
        ("cli_help_status", &["status", "--help"]),
        ("cli_help_web", &["web", "--help"]),
        ("cli_help_events", &["events", "--help"]),
        ("cli_help_history", &["history", "--help"]),
        ("cli_help_notify", &["notify", "--help"]),
        ("cli_help_chimes", &["chimes", "--help"]),
        ("cli_help_chimes_status", &["chimes", "status", "--help"]),
        ("cli_help_chimes_enable", &["chimes", "enable", "--help"]),
        ("cli_help_chimes_disable", &["chimes", "disable", "--help"]),
        ("cli_help_chimes_set", &["chimes", "set", "--help"]),
        ("cli_help_chimes_test", &["chimes", "test", "--help"]),
        ("cli_help_activity", &["activity", "--help"]),
        ("cli_help_activity_list", &["activity", "list", "--help"]),
        ("cli_help_activity_stats", &["activity", "stats", "--help"]),
        (
            "cli_help_activity_export",
            &["activity", "export", "--help"],
        ),
        ("cli_help_activity_prune", &["activity", "prune", "--help"]),
        (
            "cli_help_activity_redact",
            &["activity", "redact", "--help"],
        ),
        ("cli_help_activity_clear", &["activity", "clear", "--help"]),
        ("cli_help_activity_pause", &["activity", "pause", "--help"]),
        (
            "cli_help_activity_resume",
            &["activity", "resume", "--help"],
        ),
        ("cli_help_activity_saved", &["activity", "saved", "--help"]),
        (
            "cli_help_activity_recall",
            &["activity", "recall", "--help"],
        ),
        (
            "cli_help_activity_replay",
            &["activity", "replay", "--help"],
        ),
        ("cli_help_activity_tail", &["activity", "tail", "--help"]),
        ("cli_help_logs", &["logs", "--help"]),
        ("cli_help_reset", &["reset", "--help"]),
        ("cli_help_backup", &["backup", "--help"]),
        ("cli_help_backup_create", &["backup", "create", "--help"]),
        ("cli_help_backup_inspect", &["backup", "inspect", "--help"]),
        ("cli_help_backup_restore", &["backup", "restore", "--help"]),
        ("cli_help_recovery", &["recovery", "--help"]),
        (
            "cli_help_recovery_status",
            &["recovery", "status", "--help"],
        ),
        (
            "cli_help_recovery_activate",
            &["recovery", "activate", "--help"],
        ),
        (
            "cli_help_recovery_prepare_draft",
            &["recovery", "prepare-draft", "--help"],
        ),
        ("cli_help_burn", &["burn", "--help"]),
        ("cli_help_bug_report", &["bug-report", "--help"]),
        ("cli_help_accounts", &["accounts", "--help"]),
        ("cli_help_apps", &["apps", "--help"]),
        ("cli_help_apps_install", &["apps", "install", "--help"]),
        (
            "cli_help_accounts_identity",
            &["accounts", "identity", "--help"],
        ),
        ("cli_help_accounts_add", &["accounts", "add", "--help"]),
        ("cli_help_accounts_show", &["accounts", "show", "--help"]),
        ("cli_help_accounts_test", &["accounts", "test", "--help"]),
        (
            "cli_help_accounts_discover",
            &["accounts", "discover", "--help"],
        ),
        (
            "cli_help_accounts_reauth",
            &["accounts", "reauth", "--help"],
        ),
        (
            "cli_help_accounts_repair",
            &["accounts", "repair", "--help"],
        ),
        (
            "cli_help_accounts_disable",
            &["accounts", "disable", "--help"],
        ),
        (
            "cli_help_accounts_remove",
            &["accounts", "remove", "--help"],
        ),
        (
            "cli_help_accounts_addresses",
            &["accounts", "addresses", "--help"],
        ),
        (
            "cli_help_accounts_addresses_list",
            &["accounts", "addresses", "list", "--help"],
        ),
        (
            "cli_help_accounts_addresses_add",
            &["accounts", "addresses", "add", "--help"],
        ),
        (
            "cli_help_accounts_addresses_remove",
            &["accounts", "addresses", "remove", "--help"],
        ),
        (
            "cli_help_accounts_addresses_set-primary",
            &["accounts", "addresses", "set-primary", "--help"],
        ),
        ("cli_help_doctor", &["doctor", "--help"]),
        ("cli_help_labels", &["labels", "--help"]),
        ("cli_help_labels_create", &["labels", "create", "--help"]),
        ("cli_help_labels_delete", &["labels", "delete", "--help"]),
        ("cli_help_labels_rename", &["labels", "rename", "--help"]),
        ("cli_help_categories", &["categories", "--help"]),
        (
            "cli_help_categories_create",
            &["categories", "create", "--help"],
        ),
        (
            "cli_help_categories_rename",
            &["categories", "rename", "--help"],
        ),
        (
            "cli_help_categories_show",
            &["categories", "show", "--help"],
        ),
        (
            "cli_help_categories_assign",
            &["categories", "assign", "--help"],
        ),
        (
            "cli_help_categories_delete",
            &["categories", "delete", "--help"],
        ),
        (
            "cli_help_categories_undo",
            &["categories", "undo", "--help"],
        ),
        (
            "cli_help_rules_treatment_preview",
            &["rules", "treatment-preview", "--help"],
        ),
        (
            "cli_help_rules_treatment_apply",
            &["rules", "treatment-apply", "--help"],
        ),
        ("cli_help_rules", &["rules", "--help"]),
        ("cli_help_rules_list", &["rules", "list", "--help"]),
        ("cli_help_rules_show", &["rules", "show", "--help"]),
        ("cli_help_rules_add", &["rules", "add", "--help"]),
        ("cli_help_rules_edit", &["rules", "edit", "--help"]),
        ("cli_help_rules_validate", &["rules", "validate", "--help"]),
        ("cli_help_rules_enable", &["rules", "enable", "--help"]),
        ("cli_help_rules_disable", &["rules", "disable", "--help"]),
        ("cli_help_rules_delete", &["rules", "delete", "--help"]),
        ("cli_help_rules_dry-run", &["rules", "dry-run", "--help"]),
        ("cli_help_rules_history", &["rules", "history", "--help"]),
        ("cli_help_reply", &["reply", "--help"]),
        ("cli_help_reply_all", &["reply-all", "--help"]),
        ("cli_help_forward", &["forward", "--help"]),
        ("cli_help_drafts", &["drafts", "--help"]),
        ("cli_help_drafts_reply", &["drafts", "reply", "--help"]),
        (
            "cli_help_drafts_audience",
            &["drafts", "audience", "--help"],
        ),
        ("cli_help_drafts_list", &["drafts", "list", "--help"]),
        (
            "cli_help_drafts_scheduled",
            &["drafts", "scheduled", "--help"],
        ),
        ("cli_help_drafts_recover", &["drafts", "recover", "--help"]),
        ("cli_help_drafts_resume", &["drafts", "resume", "--help"]),
        ("cli_help_drafts_delete", &["drafts", "delete", "--help"]),
        ("cli_help_drafts_discard", &["drafts", "discard", "--help"]),
        ("cli_help_drafts_push", &["drafts", "push", "--help"]),
        ("cli_help_drafts_edit", &["drafts", "edit", "--help"]),
        ("cli_help_drafts_attach", &["drafts", "attach", "--help"]),
        ("cli_help_send", &["send", "--help"]),
        ("cli_help_send_outcome", &["send-outcome", "--help"]),
        ("cli_help_unsubscribe", &["unsubscribe", "--help"]),
        ("cli_help_attachments", &["attachments", "--help"]),
        (
            "cli_help_attachments_inline_bytes",
            &["attachments", "inline-bytes", "--help"],
        ),
        (
            "cli_help_attachments_list",
            &["attachments", "list", "--help"],
        ),
        (
            "cli_help_attachments_download",
            &["attachments", "download", "--help"],
        ),
        (
            "cli_help_attachments_open",
            &["attachments", "open", "--help"],
        ),
        ("cli_help_invite", &["invite", "--help"]),
        ("cli_help_invite_show", &["invite", "show", "--help"]),
        ("cli_help_invite_reply", &["invite", "reply", "--help"]),
        ("cli_help_invites", &["invites", "--help"]),
        ("cli_help_invites_list", &["invites", "list", "--help"]),
        (
            "cli_help_invites_backfill",
            &["invites", "backfill", "--help"],
        ),
        ("cli_help_invites_events", &["invites", "events", "--help"]),
        ("cli_help_invites_ics", &["invites", "ics", "--help"]),
        ("cli_help_invites_caldav", &["invites", "caldav", "--help"]),
        (
            "cli_help_invites_caldav_status",
            &["invites", "caldav", "status", "--help"],
        ),
        (
            "cli_help_invites_caldav_events",
            &["invites", "caldav", "events", "--help"],
        ),
        (
            "cli_help_invites_caldav_connect",
            &["invites", "caldav", "connect", "--help"],
        ),
        (
            "cli_help_invites_caldav_disconnect",
            &["invites", "caldav", "disconnect", "--help"],
        ),
        (
            "cli_help_invites_caldav_push",
            &["invites", "caldav", "push", "--help"],
        ),
        (
            "cli_help_invites_caldav_delete",
            &["invites", "caldav", "delete", "--help"],
        ),
        ("cli_help_archive", &["archive", "--help"]),
        (
            "cli_help_archive_operation",
            &["archive-operation", "--help"],
        ),
        ("cli_help_read_archive", &["read-archive", "--help"]),
        ("cli_help_route", &["route", "--help"]),
        ("cli_help_undo", &["undo", "--help"]),
        ("cli_help_jobs", &["jobs", "--help"]),
        ("cli_help_subscriptions", &["subscriptions", "--help"]),
        ("cli_help_trash", &["trash", "--help"]),
        ("cli_help_spam", &["spam", "--help"]),
        ("cli_help_star", &["star", "--help"]),
        ("cli_help_unstar", &["unstar", "--help"]),
        ("cli_help_read", &["read", "--help"]),
        ("cli_help_unread", &["unread", "--help"]),
        ("cli_help_label", &["label", "--help"]),
        ("cli_help_unlabel", &["unlabel", "--help"]),
        ("cli_help_keywords", &["keywords", "--help"]),
        ("cli_help_move", &["move", "--help"]),
        ("cli_help_snooze", &["snooze", "--help"]),
        ("cli_help_unsnooze", &["unsnooze", "--help"]),
        ("cli_help_snoozed", &["snoozed", "--help"]),
        ("cli_help_replies", &["replies", "--help"]),
        ("cli_help_replies_list", &["replies", "list", "--help"]),
        ("cli_help_replies_add", &["replies", "add", "--help"]),
        ("cli_help_replies_remove", &["replies", "remove", "--help"]),
        ("cli_help_remind", &["remind", "--help"]),
        ("cli_help_unsend", &["unsend", "--help"]),
        ("cli_help_snippets", &["snippets", "--help"]),
        ("cli_help_snippets_list", &["snippets", "list", "--help"]),
        ("cli_help_snippets_set", &["snippets", "set", "--help"]),
        (
            "cli_help_snippets_remove",
            &["snippets", "remove", "--help"],
        ),
        ("cli_help_todos", &["todos", "--help"]),
        (
            "cli_help_todos_microsoft",
            &["todos", "microsoft", "--help"],
        ),
        (
            "cli_help_todos_microsoft_status",
            &["todos", "microsoft", "status", "--help"],
        ),
        (
            "cli_help_todos_microsoft_link",
            &["todos", "microsoft", "link", "--help"],
        ),
        (
            "cli_help_todos_microsoft_sync",
            &["todos", "microsoft", "sync", "--help"],
        ),
        ("cli_help_todos_list", &["todos", "list", "--help"]),
        ("cli_help_todos_why", &["todos", "why", "--help"]),
        (
            "cli_help_todos_payment_details",
            &["todos", "payment-details", "--help"],
        ),
        ("cli_help_todos_resolve", &["todos", "resolve", "--help"]),
        ("cli_help_todos_done", &["todos", "done", "--help"]),
        ("cli_help_todos_undo", &["todos", "undo", "--help"]),
        ("cli_help_todos_correct", &["todos", "correct", "--help"]),
        (
            "cli_help_todos_undo_correction",
            &["todos", "undo-correction", "--help"],
        ),
        ("cli_help_todos_dismiss", &["todos", "dismiss", "--help"]),
        ("cli_help_todos_snooze", &["todos", "snooze", "--help"]),
        ("cli_help_todos_edit", &["todos", "edit", "--help"]),
        ("cli_help_todos_add", &["todos", "add", "--help"]),
        ("cli_help_todos_catchup", &["todos", "catchup", "--help"]),
        ("cli_help_arrivals", &["arrivals", "--help"]),
        ("cli_help_arrivals_list", &["arrivals", "list", "--help"]),
        ("cli_help_reclassify", &["reclassify", "--help"]),
        ("cli_help_corrections", &["corrections", "--help"]),
        (
            "cli_help_corrections_undo",
            &["corrections", "undo", "--help"],
        ),
        ("cli_help_records", &["records", "--help"]),
        ("cli_help_records_list", &["records", "list", "--help"]),
        ("cli_help_records_show", &["records", "show", "--help"]),
        ("cli_help_records_ask", &["records", "ask", "--help"]),
        ("cli_help_records_fix", &["records", "fix", "--help"]),
        (
            "cli_help_records_dismiss",
            &["records", "dismiss", "--help"],
        ),
        ("cli_help_records_file", &["records", "file", "--help"]),
        ("cli_help_records_sender", &["records", "sender", "--help"]),
        ("cli_help_records_export", &["records", "export", "--help"]),
        ("cli_help_keys", &["keys", "--help"]),
        ("cli_help_keys_explain", &["keys", "explain", "--help"]),
        ("cli_help_keys_check", &["keys", "check", "--help"]),
        ("cli_help_keys_set", &["keys", "set", "--help"]),
        ("cli_help_keys_reset", &["keys", "reset", "--help"]),
        (
            "cli_help_keys_single_keys",
            &["keys", "single-keys", "--help"],
        ),
        ("cli_help_modes", &["modes", "--help"]),
        ("cli_help_modes_seen", &["modes", "seen", "--help"]),
        ("cli_help_modes_explain", &["modes", "explain", "--help"]),
        ("cli_help_modes_hint", &["modes", "hint", "--help"]),
        ("cli_help_modes_rail", &["modes", "rail", "--help"]),
        ("cli_help_modes_why", &["modes", "why", "--help"]),
        ("cli_help_modes_done", &["modes", "done", "--help"]),
        ("cli_help_code", &["code", "--help"]),
        ("cli_help_now", &["now", "--help"]),
        ("cli_help_messages", &["messages", "--help"]),
        ("cli_help_messages_list", &["messages", "list", "--help"]),
        (
            "cli_help_messages_person",
            &["messages", "person", "--help"],
        ),
        ("cli_help_messages_ack", &["messages", "ack", "--help"]),
        ("cli_help_messages_merge", &["messages", "merge", "--help"]),
        ("cli_help_messages_split", &["messages", "split", "--help"]),
        ("cli_help_notices", &["notices", "--help"]),
        (
            "cli_help_notices_alert_audit",
            &["notices", "alert-audit", "--help"],
        ),
        ("cli_help_notices_let_go", &["notices", "let-go", "--help"]),
        ("cli_help_notices_source", &["notices", "source", "--help"]),
        ("cli_help_deliveries", &["deliveries", "--help"]),
        (
            "cli_help_deliveries_list",
            &["deliveries", "list", "--help"],
        ),
        ("cli_help_deliveries_get", &["deliveries", "get", "--help"]),
        (
            "cli_help_deliveries_resolve",
            &["deliveries", "resolve", "--help"],
        ),
        (
            "cli_help_deliveries_dismiss",
            &["deliveries", "dismiss", "--help"],
        ),
        (
            "cli_help_deliveries_reopen",
            &["deliveries", "reopen", "--help"],
        ),
        (
            "cli_help_deliveries_scan",
            &["deliveries", "scan", "--help"],
        ),
        ("cli_help_sender", &["sender", "--help"]),
        ("cli_help_senders", &["senders", "--help"]),
        ("cli_help_screener", &["screener", "--help"]),
        ("cli_help_screener_queue", &["screener", "queue", "--help"]),
        ("cli_help_screener_list", &["screener", "list", "--help"]),
        ("cli_help_screener_allow", &["screener", "allow", "--help"]),
        ("cli_help_screener_deny", &["screener", "deny", "--help"]),
        ("cli_help_screener_feed", &["screener", "feed", "--help"]),
        (
            "cli_help_screener_paper-trail",
            &["screener", "paper-trail", "--help"],
        ),
        ("cli_help_screener_clear", &["screener", "clear", "--help"]),
        ("cli_help_setup", &["setup", "--help"]),
        ("cli_help_demo", &["demo", "--help"]),
        ("cli_help_summarize", &["summarize", "--help"]),
        ("cli_help_draft_assist", &["draft-assist", "--help"]),
        ("cli_help_llm", &["llm", "--help"]),
        ("cli_help_llm_status", &["llm", "status", "--help"]),
        ("cli_help_open", &["open", "--help"]),
        ("cli_help_config", &["config", "--help"]),
        ("cli_help_config_show", &["config", "show", "--help"]),
        ("cli_help_config_path", &["config", "path", "--help"]),
        ("cli_help_config_edit", &["config", "edit", "--help"]),
        ("cli_help_config_get", &["config", "get", "--help"]),
        ("cli_help_config_set", &["config", "set", "--help"]),
        ("cli_help_version", &["version", "--help"]),
        ("cli_help_completions", &["completions", "--help"]),
        ("cli_help_storage", &["storage", "--help"]),
        ("cli_help_stale", &["stale", "--help"]),
        ("cli_help_contacts", &["contacts", "--help"]),
        (
            "cli_help_contacts_asymmetry",
            &["contacts", "asymmetry", "--help"],
        ),
        ("cli_help_contacts_decay", &["contacts", "decay", "--help"]),
        (
            "cli_help_contacts_refresh",
            &["contacts", "refresh", "--help"],
        ),
        ("cli_help_response_time", &["response-time", "--help"]),
        ("cli_help_wrapped", &["wrapped", "--help"]),
        ("cli_help_owed", &["owed", "--help"]),
        ("cli_help_desk", &["desk", "--help"]),
        ("cli_help_desk_dismiss", &["desk", "dismiss", "--help"]),
        ("cli_help_desk_restore", &["desk", "restore", "--help"]),
        ("cli_help_desk_done", &["desk", "done", "--help"]),
        ("cli_help_desk_later", &["desk", "later", "--help"]),
        ("cli_help_newsletters", &["newsletters", "--help"]),
        (
            "cli_help_newsletters_edition",
            &["newsletters", "edition", "--help"],
        ),
        (
            "cli_help_newsletters_later",
            &["newsletters", "later", "--help"],
        ),
        (
            "cli_help_newsletters_open",
            &["newsletters", "open", "--help"],
        ),
        (
            "cli_help_newsletters_let_go",
            &["newsletters", "let-go", "--help"],
        ),
        (
            "cli_help_newsletters_highlight",
            &["newsletters", "highlight", "--help"],
        ),
        (
            "cli_help_newsletters_note",
            &["newsletters", "note", "--help"],
        ),
        (
            "cli_help_newsletters_unhighlight",
            &["newsletters", "unhighlight", "--help"],
        ),
        (
            "cli_help_newsletters_export",
            &["newsletters", "export", "--help"],
        ),
        (
            "cli_help_newsletters_sources",
            &["newsletters", "sources", "--help"],
        ),
        (
            "cli_help_newsletters_senders",
            &["newsletters", "senders", "--help"],
        ),
        (
            "cli_help_newsletters_marginalia",
            &["newsletters", "marginalia", "--help"],
        ),
        (
            "cli_help_newsletters_marginalia_connect",
            &["newsletters", "marginalia", "connect", "--help"],
        ),
        (
            "cli_help_newsletters_marginalia_send",
            &["newsletters", "marginalia", "send", "--help"],
        ),
        (
            "cli_help_newsletters_marginalia_sync",
            &["newsletters", "marginalia", "sync", "--help"],
        ),
        ("cli_help_paper_trail", &["paper-trail", "--help"]),
        ("cli_help_sweep", &["sweep", "--help"]),
        ("cli_help_pin", &["pin", "--help"]),
        ("cli_help_unpin", &["unpin", "--help"]),
        ("cli_help_why", &["why", "--help"]),
        ("cli_help_sender_kind", &["sender", "kind", "--help"]),
        ("cli_help_ask", &["ask", "--help"]),
        ("cli_help_decisions", &["decisions", "--help"]),
        (
            "cli_help_decisions_rebuild",
            &["decisions", "rebuild", "--help"],
        ),
        ("cli_help_decisions_show", &["decisions", "show", "--help"]),
        ("cli_help_send_time", &["send-time", "--help"]),
        ("cli_help_whois", &["whois", "--help"]),
        (
            "cli_help_suggest_recipients",
            &["suggest-recipients", "--help"],
        ),
        ("cli_help_expert", &["expert", "--help"]),
        ("cli_help_cadence", &["cadence", "--help"]),
        ("cli_help_cadence_watch", &["cadence", "watch", "--help"]),
        (
            "cli_help_cadence_unwatch",
            &["cadence", "unwatch", "--help"],
        ),
        ("cli_help_cadence_list", &["cadence", "list", "--help"]),
        ("cli_help_cadence_drift", &["cadence", "drift", "--help"]),
        ("cli_help_briefing", &["briefing", "--help"]),
        (
            "cli_help_briefing_thread",
            &["briefing", "thread", "--help"],
        ),
        (
            "cli_help_briefing_recipient",
            &["briefing", "recipient", "--help"],
        ),
        ("cli_help_briefing_gists", &["briefing", "gists", "--help"]),
        (
            "cli_help_activity_saved_delete",
            &["activity", "saved", "delete", "--help"],
        ),
        (
            "cli_help_activity_saved_list",
            &["activity", "saved", "list", "--help"],
        ),
        (
            "cli_help_activity_saved_open",
            &["activity", "saved", "open", "--help"],
        ),
        (
            "cli_help_activity_saved_save",
            &["activity", "saved", "save", "--help"],
        ),
        (
            "cli_help_activity_status",
            &["activity", "status", "--help"],
        ),
        ("cli_help_activity_top", &["activity", "top", "--help"]),
        ("cli_help_assistant", &["assistant", "--help"]),
        (
            "cli_help_assistant_answer",
            &["assistant", "answer", "--help"],
        ),
        (
            "cli_help_assistant_approve",
            &["assistant", "approve", "--help"],
        ),
        (
            "cli_help_assistant_delete",
            &["assistant", "delete", "--help"],
        ),
        ("cli_help_assistant_list", &["assistant", "list", "--help"]),
        (
            "cli_help_assistant_reject",
            &["assistant", "reject", "--help"],
        ),
        (
            "cli_help_assistant_model",
            &["assistant", "model", "--help"],
        ),
        (
            "cli_help_assistant_model_set",
            &["assistant", "model", "set", "--help"],
        ),
        ("cli_help_assistant_send", &["assistant", "send", "--help"]),
        ("cli_help_assistant_show", &["assistant", "show", "--help"]),
        (
            "cli_help_assistant_status",
            &["assistant", "status", "--help"],
        ),
        ("cli_help_assistant_stop", &["assistant", "stop", "--help"]),
        (
            "cli_help_assistant_trust",
            &["assistant", "trust", "--help"],
        ),
        (
            "cli_help_briefing_context",
            &["briefing", "context", "--help"],
        ),
        ("cli_help_categories_why", &["categories", "why", "--help"]),
        ("cli_help_commitments", &["commitments", "--help"]),
        (
            "cli_help_commitments_add",
            &["commitments", "add", "--help"],
        ),
        (
            "cli_help_commitments_detect",
            &["commitments", "detect", "--help"],
        ),
        (
            "cli_help_commitments_resolve",
            &["commitments", "resolve", "--help"],
        ),
        ("cli_help_classify", &["classify", "--help"]),
        (
            "cli_help_classify_report",
            &["classify", "report", "--help"],
        ),
        ("cli_help_classify_eval", &["classify", "eval", "--help"]),
        ("cli_help_demo_reset", &["demo", "reset", "--help"]),
        ("cli_help_demo_status", &["demo", "status", "--help"]),
        ("cli_help_demo_stop", &["demo", "stop", "--help"]),
        ("cli_help_draft", &["draft", "--help"]),
        ("cli_help_draft_eval", &["draft", "eval", "--help"]),
        ("cli_help_draft_refine", &["draft", "refine", "--help"]),
        ("cli_help_humanize", &["humanize", "--help"]),
        (
            "cli_help_humanize_rewrite",
            &["humanize", "rewrite", "--help"],
        ),
        ("cli_help_humanize_score", &["humanize", "score", "--help"]),
        ("cli_help_llm_key", &["llm", "key", "--help"]),
        (
            "cli_help_llm_key_remove",
            &["llm", "key", "remove", "--help"],
        ),
        ("cli_help_llm_key_set", &["llm", "key", "set", "--help"]),
        (
            "cli_help_llm_key_status",
            &["llm", "key", "status", "--help"],
        ),
        ("cli_help_mcp", &["mcp", "--help"]),
        ("cli_help_mcp_serve", &["mcp", "serve", "--help"]),
        ("cli_help_profile", &["profile", "--help"]),
        ("cli_help_relationships", &["relationships", "--help"]),
        (
            "cli_help_relationships_rebuild",
            &["relationships", "rebuild", "--help"],
        ),
        (
            "cli_help_newsletters_marginalia_disconnect",
            &["newsletters", "marginalia", "disconnect", "--help"],
        ),
        (
            "cli_help_newsletters_marginalia_status",
            &["newsletters", "marginalia", "status", "--help"],
        ),
        (
            "cli_help_records_subscriptions",
            &["records", "subscriptions", "--help"],
        ),
        ("cli_help_replies_walk", &["replies", "walk", "--help"]),
        (
            "cli_help_rules_category-apply",
            &["rules", "category-apply", "--help"],
        ),
        (
            "cli_help_rules_category-preview",
            &["rules", "category-preview", "--help"],
        ),
        ("cli_help_rules_form", &["rules", "form", "--help"]),
        ("cli_help_signatures", &["signatures", "--help"]),
        (
            "cli_help_signatures_clear-default",
            &["signatures", "clear-default", "--help"],
        ),
        (
            "cli_help_signatures_default",
            &["signatures", "default", "--help"],
        ),
        (
            "cli_help_signatures_defaults",
            &["signatures", "defaults", "--help"],
        ),
        (
            "cli_help_signatures_list",
            &["signatures", "list", "--help"],
        ),
        (
            "cli_help_signatures_remove",
            &["signatures", "remove", "--help"],
        ),
        ("cli_help_signatures_set", &["signatures", "set", "--help"]),
        ("cli_help_threads", &["threads", "--help"]),
        ("cli_help_time", &["time", "--help"]),
        ("cli_help_voice", &["voice", "--help"]),
        ("cli_help_voice_rebuild", &["voice", "rebuild", "--help"]),
        ("cli_help_voice_show", &["voice", "show", "--help"]),
        ("cli_help_web_key", &["web", "key", "--help"]),
        ("cli_help_web_stop", &["web", "stop", "--help"]),
    ]
}
