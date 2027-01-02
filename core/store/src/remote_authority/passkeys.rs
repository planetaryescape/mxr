use super::{denied, matches, valid_owner, verifier};
use mxr_core::{
    PendingBrowserApproval, RegisteredClient, RemoteBrowserSession, RemoteCapability,
    RemotePasskeyRecord, RemotePasskeyStored, RemoteSecret,
};
use sqlx::{Row, Sqlite, Transaction};

const SESSION_TTL: i64 = 30 * 24 * 60 * 60;
const APPROVAL_TTL: i64 = 300;
const QR_TICKET_TTL: i64 = 120;
const MAX_PASSKEYS: i64 = 32;
const MAX_OWNER_SESSIONS: i64 = 32;
const MAX_PENDING_APPROVALS: i64 = 16;
const MAX_QR_TICKETS: i64 = 8;
const CODE_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

#[derive(Debug, Clone)]
pub enum BrowserApprovalPoll {
    Pending,
    Approved {
        session_id: String,
        mail_secret: RemoteSecret,
        expires_at: i64,
    },
    Expired,
}

fn secret() -> Result<RemoteSecret, sqlx::Error> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| denied())?;
    Ok(RemoteSecret::new(base16ct::lower::encode_string(&bytes)))
}

fn approval_code() -> Result<String, sqlx::Error> {
    let mut bytes = [0u8; 8];
    getrandom::fill(&mut bytes).map_err(|_| denied())?;
    let chars: Vec<char> = bytes
        .iter()
        .map(|b| CODE_ALPHABET[(*b as usize) % CODE_ALPHABET.len()] as char)
        .collect();
    let left: String = chars[..4].iter().collect();
    let right: String = chars[4..].iter().collect();
    Ok(format!("{left}-{right}"))
}

fn valid_b64url(value: &str, max_len: usize) -> bool {
    !value.is_empty()
        && value.len() <= max_len
        && value.len() % 4 != 1
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn clean_label(input: &str, fallback: &str) -> String {
    let trimmed: String = input
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(80)
        .collect();
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed
    }
}

fn passkey_from_row(row: &sqlx::sqlite::SqliteRow) -> RemotePasskeyStored {
    let transports_json: String = row.get("transports_json");
    let transports: Vec<String> = serde_json::from_str(&transports_json).unwrap_or_default();
    RemotePasskeyStored {
        record: RemotePasskeyRecord {
            credential_id: row.get("credential_id"),
            user_id: row.get("user_id"),
            name: row.get("name"),
            aaguid: row.get("aaguid"),
            device_type: row.get("device_type"),
            backed_up: row.get::<bool, _>("backed_up"),
            transports,
            created_at: row.get("created_at"),
            last_used_at: row.get("last_used_at"),
        },
        passkey_json: row.get("passkey_json"),
    }
}

fn approval_from_row(row: &sqlx::sqlite::SqliteRow) -> PendingBrowserApproval {
    PendingBrowserApproval {
        request_id: row.get("request_id"),
        code: row.get("code"),
        device_name: row.get("device_name"),
        approved: row.get("approved"),
        created_at: row.get("created_at"),
        expires_at: row.get("expires_at"),
    }
}

fn browser_session_from_row(row: &sqlx::sqlite::SqliteRow) -> RemoteBrowserSession {
    let session_id: String = row.get("session_id");
    let created_at = row
        .get::<Option<i64>, _>("created_at")
        .or_else(|| {
            let (seconds, _) = uuid::Uuid::parse_str(&session_id)
                .ok()?
                .get_timestamp()?
                .to_unix();
            i64::try_from(seconds).ok()
        })
        .unwrap_or_default();
    RemoteBrowserSession {
        label: row.get("label"),
        passkey_id: row.get("passkey_id"),
        parent_client_id: row.get("parent_client_id"),
        created_at,
        expires_at: row.get("expires_at"),
        session_id,
    }
}

