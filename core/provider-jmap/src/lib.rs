//! RFC 8620 / RFC 8621 JMAP sync and send provider for mxr.

#![cfg_attr(
    test,
    expect(
        clippy::unwrap_used,
        reason = "tests unwrap fixture setup for direct failures"
    )
)]

pub mod client;
pub mod config;
pub mod cursor;
pub mod parse;

pub use client::{
    extract_method_error, is_cannot_calculate_changes, JmapClient, JmapError, JmapMethodError,
    JmapSession, JMAP_CORE, JMAP_MAIL, JMAP_SUBMISSION,
};
pub use config::{is_loopback_url, validate_jmap_url, JmapConfig};
pub use cursor::JmapCursor;
pub use parse::{map_jmap_role, normalize_angle_bracket_id, parse_email, parse_mailbox};

use async_trait::async_trait;
use chrono::Utc;
use mxr_core::{
    AccountId, Address, Draft, DraftContent, Label, LabelId, LabelKind, MailSendProvider,
    MailSyncProvider, MutateCaps, Mutation, MxrError, PushCaps, Role, SearchCaps, SendFailure,
    SendReceipt, SendSubmissionPhase, SyncBatch, SyncCapabilities, SyncCaps, SyncCursor,
    SyncedMessage,
};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use tokio::sync::RwLock;
use tracing::warn;

const JMAP_PAGE_LIMIT: u32 = 100;
const JMAP_MAX_CHANGES: u32 = 100;

const EMAIL_GET_PROPERTIES: &[&str] = &[
    "id",
    "threadId",
    "mailboxIds",
    "keywords",
    "size",
    "receivedAt",
    "sentAt",
    "messageId",
    "inReplyTo",
    "references",
    "from",
    "to",
    "cc",
    "bcc",
    "replyTo",
    "subject",
    "preview",
    "hasAttachment",
    "textBody",
    "htmlBody",
    "bodyValues",
    "attachments",
];

/// Combined RFC 8620 / RFC 8621 JMAP sync and send provider.
pub struct JmapProvider {
    account_id: AccountId,
    client: JmapClient,
    mailbox_cache: RwLock<Vec<Label>>,
}

impl JmapProvider {
    /// Construct a new JMAP provider after validating `config`.
    pub fn new(account_id: AccountId, config: JmapConfig) -> Result<Self, MxrError> {
        let client = JmapClient::new(config)?;
        Ok(Self {
            account_id,
            client,
            mailbox_cache: RwLock::new(Vec::new()),
        })
    }

    /// Borrow the underlying JMAP HTTP client.
    pub fn client(&self) -> &JmapClient {
        &self.client
    }

    /// Discover the JMAP session and verify `Mailbox/get` succeeds.
    pub async fn test_connection(&self) -> Result<JmapSession, MxrError> {
        self.client.test_connection().await
    }

    /// Run a server-side `Email/query` text search capped at `limit` results.
    pub async fn search_remote_with_limit(
        &self,
        query: &str,
        limit: u32,
    ) -> mxr_core::provider::Result<Vec<String>> {
        let session = self.client.ensure_session().await.map_err(MxrError::from)?;
        let responses = self
            .client
            .call(
                &[JMAP_CORE, JMAP_MAIL],
                vec![json!([
                    "Email/query",
                    {
                        "accountId": session.mail_account_id,
                        "filter": { "text": query },
                        "sort": [{ "property": "receivedAt", "isAscending": false }],
                        "position": 0,
                        "limit": limit
                    },
                    "s0"
                ])],
            )
            .await
            .map_err(MxrError::from)?;
        let resp = find_response(&responses, "s0")?;
        check_method_error(resp)?;
        let ids = extract_string_array(resp.1.get("ids"));
        Ok(ids)
    }

    async fn cached_mailbox_roles(&self) -> HashMap<String, Role> {
        let guard = self.mailbox_cache.read().await;
        guard
            .iter()
            .filter_map(|label| label.role.map(|role| (label.provider_id.clone(), role)))
            .collect()
    }

    async fn find_mailbox_id_by_role(&self, target: Role) -> Option<String> {
        let guard = self.mailbox_cache.read().await;
        guard
            .iter()
            .find(|label| label.role == Some(target))
            .map(|label| label.provider_id.clone())
    }

    /// The mailbox ids to add and remove for a label change.
    ///
    /// JMAP mailbox ids are opaque, so `INBOX` and the other system names are
    /// found by role. An email must always be in a mailbox (RFC 8621 section
    /// 4.1.1), so one that only leaves the Inbox goes to the Archive mailbox,
    /// and one that only comes back leaves it.
    async fn mailbox_changes(
        &self,
        add: &[String],
        remove: &[String],
    ) -> mxr_core::provider::Result<(Vec<String>, Vec<String>)> {
        if self.mailbox_cache.read().await.is_empty() {
            self.sync_labels().await?;
        }
        let mailboxes = self.mailbox_cache.read().await;
        let ids = |references: &[String]| -> mxr_core::provider::Result<Vec<String>> {
            references
                .iter()
                .map(|reference| mailbox_id(&mailboxes, reference))
                .collect()
        };
        let of_role = |role| {
            mailboxes
                .iter()
                .find(|mailbox| mailbox.role == Some(role))
                .map(|mailbox| mailbox.provider_id.clone())
        };
        let (mut add, mut remove) = (ids(add)?, ids(remove)?);
        if let (Some(inbox), Some(archive)) = (of_role(Role::Inbox), of_role(Role::Archive)) {
            if add.is_empty() && remove.contains(&inbox) && !remove.contains(&archive) {
                add.push(archive);
            } else if remove.is_empty() && add.contains(&inbox) && !add.contains(&archive) {
                remove.push(archive);
            }
        }
        Ok((add, remove))
    }

    async fn ensure_mailbox_cache_best_effort(&self) {
        let is_empty = self.mailbox_cache.read().await.is_empty();
        if is_empty {
            if let Err(err) = self.sync_labels().await {
                warn!(
                    account = %self.account_id,
                    error = %err,
                    "best-effort Mailbox/get before JMAP send failed; continuing without mailbox hints"
                );
            }
        }
    }

    async fn resolve_identity_id(&self, session: &JmapSession, from_email: &str) -> Option<String> {
        let responses = self
            .client
            .call(
                &[JMAP_CORE, JMAP_SUBMISSION],
                vec![json!([
                    "Identity/get",
                    { "accountId": session.submission_account_id },
                    "id0"
                ])],
            )
            .await
            .ok()?;
        let resp = responses.iter().find(|entry| entry.2 == "id0")?;
        if extract_method_error(resp).is_some() {
            return None;
        }
        let list = resp.1.get("list").and_then(Value::as_array)?;
        let exact = list.iter().find(|entry| {
            entry
                .get("email")
                .and_then(Value::as_str)
                .is_some_and(|email| email.eq_ignore_ascii_case(from_email))
        });
        exact
            .or_else(|| list.first())
            .and_then(|entry| entry.get("id"))
            .and_then(Value::as_str)
            .map(str::to_string)
    }

    async fn initial_or_backfill_sync(
        &self,
        position: u32,
        prev_email_state: Option<String>,
        backfill_anchor_state: Option<String>,
    ) -> mxr_core::provider::Result<SyncBatch> {
        let session = self.client.ensure_session().await.map_err(MxrError::from)?;
        let responses = self
            .client
            .call(
                &[JMAP_CORE, JMAP_MAIL],
                vec![
                    json!([
                        "Email/query",
                        {
                            "accountId": session.mail_account_id,
                            "sort": [{ "property": "receivedAt", "isAscending": false }],
                            "position": position,
                            "limit": JMAP_PAGE_LIMIT
                        },
                        "q0"
                    ]),
                    json!([
                        "Email/get",
                        {
                            "accountId": session.mail_account_id,
                            "#ids": {
                                "resultOf": "q0",
                                "name": "Email/query",
                                "path": "/ids"
                            },
                            "properties": EMAIL_GET_PROPERTIES,
                            "fetchTextBodyValues": true,
                            "fetchHTMLBodyValues": true
                        },
                        "g0"
                    ]),
                ],
            )
            .await
            .map_err(MxrError::from)?;

        let query_resp = find_response(&responses, "q0")?;
        check_method_error(query_resp)?;
        let get_resp = find_response(&responses, "g0")?;
        check_method_error(get_resp)?;

        let queried_ids = extract_string_array(query_resp.1.get("ids"));
        let total = query_resp.1.get("total").and_then(Value::as_u64);
        let email_get_state = get_resp
            .1
            .get("state")
            .and_then(Value::as_str)
            .or_else(|| query_resp.1.get("queryState").and_then(Value::as_str))
            .filter(|s| !s.is_empty())
            .unwrap_or("0")
            .to_string();

        let mailbox_roles = self.cached_mailbox_roles().await;
        let mut upserted =
            parse_email_list(&self.account_id, get_resp.1.get("list"), &mailbox_roles);
        self.enrich_calendar_attachments(&mut upserted).await;

        let has_more = match total {
            Some(total_count) => {
                !queried_ids.is_empty()
                    && (u64::from(position) + queried_ids.len() as u64) < total_count
            }
            None => queried_ids.len() == JMAP_PAGE_LIMIT as usize,
        };

        let anchor = backfill_anchor_state.unwrap_or_else(|| {
            if position == 0 {
                email_get_state.clone()
            } else {
                prev_email_state.unwrap_or_else(|| email_get_state.clone())
            }
        });

        let next_cursor = if has_more {
            let step = u32::try_from(queried_ids.len()).unwrap_or(JMAP_PAGE_LIMIT);
            JmapCursor::backfill(email_get_state, position.saturating_add(step), Some(anchor))
                .encode()
        } else {
            let final_state = if position > 0 {
                anchor
            } else {
                email_get_state
            };
            JmapCursor::delta(final_state).encode()
        };

        let remaining_estimate = total.and_then(|total_count| {
            u32::try_from(total_count.saturating_sub(u64::from(position))).ok()
        });

        Ok(SyncBatch {
            upserted,
            deleted_provider_ids: Vec::new(),
            label_changes: Vec::new(),
            flag_updates: Vec::new(),
            next_cursor,
            has_more,
            threads_changed: Vec::new(),
            remaining_estimate,
        })
    }

