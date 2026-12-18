use super::desk::{request, Fixture, ME};
use chrono::Duration;
use mxr_core::id::{LabelId, ThreadId};
use mxr_core::types::{Envelope, Label, LabelKind};
use mxr_protocol::{Request, ResponseData};
use mxr_provider_fake::RecordedMutation;
use mxr_rules::RuleAction;

async fn save_form(fx: &Fixture, name: &str, condition: &str, action: &str) -> String {
    match request(
        fx,
        Request::UpsertRuleForm {
            account_id: Some(fx.account.clone()),
            existing_rule: None,
            name: name.into(),
            condition: condition.into(),
            action: action.into(),
            priority: 10,
            enabled: true,
        },
    )
    .await
    {
        ResponseData::RuleData { rule } => rule["id"].as_str().unwrap().to_string(),
        other => panic!("unexpected {other:?}"),
    }
}

async fn add_label(
    fx: &Fixture,
    name: &str,
    provider_id: &str,
    role: Option<mxr_core::Role>,
) -> LabelId {
    let id = LabelId::from_scoped_provider_id(&fx.account, "fake", provider_id);
    fx.state
        .store
        .upsert_label(&Label {
            id: id.clone(),
            account_id: fx.account.clone(),
            name: name.into(),
            kind: if role.is_some() {
                LabelKind::System
            } else {
                LabelKind::User
            },
            color: None,
            provider_id: provider_id.into(),
            unread_count: 0,
            total_count: 0,
            role,
        })
        .await
        .unwrap();
    id
}

async fn labels_of(fx: &Fixture, message: &Envelope) -> Vec<LabelId> {
    fx.state
        .store
        .get_message_label_ids(&message.id)
        .await
        .unwrap()
}

fn label_change(fx: &Fixture, message: &Envelope) -> Option<(Vec<String>, Vec<String>)> {
    fx.fake
        .mutations()
        .into_iter()
        .find_map(|mutation| match mutation {
            RecordedMutation::LabelsModified {
                provider_id,
                added,
                removed,
            } if provider_id == message.provider_id => Some((added, removed)),
            _ => None,
        })
}

#[tokio::test]
async fn spam_and_move_actions_save_and_read_back() {
    let fx = Fixture::new().await;
    let id = save_form(&fx, "Junk", "from:junk@example.com", "spam, Move: Receipts").await;

    let form = match request(&fx, Request::GetRuleForm { rule: id.clone() }).await {
        ResponseData::RuleFormData { form } => form,
        other => panic!("unexpected {other:?}"),
    };
    assert_eq!(form.action, "spam,move:Receipts");

    let stored = fx
        .state
        .store
        .get_rule_by_id_or_name(&id)
        .await
        .unwrap()
        .unwrap();
    let rule: mxr_rules::Rule =
        serde_json::from_value(mxr_store::row_to_rule_json(&stored)).unwrap();
    assert!(matches!(rule.actions[0], RuleAction::Spam));
    assert!(matches!(
        rule.actions[1],
        RuleAction::Move { ref label } if label == "Receipts"
    ));
    assert_eq!(
        mxr_store::row_to_rule_json(&stored)["actions"],
        serde_json::json!([{"type":"spam"},{"type":"move","label":"Receipts"}])
    );
}

#[tokio::test]
async fn a_move_action_needs_a_label() {
    let fx = Fixture::new().await;
    let msg = mxr_protocol::IpcMessage {
        expected_workspace: None,
        id: 3,
        source: ::mxr_protocol::ClientKind::default(),
        payload: mxr_protocol::IpcPayload::Request(Request::UpsertRuleForm {
            account_id: Some(fx.account.clone()),
            existing_rule: None,
            name: "Empty move".into(),
            condition: "from:a@example.com".into(),
            action: "move: ".into(),
            priority: 10,
            enabled: true,
        }),
    };
    match crate::handler::handle_request(&fx.state, &msg)
        .await
        .payload
    {
        mxr_protocol::IpcPayload::Response(mxr_protocol::Response::Error { message, .. }) => {
            assert!(
                message.contains("move action requires a label"),
                "{message}"
            );
        }
        other => panic!("expected an error, got {other:?}"),
    }
}

