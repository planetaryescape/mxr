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