    async fn delta_sync(&self, since_state: &str) -> mxr_core::provider::Result<SyncBatch> {
        let session = self.client.ensure_session().await.map_err(MxrError::from)?;
        let responses = self
            .client
            .call(
                &[JMAP_CORE, JMAP_MAIL],
                vec![json!([
                    "Email/changes",
                    {
                        "accountId": session.mail_account_id,
                        "sinceState": since_state,
                        "maxChanges": JMAP_MAX_CHANGES
                    },
                    "c0"
                ])],
            )
            .await
            .map_err(MxrError::from)?;

        let changes_resp = find_response(&responses, "c0")?;
        if is_cannot_calculate_changes(changes_resp) {
            let description =
                extract_method_error(changes_resp).map_or_else(String::new, |err| err.description);
            let reason = if description.is_empty() {
                "JMAP server returned cannotCalculateChanges".to_string()
            } else {
                format!("JMAP server returned cannotCalculateChanges: {description}")
            };
            return Err(MxrError::SyncCursorExpired { reason });
        }
        check_method_error(changes_resp)?;

        let new_state = changes_resp
            .1
            .get("newState")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or(since_state)
            .to_string();
        let has_more = changes_resp
            .1
            .get("hasMoreChanges")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let created = extract_string_array(changes_resp.1.get("created"));
        let updated = extract_string_array(changes_resp.1.get("updated"));
        let destroyed = extract_string_array(changes_resp.1.get("destroyed"));

        let mut seen = HashSet::new();
        let mut ids_to_fetch = Vec::with_capacity(created.len() + updated.len());
        for id in created.into_iter().chain(updated) {
            if seen.insert(id.clone()) {
                ids_to_fetch.push(id);
            }
        }

        let upserted = if ids_to_fetch.is_empty() {
            Vec::new()
        } else {
            let get_responses = self
                .client
                .call(
                    &[JMAP_CORE, JMAP_MAIL],
                    vec![json!([
                        "Email/get",
                        {
                            "accountId": session.mail_account_id,
                            "ids": ids_to_fetch,
                            "properties": EMAIL_GET_PROPERTIES,
                            "fetchTextBodyValues": true,
                            "fetchHTMLBodyValues": true
                        },
                        "g0"
                    ])],
                )
                .await
                .map_err(MxrError::from)?;
            let get_resp = find_response(&get_responses, "g0")?;
            check_method_error(get_resp)?;
            let mailbox_roles = self.cached_mailbox_roles().await;
            let mut parsed =
                parse_email_list(&self.account_id, get_resp.1.get("list"), &mailbox_roles);
            self.enrich_calendar_attachments(&mut parsed).await;
            parsed
        };

        Ok(SyncBatch {
            upserted,
            deleted_provider_ids: destroyed,
            label_changes: Vec::new(),
            flag_updates: Vec::new(),
            next_cursor: JmapCursor::delta(new_state).encode(),
            has_more,
            threads_changed: Vec::new(),
            remaining_estimate: None,
        })
    }

    async fn fetch_email_keywords(
        &self,
        session: &JmapSession,
        provider_message_id: &str,
    ) -> mxr_core::provider::Result<Map<String, Value>> {
        let responses = self
            .client
            .call(
                &[JMAP_CORE, JMAP_MAIL],
                vec![json!([
                    "Email/get",
                    {
                        "accountId": session.mail_account_id,
                        "ids": [provider_message_id],
                        "properties": ["keywords"]
                    },
                    "k0"
                ])],
            )
            .await
            .map_err(MxrError::from)?;
        let resp = find_response(&responses, "k0")?;
        check_method_error(resp)?;
        let not_found = extract_string_array(resp.1.get("notFound"));
        if not_found.iter().any(|id| id == provider_message_id) {
            return Err(MxrError::NotFound(format!(
                "JMAP message {provider_message_id} not found"
            )));
        }
        let keywords = resp
            .1
            .get("list")
            .and_then(Value::as_array)
            .and_then(|list| list.first())
            .and_then(|email| email.get("keywords"))
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        Ok(keywords)
    }

    async fn update_email_keywords(
        &self,
        session: &JmapSession,
        provider_message_id: &str,
        mutate: impl FnOnce(&mut Map<String, Value>),
    ) -> mxr_core::provider::Result<()> {
        let mut keywords = self
            .fetch_email_keywords(session, provider_message_id)
            .await?;
        mutate(&mut keywords);
        let mut update = Map::new();
        update.insert(
            provider_message_id.to_string(),
            json!({ "keywords": keywords }),
        );
        self.email_set_update(session, provider_message_id, update)
            .await
    }

    async fn email_set_update(
        &self,
        session: &JmapSession,
        provider_message_id: &str,
        update: Map<String, Value>,
    ) -> mxr_core::provider::Result<()> {
        let responses = self
            .client
            .call(
                &[JMAP_CORE, JMAP_MAIL],
                vec![json!([
                    "Email/set",
                    {
                        "accountId": session.mail_account_id,
                        "update": update
                    },
                    "u0"
                ])],
            )
            .await
            .map_err(MxrError::from)?;
        let resp = find_response(&responses, "u0")?;
        check_method_error(resp)?;
        if let Some(err) = resp
            .1
            .get("notUpdated")
            .and_then(Value::as_object)
            .and_then(|map| map.get(provider_message_id))
        {
            return Err(set_error("Email/set update", provider_message_id, err));
        }
        Ok(())
    }
}

#[async_trait]
impl MailSyncProvider for JmapProvider {
    fn name(&self) -> &str {
        "jmap"
    }

    fn account_id(&self) -> &AccountId {
        &self.account_id
    }

    fn capabilities(&self) -> SyncCapabilities {
        SyncCapabilities {
            sync: SyncCaps {
                delta: true,
                native_threading: true,
            },
            mutate: MutateCaps {
                labels: true,
                batch_operations: true,
                custom_keywords: true,
            },
            search: SearchCaps { server_side: true },
            push: PushCaps { streaming: false },
        }
    }

    fn describe_cursor(&self, cursor: &SyncCursor) -> String {
        match JmapCursor::decode(cursor) {
            Ok(None) => "initial".to_string(),
            Ok(Some(decoded)) => decoded.describe(),
            Err(_) => format!("expired len={}", cursor.as_bytes().len()),
        }
    }

    fn is_backfill_cursor(&self, cursor: &SyncCursor) -> bool {
        matches!(JmapCursor::decode(cursor), Ok(Some(decoded)) if decoded.is_backfill())
    }

    async fn authenticate(&mut self) -> mxr_core::provider::Result<()> {
        self.client
            .discover_session()
            .await
            .map(|_| ())
            .map_err(MxrError::from)
    }

    async fn refresh_auth(&mut self) -> mxr_core::provider::Result<()> {
        self.client.clear_session().await;
        self.client
            .discover_session()
            .await
            .map(|_| ())
            .map_err(MxrError::from)
    }

