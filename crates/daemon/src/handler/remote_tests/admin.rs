use super::*;
use mxr_core::{ResponseTimeDirection, StaleBallInCourt, StorageGroupBy};
use mxr_protocol::{RemoteRequest, RemoteResponse, Response};

pub(super) fn refusal(
    result: crate::handler::HandlerResult,
) -> (String, String, Option<serde_json::Value>) {
    match result.expect_err("expected a refusal").into_response() {
        Response::Error {
            code,
            message,
            details,
            ..
        } => (code, message, details),
        other => panic!("expected an error, got {other:?}"),
    }
}

pub(super) async fn key(
    state: &AppState,
    name: &str,
    grants: &[RemoteCapability],
) -> (mxr_core::RegisteredClient, RemoteSecret) {
    let (client, access_key) = state
        .store
        .create_remote_access_key(name, grants, chrono::Utc::now().timestamp())
        .await
        .unwrap();
    let (_, secret) = access_key.expose().split_once(':').unwrap();
    (client, RemoteSecret::new(secret.into()))
}

fn admin_request(request: RemoteRequest) -> Request {
    Request::RemoteAuthority { request }
}

#[tokio::test]
async fn host_views_read_with_mail_read_and_change_only_with_triage() {
    let state = Arc::new(AppState::in_memory().await.unwrap());
    let account_id = state.default_account_id();
    let (reader, reader_secret) = key(&state, "reader", &[RemoteCapability::MailRead]).await;
    let (triage, triage_secret) = key(
        &state,
        "triage",
        &[RemoteCapability::MailRead, RemoteCapability::MailTriage],
    )
    .await;
    let reads = [
        Request::ListActivity {
            filter: mxr_protocol::ActivityFilter::default(),
            limit: 10,
            cursor: None,
        },
        Request::CountActivity {
            filter: mxr_protocol::ActivityFilter::default(),
        },
        Request::ListStorageBreakdown {
            account_id: None,
            group_by: StorageGroupBy::Sender,
            limit: 10,
        },
        Request::ListLargestMessages {
            account_id: None,
            since_days: None,
            limit: 10,
        },
        Request::ListStaleThreads {
            account_id: None,
            perspective: StaleBallInCourt::Mine,
            older_than_days: 14,
            within_days: 90,
            limit: 10,
        },
        Request::ListContactAsymmetry {
            account_id: None,
            min_inbound: 1,
            limit: 10,
        },
        Request::ListContactDecay {
            account_id: None,
            threshold_days: 30,
            max_lookback_days: 365,
            limit: 10,
        },
        Request::ListResponseTime {
            account_id: None,
            direction: ResponseTimeDirection::IReplied,
            counterparty: None,
            since_days: Some(30),
        },
        Request::Wrapped {
            account_id: None,
            since_unix: 0,
            until_unix: chrono::Utc::now().timestamp(),
            label: "wrapped".into(),
        },
        Request::ListCadenceWatch {
            account_id: account_id.clone(),
        },
        Request::ListCadenceDrift {
            account_id: account_id.clone(),
        },
    ];
    for request in &reads {
        remote::read(&state, &reader.client_id, &reader_secret, request)
            .await
            .unwrap_or_else(|error| panic!("{request:?} must load for a reader: {error:?}"));
    }
    let writes = [
        Request::WatchCadence {
            account_id: account_id.clone(),
            email: "friend@example.com".into(),
            expected_days: Some(14.0),
            note: None,
            allow_list_sender: false,
        },
        Request::UnwatchCadence {
            account_id: account_id.clone(),
            email: "friend@example.com".into(),
        },
        Request::ScanDeliveries {
            account_id: None,
            since_days: Some(7),
            dry_run: true,
        },
        Request::RebuildAnalytics,
    ];
    for request in &writes {
        let (code, message, details) =
            refusal(remote::read(&state, &reader.client_id, &reader_secret, request).await);
        assert_eq!(code, "remote_grant_required", "{request:?}");
        assert!(message.contains("host-approved grant"), "{message}");
        let details = details.unwrap();
        assert_eq!(
            details["missing_capabilities"],
            serde_json::json!(["mail_triage"])
        );
        assert_eq!(
            details["grant_command"],
            format!(
                "mxr serve clients grant {} --allow-triage --confirm",
                reader.client_id
            )
        );
    }
    for request in &writes {
        remote::read(&state, &triage.client_id, &triage_secret, request)
            .await
            .unwrap_or_else(|error| panic!("{request:?} must run with triage: {error:?}"));
    }
    let (admin, admin_secret) = key(
        &state,
        "admin",
        &[RemoteCapability::MailRead, RemoteCapability::RemoteAdmin],
    )
    .await;
    for request in [
        Request::RedactActivity {
            ids: vec![1],
            filter: None,
            dry_run: true,
        },
        Request::PauseActivity { until_ts: None },
        Request::ResumeActivity,
    ] {
        let (code, _, details) =
            refusal(remote::read(&state, &triage.client_id, &triage_secret, &request).await);
        assert_eq!(code, "remote_grant_required", "{request:?}");
        assert_eq!(
            details.unwrap()["missing_capabilities"],
            serde_json::json!(["remote_admin"])
        );
        remote::read(&state, &admin.client_id, &admin_secret, &request)
            .await
            .unwrap_or_else(|error| panic!("{request:?} must run with admin: {error:?}"));
    }
    for request in [
        Request::ExportActivity {
            filter: mxr_protocol::ActivityFilter::default(),
            format: mxr_protocol::ActivityExportFormat::Json,
            path: None,
        },
        Request::PruneActivity {
            before_ts: 0,
            tier: None,
            dry_run: true,
        },
    ] {
        let (code, message, _) =
            refusal(remote::read(&state, &triage.client_id, &triage_secret, &request).await);
        assert_eq!(code, "remote_authority_denied");
        assert!(message.contains("runs only on the host"), "{message}");
    }
}

