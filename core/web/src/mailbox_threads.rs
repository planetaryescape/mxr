//! Thread-aware mailbox paging for `/mail/mailbox?view=threads`.
//!
//! Paging envelopes and grouping them by thread in the bridge splits one
//! thread across pages and makes `message_count` page-local. The bridge pages
//! whole threads with `Request::ListThreads` and hydrates each row from the
//! thread's envelopes. Ad-hoc search results start from matched messages, so
//! their threads are fetched by id.

use super::chrome::{derived_counts, lens_label_name, unscoped_label_role, BridgeChrome};
use super::chrome::{MessageRowView, THREAD_ROW_PARTICIPANT_LIMIT};
use super::envelope_list::{list_envelopes_by_message_ids, list_row_view};
use super::row_labels::{annotate_row_labels, LabelCatalog};
use super::*;
use mxr_core::{MessageFlags, Role, Thread};
use mxr_protocol::THREADS_BY_ID_MAX;

/// Envelope lookups are batched so a page of very long threads never builds
/// one oversized IPC frame.
const ENVELOPE_BATCH: usize = 500;

pub(crate) struct ThreadPage {
    pub(crate) lens_label: String,
    pub(crate) counts: MailboxCounts,
    pub(crate) rows: Vec<(DateTime<Utc>, MessageRowView)>,
    /// Envelope behind each row, for per-row annotations.
    pub(crate) row_envelopes: Vec<Envelope>,
    /// Threads the daemon returned; drives `has_more` in thread units.
    pub(crate) thread_count: usize,
    pub(crate) has_more: Option<bool>,
    pub(crate) degraded: Option<mxr_protocol::SearchDegraded>,
}

/// Which of a thread's messages sit in the lens, for choosing a row's
/// mutation targets.
pub(crate) enum Membership<'a> {
    Label(Option<&'a Label>),
    /// Every message outside Trash and Spam, judged by the message and by the
    /// role of its own account's labels, like `Role`.
    AllMail(&'a [Label]),
    /// A system mailbox across accounts. Each message is judged against the
    /// labels of its own account that have this role, because providers name
    /// the same mailbox differently (`SENT` on Gmail, `Sent Items` on IMAP).
    /// A message no such label matches is not in the lens, and a thread with
    /// none is not a row: a thread-level action must never reach a message
    /// that is not in the mailbox the user is looking at.
    Role {
        role: Role,
        labels: &'a [Label],
    },
    Subscription {
        sender_email: Option<&'a str>,
        labels: &'a [Label],
    },
    MessageSet(HashSet<MessageId>),
}

impl Membership<'_> {
    fn contains(&self, envelope: &Envelope) -> bool {
        match self {
            Membership::Label(label) => label.is_some_and(|label| {
                label.account_id == envelope.account_id && envelope_has_label(envelope, label)
            }),
            Membership::AllMail(labels) => {
                !envelope.is_trash_or_spam()
                    && !labels.iter().any(|label| {
                        label.account_id == envelope.account_id
                            && matches!(label.system_mailbox_role(), Some(Role::Trash | Role::Spam))
                            && envelope_has_label(envelope, label)
                    })
            }
            Membership::Role { role, labels } => {
                if *role == Role::Starred {
                    return envelope.flags.contains(MessageFlags::STARRED);
                }
                labels.iter().any(|label| {
                    label.account_id == envelope.account_id
                        && label.system_mailbox_role() == Some(*role)
                        && envelope_has_label(envelope, label)
                })
            }
            Membership::Subscription {
                sender_email,
                labels,
            } => {
                if envelope.is_trash_or_spam()
                    || labels.iter().any(|label| {
                        label.account_id == envelope.account_id
                            && matches!(label.system_mailbox_role(), Some(Role::Trash | Role::Spam))
                            && envelope_has_label(envelope, label)
                    })
                {
                    return false;
                }
                match sender_email {
                    Some(email) => envelope.from.email.eq_ignore_ascii_case(email),
                    None => {
                        !envelope.from.email.is_empty()
                            && !matches!(
                                envelope.unsubscribe,
                                mxr_core::types::UnsubscribeMethod::None
                            )
                    }
                }
            }
            Membership::MessageSet(ids) => ids.contains(&envelope.id),
        }
    }
}