    async fn sync_labels(&self) -> mxr_core::provider::Result<Vec<Label>> {
        let session = self.client.ensure_session().await.map_err(MxrError::from)?;
        let responses = self
            .client
            .call(
                &[JMAP_CORE, JMAP_MAIL],
                vec![json!([
                    "Mailbox/get",
                    { "accountId": session.mail_account_id },
                    "m0"
                ])],
            )
            .await
            .map_err(MxrError::from)?;
        let resp = find_response(&responses, "m0")?;
        check_method_error(resp)?;
        let list = resp
            .1
            .get("list")
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice);
        let mut labels = Vec::with_capacity(list.len());
        for entry in list {
            match parse_mailbox(&self.account_id, entry) {
                Ok(label) => labels.push(label),
                Err(err) => {
                    warn!(error = %err, "skipping malformed JMAP mailbox entry");
                }
            }
        }
        *self.mailbox_cache.write().await = labels.clone();
        Ok(labels)
    }

    async fn sync_messages(&self, cursor: &SyncCursor) -> mxr_core::provider::Result<SyncBatch> {
        match JmapCursor::decode(cursor)? {
            None => self.initial_or_backfill_sync(0, None, None).await,
            Some(JmapCursor::V1 {
                email_state,
                backfill_position: Some(position),
                backfill_anchor_state,
            }) => {
                self.initial_or_backfill_sync(position, Some(email_state), backfill_anchor_state)
                    .await
            }
            Some(JmapCursor::V1 {
                email_state,
                backfill_position: None,
                ..
            }) => self.delta_sync(&email_state).await,
        }
    }

    async fn fetch_message(
        &self,
        provider_message_id: &str,
    ) -> mxr_core::provider::Result<Option<SyncedMessage>> {
        let session = self.client.ensure_session().await.map_err(MxrError::from)?;
        let responses = self
            .client
            .call(
                &[JMAP_CORE, JMAP_MAIL],
                vec![json!([
                    "Email/get",
                    {
                        "accountId": session.mail_account_id,
                        "ids": [provider_message_id],
                        "properties": EMAIL_GET_PROPERTIES,
                        "fetchTextBodyValues": true,
                        "fetchHTMLBodyValues": true
                    },
                    "g0"
                ])],
            )
            .await
            .map_err(MxrError::from)?;
        let resp = find_response(&responses, "g0")?;
        check_method_error(resp)?;
        let mailbox_roles = self.cached_mailbox_roles().await;
        let first = resp
            .1
            .get("list")
            .and_then(Value::as_array)
            .and_then(|list| list.first());
        match first {
            Some(item) => {
                let mut synced = parse_email(&self.account_id, item, &mailbox_roles)?;
                self.enrich_calendar_attachment(&mut synced).await;
                Ok(Some(synced))
            }
            None => Ok(None),
        }
    }

    async fn fetch_attachment(
        &self,
        _provider_message_id: &str,
        provider_attachment_id: &str,
    ) -> mxr_core::provider::Result<Vec<u8>> {
        self.client
            .download_blob(
                provider_attachment_id,
                "attachment",
                "application/octet-stream",
            )
            .await
            .map_err(MxrError::from)
    }

    async fn apply_mutation(
        &self,
        _mutation_id: &str,
        mutation: &Mutation,
    ) -> mxr_core::provider::Result<()> {
        let session = self.client.ensure_session().await.map_err(MxrError::from)?;
        match mutation {
            Mutation::SetRead {
                provider_message_id,
                read,
            } => {
                self.update_email_keywords(&session, provider_message_id, |keywords| {
                    if *read {
                        keywords.insert("$seen".to_string(), Value::Bool(true));
                    } else {
                        keywords.remove("$seen");
                    }
                })
                .await
            }
            Mutation::SetStarred {
                provider_message_id,
                starred,
            } => {
                self.update_email_keywords(&session, provider_message_id, |keywords| {
                    if *starred {
                        keywords.insert("$flagged".to_string(), Value::Bool(true));
                    } else {
                        keywords.remove("$flagged");
                    }
                })
                .await
            }
            Mutation::SetKeywords {
                provider_message_id,
                add,
                remove,
            } => {
                self.update_email_keywords(&session, provider_message_id, |keywords| {
                    for kw in add {
                        keywords.insert(kw.clone(), Value::Bool(true));
                    }
                    for kw in remove {
                        keywords.remove(kw);
                    }
                })
                .await
            }
            Mutation::ModifyLabels {
                provider_message_id,
                add,
                remove,
            } => {
                let (add, remove) = self.mailbox_changes(add, remove).await?;
                let mut patch = Map::new();
                for label_id in &add {
                    patch.insert(
                        format!("mailboxIds/{}", escape_json_pointer_segment(label_id)),
                        Value::Bool(true),
                    );
                }
                for label_id in &remove {
                    patch.insert(
                        format!("mailboxIds/{}", escape_json_pointer_segment(label_id)),
                        Value::Null,
                    );
                }
                if patch.is_empty() {
                    return Ok(());
                }
                let mut update = Map::new();
                update.insert(provider_message_id.clone(), Value::Object(patch));
                self.email_set_update(&session, provider_message_id, update)
                    .await
            }
            Mutation::Trash {
                provider_message_id,
            } => {
                let is_empty = self.mailbox_cache.read().await.is_empty();
                if is_empty {
                    let _ = self.sync_labels().await;
                }
                if let Some(trash_id) = self.find_mailbox_id_by_role(Role::Trash).await {
                    let mut mboxes = Map::new();
                    mboxes.insert(trash_id, Value::Bool(true));
                    let mut update = Map::new();
                    update.insert(provider_message_id.clone(), json!({ "mailboxIds": mboxes }));
                    self.email_set_update(&session, provider_message_id, update)
                        .await
                } else {
                    let responses = self
                        .client
                        .call(
                            &[JMAP_CORE, JMAP_MAIL],
                            vec![json!([
                                "Email/set",
                                {
                                    "accountId": session.mail_account_id,
                                    "destroy": [provider_message_id]
                                },
                                "d0"
                            ])],
                        )
                        .await
                        .map_err(MxrError::from)?;
                    let resp = find_response(&responses, "d0")?;
                    check_method_error(resp)?;
                    if let Some(err) = resp
                        .1
                        .get("notDestroyed")
                        .and_then(Value::as_object)
                        .and_then(|map| map.get(provider_message_id))
                    {
                        return Err(set_error("Email/set destroy", provider_message_id, err));
                    }
                    Ok(())
                }
            }
        }
    }

    async fn create_label(
        &self,
        name: &str,
        _color: Option<&str>,
    ) -> mxr_core::provider::Result<Label> {
        let session = self.client.ensure_session().await.map_err(MxrError::from)?;
        let responses = self
            .client
            .call(
                &[JMAP_CORE, JMAP_MAIL],
                vec![json!([
                    "Mailbox/set",
                    {
                        "accountId": session.mail_account_id,
                        "create": {
                            "m1": { "name": name }
                        }
                    },
                    "mc0"
                ])],
            )
            .await
            .map_err(MxrError::from)?;
        let resp = find_response(&responses, "mc0")?;
        check_method_error(resp)?;
        if let Some(err) = resp
            .1
            .get("notCreated")
            .and_then(Value::as_object)
            .and_then(|map| map.get("m1"))
        {
            return Err(MxrError::Provider(format_set_error(
                "Mailbox/set create",
                name,
                err,
            )));
        }
        let created_id = resp
            .1
            .get("created")
            .and_then(|map| map.get("m1"))
            .and_then(|obj| obj.get("id"))
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
            .ok_or_else(|| {
                MxrError::Provider(
                    "JMAP Mailbox/set create did not return created.m1.id".to_string(),
                )
            })?
            .to_string();
        let label = Label {
            id: LabelId::from_scoped_provider_id(&self.account_id, "jmap", &created_id),
            account_id: self.account_id.clone(),
            name: name.to_string(),
            kind: LabelKind::User,
            color: None,
            provider_id: created_id,
            unread_count: 0,
            total_count: 0,
            role: None,
        };
        self.mailbox_cache.write().await.push(label.clone());
        Ok(label)
    }

    async fn rename_label(
        &self,
        provider_label_id: &str,
        new_name: &str,
    ) -> mxr_core::provider::Result<Label> {
        let session = self.client.ensure_session().await.map_err(MxrError::from)?;
        let mut update = Map::new();
        update.insert(provider_label_id.to_string(), json!({ "name": new_name }));
        let responses = self
            .client
            .call(
                &[JMAP_CORE, JMAP_MAIL],
                vec![json!([
                    "Mailbox/set",
                    {
                        "accountId": session.mail_account_id,
                        "update": update
                    },
                    "mr0"
                ])],
            )
            .await
            .map_err(MxrError::from)?;
        let resp = find_response(&responses, "mr0")?;
        check_method_error(resp)?;
        if let Some(err) = resp
            .1
            .get("notUpdated")
            .and_then(Value::as_object)
            .and_then(|map| map.get(provider_label_id))
        {
            return Err(MxrError::Provider(format_set_error(
                "Mailbox/set update",
                provider_label_id,
                err,
            )));
        }

        let mut cache = self.mailbox_cache.write().await;
        if let Some(existing) = cache
            .iter_mut()
            .find(|label| label.provider_id == provider_label_id)
        {
            existing.name = new_name.to_string();
            return Ok(existing.clone());
        }
        let label = Label {
            id: LabelId::from_scoped_provider_id(&self.account_id, "jmap", provider_label_id),
            account_id: self.account_id.clone(),
            name: new_name.to_string(),
            kind: LabelKind::User,
            color: None,
            provider_id: provider_label_id.to_string(),
            unread_count: 0,
            total_count: 0,
            role: None,
        };
        cache.push(label.clone());
        Ok(label)
    }

    async fn delete_label(&self, provider_label_id: &str) -> mxr_core::provider::Result<()> {
        let session = self.client.ensure_session().await.map_err(MxrError::from)?;
        let responses = self
            .client
            .call(
                &[JMAP_CORE, JMAP_MAIL],
                vec![json!([
                    "Mailbox/set",
                    {
                        "accountId": session.mail_account_id,
                        "destroy": [provider_label_id]
                    },
                    "md0"
                ])],
            )
            .await
            .map_err(MxrError::from)?;
        let resp = find_response(&responses, "md0")?;
        check_method_error(resp)?;
        if let Some(err) = resp
            .1
            .get("notDestroyed")
            .and_then(Value::as_object)
            .and_then(|map| map.get(provider_label_id))
        {
            return Err(MxrError::Provider(format_set_error(
                "Mailbox/set destroy",
                provider_label_id,
                err,
            )));
        }
        self.mailbox_cache
            .write()
            .await
            .retain(|label| label.provider_id != provider_label_id);
        Ok(())
    }

    async fn search_remote(&self, query: &str) -> mxr_core::provider::Result<Vec<String>> {
        self.search_remote_with_limit(query, JMAP_PAGE_LIMIT).await
    }
}