#[tokio::test]
async fn device_management_needs_the_host_granted_admin_capability() {
    let state = Arc::new(AppState::in_memory().await.unwrap());
    let all_mail = [
        RemoteCapability::MailRead,
        RemoteCapability::MailSend,
        RemoteCapability::MailTriage,
        RemoteCapability::MailAi,
    ];
    let (full, full_secret) = key(&state, "full", &all_mail).await;
    let (victim, victim_secret) = key(&state, "victim", &[RemoteCapability::MailRead]).await;
    let requests = [
        RemoteRequest::Clients,
        RemoteRequest::AccessKeys,
        RemoteRequest::Pairings,
        RemoteRequest::ListBrowserApprovals,
        RemoteRequest::ListPasskeys,
        RemoteRequest::CreateAccessKey {
            name: "sneaky".into(),
            capabilities: vec![RemoteCapability::MailRead],
        },
        RemoteRequest::RevokeClient {
            client_id: victim.client_id.clone(),
            dry_run: false,
        },
        RemoteRequest::ApprovePairing {
            request_id: "missing".into(),
            dry_run: false,
        },
        RemoteRequest::RejectPairing {
            request_id: "missing".into(),
        },
        RemoteRequest::ApproveBrowserApproval {
            request_id: "missing".into(),
            approved_by: "phone".into(),
        },
        RemoteRequest::RejectBrowserApproval {
            request_id: "missing".into(),
        },
        RemoteRequest::DeletePasskey {
            credential_id: "missing".into(),
        },
    ];
    for request in requests {
        let (code, message, details) = refusal(
            remote::read(
                &state,
                &full.client_id,
                &full_secret,
                &admin_request(request.clone()),
            )
            .await,
        );
        assert_eq!(code, "remote_grant_required", "{request:?}");
        assert!(message.contains("only the host can grant it"), "{message}");
        let details = details.unwrap();
        assert_eq!(
            details["missing_capabilities"],
            serde_json::json!(["remote_admin"])
        );
        assert_eq!(
            details["grant_command"],
            format!(
                "mxr serve clients grant {} --allow-admin --confirm",
                full.client_id
            )
        );
    }
    assert!(state
        .store
        .authenticate_remote_client(
            &victim.client_id,
            &victim_secret,
            chrono::Utc::now().timestamp()
        )
        .await
        .is_ok());
    assert_eq!(
        state.store.remote_access_keys().await.unwrap().len(),
        2,
        "a denied request must not create a key"
    );
}

