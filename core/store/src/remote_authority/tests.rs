mod auth_reads;
use super::*;
fn secrets() -> (RemoteSecret, RemoteSecret, RemoteSecret, RemoteSecret) {
    let mail = RemoteSecret::new("a".repeat(64));
    let cleanup = RemoteSecret::new("b".repeat(64));
    let mv = RemoteSecret::new(verifier(&mail).unwrap());
    let cv = RemoteSecret::new(verifier(&cleanup).unwrap());
    (mail, cleanup, mv, cv)
}
async fn start(store: &crate::Store, now: i64) -> PendingPairing {
    let (_, _, mv, cv) = secrets();
    store
        .start_remote_pairing("fixture", &[RemoteCapability::MailRead], &mv, &cv, now)
        .await
        .unwrap()
}
#[tokio::test]
async fn workflow_grants_are_approved_persisted_and_cannot_escalate_an_existing_pairing() {
    let store = crate::Store::in_memory().await.unwrap();
    let (mail, cleanup, mv, cv) = secrets();
    let grants = vec![
        RemoteCapability::MailRead,
        RemoteCapability::MailTriage,
        RemoteCapability::MailAi,
    ];
    let pairing = store
        .start_remote_pairing("workflow client", &grants, &mv, &cv, 100)
        .await
        .unwrap();
    assert_eq!(pairing.capabilities, grants);
    let preview = store
        .approve_remote_pairing(&pairing.request_id, true, 101)
        .await
        .unwrap();
    assert_eq!(preview.capabilities, grants);
    assert!(!preview.approved);
    assert!(store
        .claim_remote_pairing(&pairing.request_id, &mail, &cleanup, 102)
        .await
        .is_err());
    for changed in [
        vec![RemoteCapability::MailRead, RemoteCapability::MailTriage],
        vec![
            RemoteCapability::MailRead,
            RemoteCapability::MailTriage,
            RemoteCapability::MailAi,
            RemoteCapability::MailSend,
        ],
        vec![
            RemoteCapability::MailRead,
            RemoteCapability::MailAi,
            RemoteCapability::MailAi,
        ],
        vec![RemoteCapability::MailAi],
    ] {
        assert!(store
            .start_remote_pairing("workflow client", &changed, &mv, &cv, 103)
            .await
            .is_err());
    }
    store
        .approve_remote_pairing(&pairing.request_id, false, 104)
        .await
        .unwrap();
    let client = store
        .claim_remote_pairing(&pairing.request_id, &mail, &cleanup, 105)
        .await
        .unwrap();
    assert_eq!(client.capabilities, grants);
    assert_eq!(
        store
            .authenticate_remote_client(&client.client_id, &mail, 106)
            .await
            .unwrap()
            .capabilities,
        grants
    );
    store
        .revoke_remote_client(&client.client_id, false, 107)
        .await
        .unwrap();
    assert!(store
        .authenticate_remote_client(&client.client_id, &mail, 108)
        .await
        .is_err());
}

#[tokio::test]
async fn lost_start_ack_reuses_pairing_and_retirement_prevents_stale_start() {
    let store = crate::Store::in_memory().await.unwrap();
    let pending = start(&store, 100).await;
    assert_eq!(pending, start(&store, 101).await);
    let (mail, cleanup, mv, cv) = secrets();
    let id = pending.request_id.as_str();
    let state = |id, mail, cleanup| store.remote_pairing_state(id, mail, cleanup, 101);
    let waiting = super::RemotePairingState::Waiting;
    let denied = super::RemotePairingState::Denied;
    assert_eq!(state(id, &mail, &cleanup).await.unwrap(), waiting);
    assert_eq!(state(id, &cleanup, &mail).await.unwrap(), denied);
    assert_eq!(state("missing", &mail, &cleanup).await.unwrap(), denied);
    assert!(store.abandon_remote_pairing(&mail, 101).await.is_err());
    store.abandon_remote_pairing(&cleanup, 102).await.unwrap();
    let closed = super::RemotePairingState::Closed;
    assert_eq!(state(id, &mail, &cleanup).await.unwrap(), closed);
    assert_eq!(state(id, &cleanup, &mail).await.unwrap(), denied);
    let other = store
        .start_remote_pairing("other", &[RemoteCapability::MailRead], &cv, &mv, 102)
        .await
        .unwrap();
    for guess in [other.request_id.as_str(), "missing"] {
        assert_eq!(state(guess, &mail, &cleanup).await.unwrap(), closed);
    }
    store.abandon_remote_pairing(&cleanup, 103).await.unwrap();
    assert!(store
        .approve_remote_pairing(&pending.request_id, false, 103)
        .await
        .is_err());
    assert!(store
        .start_remote_pairing("fixture", &[RemoteCapability::MailRead], &mv, &cv, 104)
        .await
        .is_err());
    assert!(store.remote_clients().await.unwrap().is_empty());
}

