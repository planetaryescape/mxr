use super::*;
use chrono::Duration;
use mxr_core::id::{LabelId, MessageId, ThreadId};
use mxr_core::types::{
    Address, Envelope, EventSource, Label, LabelKind, MessageDirection, MessageFlags, Snoozed,
};

pub(super) const ME: &str = "user@example.com";

pub(super) struct Fixture {
    pub(super) state: Arc<AppState>,
    pub(super) fake: Arc<mxr_provider_fake::FakeProvider>,
    pub(super) account: mxr_core::AccountId,
    pub(super) inbox: LabelId,
    now: chrono::DateTime<chrono::Utc>,
}

impl Fixture {
    pub(super) fn with_persistent_state(state: Arc<AppState>) -> Self {
        let account = state.default_account_id();
        let inbox = LabelId::from_scoped_provider_id(&account, "fake", "INBOX");
        let fake = Arc::new(mxr_provider_fake::FakeProvider::new(account.clone()));
        Self {
            state,
            fake,
            account,
            inbox,
            now: chrono::Utc::now(),
        }
    }

    pub(super) async fn new() -> Self {
        Self::with_config(mxr_config::MxrConfig::default()).await
    }

    pub(super) async fn with_config(config: mxr_config::MxrConfig) -> Self {
        let now = chrono::Utc::now();
        let (state, fake) = AppState::in_memory_with_fake_config(config).await.unwrap();
        let state = Arc::new(state);
        let account = state.default_account_id();
        let inbox = LabelId::from_scoped_provider_id(&account, "fake", "INBOX");
        state
            .store
            .upsert_label(&Label {
                id: inbox.clone(),
                account_id: account.clone(),
                name: "Inbox".into(),
                kind: LabelKind::System,
                color: None,
                provider_id: "INBOX".into(),
                unread_count: 0,
                total_count: 0,
                role: Some(mxr_core::Role::Inbox),
            })
            .await
            .unwrap();
        Self {
            state,
            fake,
            account,
            inbox,
            now,
        }
    }

    pub(super) async fn message(
        &self,
        thread: &ThreadId,
        from: &str,
        to: &str,
        age: Duration,
        in_reply_to: Option<&str>,
    ) -> Envelope {
        let outbound = from == ME;
        let id = MessageId::new();
        let envelope = Envelope {
            id: id.clone(),
            account_id: self.account.clone(),
            provider_id: format!("desk-{id}"),
            thread_id: thread.clone(),
            message_id_header: Some(format!("<{id}@example.com>")),
            in_reply_to: in_reply_to.map(str::to_string),
            references: vec![],
            from: Address {
                name: None,
                email: from.into(),
            },
            to: vec![Address {
                name: None,
                email: to.into(),
            }],
            cc: vec![],
            bcc: vec![],
            subject: "Re: Launch plan".into(),
            date: self.now - age,
            flags: if outbound {
                MessageFlags::READ | MessageFlags::SENT
            } else {
                MessageFlags::empty()
            },
            snippet: String::new(),
            has_attachments: false,
            size_bytes: 10,
            unsubscribe: UnsubscribeMethod::None,
            link_count: 0,
            body_word_count: 0,
            label_provider_ids: vec![],
            keywords: std::collections::BTreeSet::new(),
        };
        let direction = if outbound {
            MessageDirection::Outbound
        } else {
            MessageDirection::Inbound
        };
        self.store_envelope(&envelope, direction).await;
        if !outbound {
            self.state
                .store
                .insert_body(&mxr_core::MessageBody {
                    message_id: envelope.id.clone(),
                    text_plain: Some("Could you review the launch plan?".into()),
                    text_html: None,
                    attachments: vec![],
                    fetched_at: self.now,
                    metadata: Default::default(),
                })
                .await
                .unwrap();
        }
        envelope
    }

    pub(super) async fn store_envelope(&self, envelope: &Envelope, direction: MessageDirection) {
        let store = &self.state.store;
        store
            .upsert_envelope_with_direction(envelope, direction)
            .await
            .unwrap();
        if direction == MessageDirection::Inbound {
            store
                .set_message_labels(
                    &envelope.id,
                    std::slice::from_ref(&self.inbox),
                    EventSource::User,
                )
                .await
                .unwrap();
        }
        store.try_create_reply_pair(envelope).await.unwrap();
    }

    pub(super) async fn attention_message(
        &self,
        thread: &ThreadId,
        from: &str,
        to: &str,
        age: Duration,
        in_reply_to: Option<&str>,
    ) -> Envelope {
        let envelope = self.message(thread, from, to, age, in_reply_to).await;
        self.state
            .store
            .insert_body(&mxr_core::MessageBody {
                message_id: envelope.id.clone(),
                text_plain: Some("Could you reply with your availability?".into()),
                text_html: None,
                attachments: vec![],
                fetched_at: self.now,
                metadata: Default::default(),
            })
            .await
            .unwrap();
        envelope
    }