/// The lens-specific inputs to a thread listing.
struct ThreadLens<'a> {
    label_filter: Option<LabelId>,
    /// System mailbox to list across every account; set only without an
    /// account scope.
    label_role: Option<String>,
    category_id: Option<mxr_core::CategoryId>,
    saved_search: Option<String>,
    subscription_sender: Option<String>,
    subscriptions: bool,
    membership: Membership<'a>,
    /// Unread and total to show; `None` falls back to the page.
    counts: Option<(u32, u32)>,
    lens_label: String,
}

fn thread_lens<'a>(
    chrome: &'a BridgeChrome,
    lens: &'a MailboxLensRequest,
    account_id: Option<&AccountId>,
) -> Result<Option<ThreadLens<'a>>, BridgeError> {
    let role_membership = |role: Role| {
        if account_id.is_none() {
            Membership::Role {
                role,
                labels: &chrome.scope_labels,
            }
        } else {
            Membership::Label(chrome.mailbox_label(role))
        }
    };
    Ok(Some(match lens.kind {
        MailboxLensKind::Inbox => ThreadLens {
            label_filter: chrome.inbox_label_id.clone(),
            label_role: account_id
                .is_none()
                .then(|| Role::Inbox.system_mailbox_wire_name().map(str::to_string))
                .flatten(),
            category_id: None,
            saved_search: None,
            subscription_sender: None,
            subscriptions: false,
            membership: role_membership(Role::Inbox),
            counts: chrome.role_counts(Role::Inbox),
            lens_label: "Inbox".to_string(),
        },
        MailboxLensKind::AllMail => ThreadLens {
            label_filter: None,
            label_role: Role::AllMail.system_mailbox_wire_name().map(str::to_string),
            category_id: None,
            saved_search: None,
            subscription_sender: None,
            subscriptions: false,
            membership: Membership::AllMail(&chrome.scope_labels),
            counts: Some(
                chrome
                    .role_counts(Role::AllMail)
                    .unwrap_or_else(|| (0, chrome.all_accounts_total.unwrap_or(0))),
            ),
            lens_label: "All Mail".to_string(),
        },
        MailboxLensKind::Label => {
            let label_id = lens
                .label_id
                .as_deref()
                .ok_or_else(|| BridgeError::BadRequest("label lens missing label_id".into()))
                .and_then(parse_label_id)?;
            let label = chrome.label_by_id(&label_id);
            let label_role = unscoped_label_role(account_id, label);
            let membership = match (
                label_role.is_some(),
                label.and_then(Label::system_mailbox_role),
            ) {
                (true, Some(role)) => role_membership(role),
                _ => Membership::Label(label),
            };
            ThreadLens {
                label_filter: Some(label_id),
                label_role,
                category_id: None,
                saved_search: None,
                subscription_sender: None,
                subscriptions: false,
                membership,
                counts: label.map(|label| chrome.label_counts(label)),
                lens_label: label.map_or_else(|| "Label".to_string(), lens_label_name),
            }
        }
        MailboxLensKind::Starred => ThreadLens {
            label_filter: None,
            label_role: Role::Starred.system_mailbox_wire_name().map(str::to_string),
            category_id: None,
            saved_search: None,
            subscription_sender: None,
            subscriptions: false,
            membership: Membership::Role {
                role: Role::Starred,
                labels: &chrome.scope_labels,
            },
            counts: chrome.role_counts(Role::Starred),
            lens_label: "Starred".to_string(),
        },
        MailboxLensKind::Category => {
            let category_id: mxr_core::CategoryId = lens
                .category_id
                .as_deref()
                .ok_or_else(|| BridgeError::BadRequest("category lens missing category_id".into()))?
                .parse()
                .map_err(|_| BridgeError::BadRequest("invalid category_id".into()))?;
            let category = chrome
                .categories
                .iter()
                .find(|item| item.id == category_id)
                .ok_or_else(|| {
                    BridgeError::BadRequest("category not found in this account".into())
                })?;
            ThreadLens {
                label_filter: None,
                label_role: None,
                category_id: Some(category_id),
                saved_search: None,
                subscription_sender: None,
                subscriptions: false,
                membership: Membership::AllMail(&chrome.scope_labels),
                counts: Some((category.unread_count, category.total_count)),
                lens_label: category.name.clone(),
            }
        }
        MailboxLensKind::SavedSearch => {
            let name = lens.saved_search.as_deref().ok_or_else(|| {
                BridgeError::BadRequest("saved search lens missing saved_search".into())
            })?;
            ThreadLens {
                label_filter: None,
                label_role: None,
                category_id: None,
                saved_search: Some(name.to_string()),
                subscription_sender: None,
                subscriptions: false,
                membership: Membership::AllMail(&chrome.scope_labels),
                counts: None,
                lens_label: chrome
                    .searches
                    .iter()
                    .find(|search| search.name == name)
                    .map_or_else(|| name.to_string(), |search| search.name.clone()),
            }
        }
        MailboxLensKind::Subscription => {
            let (lens_label, counts) = match lens.sender_email.as_deref() {
                Some(sender_email) => (
                    chrome
                        .subscriptions
                        .iter()
                        .find(|subscription| subscription.sender_email == sender_email)
                        .and_then(|subscription| subscription.sender_name.clone())
                        .unwrap_or_else(|| sender_email.to_string()),
                    None,
                ),
                None => (
                    "Subscriptions".to_string(),
                    Some((
                        chrome
                            .subscriptions
                            .iter()
                            .filter(|subscription| {
                                !subscription.latest_flags.contains(MessageFlags::READ)
                            })
                            .count() as u32,
                        chrome.subscriptions.len() as u32,
                    )),
                ),
            };
            ThreadLens {
                label_filter: None,
                label_role: None,
                category_id: None,
                saved_search: None,
                subscription_sender: lens.sender_email.clone(),
                subscriptions: true,
                membership: Membership::Subscription {
                    sender_email: lens.sender_email.as_deref(),
                    labels: &chrome.scope_labels,
                },
                counts,
                lens_label,
            }
        }
    }))
}