#[tokio::test]
async fn claims_serialize_retry_and_cleanup_never_authorizes_mail() {
    let store = crate::Store::in_memory().await.unwrap();
    let p = start(&store, 100).await;
    let (mail, cleanup, _, _) = secrets();
    store
        .approve_remote_pairing(&p.request_id, false, 101)
        .await
        .unwrap();
    let (a, b) = tokio::join!(
        store.claim_remote_pairing(&p.request_id, &mail, &cleanup, 102),
        store.claim_remote_pairing(&p.request_id, &mail, &cleanup, 102)
    );
    let a = a.unwrap();
    assert_eq!(a, b.unwrap());
    assert_eq!(store.remote_clients().await.unwrap().len(), 1);
    assert!(store
        .authenticate_remote_client(&a.client_id, &cleanup, 103)
        .await
        .is_err());
    assert!(store
        .cleanup_remote_client(&a.client_id, &mail, 103)
        .await
        .is_err());
    assert!(store
        .revoke_remote_client(&a.client_id, true, 103)
        .await
        .unwrap()
        .revoked_at
        .is_none());
    assert!(store
        .authenticate_remote_client(&a.client_id, &mail, 103)
        .await
        .is_ok());
    store
        .cleanup_remote_client(&a.client_id, &cleanup, 104)
        .await
        .unwrap();
    store
        .cleanup_remote_client(&a.client_id, &cleanup, 105)
        .await
        .unwrap();
    assert!(store
        .authenticate_remote_client(&a.client_id, &mail, 105)
        .await
        .is_err());
    assert!(store
        .claim_remote_pairing(&p.request_id, &mail, &cleanup, 105)
        .await
        .is_err());
    assert_eq!(
        store
            .remote_pairing_state(&p.request_id, &mail, &cleanup, 105)
            .await
            .unwrap(),
        super::RemotePairingState::Closed
    );
    assert!(store
        .cleanup_remote_client("another-client", &cleanup, 105)
        .await
        .is_err());
}
#[tokio::test]
async fn limits_expiry_and_invalid_proof_are_enforced() {
    let store = crate::Store::in_memory().await.unwrap();
    let p = start(&store, 100).await;
    let (mail, cleanup, mv, cv) = secrets();
    for name in ["", "bad\nname"] {
        assert!(store
            .start_remote_pairing(name, &[RemoteCapability::MailRead], &mv, &cv, 100)
            .await
            .is_err());
    }
    assert!(store
        .start_remote_pairing(
            &"x".repeat(81),
            &[RemoteCapability::MailRead],
            &mv,
            &cv,
            100
        )
        .await
        .is_err());
    assert!(store
        .start_remote_pairing(
            "fixture",
            &[RemoteCapability::MailRead, RemoteCapability::MailRead],
            &mv,
            &cv,
            100
        )
        .await
        .is_err());
    assert!(store
        .start_remote_pairing("fixture", &[], &mv, &cv, 100)
        .await
        .is_err());
    assert!(store
        .start_remote_pairing("fixture", &[RemoteCapability::MailRead], &mv, &mv, 100)
        .await
        .is_err());
    store
        .approve_remote_pairing(&p.request_id, false, 100)
        .await
        .unwrap();
    let wrong = RemoteSecret::new("c".repeat(64));
    assert!(store
        .claim_remote_pairing(
            &p.request_id,
            &RemoteSecret::new("malformed".into()),
            &cleanup,
            101
        )
        .await
        .is_err());
    for _ in 1..MAX_CLAIM_FAILURES {
        assert!(store
            .claim_remote_pairing(&p.request_id, &wrong, &cleanup, 101)
            .await
            .is_err());
    }
    assert!(store
        .claim_remote_pairing(&p.request_id, &mail, &cleanup, 101)
        .await
        .is_err());
    assert!(store.remote_pairings(101).await.unwrap().is_empty());
    for index in 0..MAX_PENDING_PAIRINGS {
        let name = format!("fixture-{index}");
        let mail = RemoteSecret::new(format!("{index:064x}"));
        let cleanup = RemoteSecret::new(format!("{:064x}", index + MAX_PENDING_PAIRINGS));
        store
            .start_remote_pairing(
                &name,
                &[RemoteCapability::MailRead],
                &RemoteSecret::new(verifier(&mail).unwrap()),
                &RemoteSecret::new(verifier(&cleanup).unwrap()),
                101,
            )
            .await
            .unwrap();
    }
    assert!(store
        .start_remote_pairing("overflow", &[RemoteCapability::MailRead], &mv, &cv, 101)
        .await
        .is_err());
    assert!(store
        .approve_remote_pairing(&p.request_id, false, 100 + PAIRING_TTL_SECONDS)
        .await
        .is_err());
    assert!(store
        .remote_pairings(102 + PAIRING_TTL_SECONDS)
        .await
        .unwrap()
        .is_empty());
    start(&store, 102 + PAIRING_TTL_SECONDS).await;
}
#[tokio::test]
async fn concurrent_approval_claim_and_revoke_have_one_durable_order() {
    let store = crate::Store::in_memory().await.unwrap();
    let p = start(&store, 100).await;
    let (mail, cleanup, _, _) = secrets();
    let (approved, claimed) = tokio::join!(
        store.approve_remote_pairing(&p.request_id, false, 101),
        store.claim_remote_pairing(&p.request_id, &mail, &cleanup, 101)
    );
    assert!(approved.is_ok());
    let c = match claimed {
        Ok(c) => c,
        Err(_) => store
            .claim_remote_pairing(&p.request_id, &mail, &cleanup, 102)
            .await
            .unwrap(),
    };
    let (_, revoked) = tokio::join!(
        store.claim_remote_pairing(&p.request_id, &mail, &cleanup, 103),
        store.revoke_remote_client(&c.client_id, false, 103)
    );
    assert!(revoked.unwrap().revoked_at.is_some());
    assert!(store
        .claim_remote_pairing(&p.request_id, &mail, &cleanup, 104)
        .await
        .is_err());
    assert!(store
        .authenticate_remote_client(&c.client_id, &mail, 104)
        .await
        .is_err());
}
#[tokio::test]
async fn restart_preserves_authority_but_recovery_generation_invalidates_it() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("mxr.db");
    let store = crate::Store::new(&path).await.unwrap();
    let p = start(&store, 100).await;
    let (mail, cleanup, _, _) = secrets();
    store
        .approve_remote_pairing(&p.request_id, false, 101)
        .await
        .unwrap();
    let c = store
        .claim_remote_pairing(&p.request_id, &mail, &cleanup, 102)
        .await
        .unwrap();
    let identity = store.remote_authority_status().await.unwrap();
    store.reader().close().await;
    store.writer().close().await;
    drop(store);
    let store = crate::Store::new(&path).await.unwrap();
    assert_eq!(identity, store.remote_authority_status().await.unwrap());
    assert!(store
        .authenticate_remote_client(&c.client_id, &mail, 103)
        .await
        .is_ok());
    assert!(store
        .authenticate_remote_client(&c.client_id, &mail, c.expires_at)
        .await
        .is_err());
    store
        .cleanup_remote_client(&c.client_id, &cleanup, c.expires_at + 1)
        .await
        .unwrap();
    store.rotate_archive_generation().await.unwrap();
    assert!(store
        .remote_authority_status()
        .await
        .unwrap()
        .host_id
        .is_none());
    assert!(store
        .cleanup_remote_client(&c.client_id, &cleanup, c.expires_at + 2)
        .await
        .is_err());
    let p2 = start(&store, 200).await;
    assert_ne!(p.request_id, p2.request_id);
    assert_ne!(
        identity.host_id,
        store.remote_authority_status().await.unwrap().host_id
    );
}