    pub(super) async fn promise(
        &self,
        thread: &ThreadId,
        evidence: &MessageId,
        due_in: Duration,
    ) -> String {
        let ResponseData::RecordedPromise {
            commitment,
            dry_run,
        } = request(
            self,
            Request::RecordPromise {
                message_id: evidence.clone(),
                what: "send the security review notes".into(),
                due_at: chrono::Utc::now() + due_in,
                dry_run: false,
            },
        )
        .await
        else {
            panic!("recorded promise")
        };
        assert!(!dry_run);
        assert_eq!(&commitment.thread_id, thread);
        commitment.id
    }

    pub(super) async fn desk(&self, lane_limit: u32) -> ResponseData {
        let msg = IpcMessage {
            expected_workspace: None,
            id: 1,
            source: ::mxr_protocol::ClientKind::default(),
            payload: IpcPayload::Request(Request::GetDesk {
                account_id: None,
                lane_limit,
            }),
        };
        match handle_request(&self.state, &msg).await.payload {
            IpcPayload::Response(Response::Ok { data }) => data,
            other => panic!("expected desk, got {other:?}"),
        }
    }
}

pub(super) fn thread_ids(lane: &DeskLaneData) -> Vec<ThreadId> {
    lane.rows.iter().map(|row| row.thread_id.clone()).collect()
}

#[tokio::test]
async fn get_desk_assigns_lanes_dedupes_and_explains_pace() {
    let fx = Fixture::new().await;

    for days in [40, 45] {
        let old = ThreadId::new();
        let asked = fx
            .attention_message(&old, "maya@example.com", ME, Duration::days(days), None)
            .await;
        fx.attention_message(
            &old,
            ME,
            "maya@example.com",
            Duration::days(days) - Duration::hours(1),
            asked.message_id_header.as_deref(),
        )
        .await;
    }

    let owed = ThreadId::new();
    let mine = fx
        .attention_message(&owed, ME, "maya@example.com", Duration::days(3), None)
        .await;
    let reply = fx
        .attention_message(
            &owed,
            "maya@example.com",
            ME,
            Duration::days(2),
            mine.message_id_header.as_deref(),
        )
        .await;
    fx.promise(&owed, &mine.id, Duration::days(1)).await;

    let waiting = ThreadId::new();
    fx.attention_message(&waiting, ME, "jon@example.com", Duration::days(3), None)
        .await;

    let due = ThreadId::new();
    let to_nora = fx
        .attention_message(&due, ME, "nora@example.com", Duration::days(5), None)
        .await;
    let due_id = fx.promise(&due, &to_nora.id, Duration::days(2)).await;

    let older_new = ThreadId::new();
    fx.attention_message(
        &older_new,
        "theo@example.com",
        ME,
        Duration::hours(20),
        None,
    )
    .await;
    let newer_new = ThreadId::new();
    fx.attention_message(&newer_new, "iris@example.com", ME, Duration::hours(2), None)
        .await;

    let snoozed = ThreadId::new();
    let napping = fx
        .attention_message(&snoozed, "ari@example.com", ME, Duration::hours(1), None)
        .await;
    fx.state
        .store
        .insert_snooze(&Snoozed {
            message_id: napping.id.clone(),
            account_id: fx.account.clone(),
            snoozed_at: chrono::Utc::now(),
            wake_at: chrono::Utc::now() + Duration::days(1),
            original_labels: vec![fx.inbox.clone()],
        })
        .await
        .unwrap();

    let newsletter_thread = ThreadId::new();
    let mut newsletter = fx
        .attention_message(
            &newsletter_thread,
            "weekly@lists.example.com",
            ME,
            Duration::hours(3),
            None,
        )
        .await;
    newsletter.unsubscribe = UnsubscribeMethod::OneClick {
        url: "https://lists.example.com/unsubscribe".into(),
    };
    newsletter.subject = "Issue 42: the launch".into();
    fx.store_envelope(&newsletter, MessageDirection::Inbound)
        .await;
    fx.state
        .store
        .insert_body(&mxr_core::MessageBody {
            message_id: newsletter.id.clone(),
            text_plain: Some("In this issue: the launch plan.".into()),
            text_html: None,
            attachments: vec![],
            fetched_at: fx.now,
            metadata: Default::default(),
        })
        .await
        .unwrap();

    let ResponseData::Desk {
        owed: owed_lane,
        due: due_lane,
        waiting: waiting_lane,
        people_new,
        elsewhere,
        last_from_people_at,
        ..
    } = fx.desk(25).await
    else {
        panic!("expected a desk");
    };

    assert_eq!(thread_ids(&owed_lane), vec![owed.clone()]);
    let row = &owed_lane.rows[0];
    assert_eq!(row.reason, "replied to your message");
    assert_eq!(row.subject, "Launch plan");
    assert_eq!(row.message_id, reply.id);
    assert_eq!(row.message_ids.len(), 2);
    assert_eq!(row.usual_seconds, Some(3600));
    assert_eq!(row.usual_samples, 2);
    assert!(row.overdue, "two days against a one hour habit");

    assert_eq!(thread_ids(&due_lane), vec![due.clone()]);
    assert_eq!(due_lane.rows[0].commitment_id.as_deref(), Some(&*due_id));
    assert!(due_lane.rows[0].reason.contains("security review notes"));
    assert!(due_lane.rows[0].age_seconds < 0, "not due yet");

    assert_eq!(thread_ids(&waiting_lane), vec![waiting.clone()]);
    assert_eq!(waiting_lane.rows[0].counterparty_email, "jon@example.com");
    assert_eq!(waiting_lane.rows[0].reason, "no reply yet");

    assert_eq!(thread_ids(&people_new), vec![newer_new, older_new]);
    assert_eq!(people_new.rows[0].reason, "first message from them");
    assert!(people_new.rows[0].unread);

    assert_eq!(elsewhere.reading, 1);
    assert!(elsewhere.screener > 0);
    assert_eq!(elsewhere.screener_account.as_ref(), Some(&fx.account));
    assert!(last_from_people_at.is_some());

    let ResponseData::Rail { rail } = request(&fx, Request::GetRail { account_id: None }).await
    else {
        panic!("expected the rail");
    };
    let screener = rail.more.iter().find(|link| link.id == "screener").unwrap();
    assert_eq!(screener.count, Some(elsewhere.screener));
    assert_eq!(screener.account_id, elsewhere.screener_account);
    assert_eq!(rail.waiting_threads, Some(thread_ids(&waiting_lane)));

    let ResponseData::Desk {
        people_new: trimmed,
        ..
    } = fx.desk(1).await
    else {
        panic!("expected a desk");
    };
    assert_eq!(trimmed.rows.len(), 1);
    assert_eq!(trimmed.total, 2);
}

