use super::*;

fn invite(message_id: MessageId, account_id: AccountId) -> mxr_protocol::CalendarInviteData {
    mxr_protocol::CalendarInviteData {
        id: mxr_core::CalendarInviteId::new(),
        account_id,
        message_id,
        metadata: CalendarMetadata {
            method: Some("REQUEST".into()),
            summary: Some("Planning session".into()),
            ..Default::default()
        },
        created_at: 1_700_000_000,
        updated_at: 1_700_000_000,
    }
}

#[tokio::test]
async fn invites_list_names_the_thread_of_each_invite_email() {
    let temp = TempDir::new().unwrap();
    let socket_path = temp.path().join("mxr.sock");
    let envelope = sample_envelope();
    let known = invite(envelope.id.clone(), envelope.account_id.clone());
    let unknown = invite(MessageId::new(), envelope.account_id.clone());
    let expected_thread = envelope.thread_id.to_string();
    let invites = vec![known.clone(), unknown.clone()];
    let _ipc = spawn_fake_ipc_server(
        &socket_path,
        move |request| match request {
            Request::ListInvites { limit: 200, .. } => Some(Response::Ok {
                data: ResponseData::Invites {
                    invites: invites.clone(),
                },
            }),
            Request::ListEnvelopesByIds { message_ids } => Some(Response::Ok {
                data: ResponseData::Envelopes {
                    envelopes: if message_ids.contains(&envelope.id) {
                        vec![envelope.clone()]
                    } else {
                        Vec::new()
                    },
                },
            }),
            _ => None,
        },
        None,
    )
    .await;
    let addr = bind_and_serve(
        std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
        0,
        WebServerConfig::new(socket_path, TEST_AUTH_TOKEN.into()),
    )
    .await
    .unwrap();

    let json: serde_json::Value = test_http_client()
        .get(format!("http://{addr}/api/v1/mail/invites"))
        .bearer_auth(TEST_AUTH_TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();

    let rows = json["invites"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["id"], known.id.to_string());
    assert_eq!(rows[0]["message_id"], known.message_id.to_string());
    assert_eq!(rows[0]["metadata"]["summary"], "Planning session");
    assert_eq!(rows[0]["thread_id"], expected_thread);
    assert_eq!(rows[1]["id"], unknown.id.to_string());
    assert!(rows[1]["thread_id"].is_null());
}

#[tokio::test]
async fn an_empty_invites_list_skips_the_thread_lookup() {
    let temp = TempDir::new().unwrap();
    let socket_path = temp.path().join("mxr.sock");
    let _ipc = spawn_fake_ipc_server(
        &socket_path,
        |request| match request {
            Request::ListInvites { .. } => Some(Response::Ok {
                data: ResponseData::Invites {
                    invites: Vec::new(),
                },
            }),
            Request::ListEnvelopesByIds { .. } => {
                Some(Response::error("the lookup should not run"))
            }
            _ => None,
        },
        None,
    )
    .await;
    let addr = bind_and_serve(
        std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
        0,
        WebServerConfig::new(socket_path, TEST_AUTH_TOKEN.into()),
    )
    .await
    .unwrap();

    let response = test_http_client()
        .get(format!("http://{addr}/api/v1/mail/invites"))
        .bearer_auth(TEST_AUTH_TOKEN)
        .send()
        .await
        .unwrap();
    assert!(response.status().is_success());
    let json: serde_json::Value = response.json().await.unwrap();
    assert_eq!(json["invites"], serde_json::json!([]));
}

#[tokio::test]
async fn calendar_events_list_and_ics_export_routes_round_trip() {
    let temp = TempDir::new().unwrap();
    let socket_path = temp.path().join("mxr.sock");
    let envelope = sample_envelope();
    let event = mxr_protocol::CalendarEventData {
        id: "ev-1".into(),
        account_id: envelope.account_id.clone(),
        message_id: envelope.id.clone(),
        thread_id: envelope.thread_id.clone(),
        source_kind: "schema_org".into(),
        event_kind: "reservation".into(),
        stage: "confirmed".into(),
        title: "Flight BA287".into(),
        starts_at_utc: Some(1_781_250_000),
        ends_at_utc: Some(1_781_259_900),
        starts_at_text: Some("2026-06-12T07:40:00Z".into()),
        ends_at_text: Some("2026-06-12T10:25:00Z".into()),
        tzid: Some("UTC".into()),
        all_day: false,
        location_or_url: Some("LHR".into()),
        organizer: Some("British Airways".into()),
        confirmation_ref: Some("K7QX2M".into()),
        needs_rsvp: false,
        confidence: 9.0,
        uid: "ba287@mxr.local".into(),
        caldav_href: None,
        caldav_etag: None,
        created_at: 1_700_000_000,
        updated_at: 1_700_000_000,
    };
    let expected_msg = envelope.id.clone();
    let event_clone = event.clone();
    let _ipc = spawn_fake_ipc_server(
        &socket_path,
        move |request| match request {
            Request::ListCalendarEvents { limit: 200, .. } => Some(Response::Ok {
                data: ResponseData::CalendarEvents {
                    events: vec![event_clone.clone()],
                },
            }),
            Request::ExportCalendarIcs { message_id } if message_id == expected_msg => {
                Some(Response::Ok {
                    data: ResponseData::CalendarIcs {
                        ics: "BEGIN:VCALENDAR\r\nSUMMARY:Flight BA287\r\nEND:VCALENDAR\r\n".into(),
                        filename: "flight-ba287.ics".into(),
                    },
                })
            }
            _ => None,
        },
        None,
    )
    .await;
    let addr = bind_and_serve(
        std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
        0,
        WebServerConfig::new(socket_path, TEST_AUTH_TOKEN.into()),
    )
    .await
    .unwrap();

    let events_json: serde_json::Value = test_http_client()
        .get(format!("http://{addr}/api/v1/mail/events"))
        .bearer_auth(TEST_AUTH_TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(events_json["events"][0]["title"], "Flight BA287");
    assert_eq!(events_json["events"][0]["confirmation_ref"], "K7QX2M");

    let ics_json: serde_json::Value = test_http_client()
        .get(format!(
            "http://{addr}/api/v1/mail/events/{}/ics",
            envelope.id
        ))
        .bearer_auth(TEST_AUTH_TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(ics_json["filename"], "flight-ba287.ics");
    assert!(ics_json["ics"]
        .as_str()
        .unwrap()
        .contains("SUMMARY:Flight BA287"));
}