#[tokio::test]
async fn an_admin_device_manages_devices_without_escalating_or_reaching_host_only_authority() {
    let state = Arc::new(AppState::in_memory().await.unwrap());
    let now = chrono::Utc::now().timestamp();
    let (admin, admin_secret) = key(
        &state,
        "admin phone",
        &[
            RemoteCapability::MailRead,
            RemoteCapability::MailTriage,
            RemoteCapability::RemoteAdmin,
        ],
    )
    .await;
    let (other, other_secret) = key(&state, "other", &[RemoteCapability::MailRead]).await;
    let call = |request: RemoteRequest| {
        let state = state.clone();
        let id = admin.client_id.clone();
        let secret = admin_secret.clone();
        async move { remote::read(&state, &id, &secret, &admin_request(request)).await }
    };

    let ResponseData::RemoteAuthority {
        response: RemoteResponse::Clients { clients },
    } = call(RemoteRequest::Clients).await.unwrap()
    else {
        panic!("clients")
    };
    assert_eq!(clients.len(), 2);
    let ResponseData::RemoteAuthority {
        response: RemoteResponse::Clients { clients: keys },
    } = call(RemoteRequest::AccessKeys).await.unwrap()
    else {
        panic!("keys")
    };
    assert_eq!(keys.len(), 2);

    let ResponseData::RemoteAuthority {
        response: RemoteResponse::AccessKey { client, access_key },
    } = call(RemoteRequest::CreateAccessKey {
        name: "tablet".into(),
        capabilities: vec![RemoteCapability::MailRead, RemoteCapability::MailTriage],
    })
    .await
    .unwrap()
    else {
        panic!("access key")
    };
    assert_eq!(
        client.capabilities,
        vec![RemoteCapability::MailRead, RemoteCapability::MailTriage]
    );
    assert!(access_key.expose().starts_with(&client.client_id));

    for (capabilities, expected) in [
        (
            vec![RemoteCapability::MailRead, RemoteCapability::RemoteAdmin],
            "Only the computer that runs mxr can grant device management",
        ),
        (
            vec![RemoteCapability::MailRead, RemoteCapability::MailSend],
            "A device cannot create a key with access it does not have",
        ),
        (
            vec![RemoteCapability::MailRead, RemoteCapability::MailAi],
            "A device cannot create a key with access it does not have",
        ),
    ] {
        let (code, message, _) = refusal(
            call(RemoteRequest::CreateAccessKey {
                name: "escalation".into(),
                capabilities,
            })
            .await,
        );
        assert_eq!(code, "remote_admin_refused");
        assert_eq!(message, expected);
    }
    assert_eq!(state.store.remote_access_keys().await.unwrap().len(), 3);

    let (code, _, _) = refusal(
        call(RemoteRequest::RevokeClient {
            client_id: admin.client_id.clone(),
            dry_run: true,
        })
        .await,
    );
    assert_eq!(code, "remote_admin_refused");
    let ResponseData::RemoteAuthority {
        response: RemoteResponse::Client { dry_run, .. },
    } = call(RemoteRequest::RevokeClient {
        client_id: other.client_id.clone(),
        dry_run: true,
    })
    .await
    .unwrap()
    else {
        panic!("revoke preview")
    };
    assert!(dry_run);
    assert!(state
        .store
        .authenticate_remote_client(&other.client_id, &other_secret, now + 1)
        .await
        .is_ok());
    call(RemoteRequest::RevokeClient {
        client_id: other.client_id.clone(),
        dry_run: false,
    })
    .await
    .unwrap();
    assert!(state
        .store
        .authenticate_remote_client(&other.client_id, &other_secret, now + 2)
        .await
        .is_err());

    let pairing_for = |grants: Vec<RemoteCapability>, marker: char| {
        let state = state.clone();
        async move {
            let mail = RemoteSecret::new(marker.to_string().repeat(64));
            let cleanup = RemoteSecret::new(
                char::from_digit(marker.to_digit(16).unwrap() ^ 1, 16)
                    .unwrap()
                    .to_string()
                    .repeat(64),
            );
            state
                .store
                .start_remote_pairing(
                    "new phone",
                    &grants,
                    &verifier(&mail),
                    &verifier(&cleanup),
                    chrono::Utc::now().timestamp(),
                )
                .await
                .unwrap()
        }
    };
    let wider = pairing_for(
        vec![RemoteCapability::MailRead, RemoteCapability::MailSend],
        '2',
    )
    .await;
    let (code, message, _) = refusal(
        call(RemoteRequest::ApprovePairing {
            request_id: wider.request_id.clone(),
            dry_run: false,
        })
        .await,
    );
    assert_eq!(code, "remote_admin_refused");
    assert!(message.contains("does not have"), "{message}");
    assert!(
        !state
            .store
            .remote_pairings(chrono::Utc::now().timestamp())
            .await
            .unwrap()
            .iter()
            .find(|p| p.request_id == wider.request_id)
            .unwrap()
            .approved
    );
    let narrower = pairing_for(
        vec![RemoteCapability::MailRead, RemoteCapability::MailTriage],
        '4',
    )
    .await;
    let ResponseData::RemoteAuthority {
        response: RemoteResponse::Pairing { pairing, .. },
    } = call(RemoteRequest::ApprovePairing {
        request_id: narrower.request_id.clone(),
        dry_run: false,
    })
    .await
    .unwrap()
    else {
        panic!("pairing")
    };
    assert!(pairing.approved);
    call(RemoteRequest::RejectPairing {
        request_id: wider.request_id.clone(),
    })
    .await
    .unwrap();

    let (approval, _) = state
        .store
        .start_browser_approval("Safari", chrono::Utc::now().timestamp())
        .await
        .unwrap();
    let (code, message, _) = refusal(
        call(RemoteRequest::ApproveBrowserApproval {
            request_id: approval.request_id.clone(),
            approved_by: "forged".into(),
        })
        .await,
    );
    assert_eq!(code, "remote_admin_refused");
    assert!(message.contains("read, send, triage and AI"), "{message}");
    call(RemoteRequest::RejectBrowserApproval {
        request_id: approval.request_id.clone(),
    })
    .await
    .unwrap();

    let ResponseData::RemoteAuthority {
        response: RemoteResponse::Passkeys { passkeys, .. },
    } = call(RemoteRequest::ListPasskeys).await.unwrap()
    else {
        panic!("passkeys")
    };
    assert!(passkeys.iter().all(|p| p.passkey_json.is_empty()));

    for request in [
        RemoteRequest::Status,
        RemoteRequest::Sessions,
        RemoteRequest::Drain {
            dry_run: true,
            deadline_seconds: 1,
        },
        RemoteRequest::ResumeHosting,
        RemoteRequest::GrantClient {
            client_id: admin.client_id.clone(),
            capabilities: vec![RemoteCapability::MailSend],
            dry_run: false,
        },
        RemoteRequest::IssueQrTicket {
            created_by: "phone".into(),
        },
        RemoteRequest::StartBrowserApproval {
            device_name: "phone".into(),
        },
        RemoteRequest::RenamePasskey {
            credential_id: "missing".into(),
            name: "n".into(),
        },
        RemoteRequest::GetPasskey {
            credential_id: "missing".into(),
        },
    ] {
        let (code, message, _) = refusal(call(request.clone()).await);
        assert_eq!(code, "remote_authority_denied", "{request:?}");
        assert!(message.contains("runs only on the host"), "{message}");
    }
    assert_eq!(
        state
            .store
            .authenticate_remote_client(&admin.client_id, &admin_secret, now + 3)
            .await
            .unwrap()
            .capabilities,
        vec![
            RemoteCapability::MailRead,
            RemoteCapability::MailTriage,
            RemoteCapability::RemoteAdmin
        ]
    );
}