#[async_trait]
impl MailSendProvider for JmapProvider {
    fn name(&self) -> &str {
        "jmap"
    }

    async fn send(
        &self,
        draft: &Draft,
        from: &Address,
        rfc2822_message_id: &str,
    ) -> mxr_core::provider::Result<SendReceipt> {
        self.send_classified(draft, from, rfc2822_message_id)
            .await
            .map_err(SendFailure::into_error)
    }

    async fn send_classified(
        &self,
        draft: &Draft,
        from: &Address,
        rfc2822_message_id: &str,
    ) -> std::result::Result<SendReceipt, SendFailure> {
        let attachments =
            mxr_outbound::attachments::load_attachment_paths_async(&draft.attachments)
                .await
                .map_err(|err| SendFailure::NotSubmitted {
                    phase: SendSubmissionPhase::Preparation,
                    retry_after_secs: None,
                    error: MxrError::Provider(err.to_string()),
                })?;
        let inline_assets =
            mxr_outbound::attachments::load_inline_assets_async(&draft.inline_assets)
                .await
                .map_err(|err| SendFailure::NotSubmitted {
                    phase: SendSubmissionPhase::Preparation,
                    retry_after_secs: None,
                    error: MxrError::Provider(err.to_string()),
                })?;

        mxr_outbound::email::build_message_with_id_and_parts(
            draft,
            from,
            false,
            &attachments,
            &inline_assets,
            rfc2822_message_id,
        )
        .map_err(|err| SendFailure::NotSubmitted {
            phase: SendSubmissionPhase::Preparation,
            retry_after_secs: None,
            error: MxrError::Provider(err.to_string()),
        })?;

        let rcpt_to: Vec<Value> = draft
            .to
            .iter()
            .chain(&draft.cc)
            .chain(&draft.bcc)
            .map(|addr| json!({ "email": addr.email }))
            .collect();
        if rcpt_to.is_empty() {
            return Err(SendFailure::NotSubmitted {
                phase: SendSubmissionPhase::Preparation,
                retry_after_secs: None,
                error: MxrError::Provider("Draft has no recipients".to_string()),
            });
        }

        let session = self.client.ensure_session().await.map_err(|err| {
            classify_pre_submission_error(SendSubmissionPhase::Authentication, err)
        })?;

        self.ensure_mailbox_cache_best_effort().await;
        let drafts_id = self.find_mailbox_id_by_role(Role::Drafts).await;
        let sent_id = self.find_mailbox_id_by_role(Role::Sent).await;
        let identity_id = self.resolve_identity_id(&session, &from.email).await;

        let email_create = build_jmap_email_create(
            draft,
            from,
            rfc2822_message_id,
            drafts_id.as_deref(),
            sent_id.as_deref(),
        );
        let create_responses = self
            .client
            .call(
                &[JMAP_CORE, JMAP_MAIL],
                vec![json!([
                    "Email/set",
                    {
                        "accountId": session.mail_account_id,
                        "create": { "e1": email_create }
                    },
                    "e0"
                ])],
            )
            .await
            .map_err(|err| classify_pre_submission_error(SendSubmissionPhase::Dispatch, err))?;

        let create_resp =
            find_response(&create_responses, "e0").map_err(|error| SendFailure::NotSubmitted {
                phase: SendSubmissionPhase::Dispatch,
                retry_after_secs: None,
                error,
            })?;
        if let Some(err) = extract_method_error(create_resp) {
            return Err(SendFailure::NotAccepted(MxrError::from(
                JmapError::MethodError {
                    error_type: err.error_type,
                    description: err.description,
                },
            )));
        }
        if let Some(err) = create_resp
            .1
            .get("notCreated")
            .and_then(Value::as_object)
            .and_then(|map| map.get("e1"))
        {
            return Err(SendFailure::NotAccepted(MxrError::Provider(
                format_set_error("Email/set create", "e1", err),
            )));
        }

        let created_email_id = create_resp
            .1
            .get("created")
            .and_then(|map| map.get("e1"))
            .and_then(|obj| obj.get("id"))
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
            .unwrap_or("e1")
            .to_string();

        let mut submission_obj = Map::new();
        submission_obj.insert(
            "emailId".to_string(),
            Value::String(created_email_id.clone()),
        );
        if let Some(id) = identity_id {
            submission_obj.insert("identityId".to_string(), Value::String(id));
        }
        submission_obj.insert(
            "envelope".to_string(),
            json!({
                "mailFrom": { "email": from.email },
                "rcptTo": rcpt_to
            }),
        );

        let mut submission_args = Map::new();
        submission_args.insert(
            "accountId".to_string(),
            Value::String(session.submission_account_id.clone()),
        );
        submission_args.insert(
            "create".to_string(),
            json!({ "sub1": Value::Object(submission_obj) }),
        );
        if let Some(on_success) =
            build_on_success_update_email(drafts_id.as_deref(), sent_id.as_deref())
        {
            submission_args.insert("onSuccessUpdateEmail".to_string(), on_success);
        }

        let sub_responses = self
            .client
            .call(
                &[JMAP_CORE, JMAP_MAIL, JMAP_SUBMISSION],
                vec![json!([
                    "EmailSubmission/set",
                    Value::Object(submission_args),
                    "s0"
                ])],
            )
            .await
            .map_err(classify_submission_error)?;

        let sub_resp = find_response(&sub_responses, "s0").map_err(SendFailure::Unknown)?;
        if let Some(err) = extract_method_error(sub_resp) {
            return Err(SendFailure::NotAccepted(MxrError::from(
                JmapError::MethodError {
                    error_type: err.error_type,
                    description: err.description,
                },
            )));
        }
        if let Some(err) = sub_resp
            .1
            .get("notCreated")
            .and_then(Value::as_object)
            .and_then(|map| map.get("sub1"))
        {
            return Err(SendFailure::NotAccepted(MxrError::Provider(
                format_set_error("EmailSubmission/set create", "sub1", err),
            )));
        }

        Ok(SendReceipt {
            provider_message_id: Some(created_email_id),
            sent_at: Utc::now(),
            rfc2822_message_id: rfc2822_message_id.to_string(),
        })
    }