#[tokio::test]
async fn migration_replay_preserves_grant_when_a_table_and_stamp_are_missing() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("mxr.db");
    let store = crate::Store::new(&path).await.unwrap();
    let p = start(&store, 100).await;
    let (mail, cleanup, _, _) = secrets();
    store
        .approve_remote_pairing(&p.request_id, false, 101)
        .await
        .unwrap();
    let c = store
        .claim_remote_pairing(&p.request_id, &mail, &cleanup, 102)
        .await
        .unwrap();
    let identity = store.remote_authority_status().await.unwrap();
    sqlx::raw_sql("DROP TABLE remote_pairings; DELETE FROM schema_migrations WHERE version=83;")
        .execute(store.writer())
        .await
        .unwrap();
    store.reader().close().await;
    store.writer().close().await;
    drop(store);
    let reopened = crate::Store::new(&path).await.unwrap();
    assert_eq!(identity, reopened.remote_authority_status().await.unwrap());
    assert_eq!(
        c,
        reopened
            .authenticate_remote_client(&c.client_id, &mail, 103)
            .await
            .unwrap()
    );
    assert!(reopened.remote_pairings(103).await.unwrap().is_empty());
    let stamped: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version=83)")
            .fetch_one(reopened.reader())
            .await
            .unwrap();
    assert!(stamped);
    reopened
        .cleanup_remote_client(&c.client_id, &cleanup, 104)
        .await
        .unwrap();
}