#[tokio::test]
async fn spam_and_move_rules_change_the_provider_and_the_local_labels() {
    let fx = Fixture::new().await;
    let spam = add_label(&fx, "Spam", "SPAM", Some(mxr_core::Role::Spam)).await;
    let receipts = add_label(&fx, "Receipts", "Label_7", None).await;
    let mut messages = Vec::new();
    for sender in [
        "junk@example.com",
        "billing@example.com",
        "digest@example.com",
        "lost@example.com",
    ] {
        messages.push(
            fx.message(&ThreadId::new(), sender, ME, Duration::minutes(5), None)
                .await,
        );
    }
    let spam_rule = save_form(&fx, "Junk", "from:junk@example.com", "spam").await;
    let move_rule = save_form(&fx, "Receipts", "from:billing@example.com", "move:Receipts").await;
    let archive_rule = save_form(&fx, "Digest", "from:digest@example.com", "move:Archive").await;
    let missing_rule = save_form(&fx, "Lost", "from:lost@example.com", "move:Nowhere").await;
    let idle_rule = save_form(&fx, "Idle", "from:nobody@example.com", "spam").await;

    crate::loops::apply_rules_to_messages(
        &fx.state,
        &fx.account,
        fx.fake.as_ref(),
        &messages.iter().map(|m| m.id.clone()).collect::<Vec<_>>(),
    )
    .await
    .unwrap();

    assert_eq!(
        label_change(&fx, &messages[0]),
        Some((vec!["SPAM".to_string()], vec!["INBOX".to_string()]))
    );
    assert_eq!(labels_of(&fx, &messages[0]).await, vec![spam]);

    assert_eq!(
        label_change(&fx, &messages[1]),
        Some((vec!["Label_7".to_string()], vec!["INBOX".to_string()]))
    );
    assert_eq!(labels_of(&fx, &messages[1]).await, vec![receipts]);

    assert_eq!(
        label_change(&fx, &messages[2]),
        Some((Vec::new(), vec!["INBOX".to_string()]))
    );
    assert!(labels_of(&fx, &messages[2]).await.is_empty());

    assert_eq!(label_change(&fx, &messages[3]), None);
    assert_eq!(labels_of(&fx, &messages[3]).await, vec![fx.inbox.clone()]);
    let logs: Vec<_> = fx
        .state
        .store
        .list_rule_logs(Some(&missing_rule), 10)
        .await
        .unwrap()
        .iter()
        .map(mxr_store::row_to_rule_log_json)
        .collect();
    assert_eq!(logs.len(), 1);
    assert_eq!(logs[0]["success"], false);
    assert_eq!(logs[0]["error"], "Label not found: Nowhere");

    let listed = match request(&fx, Request::ListRules).await {
        ResponseData::Rules { rules } => rules,
        other => panic!("unexpected {other:?}"),
    };
    let row = |id: &str| {
        listed
            .iter()
            .find(|rule| rule["id"] == id)
            .unwrap_or_else(|| panic!("rule {id} not listed"))
            .clone()
    };
    for id in [&spam_rule, &move_rule, &archive_rule] {
        let rule = row(id);
        assert_eq!(rule["fire_count"], 1, "{id}");
        let fired =
            chrono::DateTime::parse_from_rfc3339(rule["last_fired_at"].as_str().unwrap()).unwrap();
        assert!(chrono::Utc::now() - fired.with_timezone(&chrono::Utc) < Duration::minutes(1));
    }
    for id in [&missing_rule, &idle_rule] {
        let rule = row(id);
        assert_eq!(rule["fire_count"], 0, "{id}");
        assert!(rule["last_fired_at"].is_null(), "{id}");
    }
}

#[tokio::test]
async fn moving_to_the_inbox_keeps_the_inbox_label() {
    let fx = Fixture::new().await;
    let message = fx
        .message(
            &ThreadId::new(),
            "back@example.com",
            ME,
            Duration::minutes(5),
            None,
        )
        .await;
    save_form(&fx, "Back", "from:back@example.com", "move:Inbox").await;

    crate::loops::apply_rules_to_messages(
        &fx.state,
        &fx.account,
        fx.fake.as_ref(),
        std::slice::from_ref(&message.id),
    )
    .await
    .unwrap();

    assert_eq!(
        label_change(&fx, &message),
        Some((vec!["INBOX".to_string()], Vec::new()))
    );
    assert_eq!(labels_of(&fx, &message).await, vec![fx.inbox.clone()]);
}

#[tokio::test]
async fn an_archive_rule_removes_the_inbox_label_locally_and_at_the_provider() {
    let fx = Fixture::new().await;
    let keep = add_label(&fx, "Receipts", "Label_7", None).await;
    let message = fx
        .message(
            &ThreadId::new(),
            "news@example.com",
            ME,
            Duration::minutes(5),
            None,
        )
        .await;
    fx.state
        .store
        .add_message_label(&message.id, &keep, mxr_core::EventSource::RuleEngine)
        .await
        .unwrap();
    save_form(&fx, "News", "from:news@example.com", "archive").await;

    crate::loops::apply_rules_to_messages(
        &fx.state,
        &fx.account,
        fx.fake.as_ref(),
        std::slice::from_ref(&message.id),
    )
    .await
    .unwrap();

    assert_eq!(
        label_change(&fx, &message),
        Some((Vec::new(), vec!["INBOX".to_string()]))
    );
    assert_eq!(labels_of(&fx, &message).await, vec![keep]);
}