    async fn send_calendar_reply(
        &self,
        reply: &mxr_core::CalendarReplyMessage,
        from: &Address,
        rfc2822_message_id: &str,
    ) -> mxr_core::provider::Result<SendReceipt> {
        mxr_outbound::email::build_calendar_reply_message_with_id(reply, from, rfc2822_message_id)
            .map_err(|err| MxrError::Provider(format!("Failed to build calendar reply: {err}")))?;

        let session = self.client.ensure_session().await.map_err(MxrError::from)?;
        self.ensure_mailbox_cache_best_effort().await;
        let drafts_id = self.find_mailbox_id_by_role(Role::Drafts).await;
        let sent_id = self.find_mailbox_id_by_role(Role::Sent).await;
        let identity_id = self.resolve_identity_id(&session, &from.email).await;

        let email_create = build_jmap_calendar_reply_create(
            reply,
            from,
            rfc2822_message_id,
            drafts_id.as_deref(),
            sent_id.as_deref(),
        );
        let create_responses = self
            .client
            .call(
                &[JMAP_CORE, JMAP_MAIL],
                vec![json!([
                    "Email/set",
                    {
                        "accountId": session.mail_account_id,
                        "create": { "e1": email_create }
                    },
                    "e0"
                ])],
            )
            .await
            .map_err(MxrError::from)?;
        let create_resp = find_response(&create_responses, "e0")?;
        check_method_error(create_resp)?;
        if let Some(err) = create_resp
            .1
            .get("notCreated")
            .and_then(Value::as_object)
            .and_then(|map| map.get("e1"))
        {
            return Err(MxrError::Provider(format_set_error(
                "Email/set create",
                "e1",
                err,
            )));
        }
        let created_email_id = create_resp
            .1
            .get("created")
            .and_then(|map| map.get("e1"))
            .and_then(|obj| obj.get("id"))
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
            .unwrap_or("e1")
            .to_string();

        let mut submission_obj = Map::new();
        submission_obj.insert(
            "emailId".to_string(),
            Value::String(created_email_id.clone()),
        );
        if let Some(id) = identity_id {
            submission_obj.insert("identityId".to_string(), Value::String(id));
        }
        submission_obj.insert(
            "envelope".to_string(),
            json!({
                "mailFrom": { "email": from.email },
                "rcptTo": [{ "email": reply.to.email }]
            }),
        );
        let mut submission_args = Map::new();
        submission_args.insert(
            "accountId".to_string(),
            Value::String(session.submission_account_id.clone()),
        );
        submission_args.insert(
            "create".to_string(),
            json!({ "sub1": Value::Object(submission_obj) }),
        );
        if let Some(on_success) =
            build_on_success_update_email(drafts_id.as_deref(), sent_id.as_deref())
        {
            submission_args.insert("onSuccessUpdateEmail".to_string(), on_success);
        }

        let sub_responses = self
            .client
            .call(
                &[JMAP_CORE, JMAP_MAIL, JMAP_SUBMISSION],
                vec![json!([
                    "EmailSubmission/set",
                    Value::Object(submission_args),
                    "s0"
                ])],
            )
            .await
            .map_err(MxrError::from)?;
        let sub_resp = find_response(&sub_responses, "s0")?;
        check_method_error(sub_resp)?;
        if let Some(err) = sub_resp
            .1
            .get("notCreated")
            .and_then(Value::as_object)
            .and_then(|map| map.get("sub1"))
        {
            return Err(MxrError::Provider(format_set_error(
                "EmailSubmission/set create",
                "sub1",
                err,
            )));
        }

        Ok(SendReceipt {
            provider_message_id: Some(created_email_id),
            sent_at: Utc::now(),
            rfc2822_message_id: rfc2822_message_id.to_string(),
        })
    }

    async fn reconcile_send(
        &self,
        rfc2822_message_id: &str,
        from: &Address,
    ) -> mxr_core::provider::Result<Option<SendReceipt>> {
        let expected = mxr_core::text::normalize_message_id_header(rfc2822_message_id);
        if expected.is_empty() || expected.chars().any(char::is_whitespace) {
            return Ok(None);
        }
        let session = self.client.ensure_session().await.map_err(MxrError::from)?;
        let responses = self
            .client
            .call(
                &[JMAP_CORE, JMAP_MAIL],
                vec![
                    json!([
                        "Email/query",
                        {
                            "accountId": session.mail_account_id,
                            "filter": { "header": ["Message-ID", format!("<{expected}>")] },
                            "limit": 10
                        },
                        "q0"
                    ]),
                    json!([
                        "Email/get",
                        {
                            "accountId": session.mail_account_id,
                            "#ids": {
                                "resultOf": "q0",
                                "name": "Email/query",
                                "path": "/ids"
                            },
                            "properties": [
                                "id",
                                "messageId",
                                "from",
                                "receivedAt",
                                "sentAt",
                                "keywords"
                            ]
                        },
                        "g0"
                    ]),
                ],
            )
            .await
            .map_err(MxrError::from)?;

        let query_resp = find_response(&responses, "q0")?;
        check_method_error(query_resp)?;
        let get_resp = find_response(&responses, "g0")?;
        check_method_error(get_resp)?;

        let Some(list) = get_resp.1.get("list").and_then(Value::as_array) else {
            return Ok(None);
        };
        for email in list {
            let is_draft = email
                .get("keywords")
                .and_then(|kw| kw.get("$draft"))
                .and_then(Value::as_bool)
                == Some(true);
            if is_draft {
                continue;
            }
            let message_id_matches = email
                .get("messageId")
                .and_then(Value::as_array)
                .is_some_and(|ids| {
                    ids.iter()
                        .filter_map(Value::as_str)
                        .any(|id| mxr_core::text::normalize_message_id_header(id) == expected)
                });
            if !message_id_matches {
                continue;
            }
            let from_matches = parse::parse_jmap_address_list(email.get("from"))
                .iter()
                .any(|addr| addr.email.eq_ignore_ascii_case(&from.email));
            if !from_matches {
                continue;
            }
            let Some(provider_id) = email.get("id").and_then(Value::as_str) else {
                continue;
            };
            let sent_at = parse::parse_jmap_timestamp(email.get("sentAt"))
                .or_else(|| parse::parse_jmap_timestamp(email.get("receivedAt")))
                .unwrap_or_else(Utc::now);
            return Ok(Some(SendReceipt {
                provider_message_id: Some(provider_id.to_string()),
                sent_at,
                rfc2822_message_id: rfc2822_message_id.to_string(),
            }));
        }
        Ok(None)
    }
}

impl JmapProvider {
    async fn enrich_calendar_attachments(&self, messages: &mut [SyncedMessage]) {
        for synced in messages {
            self.enrich_calendar_attachment(synced).await;
        }
    }

    async fn enrich_calendar_attachment(&self, synced: &mut SyncedMessage) {
        if synced.body.metadata.calendar.is_some() {
            return;
        }
        let candidates: Vec<_> = synced
            .body
            .attachments
            .iter()
            .filter(|attachment| attachment.is_calendar())
            .cloned()
            .collect();
        for att in candidates {
            match self
                .client
                .download_blob(&att.provider_id, &att.filename, &att.mime_type)
                .await
            {
                Ok(bytes) => {
                    if let Some(cal) = mxr_mail_parse::calendar_metadata_from_bytes(&bytes) {
                        synced.body.metadata.calendar = Some(cal);
                        return;
                    }
                }
                Err(error) => {
                    tracing::warn!(
                        message_id = %synced.envelope.id,
                        blob_id = %att.provider_id,
                        error = %error,
                        "failed to download JMAP calendar attachment"
                    );
                }
            }
        }
    }
}

fn build_jmap_calendar_reply_create(
    reply: &mxr_core::CalendarReplyMessage,
    from: &Address,
    rfc2822_message_id: &str,
    drafts_id: Option<&str>,
    sent_id: Option<&str>,
) -> Value {
    let mut obj = Map::new();
    obj.insert("from".to_string(), json!([jmap_address(from)]));
    obj.insert("to".to_string(), json!([jmap_address(&reply.to)]));
    obj.insert("subject".to_string(), Value::String(reply.subject.clone()));

    let bare_message_id = mxr_outbound::email::normalize_message_id_bare(rfc2822_message_id);
    if !bare_message_id.is_empty() {
        obj.insert("messageId".to_string(), json!([bare_message_id]));
    }

    obj.insert(
        "bodyStructure".to_string(),
        json!({
            "type": "multipart/alternative",
            "subParts": [
                { "partId": "t1", "type": "text/plain" },
                {
                    "partId": "c1",
                    "header:Content-Type:asText": "text/calendar; charset=utf-8; method=REPLY"
                }
            ]
        }),
    );
    obj.insert(
        "bodyValues".to_string(),
        json!({
            "t1": { "value": reply.body_text },
            "c1": { "value": reply.ics }
        }),
    );

    let mut mailbox_ids = Map::new();
    if let Some(id) = drafts_id.or(sent_id) {
        mailbox_ids.insert(id.to_string(), Value::Bool(true));
    }
    obj.insert("mailboxIds".to_string(), Value::Object(mailbox_ids));

    let mut keywords = Map::new();
    keywords.insert("$seen".to_string(), Value::Bool(true));
    if drafts_id.is_some() {
        keywords.insert("$draft".to_string(), Value::Bool(true));
    }
    obj.insert("keywords".to_string(), Value::Object(keywords));

    Value::Object(obj)
}

