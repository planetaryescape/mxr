//! Transactional registration authority. A single writer transaction orders claim/revoke.
use mxr_core::{HostAuthority, PendingPairing, RegisteredClient, RemoteCapability, RemoteSecret};
mod browser;
mod passkeys;
pub use passkeys::BrowserApprovalPoll;
use sha2::{Digest, Sha256};
use sqlx::{Row, Sqlite, Transaction};

pub const PAIRING_TTL_SECONDS: i64 = 600;
pub const MAX_PENDING_PAIRINGS: i64 = 16;
pub const MAX_CLAIM_FAILURES: i64 = 5;
pub const MAIL_CREDENTIAL_TTL_SECONDS: i64 = 90 * 24 * 60 * 60;
pub const ACCESS_KEY_TTL_SECONDS: i64 = 10 * 365 * 24 * 60 * 60;
const ACCESS_KEY_PAIRING_PREFIX: &str = "key:";

#[derive(Debug, Clone, Copy)]
pub enum RemoteTarget<'a> {
    Client(&'a str),
    Pairing(&'a str),
    BrowserApproval(&'a str),
    Passkey(&'a str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteTargetState {
    Missing,
    Expired,
    Locked,
    Live,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemotePairingState {
    Waiting,
    Expired,
    Closed,
    Denied,
}

fn denied() -> sqlx::Error {
    sqlx::Error::Protocol("Remote authority denied; inspect pairing or registration state".into())
}
fn valid_hex(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn verifier(secret: &RemoteSecret) -> Result<String, sqlx::Error> {
    if !valid_hex(secret.expose()) {
        return Err(denied());
    }
    Ok(base16ct::lower::encode_string(&Sha256::digest(
        secret.expose().as_bytes(),
    )))
}
fn matches(expected: &str, presented: &str) -> bool {
    constant_time_eq::constant_time_eq(expected.as_bytes(), presented.as_bytes())
}
fn capabilities(row: &sqlx::sqlite::SqliteRow) -> Vec<RemoteCapability> {
    let mut grants = vec![RemoteCapability::MailRead];
    if row.get::<bool, _>("allow_send") {
        grants.push(RemoteCapability::MailSend);
    }
    if row.get::<bool, _>("allow_triage") {
        grants.push(RemoteCapability::MailTriage);
    }
    if row.get::<bool, _>("allow_ai") {
        grants.push(RemoteCapability::MailAi);
    }
    grants
}
fn pairing(row: &sqlx::sqlite::SqliteRow) -> PendingPairing {
    PendingPairing {
        capabilities: capabilities(row),
        request_id: row.get("request_id"),
        name: row.get("name"),
        challenge: row.get("challenge"),
        expires_at: row.get("expires_at"),
        approved: row.get("approved"),
        failed_attempts: row.get::<i64, _>("failed_attempts") as u32,
    }
}
fn client(row: &sqlx::sqlite::SqliteRow) -> RegisteredClient {
    let mut grants = capabilities(row);
    if row.get::<bool, _>("allow_admin") {
        grants.push(RemoteCapability::RemoteAdmin);
    }
    RegisteredClient {
        capabilities: grants,
        client_id: row.get("client_id"),
        name: row.get("name"),
        created_at: row.get("created_at"),
        expires_at: row.get("expires_at"),
        revoked_at: row.get("revoked_at"),
    }
}
async fn valid_owner(tx: &mut Transaction<'_, Sqlite>) -> Result<(), sqlx::Error> {
    let valid: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM remote_host h JOIN archive_workspace w ON w.singleton=h.singleton AND w.workspace_id=h.workspace_id AND w.recovery_generation=h.recovery_generation)").fetch_one(&mut **tx).await?;
    let paused: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM restore_recovery WHERE pending=1)")
            .fetch_one(&mut **tx)
            .await?;
    if !valid || paused {
        return Err(denied());
    }
    Ok(())
}

fn validate_capabilities(
    capabilities: &[RemoteCapability],
) -> Result<Vec<RemoteCapability>, sqlx::Error> {
    let has_read = capabilities.contains(&RemoteCapability::MailRead);
    let has_send = capabilities.contains(&RemoteCapability::MailSend);
    let has_triage = capabilities.contains(&RemoteCapability::MailTriage);
    let has_ai = capabilities.contains(&RemoteCapability::MailAi);
    let has_admin = capabilities.contains(&RemoteCapability::RemoteAdmin);
    if !(has_read
        && capabilities.len()
            == 1 + usize::from(has_send)
                + usize::from(has_triage)
                + usize::from(has_ai)
                + usize::from(has_admin))
    {
        return Err(denied());
    }
    let mut grants = vec![RemoteCapability::MailRead];
    if has_send {
        grants.push(RemoteCapability::MailSend);
    }
    if has_triage {
        grants.push(RemoteCapability::MailTriage);
    }
    if has_ai {
        grants.push(RemoteCapability::MailAi);
    }
    if has_admin {
        grants.push(RemoteCapability::RemoteAdmin);
    }
    Ok(grants)
}

fn validate_client_name(name: &str) -> Result<&str, sqlx::Error> {
    let trimmed = name.trim();
    if trimmed.is_empty() || name.len() > 80 || name.chars().any(char::is_control) {
        return Err(denied());
    }
    Ok(trimmed)
}

fn random_hex_secret() -> Result<RemoteSecret, sqlx::Error> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| denied())?;
    Ok(RemoteSecret::new(base16ct::lower::encode_string(&bytes)))
}

async fn ensure_host_authority(tx: &mut Transaction<'_, Sqlite>) -> Result<(), sqlx::Error> {
    let (workspace_id, recovery_generation): (String, String) = sqlx::query_as(
        "SELECT workspace_id,recovery_generation FROM archive_workspace WHERE singleton=1",
    )
    .fetch_one(&mut **tx)
    .await?;
    let paused: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM restore_recovery WHERE pending=1)")
            .fetch_one(&mut **tx)
            .await?;
    if paused {
        return Err(denied());
    }
    let stale: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM remote_host WHERE workspace_id<>? OR recovery_generation<>?)",
    )
    .bind(&workspace_id)
    .bind(&recovery_generation)
    .fetch_one(&mut **tx)
    .await?;
    if stale {
        sqlx::raw_sql(
            "DELETE FROM remote_clients; DELETE FROM remote_pairings; DELETE FROM remote_pairing_retirements; DELETE FROM remote_host;",
        )
        .execute(&mut **tx)
        .await?;
    }
    sqlx::query("INSERT INTO remote_host VALUES(1,?,?,?) ON CONFLICT(singleton) DO NOTHING")
        .bind(uuid::Uuid::now_v7().to_string())
        .bind(workspace_id)
        .bind(recovery_generation)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

