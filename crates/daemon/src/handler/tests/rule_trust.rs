use super::desk::{request, Fixture, ME};
use chrono::Duration;
use mxr_core::{AttachmentId, AttachmentMeta, MessageBody, MessageDirection, ThreadId};
use mxr_protocol::{Request, ResponseData};
use serde_json::{json, Value};

async fn save_rule(fx: &Fixture, id: &str, condition: Value, actions: Value, enabled: bool) {
    let now = chrono::Utc::now();
    request(
        fx,
        Request::UpsertRule {
            rule: json!({
                "id": id, "name": id, "account_id": fx.account, "enabled": enabled,
                "priority": 10, "conditions": condition, "actions": actions,
                "created_at": now, "updated_at": now
            }),
        },
    )
    .await;
}

async fn preview(fx: &Fixture, rule: Option<&str>, after: Option<&str>) -> Vec<Value> {
    match request(
        fx,
        Request::DryRunRules {
            rule: rule.map(str::to_string),
            all: rule.is_none(),
            after: after.map(str::to_string),
        },
    )
    .await
    {
        ResponseData::RuleDryRun { results } => results,
        other => panic!("unexpected {other:?}"),
    }
}

#[tokio::test]
async fn persisted_link_preview_matches_live_fake_effects() {
    let fx = Fixture::new().await;
    let mut messages = Vec::new();
    for (links, words) in [(0, 100), (1, 100), (10, 50)] {
        let mut envelope = fx
            .message(
                &ThreadId::new(),
                "editor@example.com",
                ME,
                Duration::minutes(1),
                None,
            )
            .await;
        envelope.link_count = links;
        envelope.body_word_count = words;
        fx.store_envelope(&envelope, MessageDirection::Inbound)
            .await;
        messages.push(envelope);
    }
    let cases = [
        (
            "any",
            json!({"type":"field","field":"link_density","match_kind":"any"}),
            vec![1, 2],
        ),
        (
            "heavy",
            json!({"type":"field","field":"link_density","match_kind":"heavy"}),
            vec![2],
        ),
        (
            "none",
            json!({"type":"field","field":"link_density","match_kind":"none"}),
            vec![0],
        ),
        (
            "not-any",
            json!({"type":"not","condition":{"type":"field","field":"link_density","match_kind":"any"}}),
            vec![0],
        ),
        (
            "nested",
            json!({"type":"and","conditions":[{"type":"field","field":"has_label","label":"INBOX"},{"type":"or","conditions":[{"type":"field","field":"link_density","match_kind":"heavy"},{"type":"not","condition":{"type":"field","field":"link_density","match_kind":"any"}}]}]}),
            vec![0, 2],
        ),
    ];
    for (id, condition, expected) in cases {
        save_rule(
            &fx,
            id,
            condition,
            json!([{"type":"add_label","label":id}]),
            true,
        )
        .await;
        let result = preview(&fx, Some(id), None).await;
        let mut ids: Vec<_> = result[0]["matches"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["message_id"].as_str().unwrap().to_string())
            .collect();
        ids.sort();
        let mut expected_ids: Vec<_> = expected
            .iter()
            .map(|&i| messages[i].id.to_string())
            .collect();
        expected_ids.sort();
        assert_eq!(ids, expected_ids, "preview {id}");
    }
    assert!(
        fx.fake.mutations().is_empty(),
        "preview must not mutate the provider"
    );
    crate::loops::apply_rules_to_messages(
        &fx.state,
        &fx.account,
        fx.fake.as_ref(),
        &messages.iter().map(|m| m.id.clone()).collect::<Vec<_>>(),
    )
    .await
    .unwrap();
    for (index, message) in messages.iter().enumerate() {
        let expected = match index {
            0 => vec!["none", "not-any", "nested"],
            1 => vec!["any"],
            _ => vec!["any", "heavy", "nested"],
        };
        let mut logged: Vec<_> = fx
            .state
            .store
            .list_rule_logs(None, 100)
            .await
            .unwrap()
            .iter()
            .map(mxr_store::row_to_rule_log_json)
            .filter(|log| log["message_id"] == message.id.to_string())
            .map(|log| log["rule_id"].as_str().unwrap().to_string())
            .collect();
        logged.sort();
        let mut expected: Vec<_> = expected.into_iter().map(str::to_string).collect();
        expected.sort();
        assert_eq!(logged, expected, "live message {index}");
    }
    assert_eq!(fx.fake.mutations().len(), 7);
}

