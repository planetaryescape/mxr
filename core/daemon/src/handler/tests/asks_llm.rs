use super::desk::{Fixture, ME};
use crate::handler::asks_llm::enrich_account;
use chrono::{DateTime, Duration, Utc};
use mxr_core::asks::{AskAnswer, AskLlmVerdict};
use mxr_core::types::{Address, EventSource, MessageBody, MessageDirection, MessageFlags};
use mxr_core::{MessageId, ThreadId};
use mxr_llm::{
    CompletionRequest, CompletionResponse, LlmCapabilities, LlmError, LlmProvider,
    UNTRUSTED_MAIL_BEGIN, UNTRUSTED_MAIL_END, UNTRUSTED_MAIL_GUARD,
};
use std::sync::{Arc, Mutex};

struct ScriptedLlm {
    responses: Mutex<Vec<(String, String)>>,
    requests: Mutex<Vec<CompletionRequest>>,
}

impl ScriptedLlm {
    fn new(rules: Vec<(&str, &str)>) -> Self {
        Self {
            responses: Mutex::new(
                rules
                    .into_iter()
                    .map(|(needle, json)| (needle.to_string(), json.to_string()))
                    .collect(),
            ),
            requests: Mutex::new(Vec::new()),
        }
    }

    fn calls(&self) -> usize {
        self.requests.lock().unwrap().len()
    }
}

