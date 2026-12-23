use super::desk::{request, Fixture, ME};
use crate::handler::{rule_forms, rule_treatment};
use chrono::Duration;
use mxr_core::ThreadId;
use mxr_protocol::{ModeKindData, Request, ResponseData, RuleFormData};

fn form(fx: &Fixture) -> RuleFormData {
    RuleFormData {
        id: None,
        account_id: Some(fx.account.clone()),
        name: "Reading notes".into(),
        condition: "from:editor@example.com".into(),
        action: "treatment:reading".into(),
        priority: 10,
        enabled: true,
    }
}
async fn mail(fx: &Fixture) -> mxr_core::Envelope {
    fx.message(
        &ThreadId::new(),
        "editor@example.com",
        ME,
        Duration::minutes(2),
        None,
    )
    .await
}
fn preview(data: ResponseData) -> serde_json::Value {
    match data {
        ResponseData::RuleTreatmentResult { preview } => serde_json::to_value(preview).unwrap(),
        other => panic!("Unexpected {other:?}"),
    }
}

#[tokio::test]
async fn a_sorting_rule_takes_either_mode_name_and_keeps_the_stored_one() {
    let fx = Fixture::new().await;
    for (typed, stored) in [
        ("treatment:reading", "treatment:reading"),
        ("treatment:newsletters", "treatment:reading"),
        ("treatment:updates", "treatment:updates"),
        ("treatment:Notices", "treatment:updates"),
    ] {
        let form = RuleFormData {
            action: typed.into(),
            ..form(&fx)
        };
        let rule = rule_forms::build_rule_from_form(&fx.state, &form)
            .await
            .unwrap();
        assert_eq!(rule_forms::rule_to_form_data(&rule).unwrap().action, stored);
    }
}