/// Returns `None` for lenses that have no daemon-side thread listing; the
/// caller falls back to grouping an envelope page.
pub(crate) async fn load_thread_page(
    socket_path: &Path,
    chrome: &BridgeChrome,
    lens: &MailboxLensRequest,
    account_id: Option<&AccountId>,
    limit: u32,
    offset: u32,
) -> Result<Option<ThreadPage>, BridgeError> {
    let Some(thread_lens) = thread_lens(chrome, lens, account_id)? else {
        return Ok(None);
    };
    let (threads, scope_message_ids, has_more, degraded) = match ipc_request(
        socket_path,
        Request::ListThreads {
            account_id: account_id.cloned(),
            label_id: thread_lens.label_filter.clone(),
            limit,
            offset,
            sort: Some(SortOrder::DateDesc),
            label_role: thread_lens.label_role.clone(),
            thread_ids: Vec::new(),
            category_id: thread_lens.category_id.clone(),
            saved_search: thread_lens.saved_search.clone(),
            subscription_sender: thread_lens.subscription_sender.clone(),
            subscriptions: thread_lens.subscriptions,
        },
    )
    .await?
    {
        ResponseData::Threads {
            threads,
            scope_message_ids,
            has_more,
            degraded,
        } => (threads, scope_message_ids, has_more, degraded),
        _ => return Err(BridgeError::UnexpectedResponse),
    };

    let envelopes_by_id = thread_envelopes(socket_path, &threads).await?;
    let membership = match scope_message_ids {
        Some(ids) => Membership::MessageSet(ids.into_iter().collect()),
        None => thread_lens.membership,
    };

    let ThreadRows {
        mut rows,
        row_envelopes,
        dropped,
    } = thread_rows(&threads, &envelopes_by_id, &membership);
    if !dropped.is_empty() {
        tracing::debug!(
            dropped = dropped.len(),
            thread_ids = ?dropped.iter().map(ToString::to_string).collect::<Vec<_>>(),
            "thread page left out threads with no message in the lens"
        );
    }

    let page_envelopes = envelopes_by_id.values().cloned().collect::<Vec<_>>();
    let catalog = LabelCatalog::load(socket_path, &page_envelopes, &chrome.labels).await;
    annotate_row_labels(&mut rows, &page_envelopes, &catalog);

    let counts = thread_lens
        .counts
        .map_or_else(|| derived_counts(&page_envelopes), MailboxCounts::from);

    Ok(Some(ThreadPage {
        lens_label: thread_lens.lens_label,
        counts,
        rows,
        row_envelopes,
        thread_count: threads.len(),
        has_more,
        degraded,
    }))
}