async fn revoke_registration(
    tx: &mut Transaction<'_, Sqlite>,
    id: &str,
    now: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE remote_clients SET revoked_at=COALESCE(revoked_at,?),mail_verifier='',name='' WHERE client_id=?")
        .bind(now).bind(id).execute(&mut **tx).await?;
    sqlx::query("DELETE FROM remote_browser_sessions WHERE parent_client_id=?")
        .bind(id)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

impl crate::Store {
    pub async fn remote_authority_status(&self) -> Result<HostAuthority, sqlx::Error> {
        let owner = self.read_archive_workspace().await?;
        let host_id: Option<String> = sqlx::query_scalar("SELECT h.host_id FROM remote_host h JOIN archive_workspace w ON w.singleton=h.singleton AND w.workspace_id=h.workspace_id AND w.recovery_generation=h.recovery_generation").fetch_optional(self.reader()).await?;
        Ok(HostAuthority {
            host_id,
            workspace_id: owner.as_ref().map(|o| o.0.clone()),
            recovery_generation: owner.map(|o| o.1),
            hosting_available: true,
        })
    }
    pub async fn remote_pairings(&self, now: i64) -> Result<Vec<PendingPairing>, sqlx::Error> {
        let rows = sqlx::query("SELECT * FROM remote_pairings WHERE expires_at>? AND failed_attempts<? ORDER BY request_id").bind(now).bind(MAX_CLAIM_FAILURES).fetch_all(self.reader()).await?;
        Ok(rows.iter().map(pairing).collect())
    }
    /// Why a device-management target cannot be acted on, read without changing it.
    pub async fn remote_target_state(
        &self,
        target: RemoteTarget<'_>,
        now: i64,
    ) -> Result<RemoteTargetState, sqlx::Error> {
        let (sql, id) = match target {
            RemoteTarget::Client(id) => (
                "SELECT 0 AS expired, 0 AS locked FROM remote_clients WHERE client_id=?1",
                id,
            ),
            RemoteTarget::Pairing(id) => (
                "SELECT expires_at<=?2 AS expired, failed_attempts>=?3 AS locked FROM remote_pairings WHERE request_id=?1",
                id,
            ),
            RemoteTarget::BrowserApproval(id) => (
                "SELECT expires_at<=?2 AS expired, 0 AS locked FROM remote_browser_approvals WHERE request_id=?1",
                id,
            ),
            RemoteTarget::Passkey(id) => (
                "SELECT 0 AS expired, 0 AS locked FROM remote_passkeys WHERE credential_id=?1",
                id,
            ),
        };
        let row = sqlx::query(sql)
            .bind(id)
            .bind(now)
            .bind(MAX_CLAIM_FAILURES)
            .fetch_optional(self.reader())
            .await?;
        Ok(match row {
            None => RemoteTargetState::Missing,
            Some(row) if row.get::<bool, _>("locked") => RemoteTargetState::Locked,
            Some(row) if row.get::<bool, _>("expired") => RemoteTargetState::Expired,
            Some(_) => RemoteTargetState::Live,
        })
    }
    pub async fn remote_clients(&self) -> Result<Vec<RegisteredClient>, sqlx::Error> {
        let rows = sqlx::query("SELECT * FROM remote_clients ORDER BY client_id")
            .fetch_all(self.reader())
            .await?;
        Ok(rows.iter().map(client).collect())
    }
    pub async fn remote_access_keys(&self) -> Result<Vec<RegisteredClient>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT * FROM remote_clients WHERE pairing_id LIKE 'key:%' ORDER BY created_at DESC, client_id DESC",
        )
        .fetch_all(self.reader())
        .await?;
        Ok(rows.iter().map(client).collect())
    }
    pub async fn create_remote_access_key(
        &self,
        name: &str,
        capabilities: &[RemoteCapability],
        now: i64,
    ) -> Result<(RegisteredClient, RemoteSecret), sqlx::Error> {
        let trimmed = validate_client_name(name)?;
        let grants = validate_capabilities(capabilities)?;
        self.archive_workspace().await?;
        let mut tx = self.writer().begin().await?;
        ensure_host_authority(&mut tx).await?;
        let client_id = uuid::Uuid::now_v7().to_string();
        let mail_secret = random_hex_secret()?;
        let cleanup_secret = random_hex_secret()?;
        let mail_hash = verifier(&mail_secret)?;
        let cleanup_hash = verifier(&cleanup_secret)?;
        if matches(&mail_hash, &cleanup_hash) {
            return Err(denied());
        }
        let result = RegisteredClient {
            capabilities: grants,
            client_id: client_id.clone(),
            name: trimmed.into(),
            created_at: now,
            expires_at: now + ACCESS_KEY_TTL_SECONDS,
            revoked_at: None,
        };
        let pairing_id = format!("{ACCESS_KEY_PAIRING_PREFIX}{client_id}");
        sqlx::query("INSERT INTO remote_clients(client_id,pairing_id,name,mail_verifier,cleanup_verifier,created_at,expires_at,revoked_at,allow_send,allow_triage,allow_ai,allow_admin) VALUES(?,?,?,?,?,?,?,NULL,?,?,?,?)")
            .bind(&result.client_id)
            .bind(&pairing_id)
            .bind(&result.name)
            .bind(&mail_hash)
            .bind(&cleanup_hash)
            .bind(now)
            .bind(result.expires_at)
            .bind(result.capabilities.contains(&RemoteCapability::MailSend))
            .bind(result.capabilities.contains(&RemoteCapability::MailTriage))
            .bind(result.capabilities.contains(&RemoteCapability::MailAi))
            .bind(result.capabilities.contains(&RemoteCapability::RemoteAdmin))
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        let access_key = RemoteSecret::new(format!("{client_id}:{}", mail_secret.expose()));
        Ok((result, access_key))
    }
    pub async fn start_remote_pairing(
        &self,
        name: &str,
        capabilities: &[RemoteCapability],
        mail: &RemoteSecret,
        cleanup: &RemoteSecret,
        now: i64,
    ) -> Result<PendingPairing, sqlx::Error> {
        let has_read = capabilities.contains(&RemoteCapability::MailRead);
        let has_send = capabilities.contains(&RemoteCapability::MailSend);
        let has_triage = capabilities.contains(&RemoteCapability::MailTriage);
        let has_ai = capabilities.contains(&RemoteCapability::MailAi);
        if !(has_read
            && capabilities.len()
                == 1 + usize::from(has_send) + usize::from(has_triage) + usize::from(has_ai))
            || name.trim().is_empty()
            || name.len() > 80
            || name.chars().any(char::is_control)
            || !valid_hex(mail.expose())
            || !valid_hex(cleanup.expose())
            || matches(mail.expose(), cleanup.expose())
        {
            return Err(denied());
        }
        let mut grants = vec![RemoteCapability::MailRead];
        if has_send {
            grants.push(RemoteCapability::MailSend);
        }
        if has_triage {
            grants.push(RemoteCapability::MailTriage);
        }
        if has_ai {
            grants.push(RemoteCapability::MailAi);
        }
        self.archive_workspace().await?;
        let mut tx = self.writer().begin().await?;
        let (workspace_id, recovery_generation): (String, String) = sqlx::query_as(
            "SELECT workspace_id,recovery_generation FROM archive_workspace WHERE singleton=1",
        )
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query("DELETE FROM remote_pairings WHERE expires_at<=? OR failed_attempts>=?")
            .bind(now)
            .bind(MAX_CLAIM_FAILURES)
            .execute(&mut *tx)
            .await?;
        let paused: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM restore_recovery WHERE pending=1)")
                .fetch_one(&mut *tx)
                .await?;
        if paused {
            return Err(denied());
        }
        let stale:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM remote_host WHERE workspace_id<>? OR recovery_generation<>?)").bind(&workspace_id).bind(&recovery_generation).fetch_one(&mut *tx).await?;
        if stale {
            sqlx::raw_sql(
                "DELETE FROM remote_qr_tickets; DELETE FROM remote_browser_approvals; DELETE FROM remote_passkey_sessions; DELETE FROM remote_passkeys; DELETE FROM remote_clients; DELETE FROM remote_pairings; DELETE FROM remote_pairing_retirements; DELETE FROM remote_host;",
            )
            .execute(&mut *tx)
            .await?;
        }
        if let Some(row) = sqlx::query(
            "SELECT * FROM remote_pairings WHERE mail_verifier=? AND cleanup_verifier=? AND name=?",
        )
        .bind(mail.expose())
        .bind(cleanup.expose())
        .bind(name.trim())
        .fetch_optional(&mut *tx)
        .await?
        {
            let existing = pairing(&row);
            if existing.capabilities != grants {
                return Err(denied());
            }
            tx.commit().await?;
            return Ok(existing);
        }
        let retired: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM remote_pairing_retirements WHERE cleanup_verifier=?)",
        )
        .bind(cleanup.expose())
        .fetch_one(&mut *tx)
        .await?;
        if retired {
            return Err(denied());
        }
        let claimed: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM remote_clients WHERE cleanup_verifier=?)",
        )
        .bind(cleanup.expose())
        .fetch_one(&mut *tx)
        .await?;
        if claimed {
            return Err(denied());
        }
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM remote_pairings")
            .fetch_one(&mut *tx)
            .await?;
        if count >= MAX_PENDING_PAIRINGS {
            return Err(sqlx::Error::Protocol(
                "Too many pending pairings; wait for expiry".into(),
            ));
        }
        sqlx::query("INSERT INTO remote_host VALUES(1,?,?,?) ON CONFLICT(singleton) DO NOTHING")
            .bind(uuid::Uuid::now_v7().to_string())
            .bind(workspace_id)
            .bind(recovery_generation)
            .execute(&mut *tx)
            .await?;
        let request_id = uuid::Uuid::now_v7().to_string();
        let challenge = base16ct::lower::encode_string(&Sha256::digest(
            format!(
                "mxr-pairing-v3:{request_id}:{}:{}:{}:{has_triage}:{has_ai}",
                mail.expose(),
                cleanup.expose(),
                capabilities.contains(&RemoteCapability::MailSend)
            )
            .as_bytes(),
        ));
        sqlx::query("INSERT INTO remote_pairings(request_id,name,challenge,mail_verifier,cleanup_verifier,expires_at,allow_send,allow_triage,allow_ai) VALUES(?,?,?,?,?,?,?,?,?)").bind(&request_id).bind(name.trim()).bind(&challenge).bind(mail.expose()).bind(cleanup.expose()).bind(now+PAIRING_TTL_SECONDS).bind(has_send).bind(has_triage).bind(has_ai).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(PendingPairing {
            capabilities: grants,
            request_id,
            name: name.trim().into(),
            challenge,
            expires_at: now + PAIRING_TTL_SECONDS,
            approved: false,
            failed_attempts: 0,
        })
    }
    pub async fn approve_remote_pairing(
        &self,
        id: &str,
        dry_run: bool,
        now: i64,
    ) -> Result<PendingPairing, sqlx::Error> {
        let mut tx = self.writer().begin().await?;
        valid_owner(&mut tx).await?;
        let row=sqlx::query("SELECT * FROM remote_pairings WHERE request_id=? AND expires_at>? AND failed_attempts<?").bind(id).bind(now).bind(MAX_CLAIM_FAILURES).fetch_optional(&mut *tx).await?.ok_or_else(denied)?;
        let mut result = pairing(&row);
        if !dry_run {
            sqlx::query("UPDATE remote_pairings SET approved=1 WHERE request_id=?")
                .bind(id)
                .execute(&mut *tx)
                .await?;
            result.approved = true;
        }
        tx.commit().await?;
        Ok(result)
    }
    pub async fn claim_remote_pairing(
        &self,
        id: &str,
        mail: &RemoteSecret,
        cleanup: &RemoteSecret,
        now: i64,
    ) -> Result<RegisteredClient, sqlx::Error> {
        let mail = verifier(mail).unwrap_or_default();
        let cleanup = verifier(cleanup).unwrap_or_default();
        let mut tx = self.writer().begin().await?;
        valid_owner(&mut tx).await?;
        if let Some(row) = sqlx::query("SELECT * FROM remote_clients WHERE pairing_id=?")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
        {
            let result = client(&row);
            if result.revoked_at.is_some()
                || result.expires_at <= now
                || !matches(&row.get::<String, _>("mail_verifier"), &mail)
                || !matches(&row.get::<String, _>("cleanup_verifier"), &cleanup)
            {
                return Err(denied());
            }
            tx.commit().await?;
            return Ok(result);
        }
        let row=sqlx::query("SELECT * FROM remote_pairings WHERE request_id=? AND approved=1 AND expires_at>? AND failed_attempts<?").bind(id).bind(now).bind(MAX_CLAIM_FAILURES).fetch_optional(&mut *tx).await?.ok_or_else(denied)?;
        if !matches(&row.get::<String, _>("mail_verifier"), &mail)
            || !matches(&row.get::<String, _>("cleanup_verifier"), &cleanup)
        {
            sqlx::query(
                "UPDATE remote_pairings SET failed_attempts=failed_attempts+1 WHERE request_id=?",
            )
            .bind(id)
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
            return Err(denied());
        }
        let result = RegisteredClient {
            capabilities: capabilities(&row),
            client_id: uuid::Uuid::now_v7().to_string(),
            name: row.get("name"),
            created_at: now,
            expires_at: now + MAIL_CREDENTIAL_TTL_SECONDS,
            revoked_at: None,
        };
        sqlx::query("INSERT INTO remote_clients(client_id,pairing_id,name,mail_verifier,cleanup_verifier,created_at,expires_at,revoked_at,allow_send,allow_triage,allow_ai) VALUES(?,?,?,?,?,?,?,NULL,?,?,?)").bind(&result.client_id).bind(id).bind(&result.name).bind(mail).bind(cleanup).bind(now).bind(result.expires_at).bind(result.capabilities.contains(&RemoteCapability::MailSend)).bind(result.capabilities.contains(&RemoteCapability::MailTriage)).bind(result.capabilities.contains(&RemoteCapability::MailAi)).execute(&mut *tx).await?;
        sqlx::query("DELETE FROM remote_pairings WHERE request_id=?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(result)
    }
    pub async fn remote_pairing_state(
        &self,
        id: &str,
        mail: &RemoteSecret,
        cleanup: &RemoteSecret,
        now: i64,
    ) -> Result<RemotePairingState, sqlx::Error> {
        let mail = verifier(mail)?;
        let cleanup = verifier(cleanup)?;
        valid_owner(&mut self.reader().begin().await?).await?;
        let retired: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM remote_pairing_retirements WHERE cleanup_verifier=?1)
                 OR EXISTS(SELECT 1 FROM remote_clients WHERE cleanup_verifier=?1 AND revoked_at IS NOT NULL)",
        )
        .bind(&cleanup)
        .fetch_one(self.reader())
        .await?;
        if retired {
            return Ok(RemotePairingState::Closed);
        }
        let Some(row) = sqlx::query("SELECT * FROM remote_pairings WHERE request_id=?")
            .bind(id)
            .fetch_optional(self.reader())
            .await?
        else {
            return Ok(RemotePairingState::Denied);
        };
        if !matches(&row.get::<String, _>("mail_verifier"), &mail)
            || !matches(&row.get::<String, _>("cleanup_verifier"), &cleanup)
            || row.get::<i64, _>("failed_attempts") >= MAX_CLAIM_FAILURES
        {
            return Ok(RemotePairingState::Denied);
        }
        if row.get::<i64, _>("expires_at") <= now {
            return Ok(RemotePairingState::Expired);
        }
        Ok(RemotePairingState::Waiting)
    }
    pub async fn authenticate_remote_client(
        &self,
        id: &str,
        mail: &RemoteSecret,
        now: i64,
    ) -> Result<RegisteredClient, sqlx::Error> {
        if let Some(session_id) = id.strip_prefix("browser:") {
            return self
                .authenticate_browser_session(session_id, mail, now)
                .await;
        }
        let mail = verifier(mail)?;
        let row = sqlx::query(
            "SELECT c.* FROM remote_clients c
             WHERE c.client_id=?1 AND c.revoked_at IS NULL AND c.expires_at>?2
               AND EXISTS (SELECT 1 FROM remote_host h JOIN archive_workspace w
                   ON w.singleton=h.singleton AND w.workspace_id=h.workspace_id
                   AND w.recovery_generation=h.recovery_generation)
               AND NOT EXISTS (SELECT 1 FROM restore_recovery WHERE pending=1)",
        )
        .bind(id)
        .bind(now)
        .fetch_optional(self.reader())
        .await?
        .ok_or_else(denied)?;
        if !matches(&row.get::<String, _>("mail_verifier"), &mail) {
            return Err(denied());
        }
        Ok(client(&row))
    }

    pub async fn revoke_remote_client(
        &self,
        id: &str,
        dry_run: bool,
        now: i64,
    ) -> Result<RegisteredClient, sqlx::Error> {
        let mut tx = self.writer().begin().await?;
        let row = sqlx::query("SELECT * FROM remote_clients WHERE client_id=?")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(denied)?;
        let mut result = client(&row);
        if !dry_run {
            revoke_registration(&mut tx, id, now).await?;
            result.revoked_at = Some(result.revoked_at.unwrap_or(now));
        }
        tx.commit().await?;
        Ok(result)
    }
    pub async fn grant_remote_client(
        &self,
        id: &str,
        added: &[RemoteCapability],
        dry_run: bool,
        now: i64,
    ) -> Result<RegisteredClient, sqlx::Error> {
        if added.is_empty() {
            return Err(denied());
        }
        let mut tx = self.writer().begin().await?;
        valid_owner(&mut tx).await?;
        let row = sqlx::query(
            "SELECT * FROM remote_clients WHERE client_id=? AND revoked_at IS NULL AND expires_at>?",
        )
        .bind(id)
        .bind(now)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(denied)?;
        let mut result = client(&row);
        let mut wanted = result.capabilities.clone();
        for capability in added {
            if !wanted.contains(capability) {
                wanted.push(capability.clone());
            }
        }
        result.capabilities = validate_capabilities(&wanted)?;
        if !dry_run {
            sqlx::query("UPDATE remote_clients SET allow_send=?,allow_triage=?,allow_ai=?,allow_admin=? WHERE client_id=?")
                .bind(result.capabilities.contains(&RemoteCapability::MailSend))
                .bind(result.capabilities.contains(&RemoteCapability::MailTriage))
                .bind(result.capabilities.contains(&RemoteCapability::MailAi))
                .bind(result.capabilities.contains(&RemoteCapability::RemoteAdmin))
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(result)
    }
    /// Retire only the pending/claimed registration bound to this installation's cleanup proof.
    /// This is idempotent even when the start/claim acknowledgement was lost.
    pub async fn abandon_remote_pairing(
        &self,
        cleanup: &RemoteSecret,
        now: i64,
    ) -> Result<(), sqlx::Error> {
        let cleanup = verifier(cleanup)?;
        let mut tx = self.writer().begin().await?;
        valid_owner(&mut tx).await?;
        let known: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM remote_pairings WHERE cleanup_verifier=? UNION ALL SELECT 1 FROM remote_clients WHERE cleanup_verifier=? UNION ALL SELECT 1 FROM remote_pairing_retirements WHERE cleanup_verifier=?)").bind(&cleanup).bind(&cleanup).bind(&cleanup).fetch_one(&mut *tx).await?;
        if !known {
            return Err(denied());
        }
        sqlx::query("INSERT INTO remote_pairing_retirements(cleanup_verifier) VALUES(?) ON CONFLICT DO NOTHING").bind(&cleanup).execute(&mut *tx).await?;
        sqlx::query("DELETE FROM remote_pairings WHERE cleanup_verifier=?")
            .bind(&cleanup)
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE remote_clients SET revoked_at=COALESCE(revoked_at,?),mail_verifier='',name='' WHERE cleanup_verifier=?").bind(now).bind(cleanup).execute(&mut *tx).await?;
        tx.commit().await
    }
    pub async fn cleanup_remote_client(
        &self,
        id: &str,
        cleanup: &RemoteSecret,
        now: i64,
    ) -> Result<(), sqlx::Error> {
        let cleanup = verifier(cleanup)?;
        let mut tx = self.writer().begin().await?;
        valid_owner(&mut tx).await?;
        let row = sqlx::query("SELECT cleanup_verifier FROM remote_clients WHERE client_id=?")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(denied)?;
        if !matches(&row.get::<String, _>("cleanup_verifier"), &cleanup) {
            return Err(denied());
        }
        revoke_registration(&mut tx, id, now).await?;
        tx.commit().await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