#[tokio::test]
async fn preview_apply_sync_and_manual_correction_use_one_classification() {
    let fx = Fixture::new().await;
    let message = mail(&fx).await;
    let mut form = form(&fx);
    let before = preview(rule_treatment::run(&fx.state, &form, None).await.unwrap());
    assert_eq!(before["result"]["matches"].as_array().unwrap().len(), 1);
    assert_eq!(before["result"]["matches"][0]["before"], "messages");
    assert_eq!(before["result"]["matches"][0]["after"], "reading");
    assert!(fx.state.store.list_rules().await.unwrap().is_empty());
    assert!(fx
        .state
        .store
        .rule_treatments(&fx.account)
        .await
        .unwrap()
        .is_empty());
    let applied = preview(
        rule_treatment::run(&fx.state, &form, before["token"].as_str())
            .await
            .unwrap(),
    );
    assert_eq!(applied["result"], before["result"]);
    form.id = applied["rule_id"].as_str().map(str::to_string);
    assert_eq!(
        fx.state.store.rule_treatments(&fx.account).await.unwrap()[&message.id].0,
        "reading"
    );
    let moved = request(
        &fx,
        Request::MoveMessage {
            message_id: message.id.clone(),
            mode: ModeKindData::Messages,
            sender: false,
            dry_run: false,
            source: None,
        },
    )
    .await;
    assert!(matches!(moved, ResponseData::MessageMoved { .. }));
    let blocked = preview(rule_treatment::run(&fx.state, &form, None).await.unwrap());
    assert_eq!(blocked["result"]["matches"][0]["after"], "messages");
    assert_eq!(blocked["result"]["matches"][0]["blocked"], true);
    let next = mail(&fx).await;
    for _ in 0..2 {
        crate::loops::apply_rules_to_messages(
            &fx.state,
            &fx.account,
            fx.fake.as_ref(),
            &[message.id.clone(), next.id.clone()],
        )
        .await
        .unwrap();
    }
    let replay = preview(rule_treatment::run(&fx.state, &form, None).await.unwrap());
    let rows = replay["result"]["matches"].as_array().unwrap();
    assert_eq!(
        rows.iter()
            .find(|r| r["message_id"] == message.id.to_string())
            .unwrap()["after"],
        "messages"
    );
    assert_eq!(
        rows.iter()
            .find(|r| r["message_id"] == next.id.to_string())
            .unwrap()["after"],
        "reading"
    );
    assert!(fx
        .state
        .store
        .list_rule_logs(None, 100)
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn changed_preview_and_reused_token_cannot_apply() {
    let fx = Fixture::new().await;
    mail(&fx).await;
    let form = form(&fx);
    let before = preview(rule_treatment::run(&fx.state, &form, None).await.unwrap());
    mail(&fx).await;
    assert!(
        rule_treatment::run(&fx.state, &form, before["token"].as_str())
            .await
            .is_err()
    );
    assert!(fx.state.store.list_rules().await.unwrap().is_empty());
    let before = preview(rule_treatment::run(&fx.state, &form, None).await.unwrap());
    rule_treatment::run(&fx.state, &form, before["token"].as_str())
        .await
        .unwrap();
    assert!(
        rule_treatment::run(&fx.state, &form, before["token"].as_str())
            .await
            .is_err()
    );
}

async fn mail_with_cc(fx: &Fixture, cc: &[&str]) -> mxr_core::Envelope {
    let mut envelope = fx
        .message(
            &ThreadId::new(),
            "sender@example.com",
            ME,
            Duration::minutes(2),
            None,
        )
        .await;
    envelope.cc = cc
        .iter()
        .map(|email| mxr_core::Address {
            name: None,
            email: (*email).to_string(),
        })
        .collect();
    fx.store_envelope(&envelope, mxr_core::MessageDirection::Inbound)
        .await;
    envelope
}

#[tokio::test]
async fn cc_sorting_rule_preview_apply_sync_and_invalid_regex_rejection() {
    let fx = Fixture::new().await;
    let matching = mail_with_cc(&fx, &["other@example.com", "digest-cc@example.com"]).await;
    let non_matching = mail_with_cc(&fx, &["other@example.com"]).await;
    let missing_cc = mail_with_cc(&fx, &[]).await;

    let form = RuleFormData {
        id: None,
        account_id: Some(fx.account.clone()),
        name: "CC Updates".into(),
        condition: "cc:digest-cc@example.com".into(),
        action: "treatment:updates".into(),
        priority: 10,
        enabled: true,
    };
    let before = preview(rule_treatment::run(&fx.state, &form, None).await.unwrap());
    let rows = before["result"]["matches"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["message_id"], matching.id.to_string());
    assert_eq!(rows[0]["after"], "updates");

    rule_treatment::run(&fx.state, &form, before["token"].as_str())
        .await
        .unwrap();
    let treatments = fx.state.store.rule_treatments(&fx.account).await.unwrap();
    assert_eq!(
        treatments.get(&matching.id).map(|t| t.0.as_str()),
        Some("updates")
    );
    assert_eq!(treatments.get(&non_matching.id), None);
    assert_eq!(treatments.get(&missing_cc.id), None);

    let synced_match = mail_with_cc(&fx, &["digest-cc@example.com"]).await;
    let synced_miss = mail_with_cc(&fx, &[]).await;
    crate::loops::apply_rules_to_messages(
        &fx.state,
        &fx.account,
        fx.fake.as_ref(),
        &[synced_match.id.clone(), synced_miss.id.clone()],
    )
    .await
    .unwrap();
    let after_sync = fx.state.store.rule_treatments(&fx.account).await.unwrap();
    assert_eq!(
        after_sync.get(&synced_match.id).map(|t| t.0.as_str()),
        Some("updates")
    );
    assert_eq!(after_sync.get(&synced_miss.id), None);

    let invalid_rule = mxr_rules::Rule {
        id: mxr_rules::RuleId::new(),
        account_id: Some(fx.account.clone()),
        name: "Bad regex".into(),
        enabled: true,
        priority: 10,
        conditions: mxr_rules::Conditions::Field(mxr_rules::FieldCondition::Cc {
            pattern: mxr_rules::StringMatch::Regex("[invalid".into()),
        }),
        actions: vec![mxr_rules::RuleAction::SetTreatment {
            treatment: mxr_rules::Treatment::Updates,
        }],
        created_at: chrono::Utc::now(),
        updated_at: chrono::Utc::now(),
    };
    assert!(rule_treatment::validate(&fx.state, &invalid_rule)
        .await
        .is_err());
}