fn build_jmap_email_create(
    draft: &Draft,
    from: &Address,
    rfc2822_message_id: &str,
    drafts_id: Option<&str>,
    sent_id: Option<&str>,
) -> Value {
    let mut obj = Map::new();
    obj.insert("from".to_string(), json!([jmap_address(from)]));
    if !draft.to.is_empty() {
        obj.insert(
            "to".to_string(),
            Value::Array(draft.to.iter().map(jmap_address).collect()),
        );
    }
    if !draft.cc.is_empty() {
        obj.insert(
            "cc".to_string(),
            Value::Array(draft.cc.iter().map(jmap_address).collect()),
        );
    }
    if !draft.bcc.is_empty() {
        obj.insert(
            "bcc".to_string(),
            Value::Array(draft.bcc.iter().map(jmap_address).collect()),
        );
    }
    obj.insert("subject".to_string(), Value::String(draft.subject.clone()));

    let bare_message_id = mxr_outbound::email::normalize_message_id_bare(rfc2822_message_id);
    if !bare_message_id.is_empty() {
        obj.insert("messageId".to_string(), json!([bare_message_id]));
    }

    if let Some(reply_headers) = &draft.reply_headers {
        let bare_in_reply_to =
            mxr_outbound::email::normalize_message_id_bare(&reply_headers.in_reply_to);
        if !bare_in_reply_to.is_empty() {
            obj.insert("inReplyTo".to_string(), json!([bare_in_reply_to]));
        }
        let mut refs: Vec<String> = reply_headers
            .references
            .iter()
            .map(|r| mxr_outbound::email::normalize_message_id_bare(r))
            .filter(|r| !r.is_empty())
            .collect();
        if !bare_in_reply_to.is_empty() && !refs.iter().any(|r| r == &bare_in_reply_to) {
            refs.push(bare_in_reply_to);
        }
        if !refs.is_empty() {
            obj.insert("references".to_string(), json!(refs));
        }
    }

    let (plain, html) = render_draft_bodies(&draft.content);
    let mut body_values = Map::new();
    body_values.insert("t1".to_string(), json!({ "value": plain }));
    obj.insert(
        "textBody".to_string(),
        json!([{ "partId": "t1", "type": "text/plain" }]),
    );
    if !html.is_empty() {
        body_values.insert("h1".to_string(), json!({ "value": html }));
        obj.insert(
            "htmlBody".to_string(),
            json!([{ "partId": "h1", "type": "text/html" }]),
        );
    }
    obj.insert("bodyValues".to_string(), Value::Object(body_values));

    let mut mailbox_ids = Map::new();
    if let Some(id) = drafts_id.or(sent_id) {
        mailbox_ids.insert(id.to_string(), Value::Bool(true));
    }
    obj.insert("mailboxIds".to_string(), Value::Object(mailbox_ids));

    let mut keywords = Map::new();
    keywords.insert("$seen".to_string(), Value::Bool(true));
    if drafts_id.is_some() {
        keywords.insert("$draft".to_string(), Value::Bool(true));
    }
    obj.insert("keywords".to_string(), Value::Object(keywords));

    Value::Object(obj)
}

fn build_on_success_update_email(drafts_id: Option<&str>, sent_id: Option<&str>) -> Option<Value> {
    if drafts_id.is_none() && sent_id.is_none() {
        return None;
    }
    let mut patch = Map::new();
    if drafts_id != sent_id {
        if let Some(drafts) = drafts_id {
            patch.insert(
                format!("mailboxIds/{}", escape_json_pointer_segment(drafts)),
                Value::Null,
            );
        }
        if let Some(sent) = sent_id {
            patch.insert(
                format!("mailboxIds/{}", escape_json_pointer_segment(sent)),
                Value::Bool(true),
            );
        }
    }
    if drafts_id.is_some() {
        patch.insert("keywords/$draft".to_string(), Value::Null);
    }
    if patch.is_empty() {
        return None;
    }
    Some(json!({ "#sub1": Value::Object(patch) }))
}

fn render_draft_bodies(content: &DraftContent) -> (String, String) {
    match content {
        DraftContent::Markdown { source } => {
            let rendered = mxr_outbound::render::render_markdown(source);
            (rendered.plain, rendered.html)
        }
        DraftContent::Html { html, text } => {
            let plain = text
                .clone()
                .unwrap_or_else(|| mxr_outbound::html::generate_text_alternative(html));
            (plain, html.clone())
        }
    }
}

fn jmap_address(addr: &Address) -> Value {
    let mut obj = Map::new();
    if let Some(name) = addr.name.as_deref().filter(|n| !n.is_empty()) {
        obj.insert("name".to_string(), Value::String(name.to_string()));
    }
    obj.insert("email".to_string(), Value::String(addr.email.clone()));
    Value::Object(obj)
}

fn classify_pre_submission_error(phase: SendSubmissionPhase, err: JmapError) -> SendFailure {
    let retry_after_secs = match &err {
        JmapError::RateLimited {
            retry_after_secs, ..
        } => Some(*retry_after_secs),
        JmapError::Transport(_)
        | JmapError::HttpStatus {
            status: 500..=599, ..
        } => Some(60),
        _ => None,
    };
    SendFailure::NotSubmitted {
        phase,
        retry_after_secs,
        error: MxrError::from(err),
    }
}

fn classify_submission_error(err: JmapError) -> SendFailure {
    match err {
        JmapError::RateLimited {
            retry_after_secs,
            detail,
        } => SendFailure::NotSubmitted {
            phase: SendSubmissionPhase::ProviderResponse,
            retry_after_secs: Some(retry_after_secs),
            error: MxrError::RateLimited {
                retry_after_secs,
                detail: Some(detail),
            },
        },
        JmapError::Auth(msg) => SendFailure::NotSubmitted {
            phase: SendSubmissionPhase::ProviderResponse,
            retry_after_secs: None,
            error: MxrError::ProviderAuth(msg),
        },
        JmapError::HttpStatus {
            status: status @ (400 | 404 | 413 | 422),
            body,
        } => SendFailure::NotAccepted(MxrError::Provider(format!(
            "JMAP EmailSubmission/set rejected (HTTP {status}): {body}"
        ))),
        JmapError::Transport(ref transport_err)
            if transport_err.is_builder() || transport_err.is_connect() =>
        {
            SendFailure::NotSubmitted {
                phase: SendSubmissionPhase::Dispatch,
                retry_after_secs: Some(60),
                error: MxrError::from(err),
            }
        }
        other => SendFailure::Unknown(MxrError::from(other)),
    }
}

fn find_response<'a>(
    responses: &'a [(String, Value, String)],
    call_id: &str,
) -> Result<&'a (String, Value, String), MxrError> {
    responses
        .iter()
        .find(|entry| entry.2 == call_id)
        .ok_or_else(|| {
            MxrError::Provider(format!("JMAP response missing expected callId '{call_id}'"))
        })
}

fn check_method_error(response: &(String, Value, String)) -> Result<(), MxrError> {
    if let Some(err) = extract_method_error(response) {
        return Err(MxrError::from(JmapError::MethodError {
            error_type: err.error_type,
            description: err.description,
        }));
    }
    Ok(())
}