#[tokio::test]
async fn claimed_pairing_cleanup_is_exact_and_revocation_blocks_later_admission() {
    let store = crate::Store::in_memory().await.unwrap();
    let pending = start(&store, 100).await;
    let (mail, cleanup, _, _) = secrets();
    store
        .approve_remote_pairing(&pending.request_id, false, 101)
        .await
        .unwrap();
    let client = store
        .claim_remote_pairing(&pending.request_id, &mail, &cleanup, 102)
        .await
        .unwrap();
    store
        .authenticate_remote_client(&client.client_id, &mail, 103)
        .await
        .unwrap();
    store.abandon_remote_pairing(&cleanup, 104).await.unwrap();
    assert!(store
        .authenticate_remote_client(&client.client_id, &mail, 105)
        .await
        .is_err());
    assert!(store
        .claim_remote_pairing(&pending.request_id, &mail, &cleanup, 106)
        .await
        .is_err());
}

#[tokio::test]
async fn send_grant_requires_approval_is_persisted_and_cannot_upgrade_existing_proofs() {
    let store = crate::Store::in_memory().await.unwrap();
    let (mail, cleanup, mv, cv) = secrets();
    let grants = [RemoteCapability::MailRead, RemoteCapability::MailSend];
    let p = store
        .start_remote_pairing("send client", &grants, &mv, &cv, 100)
        .await
        .unwrap();
    assert_eq!(p.capabilities, grants);
    let reordered = store
        .start_remote_pairing(
            "send client",
            &[RemoteCapability::MailSend, RemoteCapability::MailRead],
            &mv,
            &cv,
            100,
        )
        .await
        .unwrap();
    assert_eq!(reordered.request_id, p.request_id);
    assert_eq!(reordered.capabilities, grants);
    assert!(store
        .claim_remote_pairing(&p.request_id, &mail, &cleanup, 101)
        .await
        .is_err());
    let preview = store
        .approve_remote_pairing(&p.request_id, true, 102)
        .await
        .unwrap();
    assert_eq!(preview.capabilities, grants);
    assert!(!preview.approved);
    assert!(store
        .start_remote_pairing("send client", &[RemoteCapability::MailRead], &mv, &cv, 102)
        .await
        .is_err());
    store
        .approve_remote_pairing(&p.request_id, false, 103)
        .await
        .unwrap();
    let client = store
        .claim_remote_pairing(&p.request_id, &mail, &cleanup, 104)
        .await
        .unwrap();
    assert_eq!(
        store
            .authenticate_remote_client(&client.client_id, &mail, 105)
            .await
            .unwrap()
            .capabilities,
        grants
    );
    assert_eq!(
        store
            .claim_remote_pairing(&p.request_id, &mail, &cleanup, 105)
            .await
            .unwrap()
            .client_id,
        client.client_id
    );
    assert!(store
        .authenticate_remote_client(&client.client_id, &mail, client.expires_at)
        .await
        .is_err());
    store
        .revoke_remote_client(&client.client_id, false, 106)
        .await
        .unwrap();
    assert!(store
        .authenticate_remote_client(&client.client_id, &mail, 107)
        .await
        .is_err());
}