async fn ensure_owner(tx: &mut Transaction<'_, Sqlite>) -> Result<(), sqlx::Error> {
    let (workspace_id, recovery_generation): (String, String) = sqlx::query_as(
        "SELECT workspace_id, recovery_generation FROM archive_workspace WHERE singleton=1",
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
            "DELETE FROM remote_qr_tickets; DELETE FROM remote_browser_approvals; DELETE FROM remote_passkey_sessions; DELETE FROM remote_passkeys; DELETE FROM remote_clients; DELETE FROM remote_pairings; DELETE FROM remote_pairing_retirements; DELETE FROM remote_host;",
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

async fn insert_owner_session(
    tx: &mut Transaction<'_, Sqlite>,
    passkey_id: Option<&str>,
    label: &str,
    previous: Option<&(String, RemoteSecret)>,
    now: i64,
) -> Result<(String, RemoteSecret, i64), sqlx::Error> {
    sqlx::query("DELETE FROM remote_passkey_sessions WHERE expires_at<=?")
        .bind(now)
        .execute(&mut **tx)
        .await?;
    if let Some((id, mail)) = previous {
        if let (Some(id), Ok(proof)) = (id.strip_prefix("browser:"), verifier(mail)) {
            sqlx::query(
                "DELETE FROM remote_passkey_sessions WHERE session_id=? AND mail_verifier=?",
            )
            .bind(id)
            .bind(&proof)
            .execute(&mut **tx)
            .await?;
            sqlx::query(
                "DELETE FROM remote_browser_sessions WHERE session_id=? AND mail_verifier=?",
            )
            .bind(id)
            .bind(proof)
            .execute(&mut **tx)
            .await?;
        }
    }
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM remote_passkey_sessions")
        .fetch_one(&mut **tx)
        .await?;
    if count >= MAX_OWNER_SESSIONS {
        let excess = count - MAX_OWNER_SESSIONS + 1;
        sqlx::query(
            "DELETE FROM remote_passkey_sessions WHERE session_id IN (SELECT session_id FROM remote_passkey_sessions ORDER BY created_at ASC LIMIT ?)",
        )
        .bind(excess)
        .execute(&mut **tx)
        .await?;
    }
    let session_id = uuid::Uuid::now_v7().to_string();
    let mail = secret()?;
    let expires = now + SESSION_TTL;
    let label = clean_label(label, "Browser");
    sqlx::query(
        "INSERT INTO remote_passkey_sessions(session_id, mail_verifier, passkey_id, label, created_at, expires_at) VALUES(?,?,?,?,?,?)",
    )
    .bind(&session_id)
    .bind(verifier(&mail)?)
    .bind(passkey_id)
    .bind(label)
    .bind(now)
    .bind(expires)
    .execute(&mut **tx)
    .await?;
    Ok((format!("browser:{session_id}"), mail, expires))
}

impl crate::Store {
    pub async fn list_remote_passkeys(&self) -> Result<Vec<RemotePasskeyStored>, sqlx::Error> {
        let rows = sqlx::query("SELECT * FROM remote_passkeys ORDER BY created_at DESC")
            .fetch_all(self.reader())
            .await?;
        Ok(rows.iter().map(passkey_from_row).collect())
    }

    pub async fn get_remote_passkey(
        &self,
        credential_id: &str,
    ) -> Result<Option<RemotePasskeyStored>, sqlx::Error> {
        let row = sqlx::query("SELECT * FROM remote_passkeys WHERE credential_id=?")
            .bind(credential_id)
            .fetch_optional(self.reader())
            .await?;
        Ok(row.as_ref().map(passkey_from_row))
    }

    pub async fn has_remote_passkeys(&self) -> Result<bool, sqlx::Error> {
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM remote_passkeys)")
            .fetch_one(self.reader())
            .await
    }

    pub async fn register_remote_passkey(
        &self,
        record: &RemotePasskeyRecord,
        passkey_json: &str,
        now: i64,
    ) -> Result<RemotePasskeyRecord, sqlx::Error> {
        if !valid_b64url(&record.credential_id, 1364)
            || !valid_b64url(&record.user_id, 512)
            || passkey_json.is_empty()
            || passkey_json.len() > 65_536
        {
            return Err(denied());
        }
        self.archive_workspace().await?;
        let mut tx = self.writer().begin().await?;
        ensure_owner(&mut tx).await?;
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM remote_passkeys")
            .fetch_one(&mut *tx)
            .await?;
        if count >= MAX_PASSKEYS {
            return Err(sqlx::Error::Protocol(
                "Maximum number of passkeys reached".into(),
            ));
        }
        let name = clean_label(&record.name, "Passkey");
        let transports_json =
            serde_json::to_string(&record.transports).unwrap_or_else(|_| "[]".into());
        sqlx::query(
            "INSERT INTO remote_passkeys(credential_id, user_id, name, aaguid, device_type, backed_up, transports_json, passkey_json, created_at, last_used_at) VALUES(?,?,?,?,?,?,?,?,?,NULL)",
        )
        .bind(&record.credential_id)
        .bind(&record.user_id)
        .bind(&name)
        .bind(&record.aaguid)
        .bind(&record.device_type)
        .bind(record.backed_up)
        .bind(&transports_json)
        .bind(passkey_json)
        .bind(now)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(RemotePasskeyRecord {
            name,
            created_at: now,
            last_used_at: None,
            ..record.clone()
        })
    }

    pub async fn complete_passkey_auth(
        &self,
        credential_id: &str,
        expected_passkey_json: &str,
        passkey_json: &str,
        backed_up: bool,
        replace_session: Option<&(String, RemoteSecret)>,
        now: i64,
    ) -> Result<(String, RemoteSecret, i64), sqlx::Error> {
        let mut tx = self.writer().begin().await?;
        valid_owner(&mut tx).await?;
        let name: String =
            sqlx::query_scalar("SELECT name FROM remote_passkeys WHERE credential_id=?")
                .bind(credential_id)
                .fetch_optional(&mut *tx)
                .await?
                .ok_or_else(denied)?;
        let updated = sqlx::query(
            "UPDATE remote_passkeys SET passkey_json=?, backed_up=?, last_used_at=? WHERE credential_id=? AND passkey_json=?",
        )
        .bind(passkey_json)
        .bind(backed_up)
        .bind(now)
        .bind(credential_id)
        .bind(expected_passkey_json)
        .execute(&mut *tx)
        .await?;
        if updated.rows_affected() == 0 {
            return Err(sqlx::Error::Protocol(
                "Passkey state changed concurrently; retry sign-in".into(),
            ));
        }
        let session =
            insert_owner_session(&mut tx, Some(credential_id), &name, replace_session, now).await?;
        tx.commit().await?;
        Ok(session)
    }

    pub async fn list_browser_sessions(
        &self,
        now: i64,
    ) -> Result<Vec<RemoteBrowserSession>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT session_id, label, passkey_id, NULL AS parent_client_id, created_at, expires_at
             FROM remote_passkey_sessions o WHERE expires_at>?1
               AND (passkey_id IS NULL OR EXISTS(SELECT 1 FROM remote_passkeys k WHERE k.credential_id=o.passkey_id))
             UNION ALL
             SELECT s.session_id, p.name, NULL, s.parent_client_id, NULL, s.expires_at
             FROM remote_browser_sessions s JOIN remote_clients p ON p.client_id=s.parent_client_id
             WHERE s.expires_at>?1 AND p.revoked_at IS NULL AND p.expires_at>?1",
        )
        .bind(now)
        .fetch_all(self.reader())
        .await?;
        let mut sessions: Vec<_> = rows.iter().map(browser_session_from_row).collect();
        sessions.sort_by(|a, b| (b.created_at, &b.session_id).cmp(&(a.created_at, &a.session_id)));
        Ok(sessions)
    }

    pub async fn end_browser_session(
        &self,
        session_id: &str,
        now: i64,
    ) -> Result<Option<RemoteBrowserSession>, sqlx::Error> {
        let Some(session) = self
            .list_browser_sessions(now)
            .await?
            .into_iter()
            .find(|session| session.session_id == session_id)
        else {
            return Ok(None);
        };
        let mut tx = self.writer().begin().await?;
        sqlx::query("DELETE FROM remote_passkey_sessions WHERE session_id=?")
            .bind(session_id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM remote_browser_sessions WHERE session_id=?")
            .bind(session_id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(Some(session))
    }

    pub async fn revoke_browser_session(
        &self,
        session_id: &str,
        mail: &RemoteSecret,
    ) -> Result<(), sqlx::Error> {
        let Some(raw_id) = session_id.strip_prefix("browser:") else {
            return Err(denied());
        };
        let proof = verifier(mail)?;
        let mut tx = self.writer().begin().await?;
        sqlx::query("DELETE FROM remote_passkey_sessions WHERE session_id=? AND mail_verifier=?")
            .bind(raw_id)
            .bind(&proof)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM remote_browser_sessions WHERE session_id=? AND mail_verifier=?")
            .bind(raw_id)
            .bind(proof)
            .execute(&mut *tx)
            .await?;
        tx.commit().await
    }

    pub async fn rename_remote_passkey(
        &self,
        credential_id: &str,
        name: &str,
    ) -> Result<RemotePasskeyRecord, sqlx::Error> {
        let cleaned = clean_label(name, "");
        if cleaned.is_empty() {
            return Err(denied());
        }
        let mut tx = self.writer().begin().await?;
        valid_owner(&mut tx).await?;
        let result = sqlx::query("UPDATE remote_passkeys SET name=? WHERE credential_id=?")
            .bind(&cleaned)
            .bind(credential_id)
            .execute(&mut *tx)
            .await?;
        if result.rows_affected() == 0 {
            return Err(denied());
        }
        let row = sqlx::query("SELECT * FROM remote_passkeys WHERE credential_id=?")
            .bind(credential_id)
            .fetch_one(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(passkey_from_row(&row).record)
    }

    pub async fn delete_remote_passkey(&self, credential_id: &str) -> Result<(), sqlx::Error> {
        let mut tx = self.writer().begin().await?;
        valid_owner(&mut tx).await?;
        let result = sqlx::query("DELETE FROM remote_passkeys WHERE credential_id=?")
            .bind(credential_id)
            .execute(&mut *tx)
            .await?;
        if result.rows_affected() == 0 {
            return Err(denied());
        }
        tx.commit().await
    }

    pub(super) async fn authenticate_owner_browser_session(
        &self,
        session_id: &str,
        mail: &RemoteSecret,
        now: i64,
    ) -> Result<RegisteredClient, sqlx::Error> {
        let proof = verifier(mail)?;
        let row = sqlx::query(
            "SELECT s.session_id, s.mail_verifier, s.passkey_id, s.label, s.created_at, s.expires_at
             FROM remote_passkey_sessions s
             WHERE s.session_id=?1 AND s.expires_at>?2
               AND (s.passkey_id IS NULL OR EXISTS(SELECT 1 FROM remote_passkeys p WHERE p.credential_id=s.passkey_id))
               AND EXISTS (SELECT 1 FROM remote_host h JOIN archive_workspace w
                   ON w.singleton=h.singleton AND w.workspace_id=h.workspace_id
                   AND w.recovery_generation=h.recovery_generation)
               AND NOT EXISTS (SELECT 1 FROM restore_recovery WHERE pending=1)",
        )
        .bind(session_id)
        .bind(now)
        .fetch_optional(self.reader())
        .await?
        .ok_or_else(denied)?;
        if !matches(&row.get::<String, _>("mail_verifier"), &proof) {
            return Err(denied());
        }
        let owner_id = match row.get::<Option<String>, _>("passkey_id") {
            Some(passkey_id) => format!("host-passkey:{passkey_id}"),
            None => format!("host-browser:{session_id}"),
        };
        Ok(RegisteredClient {
            capabilities: vec![
                RemoteCapability::MailRead,
                RemoteCapability::MailSend,
                RemoteCapability::MailTriage,
                RemoteCapability::MailAi,
            ],
            client_id: owner_id,
            name: row.get("label"),
            created_at: row.get("created_at"),
            expires_at: row.get("expires_at"),
            revoked_at: None,
        })
    }

    pub async fn start_browser_approval(
        &self,
        device_name: &str,
        now: i64,
    ) -> Result<(PendingBrowserApproval, RemoteSecret), sqlx::Error> {
        self.archive_workspace().await?;
        let mut tx = self.writer().begin().await?;
        ensure_owner(&mut tx).await?;
        sqlx::query("DELETE FROM remote_browser_approvals WHERE expires_at<=?")
            .bind(now)
            .execute(&mut *tx)
            .await?;
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM remote_browser_approvals")
            .fetch_one(&mut *tx)
            .await?;
        if count >= MAX_PENDING_APPROVALS {
            let excess = count - MAX_PENDING_APPROVALS + 1;
            sqlx::query(
                "DELETE FROM remote_browser_approvals WHERE request_id IN (SELECT request_id FROM remote_browser_approvals WHERE approved=0 ORDER BY created_at ASC LIMIT ?)",
            )
            .bind(excess)
            .execute(&mut *tx)
            .await?;
            let remaining: i64 =
                sqlx::query_scalar("SELECT COUNT(*) FROM remote_browser_approvals")
                    .fetch_one(&mut *tx)
                    .await?;
            if remaining >= MAX_PENDING_APPROVALS {
                return Err(sqlx::Error::Protocol(
                    "Too many pending browser sign-in requests; wait for expiry".into(),
                ));
            }
        }
        let request_id = uuid::Uuid::now_v7().to_string();
        let code = approval_code()?;
        let claim_secret = secret()?;
        let device_name = clean_label(device_name, "Browser");
        let expires_at = now + APPROVAL_TTL;
        sqlx::query(
            "INSERT INTO remote_browser_approvals(request_id, code, device_name, claim_verifier, approved, approved_by, expires_at, created_at) VALUES(?,?,?,?,0,NULL,?,?)",
        )
        .bind(&request_id)
        .bind(&code)
        .bind(&device_name)
        .bind(verifier(&claim_secret)?)
        .bind(expires_at)
        .bind(now)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok((
            PendingBrowserApproval {
                request_id,
                code,
                device_name,
                approved: false,
                created_at: now,
                expires_at,
            },
            claim_secret,
        ))
    }

    pub async fn list_browser_approvals(
        &self,
        now: i64,
    ) -> Result<Vec<PendingBrowserApproval>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT * FROM remote_browser_approvals WHERE expires_at>? ORDER BY created_at DESC",
        )
        .bind(now)
        .fetch_all(self.reader())
        .await?;
        Ok(rows.iter().map(approval_from_row).collect())
    }

    pub async fn approve_browser_approval(
        &self,
        request_id: &str,
        approved_by: &str,
        now: i64,
    ) -> Result<PendingBrowserApproval, sqlx::Error> {
        self.approve_browser_approval_as(request_id, approved_by, None, now)
            .await
    }

    /// A device's approval makes the new browser session that device's child.
    pub async fn approve_browser_approval_for_client(
        &self,
        request_id: &str,
        client: &RegisteredClient,
        now: i64,
    ) -> Result<PendingBrowserApproval, sqlx::Error> {
        self.approve_browser_approval_as(request_id, &client.name, Some(&client.client_id), now)
            .await
    }

    async fn approve_browser_approval_as(
        &self,
        request_id: &str,
        approved_by: &str,
        parent_client_id: Option<&str>,
        now: i64,
    ) -> Result<PendingBrowserApproval, sqlx::Error> {
        let mut tx = self.writer().begin().await?;
        valid_owner(&mut tx).await?;
        let row = sqlx::query(
            "SELECT * FROM remote_browser_approvals WHERE request_id=? AND expires_at>?",
        )
        .bind(request_id)
        .bind(now)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(denied)?;
        let mut approval = approval_from_row(&row);
        sqlx::query(
            "UPDATE remote_browser_approvals SET approved=1, approved_by=?, approved_by_client_id=? WHERE request_id=?",
        )
        .bind(clean_label(approved_by, "owner"))
        .bind(parent_client_id)
        .bind(request_id)
        .execute(&mut *tx)
        .await?;
        approval.approved = true;
        tx.commit().await?;
        Ok(approval)
    }

    pub async fn reject_browser_approval(&self, request_id: &str) -> Result<(), sqlx::Error> {
        let mut tx = self.writer().begin().await?;
        valid_owner(&mut tx).await?;
        sqlx::query("DELETE FROM remote_browser_approvals WHERE request_id=?")
            .bind(request_id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await
    }

    pub async fn cancel_browser_approval(
        &self,
        request_id: &str,
        claim_secret: &RemoteSecret,
    ) -> Result<(), sqlx::Error> {
        let proof = verifier(claim_secret)?;
        let mut tx = self.writer().begin().await?;
        valid_owner(&mut tx).await?;
        sqlx::query("DELETE FROM remote_browser_approvals WHERE request_id=? AND claim_verifier=?")
            .bind(request_id)
            .bind(proof)
            .execute(&mut *tx)
            .await?;
        tx.commit().await
    }

    pub async fn reject_remote_pairing(&self, request_id: &str) -> Result<(), sqlx::Error> {
        let mut tx = self.writer().begin().await?;
        valid_owner(&mut tx).await?;
        if let Some(cleanup_verifier) = sqlx::query_scalar::<_, String>(
            "SELECT cleanup_verifier FROM remote_pairings WHERE request_id=?",
        )
        .bind(request_id)
        .fetch_optional(&mut *tx)
        .await?
        {
            sqlx::query(
                "INSERT INTO remote_pairing_retirements(cleanup_verifier) VALUES(?) ON CONFLICT DO NOTHING",
            )
            .bind(cleanup_verifier)
            .execute(&mut *tx)
            .await?;
        }
        sqlx::query("DELETE FROM remote_pairings WHERE request_id=?")
            .bind(request_id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await
    }

    pub async fn poll_browser_approval(
        &self,
        request_id: &str,
        claim_secret: &RemoteSecret,
        replace_session: Option<&(String, RemoteSecret)>,
        now: i64,
    ) -> Result<BrowserApprovalPoll, sqlx::Error> {
        let proof = verifier(claim_secret)?;
        let mut tx = self.writer().begin().await?;
        valid_owner(&mut tx).await?;
        sqlx::query("DELETE FROM remote_browser_approvals WHERE expires_at<=?")
            .bind(now)
            .execute(&mut *tx)
            .await?;
        let Some(row) = sqlx::query(
            "SELECT device_name, claim_verifier, approved, approved_by_client_id FROM remote_browser_approvals WHERE request_id=? AND expires_at>?",
        )
        .bind(request_id)
        .bind(now)
        .fetch_optional(&mut *tx)
        .await?
        else {
            tx.commit().await?;
            return Ok(BrowserApprovalPoll::Expired);
        };
        if !matches(&row.get::<String, _>("claim_verifier"), &proof) {
            return Err(denied());
        }
        let approved: bool = row.get("approved");
        if !approved {
            tx.commit().await?;
            return Ok(BrowserApprovalPoll::Pending);
        }
        let device_name: String = row.get("device_name");
        let parent: Option<String> = row.get("approved_by_client_id");
        sqlx::query("DELETE FROM remote_browser_approvals WHERE request_id=?")
            .bind(request_id)
            .execute(&mut *tx)
            .await?;
        let (session_id, mail_secret, expires_at) = match parent {
            Some(parent) => {
                let Some(session) = super::browser::insert_device_child_session(
                    &mut tx,
                    &parent,
                    replace_session,
                    now,
                )
                .await?
                else {
                    tx.commit().await?;
                    return Ok(BrowserApprovalPoll::Expired);
                };
                session
            }
            None => insert_owner_session(&mut tx, None, &device_name, replace_session, now).await?,
        };
        tx.commit().await?;
        Ok(BrowserApprovalPoll::Approved {
            session_id,
            mail_secret,
            expires_at,
        })
    }

    pub async fn issue_qr_ticket(
        &self,
        created_by: &str,
        now: i64,
    ) -> Result<(RemoteSecret, i64), sqlx::Error> {
        self.archive_workspace().await?;
        let mut tx = self.writer().begin().await?;
        ensure_owner(&mut tx).await?;
        sqlx::query("DELETE FROM remote_qr_tickets WHERE expires_at<=?")
            .bind(now)
            .execute(&mut *tx)
            .await?;
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM remote_qr_tickets")
            .fetch_one(&mut *tx)
            .await?;
        if count >= MAX_QR_TICKETS {
            let excess = count - MAX_QR_TICKETS + 1;
            sqlx::query(
                "DELETE FROM remote_qr_tickets WHERE ticket_verifier IN (SELECT ticket_verifier FROM remote_qr_tickets ORDER BY expires_at ASC LIMIT ?)",
            )
            .bind(excess)
            .execute(&mut *tx)
            .await?;
        }
        let ticket = secret()?;
        let expires_at = now + QR_TICKET_TTL;
        sqlx::query(
            "INSERT INTO remote_qr_tickets(ticket_verifier, created_by, expires_at) VALUES(?,?,?)",
        )
        .bind(verifier(&ticket)?)
        .bind(clean_label(created_by, "owner"))
        .bind(expires_at)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok((ticket, expires_at))
    }

    pub async fn claim_qr_ticket(
        &self,
        ticket: &RemoteSecret,
        label: &str,
        replace_session: Option<&(String, RemoteSecret)>,
        now: i64,
    ) -> Result<(String, RemoteSecret, i64), sqlx::Error> {
        let proof = verifier(ticket)?;
        let mut tx = self.writer().begin().await?;
        valid_owner(&mut tx).await?;
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM remote_qr_tickets WHERE ticket_verifier=? AND expires_at>?)",
        )
        .bind(&proof)
        .bind(now)
        .fetch_one(&mut *tx)
        .await?;
        if !exists {
            return Err(denied());
        }
        sqlx::query("DELETE FROM remote_qr_tickets WHERE ticket_verifier=?")
            .bind(proof)
            .execute(&mut *tx)
            .await?;
        let session = insert_owner_session(&mut tx, None, label, replace_session, now).await?;
        tx.commit().await?;
        Ok(session)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_passkey(id: &str) -> RemotePasskeyRecord {
        RemotePasskeyRecord {
            credential_id: id.into(),
            user_id: "AQIDBAUGBwgJCgsMDQ4PEA".into(),
            name: "MacBook Touch ID".into(),
            aaguid: "fbfc3007-154e-4ecc-8c0b-6e020557d7bd".into(),
            device_type: "multiDevice".into(),
            backed_up: true,
            transports: vec!["internal".into(), "hybrid".into()],
            created_at: 0,
            last_used_at: None,
        }
    }

    #[tokio::test]
    async fn passkey_lifecycle_and_cascade_session_revocation() {
        let store = crate::Store::in_memory().await.unwrap();
        assert!(!store.has_remote_passkeys().await.unwrap());
        let saved = store
            .register_remote_passkey(&sample_passkey("Y3JlZC0x"), "{\"cred\":1}", 100)
            .await
            .unwrap();
        assert_eq!(saved.name, "MacBook Touch ID");
        assert!(store.has_remote_passkeys().await.unwrap());
        let (session_id, secret, expires) = store
            .complete_passkey_auth("Y3JlZC0x", "{\"cred\":1}", "{\"cred\":2}", true, None, 105)
            .await
            .unwrap();
        assert!(store
            .complete_passkey_auth("Y3JlZC0x", "{\"cred\":1}", "{\"cred\":3}", true, None, 105)
            .await
            .is_err());
        assert!(session_id.starts_with("browser:"));
        assert!(expires > 105);
        let auth = store
            .authenticate_remote_client(&session_id, &secret, 106)
            .await
            .unwrap();
        assert_eq!(auth.capabilities.len(), 4);
        store
            .revoke_browser_session(&session_id, &secret)
            .await
            .unwrap();
        assert!(store
            .authenticate_remote_client(&session_id, &secret, 106)
            .await
            .is_err());
        let (session2, secret2, _) = store
            .complete_passkey_auth("Y3JlZC0x", "{\"cred\":2}", "{\"cred\":3}", true, None, 106)
            .await
            .unwrap();
        let renamed = store
            .rename_remote_passkey("Y3JlZC0x", "Work Mac")
            .await
            .unwrap();
        assert_eq!(renamed.name, "Work Mac");
        assert_eq!(renamed.last_used_at, Some(106));
        store.delete_remote_passkey("Y3JlZC0x").await.unwrap();
        assert!(store
            .authenticate_remote_client(&session2, &secret2, 107)
            .await
            .is_err());
    }

    #[tokio::test]
    async fn browser_approval_and_qr_ticket_issue_single_use_sessions() {
        let store = crate::Store::in_memory().await.unwrap();
        let (approval, claim_secret) = store
            .start_browser_approval("Safari on iPhone", 200)
            .await
            .unwrap();
        assert_eq!(approval.code.len(), 9);
        assert!(matches!(
            store
                .poll_browser_approval(&approval.request_id, &claim_secret, None, 201)
                .await
                .unwrap(),
            BrowserApprovalPoll::Pending
        ));
        store
            .approve_browser_approval(&approval.request_id, "owner", 202)
            .await
            .unwrap();
        let BrowserApprovalPoll::Approved {
            session_id,
            mail_secret,
            ..
        } = store
            .poll_browser_approval(&approval.request_id, &claim_secret, None, 203)
            .await
            .unwrap()
        else {
            panic!("expected approved browser session");
        };
        assert!(store
            .authenticate_remote_client(&session_id, &mail_secret, 204)
            .await
            .is_ok());
        assert!(matches!(
            store
                .poll_browser_approval(&approval.request_id, &claim_secret, None, 204)
                .await
                .unwrap(),
            BrowserApprovalPoll::Expired
        ));

        let (ticket, _) = store.issue_qr_ticket("owner", 205).await.unwrap();
        let (qr_session, qr_secret, _) = store
            .claim_qr_ticket(&ticket, "iPhone Safari", None, 206)
            .await
            .unwrap();
        assert!(store
            .authenticate_remote_client(&qr_session, &qr_secret, 207)
            .await
            .is_ok());
        assert!(store
            .claim_qr_ticket(&ticket, "Replay", None, 207)
            .await
            .is_err());

        let listed = store.list_browser_sessions(208).await.unwrap();
        assert_eq!(
            listed
                .iter()
                .map(|one| one.label.as_str())
                .collect::<Vec<_>>(),
            ["iPhone Safari", "Safari on iPhone"]
        );
        store
            .end_browser_session(&listed[0].session_id, 208)
            .await
            .unwrap()
            .unwrap();
        assert!(store
            .authenticate_remote_client(&qr_session, &qr_secret, 209)
            .await
            .is_err());
        assert!(store
            .authenticate_remote_client(&session_id, &mail_secret, 209)
            .await
            .is_ok());
    }

    #[tokio::test]
    async fn a_device_approved_browser_session_is_that_devices_child() {
        let store = crate::Store::in_memory().await.unwrap();
        let grants = [
            RemoteCapability::MailRead,
            RemoteCapability::MailSend,
            RemoteCapability::MailTriage,
            RemoteCapability::MailAi,
            RemoteCapability::RemoteAdmin,
        ];
        let (device, _) = store
            .create_remote_access_key("admin phone", &grants, 200)
            .await
            .unwrap();
        let (approval, claim_secret) = store
            .start_browser_approval("Safari on iPad", 201)
            .await
            .unwrap();
        store
            .approve_browser_approval_for_client(&approval.request_id, &device, 202)
            .await
            .unwrap();
        let BrowserApprovalPoll::Approved {
            session_id,
            mail_secret,
            ..
        } = store
            .poll_browser_approval(&approval.request_id, &claim_secret, None, 203)
            .await
            .unwrap()
        else {
            panic!("expected approved browser session");
        };
        let child = store
            .authenticate_remote_client(&session_id, &mail_secret, 204)
            .await
            .unwrap();
        assert_eq!(child.client_id, device.client_id);
        assert_eq!(child.capabilities, device.capabilities);
        let listed = store.list_browser_sessions(204).await.unwrap();
        assert_eq!(listed[0].parent_client_id, Some(device.client_id.clone()));
        assert!(listed[0].created_at > 0);

        let (late, late_secret) = store.start_browser_approval("Firefox", 205).await.unwrap();
        store
            .approve_browser_approval_for_client(&late.request_id, &device, 206)
            .await
            .unwrap();
        store
            .revoke_remote_client(&device.client_id, false, 207)
            .await
            .unwrap();
        assert!(store
            .authenticate_remote_client(&session_id, &mail_secret, 208)
            .await
            .is_err());
        assert!(matches!(
            store
                .poll_browser_approval(&late.request_id, &late_secret, None, 208)
                .await
                .unwrap(),
            BrowserApprovalPoll::Expired
        ));
    }
}