fn extract_string_array(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map_or_else(Vec::new, |arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
}

fn parse_email_list(
    account_id: &AccountId,
    list: Option<&Value>,
    mailbox_roles: &HashMap<String, Role>,
) -> Vec<SyncedMessage> {
    let Some(items) = list.and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut parsed = Vec::with_capacity(items.len());
    for item in items {
        match parse_email(account_id, item, mailbox_roles) {
            Ok(msg) => parsed.push(msg),
            Err(err) => {
                warn!(error = %err, "skipping malformed JMAP Email entry");
            }
        }
    }
    parsed
}

fn mailbox_id(mailboxes: &[Label], reference: &str) -> mxr_core::provider::Result<String> {
    if mailboxes.iter().any(|m| m.provider_id == reference) {
        return Ok(reference.to_string());
    }
    let role = match reference.to_ascii_uppercase().as_str() {
        "INBOX" => Role::Inbox,
        "TRASH" => Role::Trash,
        "SPAM" => Role::Spam,
        "ARCHIVE" => Role::Archive,
        "SENT" => Role::Sent,
        "DRAFTS" => Role::Drafts,
        _ => return Ok(reference.to_string()),
    };
    mailboxes
        .iter()
        .find(|mailbox| mailbox.role == Some(role))
        .map(|mailbox| mailbox.provider_id.clone())
        .ok_or_else(|| MxrError::Refused(format!("this mail server has no {reference} mailbox")))
}

fn escape_json_pointer_segment(segment: &str) -> String {
    segment.replace('~', "~0").replace('/', "~1")
}

fn set_error(op: &str, id: &str, err: &Value) -> MxrError {
    let message = format_set_error(op, id, err);
    match err.get("type").and_then(Value::as_str) {
        Some("notFound") => MxrError::NotFound(message),
        Some(
            "forbidden" | "invalidPatch" | "invalidProperties" | "singleton" | "tooLarge"
            | "tooManyKeywords" | "tooManyMailboxes" | "willDestroy",
        ) => MxrError::Refused(message),
        _ => MxrError::Provider(message),
    }
}

fn format_set_error(op: &str, id: &str, err: &Value) -> String {
    let err_type = err.get("type").and_then(Value::as_str).unwrap_or("unknown");
    let description = err.get("description").and_then(Value::as_str).unwrap_or("");
    if description.is_empty() {
        format!("JMAP {op} failed for '{id}': {err_type}")
    } else {
        format!("JMAP {op} failed for '{id}': {err_type} ({description})")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mxr_core::{DraftId, DraftIntent, MessageFlags, ReplyHeaders};
    use std::sync::{Arc, Mutex};
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

    fn session_json(base_url: &str) -> Value {
        json!({
            "capabilities": {
                "urn:ietf:params:jmap:core": {},
                "urn:ietf:params:jmap:mail": {},
                "urn:ietf:params:jmap:submission": {}
            },
            "accounts": {
                "acc-1": {
                    "name": "alice@example.test",
                    "isPersonal": true,
                    "isReadOnly": false,
                    "accountCapabilities": {
                        "urn:ietf:params:jmap:mail": {},
                        "urn:ietf:params:jmap:submission": {}
                    }
                }
            },
            "primaryAccounts": {
                "urn:ietf:params:jmap:mail": "acc-1",
                "urn:ietf:params:jmap:submission": "acc-1"
            },
            "username": "alice@example.test",
            "apiUrl": format!("{base_url}/jmap/api"),
            "downloadUrl": format!("{base_url}/jmap/download/{{accountId}}/{{blobId}}/{{name}}"),
            "uploadUrl": format!("{base_url}/jmap/upload/{{accountId}}/"),
            "state": "s1"
        })
    }

    fn loopback_config(server: &MockServer) -> JmapConfig {
        JmapConfig {
            session_url: format!("{}/.well-known/jmap", server.uri()),
            username: "alice@example.test".to_string(),
            password: "secret".to_string(),
            bearer_token: None,
            auth_required: true,
        }
    }

    fn sample_draft(account_id: AccountId) -> Draft {
        let now = Utc::now();
        Draft {
            revision: Some(1),
            id: DraftId::new(),
            account_id,
            from: None,
            reply_headers: Some(ReplyHeaders {
                in_reply_to: "<parent@example.test>".to_string(),
                references: vec!["<root@example.test>".to_string()],
                thread_id: None,
            }),
            intent: DraftIntent::Reply,
            to: vec![Address {
                name: Some("Bob".to_string()),
                email: "bob@example.test".to_string(),
            }],
            cc: vec![Address {
                name: None,
                email: "carol@example.test".to_string(),
            }],
            bcc: vec![Address {
                name: None,
                email: "audit@example.test".to_string(),
            }],
            subject: "Re: Status".to_string(),
            content: DraftContent::markdown("Looks **good**."),
            attachments: Vec::new(),
            managed_attachments: None,
            inline_assets: Vec::new(),
            created_at: now,
            updated_at: now,
            inline_calendar_reply: None,
        }
    }

    struct JmapWireResponder {
        recorded: Arc<Mutex<Vec<Value>>>,
        submission_not_created: bool,
        submission_http_500: bool,
    }

    impl Respond for JmapWireResponder {
        fn respond(&self, request: &Request) -> ResponseTemplate {
            let body: Value = request.body_json().unwrap();
            self.recorded.lock().unwrap().push(body.clone());
            let calls = body["methodCalls"].as_array().unwrap();
            let mut responses = Vec::new();
            for call in calls {
                let name = call[0].as_str().unwrap();
                let call_id = call[2].as_str().unwrap();
                match name {
                    "Mailbox/get" => {
                        responses.push(json!([
                            "Mailbox/get",
                            {
                                "accountId": "acc-1",
                                "state": "m1",
                                "list": [
                                    { "id": "mb-inbox", "name": "Inbox", "role": "inbox" },
                                    { "id": "mb-archive", "name": "Archive", "role": "archive" },
                                    { "id": "mb-drafts", "name": "Drafts", "role": "drafts" },
                                    { "id": "mb-sent", "name": "Sent", "role": "sent" },
                                    { "id": "mb-bills", "name": "Bills" }
                                ]
                            },
                            call_id
                        ]));
                    }
                    "Identity/get" => {
                        responses.push(json!([
                            "Identity/get",
                            {
                                "accountId": "acc-1",
                                "state": "id1",
                                "list": [
                                    { "id": "ident-1", "email": "alice@example.test", "name": "Alice" }
                                ]
                            },
                            call_id
                        ]));
                    }
                    "Email/set" => {
                        responses.push(json!([
                            "Email/set",
                            {
                                "accountId": "acc-1",
                                "oldState": "s1",
                                "newState": "s2",
                                "created": { "e1": { "id": "email-created-77" } }
                            },
                            call_id
                        ]));
                    }
                    "EmailSubmission/set" => {
                        if self.submission_http_500 {
                            return ResponseTemplate::new(500)
                                .set_body_string("upstream gateway timeout");
                        }
                        if self.submission_not_created {
                            responses.push(json!([
                                "EmailSubmission/set",
                                {
                                    "accountId": "acc-1",
                                    "oldState": "sub0",
                                    "newState": "sub0",
                                    "notCreated": {
                                        "sub1": {
                                            "type": "invalidRecipients",
                                            "description": "recipient rejected"
                                        }
                                    }
                                },
                                call_id
                            ]));
                        } else {
                            responses.push(json!([
                                "EmailSubmission/set",
                                {
                                    "accountId": "acc-1",
                                    "oldState": "sub0",
                                    "newState": "sub1",
                                    "created": { "sub1": { "id": "sub-created-1" } }
                                },
                                call_id
                            ]));
                        }
                    }
                    _ => {
                        responses.push(json!(["error", { "type": "unknownMethod" }, call_id]));
                    }
                }
            }
            ResponseTemplate::new(200).set_body_json(json!({
                "methodResponses": responses,
                "sessionState": "s2"
            }))
        }
    }

    #[test]
    fn provider_constructor_rejects_remote_http_url() {
        let cfg = JmapConfig {
            session_url: "http://jmap.remote.example/.well-known/jmap".to_string(),
            username: "u".to_string(),
            password: "p".to_string(),
            bearer_token: None,
            auth_required: true,
        };
        let err = JmapProvider::new(AccountId::new(), cfg)
            .err()
            .expect("remote http URL must be rejected");
        assert!(matches!(err, MxrError::Provider(_)));
    }

    #[tokio::test]
    async fn cannot_calculate_changes_maps_to_sync_cursor_expired() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/.well-known/jmap"))
            .respond_with(ResponseTemplate::new(200).set_body_json(session_json(&server.uri())))
            .mount(&server)
            .await;

        Mock::given(method("POST"))
            .and(path("/jmap/api"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "methodResponses": [
                    [
                        "error",
                        {
                            "type": "cannotCalculateChanges",
                            "description": "state token pruned"
                        },
                        "c0"
                    ]
                ],
                "sessionState": "s99"
            })))
            .mount(&server)
            .await;

        let provider = JmapProvider::new(AccountId::new(), loopback_config(&server)).unwrap();
        let stale_cursor = JmapCursor::delta("s1").encode();
        let err = provider.sync_messages(&stale_cursor).await.unwrap_err();
        assert!(
            matches!(err, MxrError::SyncCursorExpired { .. }),
            "expected SyncCursorExpired, got {err:?}"
        );
    }

    #[tokio::test]
    async fn initial_and_delta_sync_parse_messages_and_track_state() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/.well-known/jmap"))
            .respond_with(ResponseTemplate::new(200).set_body_json(session_json(&server.uri())))
            .mount(&server)
            .await;

        struct SyncResponder;
        impl Respond for SyncResponder {
            fn respond(&self, request: &Request) -> ResponseTemplate {
                let body: Value = request.body_json().unwrap();
                let first_method = body["methodCalls"][0][0].as_str().unwrap();
                let resp = match first_method {
                    "Email/query" => json!({
                        "methodResponses": [
                            [
                                "Email/query",
                                {
                                    "accountId": "acc-1",
                                    "queryState": "s10",
                                    "position": 0,
                                    "ids": ["m1"]
                                },
                                "q0"
                            ],
                            [
                                "Email/get",
                                {
                                    "accountId": "acc-1",
                                    "state": "s10",
                                    "list": [{
                                        "id": "m1",
                                        "threadId": "t1",
                                        "mailboxIds": { "mb-inbox": true },
                                        "keywords": { "$seen": true, "$custom": true },
                                        "messageId": ["m1@example.test"],
                                        "subject": "Hello JMAP",
                                        "from": [{ "name": "Sender", "email": "sender@example.test" }],
                                        "receivedAt": "2026-05-01T10:00:00Z",
                                        "bodyValues": { "1": { "value": "Body text" } }
                                    }],
                                    "notFound": []
                                },
                                "g0"
                            ]
                        ]
                    }),
                    "Email/changes" => json!({
                        "methodResponses": [
                            [
                                "Email/changes",
                                {
                                    "accountId": "acc-1",
                                    "oldState": "s10",
                                    "newState": "s11",
                                    "hasMoreChanges": false,
                                    "created": [],
                                    "updated": [],
                                    "destroyed": ["m1"]
                                },
                                "c0"
                            ]
                        ]
                    }),
                    _ => json!({ "methodResponses": [] }),
                };
                ResponseTemplate::new(200).set_body_json(resp)
            }
        }

        Mock::given(method("POST"))
            .and(path("/jmap/api"))
            .respond_with(SyncResponder)
            .mount(&server)
            .await;

        let provider = JmapProvider::new(AccountId::new(), loopback_config(&server)).unwrap();
        let initial = provider.sync_messages(&SyncCursor::empty()).await.unwrap();
        assert_eq!(initial.upserted.len(), 1);
        assert_eq!(initial.upserted[0].envelope.subject, "Hello JMAP");
        assert!(initial.upserted[0]
            .envelope
            .flags
            .contains(MessageFlags::READ));
        assert!(initial.upserted[0].envelope.keywords.contains("$custom"));
        assert!(!initial.has_more);
        assert_eq!(
            JmapCursor::decode(&initial.next_cursor).unwrap(),
            Some(JmapCursor::delta("s10"))
        );

        let delta = provider.sync_messages(&initial.next_cursor).await.unwrap();
        assert!(delta.upserted.is_empty());
        assert_eq!(delta.deleted_provider_ids, vec!["m1"]);
        assert_eq!(
            JmapCursor::decode(&delta.next_cursor).unwrap(),
            Some(JmapCursor::delta("s11"))
        );
    }

    #[tokio::test]
    async fn send_classified_discovers_session_lazily_and_emits_email_submission_payload() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/.well-known/jmap"))
            .respond_with(ResponseTemplate::new(200).set_body_json(session_json(&server.uri())))
            .expect(1)
            .mount(&server)
            .await;

        let recorded = Arc::new(Mutex::new(Vec::new()));
        Mock::given(method("POST"))
            .and(path("/jmap/api"))
            .respond_with(JmapWireResponder {
                recorded: Arc::clone(&recorded),
                submission_not_created: false,
                submission_http_500: false,
            })
            .mount(&server)
            .await;

        let account_id = AccountId::new();
        let provider = JmapProvider::new(account_id.clone(), loopback_config(&server)).unwrap();
        let draft = sample_draft(account_id);
        let from = Address {
            name: Some("Alice".to_string()),
            email: "alice@example.test".to_string(),
        };

        let receipt = provider
            .send_classified(&draft, &from, "<out-1@example.test>")
            .await
            .unwrap();
        assert_eq!(
            receipt.provider_message_id.as_deref(),
            Some("email-created-77")
        );
        assert_eq!(receipt.rfc2822_message_id, "<out-1@example.test>");

        let requests = recorded.lock().unwrap().clone();
        let email_set = requests
            .iter()
            .find(|req| req["methodCalls"][0][0] == "Email/set")
            .expect("Email/set call must be sent");
        let created_obj = &email_set["methodCalls"][0][1]["create"]["e1"];
        assert_eq!(created_obj["messageId"], json!(["out-1@example.test"]));
        assert_eq!(created_obj["inReplyTo"], json!(["parent@example.test"]));
        assert_eq!(
            created_obj["references"],
            json!(["root@example.test", "parent@example.test"])
        );
        assert_eq!(created_obj["mailboxIds"], json!({ "mb-drafts": true }));

        let sub_set = requests
            .iter()
            .find(|req| req["methodCalls"][0][0] == "EmailSubmission/set")
            .expect("EmailSubmission/set call must be sent");
        let sub_args = &sub_set["methodCalls"][0][1];
        let sub_create = &sub_args["create"]["sub1"];
        assert_eq!(sub_create["emailId"], json!("email-created-77"));
        assert_eq!(sub_create["identityId"], json!("ident-1"));
        assert_eq!(
            sub_create["envelope"]["mailFrom"]["email"],
            json!("alice@example.test")
        );
        assert_eq!(
            sub_create["envelope"]["rcptTo"],
            json!([
                { "email": "bob@example.test" },
                { "email": "carol@example.test" },
                { "email": "audit@example.test" }
            ])
        );
        assert_eq!(
            sub_args["onSuccessUpdateEmail"]["#sub1"]["mailboxIds/mb-drafts"],
            Value::Null
        );
        assert_eq!(
            sub_args["onSuccessUpdateEmail"]["#sub1"]["mailboxIds/mb-sent"],
            Value::Bool(true)
        );
        assert_eq!(
            sub_args["onSuccessUpdateEmail"]["#sub1"]["keywords/$draft"],
            Value::Null
        );
    }

    #[tokio::test]
    async fn send_classified_maps_not_created_and_server_errors_accurately() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/.well-known/jmap"))
            .respond_with(ResponseTemplate::new(200).set_body_json(session_json(&server.uri())))
            .mount(&server)
            .await;

        let recorded = Arc::new(Mutex::new(Vec::new()));
        Mock::given(method("POST"))
            .and(path("/jmap/api"))
            .respond_with(JmapWireResponder {
                recorded: Arc::clone(&recorded),
                submission_not_created: true,
                submission_http_500: false,
            })
            .mount(&server)
            .await;

        let account_id = AccountId::new();
        let provider = JmapProvider::new(account_id.clone(), loopback_config(&server)).unwrap();
        let draft = sample_draft(account_id.clone());
        let from = Address {
            name: None,
            email: "alice@example.test".to_string(),
        };

        let rejected = provider
            .send_classified(&draft, &from, "<out-2@example.test>")
            .await
            .unwrap_err();
        assert!(matches!(rejected, SendFailure::NotAccepted(_)));

        server.reset().await;
        Mock::given(method("GET"))
            .and(path("/.well-known/jmap"))
            .respond_with(ResponseTemplate::new(200).set_body_json(session_json(&server.uri())))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/jmap/api"))
            .respond_with(JmapWireResponder {
                recorded: Arc::clone(&recorded),
                submission_not_created: false,
                submission_http_500: true,
            })
            .mount(&server)
            .await;

        let provider_500 = JmapProvider::new(account_id, loopback_config(&server)).unwrap();
        let unknown = provider_500
            .send_classified(&draft, &from, "<out-3@example.test>")
            .await
            .unwrap_err();
        assert!(matches!(unknown, SendFailure::Unknown(_)));
    }

    #[tokio::test]
    async fn a_refused_label_change_says_whether_the_message_is_gone_or_never_will_change() {
        for (error_type, gone, refused) in [
            ("notFound", true, false),
            ("invalidProperties", false, true),
            ("forbidden", false, true),
            ("rateLimit", false, false),
        ] {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/.well-known/jmap"))
                .respond_with(ResponseTemplate::new(200).set_body_json(session_json(&server.uri())))
                .mount(&server)
                .await;
            Mock::given(method("POST"))
                .and(path("/jmap/api"))
                .and(wiremock::matchers::body_string_contains("Mailbox/get"))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                    "methodResponses": [[
                        "Mailbox/get",
                        { "list": [{ "id": "mb-inbox", "name": "Inbox", "role": "inbox" }] },
                        "m0"
                    ]],
                    "sessionState": "s1"
                })))
                .mount(&server)
                .await;
            Mock::given(method("POST"))
                .and(path("/jmap/api"))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                    "methodResponses": [[
                        "Email/set",
                        {
                            "accountId": "acc-1",
                            "notUpdated": { "m1": { "type": error_type } }
                        },
                        "u0"
                    ]],
                    "sessionState": "s1"
                })))
                .mount(&server)
                .await;
            let provider = JmapProvider::new(AccountId::new(), loopback_config(&server)).unwrap();

            let error = provider
                .apply_mutation(
                    "mut-1",
                    &Mutation::ModifyLabels {
                        provider_message_id: "m1".into(),
                        add: vec![],
                        remove: vec!["mb-inbox".into()],
                    },
                )
                .await
                .unwrap_err();

            assert_eq!(matches!(error, MxrError::NotFound(_)), gone, "{error:?}");
            assert_eq!(matches!(error, MxrError::Refused(_)), refused, "{error:?}");
        }
    }

    #[tokio::test]
    async fn system_label_names_reach_the_server_as_its_own_mailbox_ids() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/.well-known/jmap"))
            .respond_with(ResponseTemplate::new(200).set_body_json(session_json(&server.uri())))
            .mount(&server)
            .await;
        let recorded = Arc::new(Mutex::new(Vec::new()));
        Mock::given(method("POST"))
            .and(path("/jmap/api"))
            .respond_with(JmapWireResponder {
                recorded: recorded.clone(),
                submission_not_created: false,
                submission_http_500: false,
            })
            .mount(&server)
            .await;
        let provider = JmapProvider::new(AccountId::new(), loopback_config(&server)).unwrap();

        for (add, remove, patch) in [
            (
                vec![],
                vec!["INBOX"],
                json!({ "mailboxIds/mb-inbox": null, "mailboxIds/mb-archive": true }),
            ),
            (
                vec!["INBOX"],
                vec![],
                json!({ "mailboxIds/mb-inbox": true, "mailboxIds/mb-archive": null }),
            ),
            (
                vec!["mb-bills"],
                vec!["mb-inbox"],
                json!({ "mailboxIds/mb-bills": true, "mailboxIds/mb-inbox": null }),
            ),
        ] {
            provider
                .apply_mutation(
                    "mut-1",
                    &Mutation::ModifyLabels {
                        provider_message_id: "m1".into(),
                        add: add.into_iter().map(String::from).collect(),
                        remove: remove.into_iter().map(String::from).collect(),
                    },
                )
                .await
                .unwrap();
            let sent = recorded.lock().unwrap().last().unwrap().clone();
            assert_eq!(sent["methodCalls"][0][1]["update"]["m1"], patch);
        }

        let missing = provider
            .apply_mutation(
                "mut-2",
                &Mutation::ModifyLabels {
                    provider_message_id: "m1".into(),
                    add: vec!["SPAM".into()],
                    remove: vec![],
                },
            )
            .await;
        assert!(matches!(missing, Err(MxrError::Refused(_))), "{missing:?}");
    }
}