#[tokio::test]
async fn legacy_read_grant_remains_read_only_and_rejects_send_only_or_duplicate_grants() {
    let store = crate::Store::in_memory().await.unwrap();
    let (_, _, mv, cv) = secrets();
    for grants in [
        vec![RemoteCapability::MailSend],
        vec![
            RemoteCapability::MailRead,
            RemoteCapability::MailSend,
            RemoteCapability::MailSend,
        ],
    ] {
        assert!(store
            .start_remote_pairing("invalid", &grants, &mv, &cv, 100)
            .await
            .is_err());
    }
    let p = start(&store, 100).await;
    assert_eq!(p.capabilities, [RemoteCapability::MailRead]);
    assert!(store
        .start_remote_pairing(
            "fixture",
            &[RemoteCapability::MailRead, RemoteCapability::MailSend],
            &mv,
            &cv,
            101
        )
        .await
        .is_err());
    let allowed: bool =
        sqlx::query_scalar("SELECT allow_send FROM remote_pairings WHERE request_id=?")
            .bind(&p.request_id)
            .fetch_one(store.reader())
            .await
            .unwrap();
    assert!(!allowed);
}

#[tokio::test]
async fn admin_grant_comes_only_from_host_keys_or_host_grants_and_never_from_pairing() {
    let store = crate::Store::in_memory().await.unwrap();
    let now = chrono::Utc::now().timestamp();
    let (_, _, mv, cv) = secrets();
    assert!(store
        .start_remote_pairing(
            "admin pairing",
            &[RemoteCapability::MailRead, RemoteCapability::RemoteAdmin],
            &mv,
            &cv,
            now,
        )
        .await
        .is_err());
    assert!(store
        .create_remote_access_key("no read", &[RemoteCapability::RemoteAdmin], now)
        .await
        .is_err());
    let (admin, admin_key) = store
        .create_remote_access_key(
            "admin phone",
            &[RemoteCapability::MailRead, RemoteCapability::RemoteAdmin],
            now,
        )
        .await
        .unwrap();
    assert_eq!(
        admin.capabilities,
        vec![RemoteCapability::MailRead, RemoteCapability::RemoteAdmin]
    );
    let (_, admin_secret) = admin_key.expose().split_once(':').unwrap();
    let admin_secret = RemoteSecret::new(admin_secret.into());
    assert!(store
        .authenticate_remote_client(&admin.client_id, &admin_secret, now + 1)
        .await
        .unwrap()
        .capabilities
        .contains(&RemoteCapability::RemoteAdmin));
    let (session, session_secret, _) = store
        .claim_browser_key_replacing(&admin.client_id, &admin_secret, None, now + 2)
        .await
        .unwrap();
    assert!(store
        .authenticate_remote_client(&session, &session_secret, now + 3)
        .await
        .unwrap()
        .capabilities
        .contains(&RemoteCapability::RemoteAdmin));

    let (reader, reader_key) = store
        .create_remote_access_key("reader", &[RemoteCapability::MailRead], now)
        .await
        .unwrap();
    let (_, reader_secret) = reader_key.expose().split_once(':').unwrap();
    let reader_secret = RemoteSecret::new(reader_secret.into());
    let preview = store
        .grant_remote_client(
            &reader.client_id,
            &[RemoteCapability::MailTriage, RemoteCapability::RemoteAdmin],
            true,
            now + 4,
        )
        .await
        .unwrap();
    assert_eq!(
        preview.capabilities,
        vec![
            RemoteCapability::MailRead,
            RemoteCapability::MailTriage,
            RemoteCapability::RemoteAdmin
        ]
    );
    assert_eq!(
        store
            .authenticate_remote_client(&reader.client_id, &reader_secret, now + 5)
            .await
            .unwrap()
            .capabilities,
        vec![RemoteCapability::MailRead]
    );
    store
        .grant_remote_client(
            &reader.client_id,
            &[RemoteCapability::RemoteAdmin],
            false,
            now + 6,
        )
        .await
        .unwrap();
    assert_eq!(
        store
            .authenticate_remote_client(&reader.client_id, &reader_secret, now + 7)
            .await
            .unwrap()
            .capabilities,
        vec![RemoteCapability::MailRead, RemoteCapability::RemoteAdmin]
    );
    assert!(store
        .grant_remote_client(&reader.client_id, &[], false, now + 8)
        .await
        .is_err());
    assert!(store
        .grant_remote_client("missing", &[RemoteCapability::MailSend], false, now + 8)
        .await
        .is_err());
    store
        .revoke_remote_client(&reader.client_id, false, now + 9)
        .await
        .unwrap();
    assert!(store
        .grant_remote_client(
            &reader.client_id,
            &[RemoteCapability::MailSend],
            false,
            now + 10
        )
        .await
        .is_err());
}
#[tokio::test]
async fn target_state_tells_missing_expired_and_locked_requests_apart() {
    let store = crate::Store::in_memory().await.unwrap();
    let pairing = start(&store, 100).await;
    let id = pairing.request_id.as_str();
    assert_eq!(
        store
            .remote_target_state(RemoteTarget::Pairing(id), 101)
            .await
            .unwrap(),
        RemoteTargetState::Live
    );
    assert_eq!(
        store
            .remote_target_state(RemoteTarget::Pairing(id), 100 + PAIRING_TTL_SECONDS)
            .await
            .unwrap(),
        RemoteTargetState::Expired
    );
    assert_eq!(
        store
            .remote_target_state(RemoteTarget::Pairing("missing"), 101)
            .await
            .unwrap(),
        RemoteTargetState::Missing
    );
    sqlx::query("UPDATE remote_pairings SET failed_attempts=? WHERE request_id=?")
        .bind(MAX_CLAIM_FAILURES)
        .bind(id)
        .execute(store.writer())
        .await
        .unwrap();
    assert_eq!(
        store
            .remote_target_state(RemoteTarget::Pairing(id), 101)
            .await
            .unwrap(),
        RemoteTargetState::Locked
    );
    let (approval, _) = store.start_browser_approval("Safari", 100).await.unwrap();
    assert_eq!(
        store
            .remote_target_state(
                RemoteTarget::BrowserApproval(&approval.request_id),
                100 + 300
            )
            .await
            .unwrap(),
        RemoteTargetState::Expired
    );
    let (client, _) = store
        .create_remote_access_key("key", &[RemoteCapability::MailRead], 100)
        .await
        .unwrap();
    assert_eq!(
        store
            .remote_target_state(RemoteTarget::Client(&client.client_id), 101)
            .await
            .unwrap(),
        RemoteTargetState::Live
    );
    assert_eq!(
        store
            .remote_target_state(RemoteTarget::Passkey("missing"), 101)
            .await
            .unwrap(),
        RemoteTargetState::Missing
    );
}
