use super::Item;
use chrono::{DateTime, Duration, Utc};
use mxr_core::id::{AccountId, LabelId, MessageId, ThreadId};
use mxr_core::types::{Envelope, Label, LabelKind, MessageBody};
use mxr_provider_imap::{parse::imap_fetch_to_synced_message, types::FetchedMessage};

pub(super) const OWNER: &str = "alex@demo.mxr.local";
pub(super) fn header<'a>(item: &'a Item, name: &str) -> &'a str {
    item.headers
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map_or("", |(_, value)| value.as_str())
}

fn raw_message(item: &Item) -> Vec<u8> {
    let mut raw = String::new();
    for (name, value) in &item.headers {
        let lower = name.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "content-type" | "mime-version" | "content-transfer-encoding"
        ) {
            continue;
        }
        let value = value.replace("\r\n", "\n").replace('\n', "\r\n\t");
        raw.push_str(&format!("{name}: {value}\r\n"));
    }
    raw.push_str("MIME-Version: 1.0\r\n");
    let parts: Vec<(&str, &str)> = [
        ("text/plain", item.text.as_deref()),
        ("text/html", item.html.as_deref()),
        ("text/calendar; method=REQUEST", item.ics.as_deref()),
    ]
    .into_iter()
    .filter_map(|(kind, body)| Some((kind, body?)))
    .collect();
    if let [(kind, body)] = parts.as_slice() {
        raw.push_str(&format!(
            "Content-Type: {kind}; charset=utf-8\r\nContent-Transfer-Encoding: 8bit\r\n\r\n{body}"
        ));
        return raw.into_bytes();
    }
    raw.push_str("Content-Type: multipart/alternative; boundary=\"mode-bench\"\r\n\r\n");
    for (kind, body) in parts {
        raw.push_str(&format!(
            "--mode-bench\r\nContent-Type: {kind}; charset=utf-8\r\nContent-Transfer-Encoding: 8bit\r\n\r\n{body}\r\n"
        ));
    }
    raw.push_str("--mode-bench--\r\n");
    raw.into_bytes()
}

fn parsed(
    account: &AccountId,
    uid: u32,
    raw: Vec<u8>,
    provider_id: String,
    thread: &ThreadId,
    labels: &[String],
    date: DateTime<Utc>,
) -> (Envelope, MessageBody) {
    let synced = imap_fetch_to_synced_message(
        &FetchedMessage {
            uid,
            flags: vec![],
            envelope: None,
            size: Some(u32::try_from(raw.len()).unwrap()),
            body: Some(raw),
            header: None,
            internal_date: Some(date),
            gmail_labels: vec![],
            gmail_msg_id: None,
            gmail_thread_id: None,
        },
        "INBOX",
        account,
    )
    .unwrap();
    let mut envelope = synced.envelope;
    let mut body = synced.body;
    envelope.id = MessageId::from_scoped_provider_id(account, "mode-bench", &provider_id);
    body.message_id = envelope.id.clone();
    envelope.provider_id = provider_id;
    envelope.thread_id = thread.clone();
    envelope.date = date;
    envelope.label_provider_ids = labels.to_vec();
    (envelope, body)
}

fn plain(
    from: &str,
    to: &str,
    subject: &str,
    id: &str,
    reply_to: Option<&str>,
    text: &str,
) -> Vec<u8> {
    let reference = reply_to.map_or(String::new(), |id| {
        format!("In-Reply-To: {id}\r\nReferences: {id}\r\n")
    });
    format!(
        "From: {from}\r\nTo: {to}\r\nSubject: {subject}\r\nMessage-ID: {id}\r\n{reference}MIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: 8bit\r\n\r\n{text}"
    )
    .into_bytes()
}

pub(super) fn mailbox(
    account: &AccountId,
    items: &[Item],
    now: DateTime<Utc>,
) -> Vec<(Envelope, MessageBody)> {
    let mut mail = Vec::new();
    let sent = vec!["SENT".to_string()];
    let inbox = vec!["INBOX".to_string()];
    for (index, item) in items.iter().enumerate() {
        let uid = u32::try_from(index * 100 + 1).unwrap();
        let from = header(item, "from");
        let when = now - Duration::hours(2) - Duration::minutes(i64::try_from(index).unwrap());
        let thread = ThreadId::from_provider_id("mode-bench", &item.id);
        let mut extra = 0u32;
        let mut push = |raw: Vec<u8>, thread: &ThreadId, labels: &[String], at: DateTime<Utc>| {
            extra += 1;
            mail.push(parsed(
                account,
                uid + extra,
                raw,
                format!("{}-context-{extra}", item.id),
                thread,
                labels,
                at,
            ));
        };
        if item.context.wrote_to_sender {
            let id = format!("<{}-wrote@demo.mxr.local>", item.id);
            push(
                plain(
                    OWNER,
                    from,
                    "Catching up",
                    &id,
                    None,
                    "Thanks, speak soon.\r\nAlex",
                ),
                &ThreadId::from_provider_id("mode-bench-wrote", &item.id),
                &sent,
                now - Duration::days(60),
            );
        }
        for (n, subject) in item.context.sender_subjects.iter().enumerate() {
            push(
                plain(
                    from,
                    OWNER,
                    subject,
                    &format!("<{}-history-{n}@history.example>", item.id),
                    None,
                    "",
                ),
                &ThreadId::from_provider_id("mode-bench-history", &format!("{}-{n}", item.id)),
                &inbox,
                now - Duration::days(30 + i64::try_from(n).unwrap()),
            );
        }
        let referenced = header(item, "in-reply-to").trim().to_string();
        let last = item.context.earlier.len().saturating_sub(1);
        let to = header(item, "to");
        let only_copied = header(item, "cc").contains("alex@") && !to.contains("alex@");
        let copied_to = if only_copied {
            format!("{to}\r\nCc: {OWNER}")
        } else {
            OWNER.to_string()
        };
        for (n, earlier) in item.context.earlier.iter().enumerate() {
            let id = if n == last && referenced.starts_with('<') {
                referenced.clone()
            } else {
                format!("<{}-earlier-{n}@thread.example>", item.id)
            };
            let (sender, recipient, labels) = if earlier.from_me {
                (OWNER, from, &sent)
            } else {
                (from, copied_to.as_str(), &inbox)
            };
            push(
                plain(
                    sender,
                    recipient,
                    &earlier.subject,
                    &id,
                    None,
                    &earlier.text,
                ),
                &thread,
                labels,
                when - Duration::days(earlier.days_ago.max(1))
                    + Duration::minutes(i64::try_from(n).unwrap()),
            );
        }
        let labels = if item.gmail_labels.is_empty() {
            inbox.clone()
        } else {
            item.gmail_labels.clone()
        };
        mail.push(parsed(
            account,
            uid,
            raw_message(item),
            item.id.clone(),
            &thread,
            &labels,
            when,
        ));
    }
    mail
}

pub(super) fn labels(account: &AccountId) -> Vec<Label> {
    [
        "INBOX",
        "SENT",
        "IMPORTANT",
        "UNREAD",
        "STARRED",
        "CATEGORY_PERSONAL",
        "CATEGORY_UPDATES",
        "CATEGORY_PROMOTIONS",
        "CATEGORY_SOCIAL",
        "CATEGORY_FORUMS",
    ]
    .into_iter()
    .map(|name| Label {
        id: LabelId::from_provider_id("mode-bench", name),
        account_id: account.clone(),
        name: name.to_string(),
        kind: LabelKind::System,
        color: None,
        provider_id: name.to_string(),
        unread_count: 0,
        total_count: 0,
        role: None,
    })
    .collect()
}