async fn thread_envelopes(
    socket_path: &Path,
    threads: &[Thread],
) -> Result<HashMap<MessageId, Envelope>, BridgeError> {
    let message_ids = threads
        .iter()
        .flat_map(|thread| thread.message_ids.iter().cloned())
        .collect::<Vec<_>>();
    let mut envelopes_by_id = HashMap::with_capacity(message_ids.len());
    for batch in message_ids.chunks(ENVELOPE_BATCH) {
        for envelope in list_envelopes_by_message_ids(socket_path, batch).await? {
            envelopes_by_id.insert(envelope.id.clone(), envelope);
        }
    }
    Ok(envelopes_by_id)
}

/// One row per matched message's thread, in the order given. The row shows
/// the first message that matched. Its `message_ids` are what an action on
/// the row covers, and its count and unread mark describe those messages: the
/// ones that sit where a match sits, so mail in the trash or in spam joins
/// only when a match is there too. A draft joins only when it matched. When an
/// account's labels are unknown, the row covers the matches alone.
pub(crate) async fn matched_thread_rows(
    socket_path: &Path,
    account_id: Option<&AccountId>,
    matched: &[Envelope],
    known_labels: &[Label],
) -> Result<Vec<(DateTime<Utc>, MessageRowView)>, BridgeError> {
    let mut threads = HashMap::<ThreadId, Thread>::with_capacity(matched.len());
    let thread_ids = matched
        .iter()
        .map(|envelope| envelope.thread_id.clone())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    for batch in thread_ids.chunks(THREADS_BY_ID_MAX) {
        match ipc_request(
            socket_path,
            Request::ListThreads {
                account_id: account_id.cloned(),
                label_id: None,
                limit: batch.len() as u32,
                offset: 0,
                sort: None,
                label_role: None,
                thread_ids: batch.to_vec(),
                category_id: None,
                saved_search: None,
                subscription_sender: None,
                subscriptions: false,
            },
        )
        .await?
        {
            ResponseData::Threads { threads: found, .. } => {
                threads.extend(found.into_iter().map(|thread| (thread.id.clone(), thread)));
            }
            _ => return Err(BridgeError::UnexpectedResponse),
        }
    }
    let found = threads.values().cloned().collect::<Vec<_>>();
    let mut envelopes_by_id = thread_envelopes(socket_path, &found).await?;
    for envelope in matched {
        envelopes_by_id
            .entry(envelope.id.clone())
            .or_insert_with(|| envelope.clone());
    }
    let page_envelopes = envelopes_by_id.values().cloned().collect::<Vec<_>>();
    let catalog = LabelCatalog::load(socket_path, &page_envelopes, known_labels).await;

    let mut hits = HashMap::<&ThreadId, Vec<&Envelope>>::new();
    for envelope in matched {
        hits.entry(&envelope.thread_id).or_default().push(envelope);
    }
    let mut seen = HashSet::new();
    let mut rows = matched
        .iter()
        .filter(|envelope| seen.insert(envelope.thread_id.clone()))
        .map(|envelope| {
            let Some(thread) = threads.get(&envelope.thread_id) else {
                let matches = &hits[&envelope.thread_id];
                let mut row = list_row_view(envelope);
                row.kind = "thread";
                row.message_ids = Some(matches.iter().map(|hit| hit.id.to_string()).collect());
                row.message_count = Some(matches.len() as u32);
                row.unread = matches
                    .iter()
                    .any(|hit| !hit.flags.contains(MessageFlags::READ));
                return (envelope.date, row);
            };
            let members = thread
                .message_ids
                .iter()
                .filter_map(|id| envelopes_by_id.get(id))
                .collect::<Vec<_>>();
            let matches = &hits[&envelope.thread_id];
            let places = matches
                .iter()
                .map(|hit| catalog.trash_and_spam(hit))
                .collect::<HashSet<_>>();
            let only_drafts = matches.iter().all(|hit| catalog.is_draft(hit));
            let targets = members
                .iter()
                .copied()
                .filter(|member| {
                    let matched = matches.iter().any(|hit| hit.id == member.id);
                    if catalog.is_draft(member) {
                        return matched && only_drafts;
                    }
                    matched
                        || catalog.knows(member) && places.contains(&catalog.trash_and_spam(member))
                })
                .collect::<Vec<_>>();
            let mut row = conversation_row(thread, &members, &targets, envelope);
            row.message_count = Some(targets.len() as u32);
            row.unread = targets
                .iter()
                .any(|target| !target.flags.contains(MessageFlags::READ));
            (envelope.date, row)
        })
        .collect::<Vec<_>>();
    annotate_row_labels(&mut rows, &page_envelopes, &catalog);
    Ok(rows)
}