pub(super) async fn request(fx: &Fixture, request: Request) -> ResponseData {
    let msg = IpcMessage {
        expected_workspace: None,
        id: 2,
        source: ::mxr_protocol::ClientKind::default(),
        payload: IpcPayload::Request(request),
    };
    match handle_request(&fx.state, &msg).await.payload {
        IpcPayload::Response(Response::Ok { data }) => data,
        other => panic!("expected data, got {other:?}"),
    }
}

#[tokio::test]
async fn done_waiting_lasts_until_a_new_message_arrives() {
    let fx = Fixture::new().await;
    let thread = ThreadId::new();
    let asked = fx
        .attention_message(&thread, ME, "jon@example.com", Duration::days(3), None)
        .await;
    let waiting = |desk: ResponseData| match desk {
        ResponseData::Desk { waiting, .. } => thread_ids(&waiting),
        other => panic!("expected a desk, got {other:?}"),
    };
    assert_eq!(waiting(fx.desk(25).await), vec![thread.clone()]);

    let preview = request(
        &fx,
        Request::DismissDeskThreads {
            thread_ids: vec![thread.clone()],
            dry_run: true,
        },
    )
    .await;
    assert!(matches!(
        &preview,
        ResponseData::DeskThreadsDismissed { threads, dry_run: true }
            if threads.len() == 1 && threads[0].thread_id == thread
    ));
    assert_eq!(waiting(fx.desk(25).await), vec![thread.clone()]);

    request(
        &fx,
        Request::DismissDeskThreads {
            thread_ids: vec![thread.clone()],
            dry_run: false,
        },
    )
    .await;
    assert!(waiting(fx.desk(25).await).is_empty());

    let restored = request(
        &fx,
        Request::RestoreDeskThreads {
            thread_ids: vec![thread.clone()],
        },
    )
    .await;
    assert!(matches!(
        restored,
        ResponseData::DeskThreadsRestored { restored: 1 }
    ));
    assert_eq!(waiting(fx.desk(25).await), vec![thread.clone()]);
    request(
        &fx,
        Request::DismissDeskThreads {
            thread_ids: vec![thread.clone()],
            dry_run: false,
        },
    )
    .await;

    fx.attention_message(
        &thread,
        ME,
        "jon@example.com",
        Duration::days(1),
        asked.message_id_header.as_deref(),
    )
    .await;
    assert_eq!(waiting(fx.desk(25).await), vec![thread.clone()]);
}