#[async_trait::async_trait]
impl LlmProvider for ScriptedLlm {
    async fn complete(&self, req: CompletionRequest) -> Result<CompletionResponse, LlmError> {
        let user_text = req
            .messages
            .iter()
            .filter(|m| m.role == mxr_llm::ChatRole::User)
            .map(|m| m.content.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let units_section = user_text
            .split("AUTHORED UNITS")
            .nth(1)
            .unwrap_or(&user_text);
        let content = self
            .responses
            .lock()
            .unwrap()
            .iter()
            .find(|(needle, _)| units_section.contains(needle.as_str()))
            .map_or_else(
                || r#"{"verdict":"none","unit":null,"action":null}"#.into(),
                |(_, json)| json.clone(),
            );
        self.requests.lock().unwrap().push(req);
        Ok(CompletionResponse {
            content,
            model: "scripted".into(),
            finish_reason: Some("stop".into()),
        })
    }

    fn capabilities(&self) -> LlmCapabilities {
        LlmCapabilities {
            context_window: 8192,
            supports_streaming: false,
        }
    }

    fn model_name(&self) -> &str {
        "scripted"
    }
}

async fn insert_body(fx: &Fixture, id: &MessageId, text: &str, at: DateTime<Utc>) {
    fx.state
        .store
        .insert_body(&MessageBody {
            message_id: id.clone(),
            text_plain: Some(text.into()),
            text_html: None,
            attachments: vec![],
            fetched_at: at,
            metadata: Default::default(),
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn llm_enriches_casual_followup_into_needs_attention_and_is_idempotent() {
    let mut config = mxr_config::MxrConfig::default();
    config.llm.enabled = true;
    config.llm.allow_cloud_relationship_data = true;
    let fx = Fixture::with_config(config).await;
    let now = Utc::now();

    let thread = ThreadId::new();
    let promise = fx
        .message(&thread, ME, "dumi@notto.example", Duration::days(3), None)
        .await;
    insert_body(
        &fx,
        &promise.id,
        "Hey Dumi,\nI'll create a link they can use to explore the analytics.",
        now - Duration::days(3),
    )
    .await;

    let ack = fx
        .message(
            &thread,
            "dumi@notto.example",
            ME,
            Duration::days(2),
            promise.message_id_header.as_deref(),
        )
        .await;
    insert_body(
        &fx,
        &ack.id,
        "Perfect, thanks BK.\nKind regards\n-Dumi",
        now - Duration::days(2),
    )
    .await;

    let followup = fx
        .message(
            &thread,
            "dumi@notto.example",
            ME,
            Duration::hours(2),
            ack.message_id_header.as_deref(),
        )
        .await;
    insert_body(
        &fx,
        &followup.id,
        "Hi BK,\nReminder in this API link so we share with Lendsqr.\nKind regards\n-Dumi",
        now - Duration::hours(2),
    )
    .await;

    crate::handler::assessments::materialize_threads_at(
        &fx.state,
        &fx.account,
        std::slice::from_ref(&thread),
        || async { Ok(()) },
        now,
    )
    .await
    .unwrap();

    let before = fx
        .state
        .store
        .asks_for_messages(&fx.account, &[promise.id.clone(), followup.id.clone()])
        .await
        .unwrap();
    assert!(
        !before[&followup.id]
            .units
            .iter()
            .any(|u| u.answer == AskAnswer::AsksYouToReply),
        "deterministic rules miss casual reminder"
    );
    let reminder_unit_idx = before[&followup.id]
        .units
        .iter()
        .position(|u| {
            before[&followup.id]
                .quote(u)
                .is_some_and(|q| q.contains("Reminder in this API link"))
        })
        .unwrap();
    let promise_unit_idx = before[&promise.id]
        .units
        .iter()
        .position(|u| {
            before[&promise.id]
                .quote(u)
                .is_some_and(|q| q.contains("create a link"))
        })
        .unwrap();

    let llm = Arc::new(ScriptedLlm::new(vec![
        (
            "Reminder in this API link",
            &format!(
                r#"{{"verdict":"asks_you_to_reply","unit":{reminder_unit_idx},"action":"reply"}}"#
            ),
        ),
        (
            "Perfect, thanks BK",
            r#"{"verdict":"closing_acknowledgement","unit":null,"action":null}"#,
        ),
        (
            "create a link",
            &format!(
                r#"{{"verdict":"you_promised","unit":{promise_unit_idx},"action":"provide"}}"#
            ),
        ),
    ]));
    fx.state.llm.replace(llm.clone());

    let first = enrich_account(&fx.state, &fx.account, now).await.unwrap();
    assert_eq!(first.enriched, 3);
    assert!(!first.has_more_due);
    assert_eq!(llm.calls(), 3);

    for req in llm.requests.lock().unwrap().iter() {
        assert!(req.messages[0].content.contains(UNTRUSTED_MAIL_GUARD));
        assert!(req.messages[1].content.contains(UNTRUSTED_MAIL_BEGIN));
        assert!(req.messages[1].content.contains(UNTRUSTED_MAIL_END));
    }

    let second = enrich_account(&fx.state, &fx.account, now).await.unwrap();
    assert_eq!(second.enriched, 0);
    assert_eq!(llm.calls(), 3, "already judged rows are never re-sent");

    let after = fx
        .state
        .store
        .asks_for_messages(
            &fx.account,
            &[promise.id.clone(), ack.id.clone(), followup.id.clone()],
        )
        .await
        .unwrap();
    assert_eq!(
        after[&followup.id].llm_verdict,
        Some(AskLlmVerdict::AsksYouToReply)
    );
    assert!(after[&followup.id]
        .units
        .iter()
        .any(|u| u.answer == AskAnswer::AsksYouToReply));
    assert_eq!(
        after[&ack.id].llm_verdict,
        Some(AskLlmVerdict::ClosingAcknowledgement)
    );
    assert_eq!(
        after[&promise.id].llm_verdict,
        Some(AskLlmVerdict::YouPromised)
    );
    assert!(after[&promise.id]
        .units
        .iter()
        .any(|u| u.answer == AskAnswer::YouPromised));

    fx.state
        .store
        .set_read(&followup.id, true, EventSource::User)
        .await
        .unwrap();
    let messages = crate::handler::messages::messages_at(
        &fx.state,
        Some(&fx.account),
        Default::default(),
        50,
        now,
    )
    .await
    .unwrap();
    assert!(
        messages
            .your_turn
            .iter()
            .flat_map(|row| &row.topics)
            .any(|topic| topic.thread_id == thread),
        "LLM-judged follow-up stays in Needs attention even after reading"
    );
}

#[tokio::test]
async fn llm_rejects_wrong_direction_and_out_of_range_unit() {
    let mut config = mxr_config::MxrConfig::default();
    config.llm.enabled = true;
    config.llm.allow_cloud_relationship_data = true;
    let fx = Fixture::with_config(config).await;
    let now = Utc::now();

    let thread = ThreadId::new();
    let inbound = fx
        .message(&thread, "dumi@notto.example", ME, Duration::hours(1), None)
        .await;
    insert_body(
        &fx,
        &inbound.id,
        "Hi BK,\nQuick note on the platform.\nLet us catch up.",
        now - Duration::hours(1),
    )
    .await;
    crate::handler::assessments::materialize_threads_at(
        &fx.state,
        &fx.account,
        std::slice::from_ref(&thread),
        || async { Ok(()) },
        now,
    )
    .await
    .unwrap();

    let llm = Arc::new(ScriptedLlm::new(vec![(
        "Quick note on the platform",
        r#"{"verdict":"you_promised","unit":999,"action":"send"}"#,
    )]));
    fx.state.llm.replace(llm);

    let result = enrich_account(&fx.state, &fx.account, now).await.unwrap();
    assert_eq!(result.enriched, 1);

    let after = fx
        .state
        .store
        .asks_for_messages(&fx.account, std::slice::from_ref(&inbound.id))
        .await
        .unwrap();
    assert_eq!(
        after[&inbound.id].llm_verdict,
        Some(AskLlmVerdict::NoAction)
    );
    assert!(after[&inbound.id]
        .units
        .iter()
        .all(|u| u.answer == AskAnswer::Nothing));
}

#[tokio::test]
async fn llm_skips_cc_and_old_mail() {
    let mut config = mxr_config::MxrConfig::default();
    config.llm.enabled = true;
    config.llm.allow_cloud_relationship_data = true;
    let fx = Fixture::with_config(config).await;
    let now = Utc::now();

    let cc_thread = ThreadId::new();
    let mut cc_mail = fx
        .message(
            &cc_thread,
            "dumi@notto.example",
            "other@notto.example",
            Duration::hours(2),
            None,
        )
        .await;
    cc_mail.cc = vec![Address {
        name: None,
        email: ME.into(),
    }];
    cc_mail.flags = MessageFlags::empty();
    fx.store_envelope(&cc_mail, MessageDirection::Inbound).await;
    insert_body(
        &fx,
        &cc_mail.id,
        "Reminder on the link.",
        now - Duration::hours(2),
    )
    .await;

    let old_thread = ThreadId::new();
    let old_mail = fx
        .message(
            &old_thread,
            "dumi@notto.example",
            ME,
            Duration::days(60),
            None,
        )
        .await;
    insert_body(
        &fx,
        &old_mail.id,
        "Reminder on the old link.",
        now - Duration::days(60),
    )
    .await;

    crate::handler::assessments::materialize_threads_at(
        &fx.state,
        &fx.account,
        &[cc_thread, old_thread],
        || async { Ok(()) },
        now,
    )
    .await
    .unwrap();

    let llm = Arc::new(ScriptedLlm::new(vec![]));
    fx.state.llm.replace(llm.clone());

    let result = enrich_account(&fx.state, &fx.account, now).await.unwrap();
    assert_eq!(result.enriched, 0);
    assert_eq!(llm.calls(), 0);
}

#[tokio::test]
async fn llm_passes_cold_sender_relationship_and_upgrades_v1_cold_outreach_to_no_action() {
    let mut config = mxr_config::MxrConfig::default();
    config.llm.enabled = true;
    config.llm.allow_cloud_relationship_data = true;
    let fx = Fixture::with_config(config).await;
    let now = Utc::now();

    let thread = ThreadId::new();
    let pitch = fx
        .message(
            &thread,
            "oliver@getrecgen.example",
            ME,
            Duration::hours(3),
            None,
        )
        .await;
    insert_body(
        &fx,
        &pitch.id,
        "Hi Bhekani,\nLast note from me on this one. If a founding AI role near Manchester is of interest, worth a quick chat?",
        now - Duration::hours(3),
    )
    .await;

    crate::handler::assessments::materialize_threads_at(
        &fx.state,
        &fx.account,
        std::slice::from_ref(&thread),
        || async { Ok(()) },
        now,
    )
    .await
    .unwrap();

    let mut v1 = fx
        .state
        .store
        .asks_for_messages(&fx.account, std::slice::from_ref(&pitch.id))
        .await
        .unwrap()
        .remove(&pitch.id)
        .unwrap();
    let revision = fx
        .state
        .store
        .assessment_thread_revisions(&fx.account, std::slice::from_ref(&thread))
        .await
        .unwrap()[&thread];
    let tags = mxr_core::asks::AskTags {
        act: mxr_core::asks::Act::Request,
        actor: mxr_core::asks::Actor::Owner,
        state: mxr_core::asks::AskState::Pending,
        action: mxr_core::asks::ActionKind::Reply,
        amount: None,
        due: None,
        reference: None,
    };
    v1.units[1].votes.push(mxr_core::asks::AskVote {
        rule: "llm:asks".into(),
        tags: tags.clone(),
    });
    v1.units[1].tags = Some(tags);
    v1.units[1].answer = AskAnswer::AsksYouToReply;
    v1.llm_verdict = Some(AskLlmVerdict::AsksYouToReply);
    assert!(fx
        .state
        .store
        .save_asks_llm_enrichment(&fx.account, &thread, revision, &v1.input_fingerprint, &v1)
        .await
        .unwrap());

    let llm = Arc::new(ScriptedLlm::new(vec![(
        "founding AI role",
        r#"{"verdict":"none","unit":null,"action":null}"#,
    )]));
    fx.state.llm.replace(llm.clone());

    let upgraded = enrich_account(&fx.state, &fx.account, now).await.unwrap();
    assert_eq!(upgraded.enriched, 1);
    assert_eq!(llm.calls(), 1);
    let prompt = llm.requests.lock().unwrap()[0].messages[1].content.clone();
    assert!(
        prompt.contains("cold sender (owner has NEVER written to this sender"),
        "cold sender relationship context must be passed to the model"
    );

    let after = fx
        .state
        .store
        .asks_for_messages(&fx.account, std::slice::from_ref(&pitch.id))
        .await
        .unwrap();
    assert_eq!(after[&pitch.id].llm_verdict, Some(AskLlmVerdict::NoAction));
    assert!(
        after[&pitch.id]
            .units
            .iter()
            .all(|u| u.answer == AskAnswer::Nothing),
        "prior v1 llm:asks vote must be cleared when downgraded to no_action"
    );

    let second = enrich_account(&fx.state, &fx.account, now).await.unwrap();
    assert_eq!(second.enriched, 0);
    assert_eq!(llm.calls(), 1);

    let messages = crate::handler::messages::messages_at(
        &fx.state,
        Some(&fx.account),
        Default::default(),
        50,
        now,
    )
    .await
    .unwrap();
    assert!(
        !messages
            .your_turn
            .iter()
            .flat_map(|row| &row.topics)
            .any(|topic| topic.thread_id == thread),
        "cold outreach downgraded to no_action must leave Needs attention"
    );
}

#[tokio::test]
async fn llm_upgrades_v2_cold_outreach_asks_you_and_withdraws_its_todo() {
    let mut config = mxr_config::MxrConfig::default();
    config.llm.enabled = true;
    config.llm.allow_cloud_relationship_data = true;
    let fx = Fixture::with_config(config).await;
    let now = Utc::now();

    let thread = ThreadId::new();
    let pitch = fx
        .message(
            &thread,
            "oliver@getrecgen.example",
            ME,
            Duration::hours(2),
            None,
        )
        .await;
    insert_body(
        &fx,
        &pitch.id,
        "Hi Bhekani,\nSend anyone strong straight over if you know someone for this founding role.",
        now - Duration::hours(2),
    )
    .await;

    crate::handler::assessments::materialize_threads_at(
        &fx.state,
        &fx.account,
        std::slice::from_ref(&thread),
        || async { Ok(()) },
        now,
    )
    .await
    .unwrap();

    let mut v2 = fx
        .state
        .store
        .asks_for_messages(&fx.account, std::slice::from_ref(&pitch.id))
        .await
        .unwrap()
        .remove(&pitch.id)
        .unwrap();
    let revision = fx
        .state
        .store
        .assessment_thread_revisions(&fx.account, std::slice::from_ref(&thread))
        .await
        .unwrap()[&thread];
    let unit_idx = v2
        .units
        .iter()
        .position(|u| {
            v2.quote(u)
                .is_some_and(|q| q.contains("Send anyone strong"))
        })
        .unwrap();
    let tags = mxr_core::asks::AskTags {
        act: mxr_core::asks::Act::Request,
        actor: mxr_core::asks::Actor::Owner,
        state: mxr_core::asks::AskState::Pending,
        action: mxr_core::asks::ActionKind::Send,
        amount: None,
        due: None,
        reference: None,
    };
    v2.units[unit_idx].votes.push(mxr_core::asks::AskVote {
        rule: "llm:asks:v2".into(),
        tags: tags.clone(),
    });
    v2.units[unit_idx].tags = Some(tags);
    v2.units[unit_idx].answer = AskAnswer::AsksYou;
    v2.llm_verdict = Some(AskLlmVerdict::AsksYou);
    assert!(fx
        .state
        .store
        .save_asks_llm_enrichment(&fx.account, &thread, revision, &v2.input_fingerprint, &v2)
        .await
        .unwrap());
    crate::handler::assessments::replay_stored_projections(&fx.state, &fx.account, now)
        .await
        .unwrap();
    let open_before = fx
        .state
        .store
        .list_todos_in_state(Some(&fx.account), mxr_store::TodoState::Open, 50)
        .await
        .unwrap();
    assert!(
        open_before
            .iter()
            .any(|todo| todo.source_message_id.as_ref() == Some(&pitch.id)),
        "v2 asks_you created an automatic todo"
    );

    let llm = Arc::new(ScriptedLlm::new(vec![(
        "Send anyone strong",
        r#"{"verdict":"none","unit":null,"action":null}"#,
    )]));
    fx.state.llm.replace(llm.clone());

    let upgraded = enrich_account(&fx.state, &fx.account, now).await.unwrap();
    assert_eq!(upgraded.enriched, 1);
    assert_eq!(llm.calls(), 1);
    crate::handler::assessments::replay_stored_projections(&fx.state, &fx.account, now)
        .await
        .unwrap();

    let after = fx
        .state
        .store
        .asks_for_messages(&fx.account, std::slice::from_ref(&pitch.id))
        .await
        .unwrap();
    assert_eq!(after[&pitch.id].llm_verdict, Some(AskLlmVerdict::NoAction));
    assert!(after[&pitch.id]
        .units
        .iter()
        .all(|u| u.answer == AskAnswer::Nothing));
    let open_after = fx
        .state
        .store
        .list_todos_in_state(Some(&fx.account), mxr_store::TodoState::Open, 50)
        .await
        .unwrap();
    assert!(
        !open_after
            .iter()
            .any(|todo| todo.source_message_id.as_ref() == Some(&pitch.id)),
        "downgrading cold outreach asks_you to no_action must withdraw its automatic todo"
    );
}

#[tokio::test]
async fn overlapping_enrichment_for_same_account_skips_without_duplicate_llm_call() {
    let mut config = mxr_config::MxrConfig::default();
    config.llm.enabled = true;
    config.llm.allow_cloud_relationship_data = true;
    let fx = Fixture::with_config(config).await;
    let now = Utc::now();
    let thread = ThreadId::new();
    let msg = fx
        .message(&thread, "peer@example.com", ME, Duration::hours(1), None)
        .await;
    insert_body(
        &fx,
        &msg.id,
        "Reminder in this API link so we share with Lendsqr.",
        now - Duration::hours(1),
    )
    .await;
    crate::handler::assessments::materialize_threads_at(
        &fx.state,
        &fx.account,
        std::slice::from_ref(&thread),
        || async { Ok(()) },
        now,
    )
    .await
    .unwrap();

    let llm = Arc::new(ScriptedLlm::new(vec![(
        "Reminder in this API link",
        r#"{"verdict":"asks_you_to_reply","unit":0,"action":"reply"}"#,
    )]));
    fx.state.llm.replace(llm.clone());

    fx.state.asks_llm_active.lock().insert(fx.account.clone());
    let skipped = enrich_account(&fx.state, &fx.account, now).await.unwrap();
    assert_eq!(
        skipped,
        crate::handler::asks_llm::EnrichOutcome {
            enriched: 0,
            has_more_due: true,
        }
    );
    assert_eq!(llm.calls(), 0);

    fx.state.asks_llm_active.lock().remove(&fx.account);
    let completed = enrich_account(&fx.state, &fx.account, now).await.unwrap();
    assert_eq!(completed.enriched, 1);
    assert_eq!(llm.calls(), 1);
    assert!(!fx.state.asks_llm_active.lock().contains(&fx.account));
}

#[tokio::test]
async fn llm_v4_upgrades_known_contact_v3_closing_invitation_and_withdraws_its_todo() {
    let mut config = mxr_config::MxrConfig::default();
    config.llm.enabled = true;
    config.llm.allow_cloud_relationship_data = true;
    let fx = Fixture::with_config(config).await;
    let now = Utc::now();

    let thread = ThreadId::new();
    let outbound = fx
        .message(
            &thread,
            ME,
            "oliver@getrecgen.example",
            Duration::hours(4),
            None,
        )
        .await;
    insert_body(
        &fx,
        &outbound.id,
        "Hey Oliver,\nThe role is not a good match for me right now but I'll send a message out to my network.\n-BK",
        now - Duration::hours(4),
    )
    .await;
    let reply = fx
        .message(
            &thread,
            "oliver@getrecgen.example",
            ME,
            Duration::hours(2),
            outbound.message_id_header.as_deref(),
        )
        .await;
    insert_body(
        &fx,
        &reply.id,
        "Hey Bhekani,\r\n\r\nNo problem at all, hope you had a great break. Really appreciate you\r\ngetting back to me and offering to pass it on to your network, feel free to\r\nsend anyone strong straight over.\r\n\r\nWishing you a great Christmas period.",
        now - Duration::hours(2),
    )
    .await;

    crate::handler::assessments::materialize_threads_at(
        &fx.state,
        &fx.account,
        std::slice::from_ref(&thread),
        || async { Ok(()) },
        now,
    )
    .await
    .unwrap();

    let mut v3 = fx
        .state
        .store
        .asks_for_messages(&fx.account, std::slice::from_ref(&reply.id))
        .await
        .unwrap()
        .remove(&reply.id)
        .unwrap();
    let revision = fx
        .state
        .store
        .assessment_thread_revisions(&fx.account, std::slice::from_ref(&thread))
        .await
        .unwrap()[&thread];
    let unit_idx = v3
        .units
        .iter()
        .position(|u| {
            v3.quote(u)
                .is_some_and(|q| q.contains("send anyone strong straight over"))
        })
        .unwrap();
    let tags = mxr_core::asks::AskTags {
        act: mxr_core::asks::Act::Request,
        actor: mxr_core::asks::Actor::Owner,
        state: mxr_core::asks::AskState::Pending,
        action: mxr_core::asks::ActionKind::Send,
        amount: None,
        due: None,
        reference: None,
    };
    v3.units[unit_idx].votes.push(mxr_core::asks::AskVote {
        rule: "llm:asks:v3".into(),
        tags: tags.clone(),
    });
    v3.units[unit_idx].tags = Some(tags);
    v3.units[unit_idx].answer = AskAnswer::AsksYou;
    v3.llm_verdict = Some(AskLlmVerdict::AsksYou);
    assert!(fx
        .state
        .store
        .save_asks_llm_enrichment(&fx.account, &thread, revision, &v3.input_fingerprint, &v3)
        .await
        .unwrap());
    crate::handler::assessments::replay_stored_projections(&fx.state, &fx.account, now)
        .await
        .unwrap();
    let open_before = fx
        .state
        .store
        .list_todos_in_state(Some(&fx.account), mxr_store::TodoState::Open, 50)
        .await
        .unwrap();
    assert!(
        open_before
            .iter()
            .any(|todo| todo.source_message_id.as_ref() == Some(&reply.id)),
        "v3 asks_you created an automatic todo"
    );

    let llm = Arc::new(ScriptedLlm::new(vec![(
        "feel free to send anyone strong straight over",
        r#"{"verdict":"closing_acknowledgement","unit":null,"action":null}"#,
    )]));
    fx.state.llm.replace(llm.clone());

    let upgraded = enrich_account(&fx.state, &fx.account, now).await.unwrap();
    assert_eq!(upgraded.enriched, 1);
    assert_eq!(llm.calls(), 1);
    let sent_prompt = llm.requests.lock().unwrap()[0]
        .messages
        .iter()
        .find(|m| m.role == mxr_llm::ChatRole::User)
        .unwrap()
        .content
        .clone();
    assert!(
        sent_prompt.contains("AUTHORED MESSAGE (full context):"),
        "prompt must include full unwrapped authored message context: {sent_prompt}"
    );
    assert!(
        sent_prompt.contains("offering to pass it on to your network, feel free to send anyone strong straight over."),
        "prompt must unwrap hard line breaks inside the sentence: {sent_prompt}"
    );

    crate::handler::assessments::replay_stored_projections(&fx.state, &fx.account, now)
        .await
        .unwrap();
    let after = fx
        .state
        .store
        .asks_for_messages(&fx.account, std::slice::from_ref(&reply.id))
        .await
        .unwrap();
    assert_eq!(
        after[&reply.id].llm_verdict,
        Some(AskLlmVerdict::ClosingAcknowledgement)
    );
    assert!(after[&reply.id]
        .units
        .iter()
        .all(|u| u.answer == AskAnswer::Nothing));
    let open_after = fx
        .state
        .store
        .list_todos_in_state(Some(&fx.account), mxr_store::TodoState::Open, 50)
        .await
        .unwrap();
    assert!(
        !open_after
            .iter()
            .any(|todo| todo.source_message_id.as_ref() == Some(&reply.id)),
        "downgrading known-contact closing invitation to closing_acknowledgement must withdraw its automatic todo"
    );
}

#[test]
fn detects_fine_tuned_mxr_asks_verbalizer_models() {
    use crate::handler::asks_llm::is_asks_verbalizer_model;

    assert!(is_asks_verbalizer_model("mxr-asks"));
    assert!(is_asks_verbalizer_model("mxr-asks:latest"));
    assert!(is_asks_verbalizer_model("mxr-asks-qwen2.5-3b"));
    assert!(is_asks_verbalizer_model("local/mxr-asks_q4"));
    assert!(!is_asks_verbalizer_model("qwen2.5:3b-instruct"));
    assert!(!is_asks_verbalizer_model("gpt-4o-mini"));
    assert!(!is_asks_verbalizer_model("claude-sonnet-4"));
}

#[test]
fn classifies_sender_archetypes_without_exposing_raw_domains() {
    use crate::handler::asks_llm::classify_sender_archetype;

    assert_eq!(
        classify_sender_archetype("no-reply@example.com", Some("Service")),
        "automated_noreply"
    );
    assert_eq!(
        classify_sender_archetype("billing@utility.example", Some("Accounts")),
        "billing_or_finance"
    );
    assert_eq!(
        classify_sender_archetype("alice@gmail.com", Some("Alice Smith")),
        "personal_freemail"
    );
    assert_eq!(
        classify_sender_archetype("sam@company.example", Some("Sam Taylor")),
        "named_person_org"
    );
}

#[test]
fn verbalizer_decoder_applies_direction_mask_thresholds_and_text_fallback() {
    use crate::handler::asks_llm::{decode_verbalizer_completion, VERBALIZER_CALIBRATION};
    use mxr_core::asks::RecipientRole;
    use mxr_llm::{LogprobCompletion, TokenLogprob};

    let inbound_action = LogprobCompletion {
        response: CompletionResponse {
            content: " action".into(),
            model: "mxr-asks-qwen2.5-3b".into(),
            finish_reason: Some("length".into()),
        },
        top_logprobs: vec![
            TokenLogprob {
                token: " asked".into(),
                logprob: -0.01,
            },
            TokenLogprob {
                token: " action".into(),
                logprob: -0.20,
            },
            TokenLogprob {
                token: " none".into(),
                logprob: -1.80,
            },
        ],
    };
    assert_eq!(
        decode_verbalizer_completion(
            &inbound_action,
            false,
            RecipientRole::AloneTo,
            &VERBALIZER_CALIBRATION,
        ),
        Some(AskLlmVerdict::AsksYou)
    );

    let outbound_self = LogprobCompletion {
        response: CompletionResponse {
            content: " asked".into(),
            model: "mxr-asks-qwen2.5-3b".into(),
            finish_reason: Some("length".into()),
        },
        top_logprobs: vec![TokenLogprob {
            token: " asked".into(),
            logprob: -0.05,
        }],
    };
    assert_eq!(
        decode_verbalizer_completion(
            &outbound_self,
            true,
            RecipientRole::AloneTo,
            &VERBALIZER_CALIBRATION,
        ),
        Some(AskLlmVerdict::NoAction)
    );
    assert_eq!(
        decode_verbalizer_completion(
            &outbound_self,
            true,
            RecipientRole::Unknown,
            &VERBALIZER_CALIBRATION,
        ),
        Some(AskLlmVerdict::YouAskedThem)
    );

    let text_fallback = LogprobCompletion {
        response: CompletionResponse {
            content: " waiting".into(),
            model: "mxr-asks-qwen2.5-3b".into(),
            finish_reason: Some("stop".into()),
        },
        top_logprobs: Vec::new(),
    };
    assert_eq!(
        decode_verbalizer_completion(
            &text_fallback,
            false,
            RecipientRole::AloneTo,
            &VERBALIZER_CALIBRATION,
        ),
        Some(AskLlmVerdict::TheyPromisedYou)
    );

    let outbound_self_text = LogprobCompletion {
        response: CompletionResponse {
            content: " asked".into(),
            model: "mxr-asks-qwen2.5-3b".into(),
            finish_reason: Some("stop".into()),
        },
        top_logprobs: Vec::new(),
    };
    assert_eq!(
        decode_verbalizer_completion(
            &outbound_self_text,
            true,
            RecipientRole::AloneTo,
            &VERBALIZER_CALIBRATION,
        ),
        Some(AskLlmVerdict::NoAction)
    );
    assert_eq!(
        decode_verbalizer_completion(
            &outbound_self_text,
            false,
            RecipientRole::AloneTo,
            &VERBALIZER_CALIBRATION,
        ),
        Some(AskLlmVerdict::NoAction)
    );
}

struct ScriptedVerbalizerLlm {
    prompts: Mutex<Vec<String>>,
    top_logprobs: Vec<mxr_llm::TokenLogprob>,
    content: String,
}

#[async_trait::async_trait]
impl LlmProvider for ScriptedVerbalizerLlm {
    async fn complete(&self, _req: CompletionRequest) -> Result<CompletionResponse, LlmError> {
        Ok(CompletionResponse {
            content: self.content.clone(),
            model: "mxr-asks-qwen2.5-3b".into(),
            finish_reason: Some("length".into()),
        })
    }

    async fn complete_with_logprobs_as(
        &self,
        req: CompletionRequest,
        options: mxr_llm::LogprobOptions,
        _kind: mxr_llm::CallKind,
    ) -> Result<mxr_llm::LogprobCompletion, LlmError> {
        assert!(options.post_sampling_probs);
        assert_eq!(options.logit_bias.len(), 7);
        let user_prompt = req
            .messages
            .iter()
            .filter(|m| m.role == mxr_llm::ChatRole::User)
            .map(|m| m.content.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        self.prompts.lock().expect("lock prompts").push(user_prompt);
        Ok(mxr_llm::LogprobCompletion {
            response: CompletionResponse {
                content: self.content.clone(),
                model: "mxr-asks-qwen2.5-3b".into(),
                finish_reason: Some("length".into()),
            },
            top_logprobs: self.top_logprobs.clone(),
        })
    }

    fn capabilities(&self) -> LlmCapabilities {
        LlmCapabilities {
            context_window: 8192,
            supports_streaming: false,
        }
    }

    fn model_name(&self) -> &str {
        "mxr-asks-qwen2.5-3b"
    }
}

#[tokio::test]
async fn fine_tuned_verbalizer_model_enriches_asks_with_calibrated_logprobs() {
    let mut config = mxr_config::MxrConfig::default();
    config.llm.enabled = true;
    config.llm.allow_cloud_relationship_data = true;
    let fx = Fixture::with_config(config).await;
    let now = Utc::now();

    let thread = ThreadId::new();
    let msg = fx
        .message(&thread, "alex@partner.example", ME, Duration::days(1), None)
        .await;
    insert_body(
        &fx,
        &msg.id,
        "Hi BK,\nReminder on the signed invoice before Friday.",
        now - Duration::days(1),
    )
    .await;
    crate::handler::assessments::materialize_threads_at(
        &fx.state,
        &fx.account,
        std::slice::from_ref(&thread),
        || async { Ok(()) },
        now,
    )
    .await
    .expect("materialize thread");

    let llm = Arc::new(ScriptedVerbalizerLlm {
        prompts: Mutex::new(Vec::new()),
        content: " action".into(),
        top_logprobs: vec![
            mxr_llm::TokenLogprob {
                token: " action".into(),
                logprob: -0.10,
            },
            mxr_llm::TokenLogprob {
                token: " none".into(),
                logprob: -2.40,
            },
        ],
    });
    fx.state.llm.replace(llm.clone());

    let outcome = enrich_account(&fx.state, &fx.account, now)
        .await
        .expect("enrich account");
    assert_eq!(outcome.enriched, 1);

    {
        let prompts = llm.prompts.lock().expect("read prompts");
        assert_eq!(prompts.len(), 1);
        assert!(prompts[0].contains("Direction: inbound | Role:"));
        assert!(prompts[0].ends_with("Label:"));
    }

    let stored = fx
        .state
        .store
        .asks_for_messages(&fx.account, std::slice::from_ref(&msg.id))
        .await
        .expect("load asks");
    assert_eq!(stored[&msg.id].llm_verdict, Some(AskLlmVerdict::AsksYou));
}
