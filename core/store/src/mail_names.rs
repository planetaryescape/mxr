use std::collections::HashMap;

use crate::Store;

/// The mail, conversations and drafts to name.
#[derive(Debug, Default)]
pub struct MailNameTargets {
    pub messages: Vec<String>,
    pub threads: Vec<String>,
    pub drafts: Vec<String>,
    /// Email addresses. Each takes the name on its newest message, or itself.
    pub senders: Vec<String>,
}

const MAIL_NAMES: &str =
    "SELECT m.id, substr(m.subject, 1, 240), COALESCE(NULLIF(trim(m.from_name), ''), m.from_email)
        FROM messages m WHERE m.id IN (SELECT value FROM json_each(?1))
    UNION ALL
    SELECT thread_id, subject, sender FROM (
        SELECT m.thread_id, substr(m.subject, 1, 240) AS subject,
               COALESCE(NULLIF(trim(m.from_name), ''), m.from_email) AS sender,
               row_number() OVER (
                   PARTITION BY m.thread_id
                   ORDER BY m.direction = 'outbound', m.date DESC, m.id
               ) AS place
        FROM messages m WHERE m.thread_id IN (SELECT value FROM json_each(?2))
    ) WHERE place = 1
    UNION ALL
    SELECT d.id, substr(d.subject, 1, 240), '' FROM drafts d
        WHERE d.id IN (SELECT value FROM json_each(?3))
    UNION ALL
    SELECT s.value, COALESCE((
        SELECT NULLIF(trim(m.from_name), '') FROM messages m
        WHERE m.from_email = s.value ORDER BY m.date DESC, m.id LIMIT 1
    ), s.value), '' FROM json_each(?4) s";

impl Store {
    /// One line for each id that still exists: "Lease renewal, Sam Okafor". A
    /// conversation takes the sender of its newest received message.
    pub async fn mail_names(
        &self,
        targets: &MailNameTargets,
    ) -> Result<HashMap<String, String>, sqlx::Error> {
        let started_at = std::time::Instant::now();
        let rows: Vec<(String, String, String)> = sqlx::query_as(MAIL_NAMES)
            .bind(crate::encode_json(&targets.messages)?)
            .bind(crate::encode_json(&targets.threads)?)
            .bind(crate::encode_json(&targets.drafts)?)
            .bind(crate::encode_json(&targets.senders)?)
            .fetch_all(self.reader())
            .await?;
        crate::trace_query("mail_names.list", started_at, rows.len());
        Ok(rows
            .into_iter()
            .map(|(id, subject, sender)| {
                let subject = match subject.trim() {
                    "" => "(no subject)",
                    subject => subject,
                };
                let line = if sender.is_empty() {
                    subject.to_string()
                } else {
                    format!("{subject}, {sender}")
                };
                (id, line)
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::MailNameTargets;
    use crate::test_fixtures::{test_account, TestEnvelopeBuilder};
    use crate::Store;

    #[tokio::test]
    async fn a_conversation_takes_the_name_of_the_person_who_wrote_and_gone_mail_has_none() {
        let store = Store::in_memory().await.unwrap();
        let account = test_account();
        store.insert_account(&account).await.unwrap();
        let mut message = TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .build();
        message.subject = "Lease renewal".into();
        message.from.name = Some("Sam Okafor".into());
        store.upsert_envelope(&message).await.unwrap();

        let names = store
            .mail_names(&MailNameTargets {
                messages: vec![message.id.as_str().clone(), "gone".into()],
                threads: vec![message.thread_id.as_str().clone()],
                drafts: Vec::new(),
                senders: vec![message.from.email.clone(), "gone@example.com".into()],
            })
            .await
            .unwrap();

        assert_eq!(names.len(), 4);
        assert_eq!(names[message.from.email.as_str()], "Sam Okafor");
        assert_eq!(names["gone@example.com"], "gone@example.com");
        assert_eq!(
            names[message.id.as_str().as_str()],
            "Lease renewal, Sam Okafor"
        );
        assert_eq!(
            names[message.thread_id.as_str().as_str()],
            "Lease renewal, Sam Okafor"
        );
    }
}