#[tokio::test]
async fn live_hook_receives_stored_mail_and_preview_never_executes_it() {
    let fx = Fixture::new().await;
    let dir = tempfile::tempdir().unwrap();
    let capture = dir.path().join("capture.jsonl");
    let marker = dir.path().join("must-not-execute");
    let cached = dir.path().join("cached.bin");
    std::fs::write(&cached, b"cached").unwrap();
    let missing = dir.path().join("missing.bin");
    let malicious = format!(
        "$(touch {}) `touch {}` ; ' \\",
        marker.display(),
        marker.display()
    );
    let mut messages = Vec::new();
    for kind in ["plain", "missing", "html", "empty"] {
        let mut envelope = fx
            .message(
                &ThreadId::new(),
                "sender@example.com",
                ME,
                Duration::days(2),
                None,
            )
            .await;
        envelope.from.name = Some(malicious.clone());
        envelope.subject = format!("{kind} {malicious}");
        envelope.date = "2026-03-17T10:30:00Z".parse().unwrap();
        envelope.has_attachments = kind == "plain";
        fx.store_envelope(&envelope, MessageDirection::Inbound)
            .await;
        if kind == "missing" {
            sqlx::query("DELETE FROM bodies WHERE message_id = ?")
                .bind(envelope.id.as_str())
                .execute(fx.state.store.writer())
                .await
                .unwrap();
        } else {
            let attachments = if kind == "plain" {
                [
                    Some(cached.clone()),
                    Some(missing.clone()),
                    Some(dir.path().to_path_buf()),
                    None,
                ]
                .into_iter()
                .enumerate()
                .map(|(i, local_path)| AttachmentMeta {
                    id: AttachmentId::new(),
                    message_id: envelope.id.clone(),
                    filename: format!("file-{i}-{malicious}"),
                    mime_type: "application/octet-stream".into(),
                    disposition: Default::default(),
                    content_id: None,
                    content_location: None,
                    size_bytes: 6 + i as u64,
                    local_path,
                    provider_id: format!("attachment-{i}"),
                })
                .collect()
            } else {
                vec![]
            };
            fx.state
                .store
                .insert_body(&MessageBody {
                    message_id: envelope.id.clone(),
                    text_plain: match kind {
                        "plain" => Some(malicious.clone()),
                        "empty" => Some(String::new()),
                        _ => None,
                    },
                    text_html: Some(format!("<p>{malicious}</p>")),
                    attachments,
                    fetched_at: chrono::Utc::now(),
                    metadata: Default::default(),
                })
                .await
                .unwrap();
        }
        messages.push(envelope);
    }
    save_rule(&fx, "capture", json!({"type":"field","field":"from","pattern":{"type":"exact","value":"sender@example.com"}}), json!([{"type":"shell_hook","command":format!("cat >> '{}' && printf '\\n' >> '{}'", capture.display(), capture.display())}]), true).await;
    assert_eq!(
        preview(&fx, Some("capture"), None).await[0]["matches"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
    assert!(!capture.exists(), "preview ran the hook");
    crate::loops::apply_rules_to_messages(
        &fx.state,
        &fx.account,
        fx.fake.as_ref(),
        &messages.iter().map(|m| m.id.clone()).collect::<Vec<_>>(),
    )
    .await
    .unwrap();
    let captured: Vec<Value> = std::fs::read_to_string(&capture)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(captured.len(), 4);
    for (envelope, payload) in messages.iter().zip(&captured) {
        assert_eq!(payload["id"], envelope.id.to_string());
        assert_eq!(
            payload["from"],
            json!({"name": malicious, "email":"sender@example.com"})
        );
        assert_eq!(payload["subject"], envelope.subject);
        assert_eq!(payload["date"], envelope.date.to_rfc3339());
    }
    assert_eq!(captured[0]["body_text"], malicious);
    assert_eq!(captured[1]["body_text"], Value::Null);
    assert_eq!(
        captured[2]["body_text"],
        Value::Null,
        "HTML must not be mislabeled as plain text"
    );
    assert_eq!(captured[3]["body_text"], "");
    let attachments = captured[0]["attachments"].as_array().unwrap();
    assert_eq!(attachments.len(), 4);
    for i in 0..4 {
        let attachment = attachments
            .iter()
            .find(|a| a["filename"] == format!("file-{i}-{malicious}"))
            .unwrap();
        assert_eq!(attachment["size_bytes"], 6 + i as u64);
        assert_eq!(
            attachment["local_path"],
            if i == 0 {
                json!(cached.display().to_string())
            } else {
                Value::Null
            }
        );
    }
    assert!(
        !marker.exists(),
        "mail text escaped JSON into the shell command"
    );
    assert_eq!(fx.fake.attachment_fetch_count(), 0);
}

#[tokio::test]
async fn cc_rule_form_roundtrip_preview_and_live_sync_match_identically() {
    use mxr_core::Address;

    let fx = Fixture::new().await;
    let fixtures: [(&str, Vec<&str>); 4] = [
        ("notifications@github.com", vec![]),
        (
            "notifications@github.com",
            vec!["subscribed@noreply.github.com"],
        ),
        (
            "notifications@github.com",
            vec![
                "subscribed@noreply.github.com",
                "mention@noreply.github.com",
            ],
        ),
        ("team@example.com", vec!["mention@noreply.github.com"]),
    ];
    let mut messages = Vec::new();
    for (from, cc) in fixtures {
        let mut envelope = fx
            .message(&ThreadId::new(), from, ME, Duration::minutes(1), None)
            .await;
        envelope.cc = cc
            .into_iter()
            .map(|email| Address {
                name: None,
                email: email.to_string(),
            })
            .collect();
        fx.store_envelope(&envelope, MessageDirection::Inbound)
            .await;
        messages.push(envelope);
    }

    let routine_id = match request(
        &fx,
        Request::UpsertRuleForm {
            account_id: Some(fx.account.clone()),
            existing_rule: None,
            name: "Routine GitHub".into(),
            condition: "from:notifications@github.com NOT (cc:mention@noreply.github.com OR cc:assign@noreply.github.com)".into(),
            action: "add-label:GitHub".into(),
            priority: 10,
            enabled: true,
        },
    )
    .await
    {
        ResponseData::RuleData { rule } => rule["id"].as_str().unwrap().to_string(),
        other => panic!("unexpected {other:?}"),
    };
    let reloaded = match request(
        &fx,
        Request::GetRuleForm {
            rule: routine_id.clone(),
        },
    )
    .await
    {
        ResponseData::RuleFormData { form } => form,
        other => panic!("unexpected {other:?}"),
    };
    assert_eq!(
        reloaded.condition,
        "(from:notifications@github.com) AND (NOT ((cc:mention@noreply.github.com) OR (cc:assign@noreply.github.com)))"
    );
    let listed = match request(&fx, Request::ListRules).await {
        ResponseData::Rules { rules } => rules,
        other => panic!("unexpected {other:?}"),
    };
    assert_eq!(listed[0]["condition"], reloaded.condition);

    let mention_id = match request(
        &fx,
        Request::UpsertRuleForm {
            account_id: Some(fx.account.clone()),
            existing_rule: None,
            name: "Direct mention".into(),
            condition: "cc:mention@noreply.github.com".into(),
            action: "add-label:Mentioned".into(),
            priority: 20,
            enabled: true,
        },
    )
    .await
    {
        ResponseData::RuleData { rule } => rule["id"].as_str().unwrap().to_string(),
        other => panic!("unexpected {other:?}"),
    };

    for (rule_id, expected) in [
        (&routine_id, vec![0usize, 1]),
        (&mention_id, vec![2usize, 3]),
    ] {
        let result = preview(&fx, Some(rule_id), None).await;
        let mut ids: Vec<_> = result[0]["matches"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["message_id"].as_str().unwrap().to_string())
            .collect();
        ids.sort();
        let mut expected_ids: Vec<_> = expected
            .iter()
            .map(|&i| messages[i].id.to_string())
            .collect();
        expected_ids.sort();
        assert_eq!(ids, expected_ids, "preview {rule_id}");
    }
    assert!(fx.fake.mutations().is_empty());

    crate::loops::apply_rules_to_messages(
        &fx.state,
        &fx.account,
        fx.fake.as_ref(),
        &messages.iter().map(|m| m.id.clone()).collect::<Vec<_>>(),
    )
    .await
    .unwrap();

    for (index, message) in messages.iter().enumerate() {
        let expected = match index {
            0 | 1 => vec![routine_id.clone()],
            _ => vec![mention_id.clone()],
        };
        let mut logged: Vec<_> = fx
            .state
            .store
            .list_rule_logs(None, 100)
            .await
            .unwrap()
            .iter()
            .map(mxr_store::row_to_rule_log_json)
            .filter(|log| log["message_id"] == message.id.to_string())
            .map(|log| log["rule_id"].as_str().unwrap().to_string())
            .collect();
        logged.sort();
        assert_eq!(logged, expected, "live message {index}");
    }
}

#[tokio::test]
async fn rule_forms_reject_missing_edits_and_preserve_shell_action_boundaries() {
    let fx = Fixture::new().await;
    let command = "printf 'a,b'; printf 'c'";
    let actions = vec![
        mxr_rules::RuleAction::ShellHook {
            command: command.into(),
        },
        mxr_rules::RuleAction::Archive,
    ];
    let mut form = mxr_protocol::RuleFormData {
        account_id: Some(fx.account.clone()),
        id: Some("deleted".into()),
        name: "example".into(),
        condition: "is:unread".into(),
        action: crate::handler::rule_actions_to_string(&actions).unwrap(),
        priority: 10,
        enabled: false,
    };
    let error = crate::handler::build_rule_from_form(&fx.state, &form)
        .await
        .unwrap_err();
    assert!(error.contains("Rule not found"));
    form.id = None;
    let rule = crate::handler::build_rule_from_form(&fx.state, &form)
        .await
        .unwrap();
    assert_eq!(
        serde_json::to_value(rule.actions).unwrap(),
        serde_json::to_value(actions).unwrap()
    );
}

#[test]
fn exact_string_matches_cannot_be_weakened_by_the_editor() {
    let exact = mxr_rules::Conditions::Field(mxr_rules::FieldCondition::Subject {
        pattern: mxr_rules::StringMatch::Exact("invoice".into()),
    });
    assert!(crate::handler::conditions_to_query(&exact).is_err());
}

#[tokio::test]
async fn rule_forms_preserve_midnight_and_zero_byte_boundaries() {
    let fx = Fixture::new().await;
    let mut envelope = fx
        .message(
            &ThreadId::new(),
            "a@example.com",
            ME,
            Duration::minutes(2),
            None,
        )
        .await;
    envelope.date = "2026-01-02T00:00:00Z".parse().unwrap();
    envelope.size_bytes = 0;
    let mut message = crate::loops::RuleMessage::from_parts(envelope, None, vec![]);
    let condition = |text| crate::handler::parse_rule_condition_string(text).unwrap();
    for query in [
        "after:2026-01-02",
        "date:2026-01-02",
        "size:0",
        "size:>=0",
        "size:<=0",
    ] {
        assert!(condition(query).evaluate(&message), "{query}");
    }
    for query in ["before:2026-01-02", "date:2026-01-01", "larger:0", "size:1"] {
        assert!(!condition(query).evaluate(&message), "{query}");
    }
    message.envelope.size_bytes = 1;
    assert!(!condition("size:0").evaluate(&message));
    assert!(condition("larger:0").evaluate(&message));
}