#[tokio::test]
async fn a_full_mail_admin_approves_browser_sign_in_under_its_own_name() {
    let state = Arc::new(AppState::in_memory().await.unwrap());
    let (admin, secret) = key(
        &state,
        "admin phone",
        &[
            RemoteCapability::MailRead,
            RemoteCapability::MailSend,
            RemoteCapability::MailTriage,
            RemoteCapability::MailAi,
            RemoteCapability::RemoteAdmin,
        ],
    )
    .await;
    let (approval, _) = state
        .store
        .start_browser_approval("Safari", chrono::Utc::now().timestamp())
        .await
        .unwrap();
    let ResponseData::RemoteAuthority {
        response: RemoteResponse::BrowserApproval { approval },
    } = remote::read(
        &state,
        &admin.client_id,
        &secret,
        &admin_request(RemoteRequest::ApproveBrowserApproval {
            request_id: approval.request_id,
            approved_by: "forged host".into(),
        }),
    )
    .await
    .unwrap()
    else {
        panic!("approval")
    };
    assert!(approval.approved);
}

#[tokio::test]
async fn host_grants_reach_an_existing_device_and_stay_local() {
    let state = Arc::new(AppState::in_memory().await.unwrap());
    let (reader, secret) = key(&state, "reader", &[RemoteCapability::MailRead]).await;
    let grant = |dry_run| RemoteRequest::GrantClient {
        client_id: reader.client_id.clone(),
        capabilities: vec![RemoteCapability::RemoteAdmin],
        dry_run,
    };
    let token = mxr_transport::PeerInfo {
        auth: mxr_transport::PeerAuth::TokenRequired,
    };
    assert!(remote::handle(&state, &token, &grant(false)).await.is_err());
    remote::handle(&state, &mxr_transport::PeerInfo::local(), &grant(true))
        .await
        .unwrap();
    assert!(refusal(
        remote::read(
            &state,
            &reader.client_id,
            &secret,
            &admin_request(RemoteRequest::Clients)
        )
        .await
    )
    .0
    .contains("remote_grant_required"));
    remote::handle(&state, &mxr_transport::PeerInfo::local(), &grant(false))
        .await
        .unwrap();
    assert!(remote::read(
        &state,
        &reader.client_id,
        &secret,
        &admin_request(RemoteRequest::Clients)
    )
    .await
    .is_ok());
}