/// The rows one page builds from the daemon's threads.
pub(crate) struct ThreadRows {
    pub(crate) rows: Vec<(DateTime<Utc>, MessageRowView)>,
    /// Envelope behind each row, in row order.
    pub(crate) row_envelopes: Vec<Envelope>,
    /// Threads with no message in the lens, so no row. A thread drops when
    /// the page holds none of its envelopes, or, in a role view, when none of
    /// its envelopes is in the mailbox. The daemon lists by the stored role
    /// and the bridge judges by the labels fetched with the chrome, so a sync
    /// that changes a label between those two reads can drop a row.
    pub(crate) dropped: Vec<ThreadId>,
}

pub(crate) fn thread_rows(
    threads: &[Thread],
    envelopes_by_id: &HashMap<MessageId, Envelope>,
    membership: &Membership<'_>,
) -> ThreadRows {
    let mut built = ThreadRows {
        rows: Vec::with_capacity(threads.len()),
        row_envelopes: Vec::with_capacity(threads.len()),
        dropped: Vec::new(),
    };
    for thread in threads {
        let envelopes = thread
            .message_ids
            .iter()
            .filter_map(|id| envelopes_by_id.get(id))
            .collect::<Vec<_>>();
        match thread_row(thread, &envelopes, membership) {
            Some((date, row, latest)) => {
                built.rows.push((date, row));
                built.row_envelopes.push(latest.clone());
            }
            None => built.dropped.push(thread.id.clone()),
        }
    }
    built
}

pub(crate) fn envelope_has_label(envelope: &Envelope, label: &Label) -> bool {
    envelope
        .label_provider_ids
        .iter()
        .any(|id| id == &label.provider_id || id == &label.name)
}

/// Build one thread row. `message_ids` lists the thread's messages that sit
/// in the lens, so a thread-level action touches exactly what the row
/// represents. The row's id, sender, subject, snippet and date come from the
/// newest in-lens message, which is also what the daemon sorted the page by.
/// `None` when the thread has no message in the lens.
fn thread_row<'a>(
    thread: &Thread,
    envelopes: &[&'a Envelope],
    membership: &Membership<'_>,
) -> Option<(DateTime<Utc>, MessageRowView, &'a Envelope)> {
    let in_lens = envelopes
        .iter()
        .copied()
        .filter(|envelope| membership.contains(envelope))
        .collect::<Vec<_>>();
    let latest = *in_lens.iter().max_by_key(|envelope| envelope.date)?;
    let row = conversation_row(thread, envelopes, &in_lens, latest);
    Some((latest.date, row, latest))
}

/// A thread's row, showing `shown`. `message_ids` are the `targets`; the
/// counts, the star and the attachment mark cover every message.
fn conversation_row(
    thread: &Thread,
    envelopes: &[&Envelope],
    targets: &[&Envelope],
    shown: &Envelope,
) -> MessageRowView {
    let mut row = list_row_view(shown);
    row.kind = "thread";
    row.message_count = Some(thread.message_count);
    row.message_ids = Some(
        targets
            .iter()
            .map(|envelope| envelope.id.to_string())
            .collect(),
    );
    row.participants = Some(
        thread
            .participants
            .iter()
            .take(THREAD_ROW_PARTICIPANT_LIMIT)
            .cloned()
            .collect(),
    );
    row.unread = thread.unread_count > 0;
    let starred_message_ids = envelopes
        .iter()
        .filter(|envelope| envelope.flags.contains(MessageFlags::STARRED))
        .map(|envelope| envelope.id.to_string())
        .collect::<Vec<_>>();
    row.starred = !starred_message_ids.is_empty();
    row.starred_message_ids = Some(starred_message_ids);
    row.has_attachments = envelopes.iter().any(|envelope| envelope.has_attachments);
    row
}
