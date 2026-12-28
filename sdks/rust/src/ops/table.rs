use crate::{replies, types};
use std::collections::HashMap;
use std::path::PathBuf;

operations! {
    GetRemoteReady {
    } -> replies::RemoteReady {
        types::Reply::RemoteReady { accepting_mail, shutdown_deadline_at, boot_id, attachment_transfer_supported, capabilities, draft_attachment_upload_supported, draft_revision_supported, send_outcome_supported, protocol_version, min_protocol_version, host_id, workspace, client_id } => replies::RemoteReady { accepting_mail, shutdown_deadline_at, boot_id, attachment_transfer_supported, capabilities, draft_attachment_upload_supported, draft_revision_supported, send_outcome_supported, protocol_version, min_protocol_version, host_id, workspace, client_id },
    }

    /// Portable compose preview. Declarations are unpersisted; no upload, audit or token is written.
    PreviewDraft {
        required { draft: types::Draft, context: types::DraftSafetyContextData, pending_attachments: Vec<types::DraftAttachment> }
    } -> replies::DraftPreview {
        types::Reply::DraftPreview { requires_save, draft, from, workspace, send_identity, pending_attachments, report } => replies::DraftPreview { requires_save, draft, from, workspace, send_identity, pending_attachments, report },
    }

    RemoteAuthority {
        required { request: types::RemoteRequest }
    } -> types::RemoteResponse {
        types::Reply::RemoteAuthority { response } => response,
    }

    ListEnvelopes {
        optional { label_id: types::LabelId, account_id: types::AccountId, label_role: String [into] }
        default { limit: u32 = 50, offset: u32 = 0 }
    } -> Vec<types::Envelope> {
        types::Reply::Envelopes { envelopes } => envelopes,
    }

    ListEnvelopesByIds {
        required { message_ids: Vec<types::MessageId> }
    } -> Vec<types::Envelope> {
        types::Reply::Envelopes { envelopes } => envelopes,
    }

    GetEnvelope {
        required { message_id: types::MessageId }
    } -> types::Envelope {
        types::Reply::Envelope { envelope } => envelope,
    }

    GetBody {
        required { message_id: types::MessageId }
    } -> types::MessageBody {
        types::Reply::Body { body } => body,
    }

    GetInvite {
        required { message_id: types::MessageId }
    } -> types::CalendarInviteData {
        types::Reply::Invite { invite } => invite,
    }

    ListInvites {
        optional { account_id: types::AccountId }
        default { limit: u32 = 50 }
    } -> Vec<types::CalendarInviteData> {
        types::Reply::Invites { invites } => invites,
    }

    ListCalendarEvents {
        optional { account_id: types::AccountId, since_utc: i64 }
        default { limit: u32 = 50 }
    } -> Vec<types::CalendarEventData> {
        types::Reply::CalendarEvents { events } => events,
    }

    ExportCalendarIcs {
        required { message_id: types::MessageId }
    } -> replies::CalendarIcs {
        types::Reply::CalendarIcs { ics, filename } => replies::CalendarIcs { ics, filename },
    }

    GetCalDavStatus {
    } -> types::CalDavStatusData {
        types::Reply::CalDavStatus { status } => status,
    }

    ListCalDavEvents {
        optional { start_utc: i64, end_utc: i64 }
        default { limit: u32 = 200 }
    } -> replies::CalDavEvents {
        types::Reply::CalDavEvents { events, connected, host } => replies::CalDavEvents {
            events,
            connected,
            host,
        },
    }

    SetCalDavConnection {
        optional { connection: types::CalDavConnectionData }
    } -> types::CalDavStatusData {
        types::Reply::CalDavStatus { status } => status,
    }

    PushCalendarEventCalDav {
        required { message_id: types::MessageId }
        default { dry_run: bool = false, force: bool = false }
    } -> types::CalDavWriteData {
        types::Reply::CalDavWrite { result } => result,
    }

    DeleteCalendarEventCalDav {
        required { message_id: types::MessageId }
        default { dry_run: bool = false, force: bool = false }
    } -> types::CalDavWriteData {
        types::Reply::CalDavWrite { result } => result,
    }

    BackfillCalendarInvites {
        optional { account_id: types::AccountId }
    } -> replies::CalendarInviteBackfill {
        types::Reply::CalendarInviteBackfill { backfilled, rehydrated } => replies::CalendarInviteBackfill { backfilled, rehydrated },
    }

    RespondInvite {
        required { message_id: types::MessageId, action: types::CalendarInviteActionData }
        default { dry_run: bool = false }
    } -> replies::InviteAnswer {
        types::Reply::InviteResponsePreview { preview } => replies::InviteAnswer::Preview(preview),
        types::Reply::InviteResponseSent { result } => replies::InviteAnswer::Sent(result),
    }

    /// Build (without sending) the iCal REPLY for an invite — used by the
    /// "respond with comment" compose path so the SPA / TUI receive the same
    /// `CalendarInviteResponsePreview` the auto-send path uses internally.
    PrepareInviteResponse {
        required { message_id: types::MessageId, action: types::CalendarInviteActionData }
    } -> types::CalendarInviteResponsePreview {
        types::Reply::InviteResponsePreview { preview } => preview,
    }

    /// Mark a previously-received invite as answered in the local store.
    /// Called by the daemon's send-completion hook after a comment-compose
    /// draft (`Draft.inline_calendar_reply.is_some()`) finishes sending, since
    /// that path bypasses `RespondInvite`.
    MarkInviteAnswered {
        required { message_id: types::MessageId, attendee_email: String [into], partstat: types::CalendarPartstat }
    } -> () {
        types::Reply::Acknowledged => (),
    }

    GetHtmlImageAssets {
        required { message_id: types::MessageId }
        default { allow_remote: bool = false }
    } -> replies::HtmlImageAssets {
        types::Reply::HtmlImageAssets { message_id, assets } => replies::HtmlImageAssets { message_id, assets },
    }

    /// Read one bounded chunk of an inline source present in this message's HTML.
    /// Remote web resources and host file sources cannot be requested.
    ReadInlineImage {
        required { message_id: types::MessageId, source: String [into], offset: u64, length: u32 }
    } -> types::InlineImageChunkData {
        types::Reply::InlineImageChunk { chunk } => chunk,
    }

    DownloadAttachment {
        required { message_id: types::MessageId, attachment_id: types::AttachmentId }
        optional { destination: PathBuf }
    } -> types::AttachmentFile {
        types::Reply::AttachmentFile { file } => file,
    }

    /// Validate upload declaration without creating a draft, resource or file.
    PreviewDraftAttachment {
        required { metadata: types::DraftAttachment }
    } -> types::DraftAttachment {
        types::Reply::DraftAttachment { metadata } => metadata,
    }

    BeginDraftAttachment {
        required { metadata: types::DraftAttachment }
    } -> types::DraftAttachment {
        types::Reply::DraftAttachment { metadata } => metadata,
    }

    WriteDraftAttachmentChunk {
        required { draft_id: types::DraftId, account_id: types::AccountId, resource_id: types::DraftAttachmentId, offset: u64, data_base64: String [into] }
    } -> () {
        types::Reply::Ack => (),
    }

    FinalizeDraftAttachment {
        required { draft_id: types::DraftId, account_id: types::AccountId, resource_id: types::DraftAttachmentId }
    } -> types::DraftAttachment {
        types::Reply::DraftAttachment { metadata } => metadata,
    }

    /// Describe an attachment for a path-free, integrity-checked transfer.
    GetAttachmentTransferMetadata {
        required { message_id: types::MessageId, attachment_id: types::AttachmentId }
    } -> types::AttachmentTransferMetadata {
        types::Reply::AttachmentTransferMetadata { metadata } => metadata,
    }

    /// Read one bounded range from a previously described attachment.
    ReadAttachmentChunk {
        required { message_id: types::MessageId, attachment_id: types::AttachmentId, offset: u64, length: u32 }
    } -> types::AttachmentChunk {
        types::Reply::AttachmentChunk { chunk } => chunk,
    }

    OpenAttachment {
        required { message_id: types::MessageId, attachment_id: types::AttachmentId }
    } -> types::AttachmentFile {
        types::Reply::AttachmentFile { file } => file,
    }

    ListBodies {
        required { message_ids: Vec<types::MessageId> }
    } -> replies::Bodies {
        types::Reply::Bodies { bodies, failures } => replies::Bodies { bodies, failures },
    }

    GetThread {
        required { thread_id: types::ThreadId }
        optional { window: types::ThreadWindow }
    } -> replies::Thread {
        types::Reply::Thread { thread, messages, summary } => replies::Thread { thread, messages, summary },
    }

    /// Paginated list of threads in date-descending order (most-recent
    /// first), with optional account/label filters. Each returned
    /// `Thread` carries its full `message_ids` member list.
    ListThreads {
        optional { account_id: types::AccountId, label_id: types::LabelId, sort: types::SortOrder, label_role: String [into], category_id: types::CategoryId, saved_search: String [into], subscription_sender: String [into] }
        default { limit: u32 = 50, offset: u32 = 0, thread_ids: Vec<types::ThreadId> = Default::default(), subscriptions: bool = false }
    } -> Vec<types::Thread> {
        types::Reply::Threads { threads, .. } => threads,
    }

    ListLabels {
        optional { account_id: types::AccountId }
        default { all_accounts: bool = false }
    } -> Vec<types::Label> {
        types::Reply::Labels { labels } => labels,
    }

    /// Unread and total for each system mailbox, summed over the named
    /// account or, with none, every enabled account. A daemon that predates
    /// it answers with an error and callers fall back to summing labels.
    SystemMailboxCounts {
        optional { account_id: types::AccountId }
    } -> Vec<types::SystemMailboxCount> {
        types::Reply::SystemMailboxCounts { mailboxes } => mailboxes,
    }

    CreateLabel {
        required { name: String [into] }
        optional { color: String [into], account_id: types::AccountId }
    } -> types::Label {
        types::Reply::Label { label } => label,
    }

    DeleteLabel {
        required { name: String [into] }
        optional { account_id: types::AccountId }
    } -> () {
        types::Reply::Ack => (),
    }

    RenameLabel {
        required { old: String [into], new: String [into] }
        optional { account_id: types::AccountId }
    } -> types::Label {
        types::Reply::Label { label } => label,
    }

    ListCategories {
        optional { account_id: types::AccountId }
    } -> Vec<types::PersonalCategory> {
        types::Reply::Categories { categories } => categories,
    }

    ListCategoryMessages {
        required { category_id: types::CategoryId }
        optional { account_id: types::AccountId }
        default { limit: u32 = 50, offset: u32 = 0 }
    } -> replies::CategoryMessages {
        types::Reply::CategoryMessages { envelopes, total, has_more } => replies::CategoryMessages { envelopes, total, has_more },
    }

    GetCategoryMemberships {
        required { message_ids: Vec<types::MessageId>, category_ids: Vec<types::CategoryId> }
        optional { account_id: types::AccountId }
    } -> Vec<types::CategoryMembershipState> {
        types::Reply::CategoryMembershipStates { states } => states,
    }

    CreateCategory {
        required { name: String [into] }
    } -> Vec<types::PersonalCategory> {
        types::Reply::Categories { categories } => categories,
    }

    PreviewCategoryName {
        required { name: String [into] }
        optional { category_id: types::CategoryId }
    } -> replies::CategoryNamePreview {
        types::Reply::CategoryNamePreview { normalized_name, available } => replies::CategoryNamePreview { normalized_name, available },
    }

    RenameCategory {
        required { category_id: types::CategoryId, new_name: String [into] }
    } -> Vec<types::PersonalCategory> {
        types::Reply::Categories { categories } => categories,
    }

    PreviewCategoryMembership {
        required { message_ids: Vec<types::MessageId>, add_category_ids: Vec<types::CategoryId>, remove_category_ids: Vec<types::CategoryId> }
        optional { account_id: types::AccountId }
    } -> types::CategoryMembershipPreview {
        types::Reply::CategoryMembershipPreview { preview } => preview,
    }

    ApplyCategoryMembership {
        required { preview_token: String [into] }
    } -> replies::CategoryMembershipApplied {
        types::Reply::CategoryMembershipApplied { mutation_id, added, removed } => replies::CategoryMembershipApplied { mutation_id, added, removed },
    }

    PreviewDeleteCategory {
        required { category_id: types::CategoryId }
    } -> types::CategoryDeletePreview {
        types::Reply::CategoryDeletePreview { preview } => preview,
    }

    DeleteCategory {
        required { preview_token: String [into] }
    } -> replies::CategoryDeleted {
        types::Reply::CategoryDeleted { category_id, name } => replies::CategoryDeleted { category_id, name },
    }

    UndoCategoryMembership {
        required { mutation_id: String [into] }
    } -> replies::CategoryMembershipUndone {
        types::Reply::CategoryMembershipUndone { restored, skipped } => replies::CategoryMembershipUndone { restored, skipped },
    }

    ListAccounts {
    } -> Vec<types::AccountSummaryData> {
        types::Reply::Accounts { accounts } => accounts,
    }

    ListAccountsConfig {
    } -> Vec<types::AccountConfigData> {
        types::Reply::AccountsConfig { accounts } => accounts,
    }

    AuthorizeAccountConfig {
        required { account: types::AccountConfigData }
        default { reauthorize: bool = false }
    } -> types::AccountOperationResult {
        types::Reply::AccountOperation { result } => result,
    }

    StartAuthSession {
        required { account: types::AccountConfigData }
        optional { redirect_port: u16 }
        default { reauthorize: bool = false, flow: types::AuthFlowData = Default::default() }
    } -> types::AuthSessionData {
        types::Reply::AuthSession { session } => session,
    }

    GetAuthSession {
        required { session_id: types::AuthSessionId }
    } -> types::AuthSessionData {
        types::Reply::AuthSession { session } => session,
    }

    CancelAuthSession {
        required { session_id: types::AuthSessionId }
    } -> types::AuthSessionData {
        types::Reply::AuthSession { session } => session,
    }

    CompleteAuthSession {
        required { session_id: types::AuthSessionId }
        optional { authorization: types::AuthCodeData }
        default { save_account: bool = false }
    } -> types::AuthSessionData {
        types::Reply::AuthSession { session } => session,
    }

    UpsertAccountConfig {
        required { account: types::AccountConfigData }
    } -> types::AccountOperationResult {
        types::Reply::AccountOperation { result } => result,
    }

    /// Writes only `[accounts.<key>] color/tag`. Unlike `UpsertAccountConfig`
    /// it never changes `default_account` or the account's other fields.
    /// `dry_run` computes the same plan and writes nothing.
    SetAccountIdentity {
        required { key: String [into] }
        optional { color: types::AccountColor, tag: String [into] }
        default { dry_run: bool = false }
    } -> types::AccountOperationResult {
        types::Reply::AccountOperation { result } => result,
    }

    SetDefaultAccount {
        required { key: String [into] }
    } -> types::AccountOperationResult {
        types::Reply::AccountOperation { result } => result,
    }

    TestAccountConfig {
        required { account: types::AccountConfigData }
    } -> types::AccountOperationResult {
        types::Reply::AccountOperation { result } => result,
    }

    DiscoverAccountSettings {
        required { email: String [into] }
    } -> types::AccountDiscoveryData {
        types::Reply::AccountDiscovery { discovery } => discovery,
    }

    ListCompanionApps {
    } -> Vec<types::CompanionAppData> {
        types::Reply::CompanionApps { apps, .. } => apps,
    }

    InstallCompanionApp {
        required { app: types::CompanionAppIdData }
    } -> Vec<types::CompanionAppData> {
        types::Reply::CompanionApps { apps, .. } => apps,
    }

    DisableAccountConfig {
        required { key: String [into] }
    } -> types::AccountOperationResult {
        types::Reply::AccountOperation { result } => result,
    }

    RemoveAccountConfig {
        required { key: String [into] }
        default { purge_local_data: bool = false, dry_run: bool = false }
    } -> types::AccountOperationResult {
        types::Reply::AccountOperation { result } => result,
    }

    RepairAccountConfig {
        required { account: types::AccountConfigData }
    } -> types::AccountOperationResult {
        types::Reply::AccountOperation { result } => result,
    }

    /// Preview or apply only the sorting action of a draft rule.
    RuleTreatment {
        required { form: types::RuleFormData }
        optional { preview_token: String [into] }
    } -> types::RuleTreatmentPreviewData {
        types::Reply::RuleTreatmentResult { preview } => preview,
    }

    RuleCategories {
        required { form: types::RuleFormData }
        optional { preview_token: String [into] }
        default { delete: bool = false }
    } -> types::RuleCategoriesPreviewData {
        types::Reply::RuleCategoriesResult { preview } => preview,
    }

    ExplainCategoryMembership {
        required { message_id: types::MessageId, category_id: types::CategoryId }
    } -> serde_json::Value {
        types::Reply::CategoryMembershipExplanation { explanation } => explanation,
    }

    ListRules {
    } -> Vec<serde_json::Value> {
        types::Reply::Rules { rules } => rules,
    }

    GetRule {
        required { rule: String [into] }
    } -> serde_json::Value {
        types::Reply::RuleData { rule } => rule,
    }

    GetRuleForm {
        required { rule: String [into] }
    } -> types::RuleFormData {
        types::Reply::RuleFormData { form } => form,
    }

    UpsertRule {
        required { rule: serde_json::Value }
    } -> serde_json::Value {
        types::Reply::RuleData { rule } => rule,
    }

    UpsertRuleForm {
        required { name: String [into], condition: String [into], action: String [into], priority: i32, enabled: bool }
        optional { account_id: types::AccountId, existing_rule: String [into] }
    } -> serde_json::Value {
        types::Reply::RuleData { rule } => rule,
    }

    DeleteRule {
        required { rule: String [into] }
    } -> () {
        types::Reply::Ack => (),
    }

    DryRunRules {
        optional { rule: String [into], after: String [into] }
        default { all: bool = false }
    } -> Vec<serde_json::Value> {
        types::Reply::RuleDryRun { results } => results,
    }

    ListSavedSearches {
    } -> Vec<types::SavedSearch> {
        types::Reply::SavedSearches { searches } => searches,
    }

    /// Return unread match counts per saved search. The TUI uses
    /// this to render `(N)` after each tab label. The handler runs
    /// each saved search's query ANDed with `is:unread` and counts
    /// hits; queries that can't be parsed return 0 so the tab strip
    /// stays visible.
    ListSavedSearchUnreadCounts {
    } -> HashMap<types::SavedSearchId, u32> {
        types::Reply::SavedSearchUnreadCounts { counts } => counts,
    }

    ListSubscriptions {
        optional { account_id: types::AccountId }
        default { limit: u32 = 50, all_accounts: bool = false }
    } -> Vec<types::SubscriptionSummary> {
        types::Reply::Subscriptions { subscriptions } => subscriptions,
    }

    ListStorageBreakdown {
        required { group_by: types::StorageGroupBy }
        optional { account_id: types::AccountId }
        default { limit: u32 = 50 }
    } -> Vec<types::StorageBucket> {
        types::Reply::StorageBreakdown { rows } => rows,
    }

    ListLargestMessages {
        optional { account_id: types::AccountId, since_days: u32 }
        default { limit: u32 = 50 }
    } -> Vec<types::LargestMessageRow> {
        types::Reply::LargestMessages { rows } => rows,
    }

    Wrapped {
        required { since_unix: i64, until_unix: i64, label: String [into] }
        optional { account_id: types::AccountId }
    } -> types::WrappedSummary {
        types::Reply::Wrapped { summary } => summary,
    }

    ListStaleThreads {
        required { perspective: types::StaleBallInCourt, older_than_days: u32, within_days: u32 }
        optional { account_id: types::AccountId }
        default { limit: u32 = 50 }
    } -> Vec<types::StaleThreadRow> {
        types::Reply::StaleThreads { rows } => rows,
    }

    ListContactAsymmetry {
        required { min_inbound: u32 }
        optional { account_id: types::AccountId }
        default { limit: u32 = 50 }
    } -> Vec<types::ContactAsymmetryRow> {
        types::Reply::ContactAsymmetry { rows } => rows,
    }

    ListContactDecay {
        required { threshold_days: u32, max_lookback_days: u32 }
        optional { account_id: types::AccountId }
        default { limit: u32 = 50 }
    } -> Vec<types::ContactDecayRow> {
        types::Reply::ContactDecay { rows } => rows,
    }

    RefreshContacts {
    } -> u32 {
        types::Reply::RefreshedContacts { rows } => rows,
    }

    RebuildAnalytics {
    } -> replies::AnalyticsRebuildSummary {
        types::Reply::AnalyticsRebuildSummary { directions_reclassified, list_ids_backfilled, reply_pairs_resolved, business_hours_backfilled, contacts_rows } => replies::AnalyticsRebuildSummary { directions_reclassified, list_ids_backfilled, reply_pairs_resolved, business_hours_backfilled, contacts_rows },
    }

    /// Walk every message body and recompute `link_count` + `body_word_count`
    /// using the current link-extractor. Drives `mxr doctor --recompute-link-counts`
    /// for users who want the link indicator/search filters to populate on
    /// pre-existing rows without waiting for the next sync.
    RecomputeLinkCounts {
    } -> () {
        types::Reply::Ack => (),
    }

    /// Rewrite the database file to hand free pages back to the disk and turn
    /// on incremental vacuum. `dry_run` only reports what it would reclaim
    /// and whether the disk has room. Writes wait while it runs.
    CompactStore {
        default { dry_run: bool = false }
    } -> types::StoreCompactionReport {
        types::Reply::StoreCompaction { report } => report,
    }

    ListResponseTime {
        required { direction: types::ResponseTimeDirection }
        optional { account_id: types::AccountId, counterparty: String [into], since_days: u32 }
    } -> types::ResponseTimeSummary {
        types::Reply::ResponseTime { summary } => summary,
    }

    ListAccountAddresses {
        required { account_id: types::AccountId }
    } -> Vec<types::AccountAddress> {
        types::Reply::AccountAddresses { addresses } => addresses,
    }

    AddAccountAddress {
        required { account_id: types::AccountId, email: String [into] }
        default { primary: bool = false, dry_run: bool = false }
    } -> replies::AccountAddressChanged {
        types::Reply::AccountAddressChanged { to_outbound, to_inbound } => replies::AccountAddressChanged { to_outbound, to_inbound },
    }

    RemoveAccountAddress {
        required { account_id: types::AccountId, email: String [into] }
        default { dry_run: bool = false }
    } -> replies::AccountAddressChanged {
        types::Reply::AccountAddressChanged { to_outbound, to_inbound } => replies::AccountAddressChanged { to_outbound, to_inbound },
    }

    SetPrimaryAccountAddress {
        required { account_id: types::AccountId, email: String [into] }
    } -> replies::AccountAddressChanged {
        types::Reply::AccountAddressChanged { to_outbound, to_inbound } => replies::AccountAddressChanged { to_outbound, to_inbound },
    }

    /// Resolve (and validate ownership of) the effective From address a draft
    /// would send from, without sending. `from == None` resolves to the
    /// account primary; a `Some` override that the account does not own is
    /// rejected. The dry-run/preview path uses this so a preview shows exactly
    /// the From a real send would use, and fails identically on an unowned one.
    ResolveSendFrom {
        required { account_id: types::AccountId }
        optional { from: types::Address }
    } -> types::Address {
        types::Reply::ResolvedSendFrom { from } => from,
    }

    GetLlmStatus {
    } -> types::LlmStatusSnapshot {
        types::Reply::LlmStatus { snapshot } => snapshot,
    }

    GetLlmConfig {
    } -> types::LlmConfigData {
        types::Reply::LlmConfig { config } => config,
    }

    UpdateLlmConfig {
        required { config: Box<types::LlmConfigData> }
    } -> types::LlmConfigData {
        types::Reply::LlmConfig { config } => config,
    }

    /// Re-read `[llm]` from config.toml and apply it to the running daemon,
    /// for edits made outside it (`mxr config set llm.*`, a text editor).
    ReloadLlmConfig {
    } -> () {
        types::Reply::Ack => (),
    }

    /// Store (or replace) a provider key, written by the daemon alone. With
    /// `dry_run` nothing is stored; the reply says what would change.
    SetLlmKey {
        required { provider: types::LlmProviderData, key: types::LlmKeySecret }
        default { dry_run: bool = false }
    } -> types::LlmKeyChangeData {
        types::Reply::LlmKeyChange { change } => change,
    }

    /// Delete the stored key for a provider. With `dry_run` nothing is
    /// removed; the reply says what would change.
    RemoveLlmKey {
        required { provider: types::LlmProviderData }
        default { dry_run: bool = false }
    } -> types::LlmKeyChangeData {
        types::Reply::LlmKeyChange { change } => change,
    }

    GetNotificationChimes {
    } -> types::NotificationChimesData {
        types::Reply::NotificationChimes { config } => config,
    }

    UpdateNotificationChimes {
        required { config: Box<types::NotificationChimesData> }
    } -> types::NotificationChimesData {
        types::Reply::NotificationChimes { config } => config,
    }

    /// Change only the given fields of the chime setting, applied to the
    /// current setting under the daemon's config lock, so concurrent clients
    /// (the web, `mxr chimes`) never overwrite each other's other fields.
    PatchNotificationChimes {
        required { patch: Box<types::NotificationChimesPatchData> }
    } -> types::NotificationChimesData {
        types::Reply::NotificationChimes { config } => config,
    }

    PreviewNotificationChime {
        required { event: types::NotificationChimeEventData }
    } -> replies::NotificationChimePreview {
        types::Reply::NotificationChimePreview { event, sound, played } => replies::NotificationChimePreview { event, sound, played },
    }

    GetSemanticStatus {
    } -> types::SemanticStatusSnapshot {
        types::Reply::SemanticStatus { snapshot } => snapshot,
    }

    EnableSemantic {
        required { enabled: bool }
    } -> types::SemanticStatusSnapshot {
        types::Reply::SemanticStatus { snapshot } => snapshot,
    }

    InstallSemanticProfile {
        required { profile: types::SemanticProfile }
    } -> types::SemanticStatusSnapshot {
        types::Reply::SemanticStatus { snapshot } => snapshot,
    }

    UseSemanticProfile {
        required { profile: types::SemanticProfile }
    } -> types::SemanticStatusSnapshot {
        types::Reply::SemanticStatus { snapshot } => snapshot,
    }

    ReindexSemantic {
        default { force: bool = false }
    } -> types::SemanticStatusSnapshot {
        types::Reply::SemanticStatus { snapshot } => snapshot,
    }

    BackfillSemantic {
    } -> types::SemanticStatusSnapshot {
        types::Reply::SemanticStatus { snapshot } => snapshot,
    }

    CreateSavedSearch {
        required { name: String [into], query: String [into], search_mode: types::SearchMode }
        optional { account_id: types::AccountId }
    } -> types::SavedSearch {
        types::Reply::SavedSearchData { search } => search,
    }

    DeleteSavedSearch {
        required { name: String [into] }
    } -> () {
        types::Reply::Ack => (),
    }

    /// Patch a saved search by its current name. Any `None` field is left
    /// untouched. `icon` is overloaded to also carry a hex color (the web app
    /// uses it for the pinned-row color tag).
    UpdateSavedSearch {
        required { name: String [into] }
        optional { new_name: String [into], query: String [into], search_mode: types::SearchMode, sort: types::SortOrder, icon: String [into], position: i32 }
    } -> types::SavedSearch {
        types::Reply::SavedSearchData { search } => search,
    }

    RunSavedSearch {
        required { name: String [into] }
        optional { account_id: types::AccountId }
        default { limit: u32 = 50, offset: u32 = 0 }
    } -> replies::SearchResults {
        types::Reply::SearchResults { results, total, has_more, next_offset, explain, limit, degraded } => replies::SearchResults { results, total, has_more, next_offset, explain, limit, degraded },
    }

    ListEvents {
        optional { level: String [into], category: String [into], since: i64, until: i64, search: String [into], category_prefix: String [into] }
        default { limit: u32 = 50, offset: u32 = 0 }
    } -> Vec<types::EventLogEntry> {
        types::Reply::EventLogEntries { entries } => entries,
    }

    GetLogs {
        optional { level: String [into], search: String [into] }
        default { limit: u32 = 50 }
    } -> Vec<String> {
        types::Reply::LogLines { lines } => lines,
    }

    /// Distinct categories present in `event_log`, ordered by recency.
    ListEventCategories {
    } -> Vec<String> {
        types::Reply::EventCategories { categories } => categories,
    }

    /// Count events matching the same filter shape as `ListEvents`.
    /// Powers pagination affordances in the diagnostics surfaces.
    CountEvents {
        optional { level: String [into], category: String [into], category_prefix: String [into], since: i64, until: i64, search: String [into] }
    } -> i64 {
        types::Reply::EventLogCount { count } => count,
    }

    GetDoctorReport {
    } -> types::DoctorReport {
        types::Reply::DoctorReport { report } => report,
    }

    GenerateBugReport {
        optional { since: String [into] }
        default { verbose: bool = false, full_logs: bool = false }
    } -> String {
        types::Reply::BugReport { content } => content,
    }

    Search {
        required { query: String [into] }
        optional { account_id: types::AccountId, mode: types::SearchMode, sort: types::SortOrder }
        default { limit: u32 = 50, offset: u32 = 0, explain: bool = false, limit_from_config: bool = false }
    } -> replies::SearchResults {
        types::Reply::SearchResults { results, total, has_more, next_offset, explain, limit, degraded } => replies::SearchResults { results, total, has_more, next_offset, explain, limit, degraded },
    }

    SyncNow {
        optional { account_id: types::AccountId }
        default { background: bool = false }
    } -> () {
        types::Reply::Ack => (),
    }

    /// Preview the accounts an explicit global sync would target. This keeps
    /// the old `SyncNow { account_id: None }` default-account meaning intact.
    PreviewSyncAll {
    } -> Vec<types::SyncTarget> {
        types::Reply::SyncPlan { targets } => targets,
    }

    /// Start or join a background sync for every enabled sync-capable account.
    SyncAll {
    } -> Vec<types::SyncAccountResult> {
        types::Reply::SyncBatch { results } => results,
    }

    GetSyncStatus {
        required { account_id: types::AccountId }
    } -> types::AccountSyncStatus {
        types::Reply::SyncStatus { sync } => sync,
    }

    /// Is the local copy current: the newest message received in any
    /// mailbox, each account's sync health (last good sync, last error
    /// with its kind and retry time) and the last `limit` arrivals with
    /// the modes they went to. Omit `account_id` for every account: the
    /// freshest mail and the worst sync state. Local reads only. Returns
    /// `Reply::Freshness`.
    GetFreshness {
        optional { account_id: types::AccountId, limit: u32 }
    } -> types::FreshnessData {
        types::Reply::Freshness { freshness } => freshness,
    }

    SetFlags {
        required { message_id: types::MessageId, flags: types::MessageFlags }
    } -> () {
        types::Reply::Ack => (),
    }

    SetKeywords {
        required { message_id: types::MessageId }
        default { add: Vec<String> = Default::default(), remove: Vec<String> = Default::default(), replace: bool = false }
    } -> () {
        types::Reply::Ack => (),
    }

    Count {
        required { query: String [into] }
        optional { account_id: types::AccountId, mode: types::SearchMode }
    } -> u32 {
        types::Reply::Count { count } => count,
    }

    SearchAggregation {
        required { query: String [into], group_by: types::SearchAggregationGroupBy }
        optional { account_id: types::AccountId, mode: types::SearchMode, limit: u32 }
    } -> replies::SearchAggregation {
        types::Reply::SearchAggregation { query, group_by, total, groups } => replies::SearchAggregation { query, group_by, total, groups },
    }

    GetHeaders {
        required { message_id: types::MessageId }
    } -> replies::Headers {
        types::Reply::Headers { headers, auth_results } => replies::Headers { headers, auth_results },
    }

    ListRuleHistory {
        optional { rule: String [into] }
        default { limit: u32 = 50 }
    } -> Vec<serde_json::Value> {
        types::Reply::RuleHistory { entries } => entries,
    }

    /// Change messages: archive, trash, star, label, move and the other [`MutationCommand`](crate::types::MutationCommand)s.
    Mutation {
        required { mutation: types::MutationCommand }
        optional { client_correlation_id: String [into] }
    } -> types::MutationResultData {
        types::Reply::MutationResult { result } => result,
    }

    /// Start a mutation as a daemon-side background job. Clients poll
    /// `ListJobs` / `GetJob` for progress and undo ids instead of holding
    /// a long-lived IPC request open.
    StartMutationJob {
        required { mutation: types::MutationCommand }
        optional { client_correlation_id: String [into] }
    } -> types::JobData {
        types::Reply::JobStarted { job } => job,
    }

    /// Identify the open mailbox: its workspace and recovery generation.
    GetArchiveWorkspace {
    } -> types::ArchiveWorkspaceData {
        types::Reply::ArchiveWorkspace { workspace } => workspace,
    }

    GetRecoveryStatus {
    } -> types::RecoveryStatusData {
        types::Reply::RecoveryStatus { recovery } => recovery,
    }

    ActivateRecovery {
        required { expected_workspace: types::ArchiveWorkspaceData }
        default { source_owner_stopped: bool = false, dry_run: bool = false }
    } -> types::RecoveryActionData {
        types::Reply::RecoveryAction { action } => action,
    }

    PrepareRecoveredDraft {
        required { draft_id: types::DraftId, expected_revision: i64, expected_workspace: types::ArchiveWorkspaceData }
        default { dry_run: bool = false }
    } -> types::RecoveryActionData {
        types::Reply::RecoveryAction { action } => action,
    }

    PreviewArchive {
        required { identity: types::ArchiveIdentityData, mutation: types::MutationCommand }
    } -> types::ArchiveOperationData {
        types::Reply::ArchiveOperation { operation } => operation,
    }

    SubmitArchive {
        required { identity: types::ArchiveIdentityData, review_id: String [into], mutation: types::MutationCommand }
    } -> types::ArchiveOperationData {
        types::Reply::ArchiveOperation { operation } => operation,
    }

    GetArchiveOperation {
        required { identity: types::ArchiveIdentityData }
    } -> types::ArchiveOperationData {
        types::Reply::ArchiveOperation { operation } => operation,
    }

    /// Resolve `selection` in the daemon and report what `mutation` would
    /// cover: an exact count, thread and account counts, a sample of the
    /// newest messages, and a single-use token. `mutation.message_ids` must be
    /// empty. Changes nothing; no message id list is returned.
    PreviewSelection {
        required { selection: types::SelectionData, mutation: types::MutationCommand }
        optional { sample_size: u32 }
    } -> types::SelectionPreviewData {
        types::Reply::SelectionPreview { preview } => preview,
    }

    /// Run `mutation` over exactly the messages a `PreviewSelection` counted,
    /// as one background job. `job_id` is chosen by the client and makes the
    /// request idempotent: a repeat returns the existing job, so a lost reply
    /// is recovered with `GetJob`. `mutation.message_ids` must be empty and
    /// `selection` and `mutation` must equal the preview's. The job keeps no
    /// undo: it cannot be undone, so the preview is the check.
    StartSelectionJob {
        required { job_id: String [into], preview_token: String [into], selection: types::SelectionData, mutation: types::MutationCommand }
        optional { client_correlation_id: String [into] }
    } -> types::JobData {
        types::Reply::JobStarted { job } => job,
    }

    /// List recent daemon-side jobs (mutation batches, long-running mail operations) with progress and failure/undo state.
    ListJobs {
    } -> Vec<types::JobData> {
        types::Reply::Jobs { jobs } => jobs,
    }

    /// Inspect one daemon-side job by id.
    GetJob {
        required { job_id: String [into] }
    } -> types::JobData {
        types::Reply::Job { job } => job,
    }

    /// Reverse a recent undoable mutation by id. Available within ~60s of
    /// the mutation landing; daemon refuses with an `Error` response
    /// past that window.
    UndoMutation {
        required { mutation_id: String [into] }
    } -> () {
        types::Reply::Ack | types::Reply::MutationResult { .. } => (),
    }

    /// What `UndoMutation` with this id would reverse, read without changing
    /// anything. `mxr undo --dry-run` asks this, so it refuses the ids the
    /// real undo refuses, with the same messages.
    UndoPreview {
        required { mutation_id: String [into] }
    } -> types::UndoPreview {
        types::Reply::UndoPreview { preview } => preview,
    }

    Unsubscribe {
        required { message_id: types::MessageId }
    } -> replies::UnsubscribeReply {
        types::Reply::Ack => replies::UnsubscribeReply::Done,
        types::Reply::UnsubscribePage { url } => replies::UnsubscribeReply::OpenPage { url },
    }

    UnsubscribePurge {
        required { address: String [into] }
        optional { account_id: types::AccountId, preview_token: String [into] }
        default { dry_run: bool = false, archive_on_no_method: bool = false }
    } -> types::UnsubscribePurgeResultData {
        types::Reply::UnsubscribePurgeResult { result } => result,
    }

    /// Commit exactly one sender unsubscribe preview. Older daemons reject
    /// this variant instead of silently clearing mail when `archive` is false.
    CommitUnsubscribePreview {
        required { address: String [into], preview_token: String [into], archive: bool }
        optional { account_id: types::AccountId }
        default { archive_on_no_method: bool = false }
    } -> types::UnsubscribePurgeResultData {
        types::Reply::UnsubscribePurgeResult { result } => result,
    }

    /// Plans the one unsubscribe request for messages picked by one email
    /// address: the newest message with a usable method. On the same date, a
    /// one-click link beats an http(s) link, which beats mailto. Read-only. The
    /// CLI sends that message through `Unsubscribe`, so the per-message receipt
    /// still applies.
    PlanUnsubscribe {
        required { message_ids: Vec<types::MessageId> }
    } -> types::UnsubscribePlanData {
        types::Reply::UnsubscribePlan { plan } => plan,
    }

    Snooze {
        required { message_id: types::MessageId, wake_at: chrono::DateTime<chrono::Utc> }
    } -> () {
        types::Reply::Ack => (),
    }

    Unsnooze {
        required { message_id: types::MessageId }
    } -> () {
        types::Reply::Ack => (),
    }

    ListSnoozed {
    } -> Vec<types::Snoozed> {
        types::Reply::SnoozedMessages { snoozed } => snoozed,
    }

    /// Toggle the reply-later flag on a message. Local-only metadata —
    /// never roundtrips to the provider. Setting a flag that is already
    /// set refreshes the timestamp, surfacing the message to the top of
    /// the queue.
    SetReplyLater {
        required { message_id: types::MessageId, flag: bool }
    } -> () {
        types::Reply::Ack => (),
    }

    /// List messages currently flagged for reply-later, ordered by most
    /// recently flagged first.
    ListReplyQueue {
    } -> Vec<types::Envelope> {
        types::Reply::ReplyQueue { messages } => messages,
    }

    /// Schedule a reminder for an outbound message: "remind me if no
    /// reply by `remind_at`." Re-sending overwrites any prior reminder
    /// on the same message.
    SetAutoReminder {
        required { sent_message_id: types::MessageId, remind_at: chrono::DateTime<chrono::Utc> }
    } -> () {
        types::Reply::Ack => (),
    }

    /// Cancel a pending reminder.
    CancelAutoReminder {
        required { sent_message_id: types::MessageId }
    } -> () {
        types::Reply::Ack => (),
    }

    /// Schedule an existing draft to be sent at `send_at`. The flusher
    /// loop scans due rows on a 60-second cadence and runs them through
    /// the same `send_stored_draft` pipeline that interactive sends use.
    ScheduleSend {
        required { draft_id: types::DraftId, send_at: chrono::DateTime<chrono::Utc> }
        optional { expected_revision: i64 }
        default { managed_attachments_reviewed: bool = false, undo_window: bool = false }
    } -> () {
        types::Reply::Ack => (),
    }

    /// Cancel a pending scheduled send (the draft itself is preserved).
    CancelScheduledSend {
        required { draft_id: types::DraftId }
        default { undo_window: bool = false }
    } -> () {
        types::Reply::Ack => (),
    }

    /// List drafts scheduled to send later that have not fired yet,
    /// soonest first. `account_id: None` lists every account.
    ListScheduledSends {
        optional { account_id: types::AccountId }
    } -> Vec<types::ScheduledSendData> {
        types::Reply::ScheduledSends { sends } => sends,
    }

    /// List all snippets, alphabetically by name.
    ListSnippets {
    } -> Vec<types::SnippetData> {
        types::Reply::Snippets { snippets } => snippets,
    }

    /// Create or update a snippet by name.
    SetSnippet {
        required { name: String [into], body: String [into], vars: Vec<String> }
    } -> types::SnippetData {
        types::Reply::SnippetData { snippet } => snippet,
    }

    /// Delete a snippet by name. No-op if absent.
    DeleteSnippet {
        required { name: String [into] }
    } -> () {
        types::Reply::Ack => (),
    }

    /// List tracked deliveries. `filter` is one of "active" (default),
    /// "delivered", "all", "dismissed".
    ListDeliveries {
        optional { account_id: types::AccountId, filter: String [into] }
    } -> Vec<types::DeliveryData> {
        types::Reply::Deliveries { deliveries } => deliveries,
    }

    /// Fetch a single delivery, including its source message ids.
    GetDelivery {
        required { delivery_id: types::DeliveryId }
    } -> types::DeliveryData {
        types::Reply::Delivery { delivery } => delivery,
    }

    /// Resolve a delivery (mark delivered/done so it leaves the active list).
    ResolveDelivery {
        required { delivery_id: types::DeliveryId }
    } -> types::DeliveryData {
        types::Reply::Delivery { delivery } => delivery,
    }

    /// Dismiss a delivery (hide a false positive).
    DismissDelivery {
        required { delivery_id: types::DeliveryId }
    } -> () {
        types::Reply::Ack => (),
    }

    /// Take back the last dismiss or manual resolve of a delivery.
    ReopenDelivery {
        required { delivery_id: types::DeliveryId }
    } -> types::DeliveryData {
        types::Reply::Delivery { delivery } => delivery,
    }

    /// Re-scan recent mail for deliveries. `dry_run` reports what would be
    /// created/updated without writing. `since_days` bounds the window.
    ScanDeliveries {
        optional { account_id: types::AccountId, since_days: u32 }
        default { dry_run: bool = false }
    } -> types::DeliveryScanSummary {
        types::Reply::DeliveryScan { summary } => summary,
    }

    /// List outgoing compose signatures, alphabetically by name.
    ListSignatures {
    } -> Vec<types::SignatureData> {
        types::Reply::Signatures { signatures } => signatures,
    }

    /// List scoped signature defaults.
    ListSignatureDefaults {
    } -> Vec<types::SignatureDefaultData> {
        types::Reply::SignatureDefaults { defaults } => defaults,
    }

    /// Create or update a signature by name.
    SetSignature {
        required { name: String [into], body: String [into] }
    } -> types::SignatureData {
        types::Reply::SignatureData { signature } => signature,
    }

    /// Delete a signature by name. Also clears defaults pointing at it.
    DeleteSignature {
        required { name: String [into] }
    } -> () {
        types::Reply::Ack => (),
    }

    /// Set the default signature for a global/account/from-address scope.
    SetSignatureDefault {
        required { name: String [into], kind: types::SignatureContextData }
        optional { account_id: types::AccountId, from_email: String [into] }
    } -> types::SignatureData {
        types::Reply::SignatureData { signature } => signature,
    }

    /// Clear the default signature for a global/account/from-address scope.
    ClearSignatureDefault {
        required { kind: types::SignatureContextData }
        optional { account_id: types::AccountId, from_email: String [into] }
    } -> () {
        types::Reply::Ack => (),
    }

    /// Resolve the signature to insert into a compose draft.
    ResolveSignature {
        required { kind: types::SignatureContextData }
        optional { name: String [into], account_id: types::AccountId, from_email: String [into] }
    } -> Option<types::SignatureData> {
        types::Reply::ResolvedSignature { signature } => signature,
    }

    /// Per-sender relationship aggregates: volume, response cadence,
    /// open threads. Returns `None` (via `Ok`/`SenderProfileData` with
    /// `present=false`) if the contact is unknown.
    GetSenderProfile {
        required { account_id: types::AccountId, email: String [into] }
    } -> Option<types::SenderProfileData> {
        types::Reply::SenderProfile { profile } => profile,
    }

    ListSenders {
        optional { account_id: types::AccountId, since_unix: i64 }
        default { limit: u32 = 50 }
    } -> Vec<types::SenderSummaryData> {
        types::Reply::Senders { senders } => senders,
    }

    GetRelationshipProfile {
        required { account_id: types::AccountId, email: String [into] }
    } -> Option<types::RelationshipProfileData> {
        types::Reply::RelationshipProfile { profile } => profile,
    }

    RebuildRelationshipProfile {
        required { account_id: types::AccountId, email: String [into] }
    } -> Option<types::RelationshipProfileData> {
        types::Reply::RelationshipProfile { profile } => profile,
    }

    /// Rebuild the relationship profile, summary included, of every
    /// contact with mail in the last `since_days` days, backfilled mail
    /// included. Background work summarises only contacts whose mail arrived
    /// live; this is how older contacts get one. `dry_run` counts the
    /// contacts and model calls without writing or calling the model.
    RebuildRelationshipProfiles {
        optional { account_id: types::AccountId }
        default { since_days: u32 = 30, dry_run: bool = false }
    } -> types::RelationshipRebuildSummary {
        types::Reply::RelationshipRebuild { summary } => summary,
    }

    ListCommitments {
        required { account_id: types::AccountId }
        optional { email: String [into], status: types::CommitmentStatusData }
    } -> Vec<types::CommitmentData> {
        types::Reply::CommitmentList { commitments } => commitments,
    }

    ResolveCommitment {
        required { commitment_id: String [into] }
    } -> () {
        types::Reply::Ack => (),
    }

    ReopenCommitment {
        required { commitment_id: String [into] }
    } -> () {
        types::Reply::Ack => (),
    }

    GetUserVoice {
        required { account_id: types::AccountId }
    } -> Option<types::UserVoiceProfileData> {
        types::Reply::UserVoice { profile } => profile,
    }

    RebuildUserVoice {
        required { account_id: types::AccountId }
    } -> Option<types::UserVoiceProfileData> {
        types::Reply::UserVoice { profile } => profile,
    }

    HumanizerScore {
        required { text: String [into] }
    } -> types::HumanizerReportSummaryData {
        types::Reply::HumanizerReport { report } => report,
    }

    HumanizerRewrite {
        required { text: String [into] }
        optional { max_iterations: u8 }
    } -> replies::HumanizedText {
        types::Reply::HumanizedText { text, report, iterations, rewrite } => replies::HumanizedText { text, report, iterations, rewrite },
    }

    /// List senders who've sent inbound messages but don't have a
    /// screener decision yet.
    ListScreenerQueue {
        required { account_id: types::AccountId }
        default { limit: u32 = 100, all_senders: bool = false }
    } -> Vec<types::ScreenerQueueEntryData> {
        types::Reply::ScreenerQueue { entries } => entries,
    }

    /// All screener decisions for an account.
    ListScreenerDecisions {
        required { account_id: types::AccountId }
    } -> Vec<types::ScreenerDecisionData> {
        types::Reply::ScreenerDecisions { decisions } => decisions,
    }

    /// Set or update the screener disposition for one sender.
    SetScreenerDecision {
        required { account_id: types::AccountId, sender_email: String [into], disposition: types::ScreenerDispositionData }
        optional { route_label: String [into] }
    } -> () {
        types::Reply::Ack => (),
    }

    /// Clear an existing screener decision (returns the sender to
    /// "no decision yet" state).
    ClearScreenerDecision {
        required { account_id: types::AccountId, sender_email: String [into] }
    } -> () {
        types::Reply::Ack => (),
    }

    /// Summarize a thread using the configured LLM (structured prompt in
    /// `handler/summarize.rs`; no fixed sentence-count contract). Returns
    /// `LlmDisabled` when LLM is not configured.
    SummarizeThread {
        required { thread_id: types::ThreadId }
    } -> replies::ThreadSummary {
        types::Reply::ThreadSummary { text, model } => replies::ThreadSummary { text, model },
    }

    /// Return per-message triage verdicts for a search query. Cached
    /// messages are returned without an LLM call; uncached messages use
    /// the same summarizer verdict format as `SummarizeThread`.
    TriageSearch {
        required { query: String [into] }
        optional { account_id: types::AccountId, mode: types::SearchMode, sort: types::SortOrder }
        default { limit: u32 = 50, offset: u32 = 0 }
    } -> replies::TriageResults {
        types::Reply::TriageResults { messages, total, has_more, next_offset, llm_calls, prompt_version } => replies::TriageResults { messages, total, has_more, next_offset, llm_calls, prompt_version },
    }

    /// Generate an LLM draft — a new message, a reply from compose, or a
    /// reply from the reader — grounded on the conversation (when any) plus
    /// the recipient relationship/voice profile. The tone and length are
    /// inferred from how the user writes to this person unless `register` /
    /// `length_hint` override them. The result is never auto-sent.
    ///
    /// Modes (resolved by the daemon):
    /// - `thread_id` set → reply to that thread.
    /// - `source_message_id` set → reply to the thread containing it.
    /// - neither → a brand-new message (requires `to`).
    ///
    /// `account_id` is required for a new message and derived from the thread
    /// otherwise.
    DraftCompose {
        required { instruction: String [into] }
        optional { account_id: types::AccountId, to: types::Address, source_message_id: types::MessageId, thread_id: types::ThreadId, register: types::VoiceRegisterData, length_hint: types::DraftLengthHintData }
    } -> replies::DraftSuggestion {
        types::Reply::DraftSuggestion { body, model, voice_match, humanizer, rewrite_iterations, inferred_register, inferred_length, context_note, provenance } => replies::DraftSuggestion { body, model, voice_match, humanizer, rewrite_iterations, inferred_register, inferred_length, context_note, provenance },
    }

    DraftRefine {
        required { draft_id: types::DraftId, knobs: types::DraftRefineKnobsData }
        optional { body: String [into] }
    } -> replies::DraftSuggestion {
        types::Reply::DraftSuggestion { body, model, voice_match, humanizer, rewrite_iterations, inferred_register, inferred_length, context_note, provenance } => replies::DraftSuggestion { body, model, voice_match, humanizer, rewrite_iterations, inferred_register, inferred_length, context_note, provenance },
    }

    /// Writing help for the text in a draft's body region: write it, finish
    /// what is typed, polish it or edit a selection. Returns a proposal; the
    /// draft is not changed until `ApplyComposeProposal`. A separate command
    /// from `DraftCompose`, so a daemon that predates it rejects it as unknown
    /// instead of drafting over the typed text.
    ComposeAssist {
        required { draft: types::DraftTargetData, text: String [into] }
        optional { selection: types::TextRangeData, action: types::AssistActionData, instruction: String [into], model: String [into], revise: String [into] }
        default { adjust: types::AssistAdjustData = Default::default() }
    } -> types::ComposeProposalData {
        types::Reply::ComposeProposal { proposal } => proposal,
    }

    /// Accept a proposal: write its text into the stored draft's text region,
    /// keeping the signature and forward header, if that region still hashes
    /// to the proposal's `base`.
    ApplyComposeProposal {
        required { proposal_id: String [into], draft_id: types::DraftId }
    } -> replies::ComposeApplied {
        types::Reply::ComposeApplied { draft_id, text_hash } => replies::ComposeApplied { draft_id, text_hash },
    }

    /// Replay the user's most recent replies: draft each one from what was
    /// known just before they replied, and compare with what they sent.
    /// Calls the configured LLM once per case; nothing is saved or sent.
    DraftEval {
        optional { account_id: types::AccountId }
        default { limit: u32 = 50, rewrite: bool = false }
    } -> replies::DraftEval {
        types::Reply::DraftEval { cases, summary } => replies::DraftEval { cases, summary },
    }

    /// Draft the labelled compose corpus with the configured LLM and grade
    /// each draft against what its case required. Nothing is saved or sent.
    /// A separate request, not a field on `DraftEval`: a daemon that predates
    /// it rejects the unknown command, instead of ignoring a field and
    /// replaying the user's own mail.
    DraftEvalQuick {
    } -> replies::DraftEvalQuick {
        types::Reply::DraftEvalQuick { cases, summary } => replies::DraftEvalQuick { cases, summary },
    }

    /// Read stored fallback decisions only. The limit is capped at 10,000.
    ClassifyReport {
        optional { account_id: types::AccountId }
        default { limit: u32 = 50 }
    } -> types::ClassifyReportData {
        types::Reply::ClassifyReport { report } => report,
    }

    /// Compare only versions actually retained in this mailbox.
    ClassifyCompare {
        required { policy_version: String [into] }
        optional { account_id: types::AccountId }
        default { limit: u32 = 50 }
    } -> types::ClassifyComparisonData {
        types::Reply::ClassifyCompare { comparison } => comparison,
    }

    /// Measure today's classifier against labelled scenarios in stored mail:
    /// sender, home, asks and records. Local; nothing is changed or sent.
    ClassifyEval {
        optional { account_id: types::AccountId }
        default { set: types::ClassifyEvalSetData = Default::default() }
    } -> replies::ClassifyEval {
        types::Reply::ClassifyEval { summary, mismatches } => replies::ClassifyEval { summary, mismatches },
    }

    PrepareReply {
        required { message_id: types::MessageId }
        default { reply_all: bool = false }
    } -> types::ReplyContext {
        types::Reply::ReplyContext { context } => context,
    }

    /// Create or return the canonical unsent reply draft for this conversation.
    EnsureReplyDraft {
        required { message_id: types::MessageId }
        default { reply_all: bool = false, dry_run: bool = false }
    } -> types::Draft {
        types::Reply::Draft { draft } => draft,
    }

    /// Change the audience of an existing reply without replacing its content.
    SetReplyDraftAudience {
        required { draft_id: types::DraftId, expected_revision: i64 }
        default { reply_all: bool = false, dry_run: bool = false }
    } -> types::Draft {
        types::Reply::Draft { draft } => draft,
    }

    PrepareForward {
        required { message_id: types::MessageId }
    } -> types::ForwardContext {
        types::Reply::ForwardContext { context } => context,
    }

    SendDraft {
        required { draft: types::Draft }
        optional { send_identity: types::SendIdentity, override_safety_token: String [into] }
        default { only_if_held: bool = false }
    } -> replies::SendReply {
        types::Reply::SendReceipt { local_message_id, provider_message_id, rfc2822_message_id } => replies::SendReply::Accepted(replies::SendReceipt { local_message_id, provider_message_id, rfc2822_message_id }),
        types::Reply::SendOutcome { outcome } => replies::SendReply::Outcome(outcome),
    }

    GetSendOutcome {
        required { account_id: types::AccountId, operation_id: String [into] }
    } -> Option<types::DraftSendOutcome> {
        types::Reply::SendOutcome { outcome } => outcome,
    }

    /// Resume a historical false-unknown only from matched local gate evidence.
    RecoverSendOutcome {
        required { account_id: types::AccountId, operation_id: String [into] }
        optional { expected_evidence_sha256: String [into] }
        default { dry_run: bool = false }
    } -> replies::SendRecovery {
        types::Reply::SendRecoveryPreview { outcome, recoverable, reason, evidence_sha256 } => replies::SendRecovery::Preview(replies::SendRecoveryPreview { outcome, recoverable, reason, evidence_sha256 }),
        types::Reply::SendOutcome { outcome } => replies::SendRecovery::Outcome(outcome),
    }

    SaveDraft {
        required { draft: types::Draft }
    } -> types::Draft {
        types::Reply::Draft { draft } => draft,
    }

    SendStoredDraft {
        required { draft_id: types::DraftId }
        optional { send_identity: types::SendIdentity, override_safety_token: String [into] }
        default { managed_attachments_reviewed: bool = false }
    } -> replies::SendReply {
        types::Reply::SendReceipt { local_message_id, provider_message_id, rfc2822_message_id } => replies::SendReply::Accepted(replies::SendReceipt { local_message_id, provider_message_id, rfc2822_message_id }),
        types::Reply::SendOutcome { outcome } => replies::SendReply::Outcome(outcome),
    }

    /// Run the safety pipeline against a draft without actually sending.
    /// Mirrors the gate that `SendDraft` and `SendStoredDraft` apply
    /// before reaching the provider, so callers can preview the report
    /// from `mxr send --check`, `mxr compose --check`, or the TUI
    /// confirm modal.
    CheckDraftSafety {
        required { draft: types::Draft }
        default { context: types::DraftSafetyContextData = Default::default() }
    } -> types::DraftSafetyReport {
        types::Reply::DraftSafetyReportResponse { report } => report,
    }

    /// Extract per-draft commitment candidates (deterministic prefilter
    /// plus LLM, gated by `LlmFeature::Commitments`). Persists into
    /// `draft_commitment_candidates`; on successful send, candidates
    /// promote to `contact_commitments`.
    ExtractDraftCommitments {
        required { draft: types::Draft }
    } -> Vec<types::DraftCommitmentCandidateData> {
        types::Reply::DraftCommitments { candidates } => candidates,
    }

    /// Explain an entity (email or free-text term) using local
    /// evidence. Returns a person summary for emails, a citation-
    /// backed summary for terms, and a candidate list for ambiguous
    /// queries.
    ExplainEntity {
        required { account_id: types::AccountId, query: String [into] }
        default { limit: u32 = 10 }
    } -> types::EntityExplanationData {
        types::Reply::EntityExplanation { entity } => entity,
    }

    /// Find people in the local archive who have answered similar
    /// questions before. Ranking distinguishes answerers from askers.
    FindExpert {
        required { account_id: types::AccountId, query: String [into] }
        default { include_self: bool = false, limit: u32 = 5 }
    } -> Vec<types::ExpertSuggestionData> {
        types::Reply::ExpertSuggestions { experts } => experts,
    }

    /// Suggest "maybe include" recipients given a draft. Excludes
    /// addresses already on the draft and never reveals Bcc'd
    /// addresses from prior threads.
    SuggestCollaborators {
        required { draft: types::Draft }
        default { limit: u32 = 5 }
    } -> Vec<types::SuggestedRecipientData> {
        types::Reply::SuggestedCollaborators { suggestions } => suggestions,
    }

    /// Render a thread briefing for someone returning to a dormant
    /// thread. Cached unless `refresh = true`.
    GetThreadBriefing {
        required { thread_id: types::ThreadId }
        default { refresh: bool = false }
    } -> types::ThreadBriefingData {
        types::Reply::ThreadBriefing { briefing } => briefing,
    }

    /// Render a recipient briefing for compose-time context.
    GetRecipientBriefing {
        required { account_id: types::AccountId, email: String [into] }
        default { refresh: bool = false }
    } -> types::ThreadBriefingData {
        types::Reply::RecipientBriefing { briefing } => briefing,
    }

    /// Add a contact to the cadence watchlist.
    WatchCadence {
        required { account_id: types::AccountId, email: String [into] }
        optional { expected_days: f64, note: String [into] }
        default { allow_list_sender: bool = false }
    } -> () {
        types::Reply::Ack => (),
    }

    /// Remove a contact from the cadence watchlist.
    UnwatchCadence {
        required { account_id: types::AccountId, email: String [into] }
    } -> () {
        types::Reply::Ack => (),
    }

    /// List currently watched contacts.
    ListCadenceWatch {
        required { account_id: types::AccountId }
    } -> Vec<types::RelationshipWatchEntryData> {
        types::Reply::CadenceWatchList { entries } => entries,
    }

    /// List watched contacts whose interval since last contact has
    /// exceeded their cadence (override or contact p50, default 30d).
    ListCadenceDrift {
        required { account_id: types::AccountId }
    } -> Vec<types::CadenceDriftRowData> {
        types::Reply::CadenceDriftList { rows } => rows,
    }

    /// Recommend the bucket (weekday, hour) at which the recipient
    /// is fastest to reply. When `proposed_at` is set, the response
    /// also includes the proposed slot's expected reply time so the
    /// caller can render a delta against the recipient's best bucket.
    SendTimeRecommendation {
        required { account_id: types::AccountId, recipients: Vec<String> }
        optional { proposed_at: chrono::DateTime<chrono::Utc> }
    } -> types::SendTimeRecommendationData {
        types::Reply::SendTimeRecommendationResponse { recommendation } => recommendation,
    }

    /// Walk every thread in the account whose latest message is
    /// within `since_days` days, run the LLM-backed decision-log
    /// extractor on each candidate, and persist new entries.
    /// Idempotent: re-running with the same thread content does
    /// not produce duplicate rows (source_hash dedupes).
    RebuildDecisionLog {
        required { account_id: types::AccountId }
        default { since_days: u32 = 180 }
    } -> replies::DecisionLogRebuildSummary {
        types::Reply::DecisionLogRebuildSummary { extracted, skipped, errors } => replies::DecisionLogRebuildSummary { extracted, skipped, errors },
    }

    /// Fetch a single decision-log row by id. Returns
    /// `Reply::DecisionDetail` with `Option<DecisionLogEntryData>`
    /// — `None` means the id is unknown (not an error).
    GetDecision {
        required { id: String [into] }
    } -> Option<types::DecisionLogEntryData> {
        types::Reply::DecisionDetail { decision } => decision,
    }

    /// List entries from the decision log. Optional topic and
    /// since-days filters.
    ListDecisionLog {
        required { account_id: types::AccountId }
        optional { topic: String [into], since_days: u32 }
        default { limit: u32 = 50 }
    } -> Vec<types::DecisionLogEntryData> {
        types::Reply::DecisionLog { decisions } => decisions,
    }

    /// Citation-validated archive question. Returns a Markdown answer
    /// plus the cited source messages; LLM-fabricated citations
    /// (msg ids not in the retrieved set) are rejected at the daemon.
    ArchiveAsk {
        required { question: String [into] }
        default { filters: types::ArchiveAskFiltersData = Default::default(), limit: u32 = 8 }
    } -> types::ArchiveAnswerData {
        types::Reply::ArchiveAnswer { answer } => answer,
    }

    /// List the replies you owe for an account. By default this is the
    /// desk's You owe lane: mail from people, in the inbox, from someone
    /// you are in conversation with, ranked by how far past your usual
    /// pace with them it is. `all` returns the raw list instead: every
    /// thread whose latest inbound has not been followed by an outbound,
    /// ranked by overdue ratio.
    ListOwedReplies {
        required { account_id: types::AccountId }
        optional { older_than_days: u32, within_days: u32 }
        default { limit: u32 = 50, all: bool = false }
    } -> replies::OwedReplies {
        types::Reply::OwedReplies { rows, people } => replies::OwedReplies { rows, people },
    }

    DeleteDraft {
        required { draft_id: types::DraftId }
        optional { expected_revision: i64 }
    } -> () {
        types::Reply::Ack => (),
    }

    /// Fetch a single locally-stored draft by id (for editing in place).
    /// Returns `Reply::Draft`; errors when no such draft exists.
    GetDraft {
        required { draft_id: types::DraftId }
    } -> types::Draft {
        types::Reply::Draft { draft } => draft,
    }

    /// Update a locally-stored draft in place, keyed by `draft.id`. Preserves
    /// the draft's `created_at`; only drafts still in `'draft'` status are
    /// editable. Errors when the draft is missing or already sending/sent.
    UpdateDraft {
        required { draft: types::Draft }
    } -> types::Draft {
        types::Reply::Draft { draft } => draft,
    }

    /// Save draft to the mail server (e.g. Gmail Drafts folder).
    SaveDraftToServer {
        required { draft: types::Draft }
    } -> types::Draft {
        types::Reply::Draft { draft } => draft,
    }

    ListDrafts {
    } -> Vec<types::Draft> {
        types::Reply::Drafts { drafts } => drafts,
    }

    ListDraftSyncStatuses {
        optional { account_id: types::AccountId }
    } -> Vec<types::DraftSyncInfo> {
        types::Reply::DraftSyncStatuses { statuses } => statuses,
    }

    GetDraftSyncStatus {
        required { draft_id: types::DraftId }
    } -> types::DraftSyncInfo {
        types::Reply::DraftSyncStatus { status } => status,
    }

    RetryDraftSync {
        required { draft_id: types::DraftId }
    } -> types::DraftSyncInfo {
        types::Reply::DraftSyncStatus { status } => status,
    }

    ResolveDraftConflict {
        required { draft_id: types::DraftId, resolution: types::DraftConflictResolution }
        optional { expected_revision: i64 }
    } -> Option<types::Draft> {
        types::Reply::Draft { draft } => Some(draft),
        types::Reply::Ack => None,
    }

    /// List drafts that look orphaned mid-send: status `'sending'` with
    /// a stale `last_heartbeat_at` (or `status_updated_at` fallback)
    /// older than 1h. Query their send outcome before taking any action;
    /// startup preserves uncertain submissions.
    ListOrphanedDrafts {
    } -> Vec<types::Draft> {
        types::Reply::Drafts { drafts } => drafts,
    }

    /// Check an orphaned draft conservatively: uncertain or sent rows
    /// refuse reset. Already-`'draft'` rows return the no-op variant.
    /// Query the retained send outcome rather than resending blindly.
    ResetOrphanedDraft {
        required { draft_id: types::DraftId }
    } -> () {
        types::Reply::Ack => (),
    }

    ExportThread {
        required { thread_id: types::ThreadId, format: types::ExportFormat }
    } -> String {
        types::Reply::ExportResult { content } => content,
    }

    ExportSearch {
        required { query: String [into], format: types::ExportFormat }
        optional { account_id: types::AccountId }
    } -> String {
        types::Reply::ExportResult { content } => content,
    }

    GetStatus {
    } -> replies::Status {
        types::Reply::Status { workspace_owner_supported, draft_revision_supported, send_outcome_supported, archive_recovery_supported, recovery_supported, recovery, attachment_transfer_supported, draft_attachment_upload_supported, uptime_secs, accounts, total_messages, daemon_pid, sync_statuses, protocol_version, daemon_version, daemon_build_id, repair_required, semantic_runtime, feature_health, degraded } => replies::Status { workspace_owner_supported, draft_revision_supported, send_outcome_supported, archive_recovery_supported, recovery_supported, recovery, attachment_transfer_supported, draft_attachment_upload_supported, uptime_secs, accounts, total_messages, daemon_pid, sync_statuses, protocol_version, daemon_version, daemon_build_id, repair_required, semantic_runtime, feature_health, degraded },
    }

    /// Build identity only: protocol, version, build id and pid. Answers
    /// without touching the store, so version checks stay cheap under load.
    /// Older daemons reject it; callers fall back to [`GetStatus`].
    GetDaemonIdentity {
    } -> replies::DaemonIdentity {
        types::Reply::DaemonIdentity { protocol_version, daemon_version, daemon_build_id, daemon_pid } => replies::DaemonIdentity { protocol_version, daemon_version, daemon_build_id, daemon_pid },
    }

    GetEventChanges {
        optional { since: String [into], limit: u32 }
    } -> replies::EventChanges {
        types::Reply::EventChanges { cursor, boot_id, events, reset_required, has_more } => replies::EventChanges { cursor, boot_id, events, reset_required, has_more },
    }

    Ping {
    } -> () {
        types::Reply::Pong => (),
    }

    Shutdown {
    } -> () {
        types::Reply::Ack => (),
    }

    /// Paginated reverse-chron list of activity rows.
    ListActivity {
        required { filter: types::ActivityFilter }
        optional { cursor: types::ActivityCursor }
        default { limit: u32 = 50 }
    } -> replies::ActivityEntries {
        types::Reply::ActivityEntries { entries, next_cursor } => replies::ActivityEntries { entries, next_cursor },
    }

    /// Total matching rows (UI badge counts).
    CountActivity {
        required { filter: types::ActivityFilter }
    } -> i64 {
        types::Reply::ActivityCount { count } => count,
    }

    /// Grouped counts over a time window.
    ActivityStats {
        required { since: i64, until: i64, group_by: types::ActivityStatGroupBy }
    } -> Vec<types::ActivityStatBucket> {
        types::Reply::ActivityStatBuckets { buckets } => buckets,
    }

    /// Export matching rows in CSV / JSON / NDJSON. When `path` is set the
    /// daemon writes the file; otherwise it returns the body inline (capped).
    ExportActivity {
        required { filter: types::ActivityFilter, format: types::ActivityExportFormat }
        optional { path: String [into] }
    } -> replies::ActivityExportResult {
        types::Reply::ActivityExportResult { format, count, size_bytes, body, path } => replies::ActivityExportResult { format, count, size_bytes, body, path },
    }

    /// Tombstone rows (set `redacted=1`, clear `context_json`). Either
    /// `ids` is non-empty OR `filter` is `Some` — not both, not neither.
    RedactActivity {
        required { ids: Vec<i64> }
        optional { filter: types::ActivityFilter }
        default { dry_run: bool = false }
    } -> replies::ActivityAffected {
        types::Reply::ActivityAffected { count, dry_run } => replies::ActivityAffected { count, dry_run },
    }

    /// Hard-delete rows older than `before_ts`. Retention pruner uses this.
    PruneActivity {
        required { before_ts: i64 }
        optional { tier: types::ActivityTier }
        default { dry_run: bool = false }
    } -> replies::ActivityAffected {
        types::Reply::ActivityAffected { count, dry_run } => replies::ActivityAffected { count, dry_run },
    }

    /// Stop recording new rows. `until_ts=None` is indefinite.
    PauseActivity {
        optional { until_ts: i64 }
    } -> () {
        types::Reply::Acknowledged => (),
    }

    /// Resume recording.
    ResumeActivity {
    } -> () {
        types::Reply::Acknowledged => (),
    }

    /// List all saved filter presets, most-recently-used first.
    ListSavedActivityFilters {
    } -> Vec<types::SavedActivityFilterEntry> {
        types::Reply::SavedActivityFilters { entries } => entries,
    }

    /// Fetch a single preset by slug.
    GetSavedActivityFilter {
        required { slug: String [into] }
    } -> Option<types::SavedActivityFilterEntry> {
        types::Reply::SavedActivityFilterDetail { entry } => entry,
    }

    /// Create or update a preset (slug is the primary key).
    UpsertSavedActivityFilter {
        required { slug: String [into], name: String [into], filter: types::ActivityFilter }
    } -> () {
        types::Reply::Acknowledged => (),
    }

    /// Delete a preset by slug.
    DeleteSavedActivityFilter {
        required { slug: String [into] }
    } -> replies::ActivityAffected {
        types::Reply::ActivityAffected { count, dry_run } => replies::ActivityAffected { count, dry_run },
    }

    /// Resolve a time phrase ("fri 3", "tomorrow 9am", "in 2d") in the
    /// daemon's local zone with the user's snooze hours. Read-only; clients
    /// preview with it and send the chosen instant to the real mutation.
    ResolveTime {
        required { input: String [into] }
        optional { now: chrono::DateTime<chrono::Utc>, time_zone: String [into] }
    } -> replies::ResolvedTime {
        types::Reply::ResolvedTime { input, resolution, error } => replies::ResolvedTime { input, resolution, error },
    }

    /// What the store knows about a conversation (relationship with the
    /// main counterparty, whether you owe a reply, open promises). No
    /// model; read-only. Returns `Reply::ThreadContext`.
    GetThreadContext {
        required { thread_id: types::ThreadId }
    } -> types::ThreadContextData {
        types::Reply::ThreadContext { context } => context,
    }

    /// One-sentence gist and the ask, from the configured model, cached per
    /// thread and latest message. Read-only. Returns
    /// `Reply::ThreadGist`; an unavailable model is a status, not an
    /// error.
    GetThreadGist {
        required { thread_id: types::ThreadId }
        default { refresh: bool = false }
    } -> types::ThreadGistData {
        types::Reply::ThreadGist { gist } => gist,
    }

    /// The desk: what needs you rather than what arrived. Replies you owe,
    /// promises coming due, threads waiting on someone, and new mail from
    /// people, each row with a reason; plus counts for everything else.
    /// Pure local store reads, no LLM. `account_id: None` covers every
    /// enabled account.
    GetDesk {
        optional { account_id: types::AccountId }
        default { lane_limit: u32 = 25 }
    } -> replies::Desk {
        types::Reply::Desk { account_id, owed, due, waiting, people_new, people, elsewhere, last_from_people_at, generated_at } => replies::Desk { account_id, owed, due, waiting, people_new, people, elsewhere, last_from_people_at, generated_at },
    }

    /// "Done waiting": take threads you wrote last off the desk's Waiting
    /// lane until a new message arrives in them. `dry_run` returns the same
    /// selection without writing.
    DismissDeskThreads {
        required { thread_ids: Vec<types::ThreadId> }
        default { dry_run: bool = false }
    } -> replies::DeskThreadsDismissed {
        types::Reply::DeskThreadsDismissed { threads, dry_run } => replies::DeskThreadsDismissed { threads, dry_run },
    }

    /// Undo `DismissDeskThreads`: the threads wait again.
    RestoreDeskThreads {
        required { thread_ids: Vec<types::ThreadId> }
    } -> u64 {
        types::Reply::DeskThreadsRestored { restored } => restored,
    }

    /// Find promises the sender makes in a draft or a sent message, with
    /// each due phrase resolved in `time_zone`. Read-only and capped by a
    /// short budget, so a send never waits on it. Returns
    /// `Reply::Promises`; an unavailable or slow model is a status.
    DetectPromises {
        required { source: types::PromiseSourceData }
        optional { now: chrono::DateTime<chrono::Utc>, time_zone: String [into] }
    } -> types::PromiseDetectionData {
        types::Reply::Promises { detection } => detection,
    }

    /// Keep a promise from a message you sent as an open commitment due at
    /// `due_at`, so it comes back when due. Idempotent per message and
    /// promise: recording it again moves the date. `dry_run` returns what
    /// would be stored without writing. Returns `Reply::RecordedPromise`.
    RecordPromise {
        required { message_id: types::MessageId, what: String [into], due_at: chrono::DateTime<chrono::Utc> }
        default { dry_run: bool = false }
    } -> replies::RecordedPromise {
        types::Reply::RecordedPromise { commitment, dry_run } => replies::RecordedPromise { commitment, dry_run },
    }

    /// Whether the optional `ms-todo` executable is installed on the daemon.
    GetMicrosoftTodoStatus {
    } -> types::MicrosoftTodoStatusData {
        types::Reply::MicrosoftTodoStatus { status } => status,
    }

    /// Link one to-do with Microsoft To Do. Preview never executes the CLI;
    /// committing requires the fingerprint returned by that preview.
    SendTodoToMicrosoft {
        required { todo_id: String [into] }
        optional { account_id: types::AccountId, fingerprint: String [into] }
        default { dry_run: bool = false }
    } -> types::MicrosoftTodoSendData {
        types::Reply::MicrosoftTodoSend { result } => result,
    }

    /// Reconcile explicitly linked tasks within the selected account. With
    /// no account, external profiles select only their allowed enabled accounts.
    /// A preview reads ms-todo's cache but changes neither application's tasks.
    SyncMicrosoftTodos {
        optional { todo_id: String [into], account_id: types::AccountId }
        default { dry_run: bool = false }
    } -> types::MicrosoftTodoSyncData {
        types::Reply::MicrosoftTodoSync { sync } => sync,
    }

    /// The Todos runway: Now, Coming up by week, Later, Whenever and Done
    /// this week, with the headline, the empty state and the catch-up
    /// count. `mark_seen` records that Todos was opened, so the next
    /// "expired since you last looked" counts from now. Returns
    /// `Reply::TodoRunway`.
    GetTodoRunway {
        optional { account_id: types::AccountId }
        default { mark_seen: bool = false }
    } -> types::TodoRunwayData {
        types::Reply::TodoRunway { runway } => runway,
    }

    /// Rows in one state, newest change first: `expired` is the Expired
    /// list. Returns `Reply::Todos`.
    ListTodos {
        required { state: types::TodoStateData }
        optional { account_id: types::AccountId }
        default { limit: u32 = 200 }
    } -> Vec<types::TodoData> {
        types::Reply::Todos { todos } => todos,
    }

    /// One row with every field's provenance. Takes a full id or a unique
    /// prefix. Returns `Reply::Todo`.
    GetTodo {
        required { todo_id: String [into] }
    } -> types::TodoData {
        types::Reply::Todo { todo } => todo,
    }

    GetTodoPaymentDetails {
        required { todo_id: String [into] }
    } -> types::TodoPaymentDetailsData {
        types::Reply::TodoPaymentDetails { details } => details,
    }

    /// Tick off, reopen or mark "not a to-do". Returns
    /// `Reply::TodoChange`.
    SetTodoState {
        required { todo_ids: Vec<String>, action: types::TodoStateActionData }
        default { dry_run: bool = false }
    } -> types::TodoChangeData {
        types::Reply::TodoChange { change } => change,
    }

    /// Four distinct user corrections. Wrong details requires edits and does
    /// not change the row until saved. Quotes are immutable source evidence.
    CorrectTodo {
        required { todo_id: String [into], reason: types::TodoCorrectionData }
        optional { time_zone: String [into] }
        default { edits: Vec<types::TodoEditData> = Default::default(), dry_run: bool = false }
    } -> types::TodoChangeData {
        types::Reply::TodoChange { change } => change,
    }

    UndoTodoCorrection {
        required { todo_id: String [into], correction_id: String [into] }
        default { dry_run: bool = false }
    } -> types::TodoChangeData {
        types::Reply::TodoChange { change } => change,
    }

    /// Preview or accept one evidence-backed later-mail resolution.
    ResolveTodoSuggestion {
        required { todo_id: String [into], suggestion_id: String [into], action: types::TodoResolutionActionData }
        default { dry_run: bool = false }
    } -> types::TodoChangeData {
        types::Reply::TodoChange { change } => change,
    }

    /// Show the row on your own date ("mon 9am", "in 3d", RFC3339), or
    /// clear it with `when: None`. Resolved in `time_zone`, else the
    /// daemon's. Returns `Reply::TodoChange`.
    ScheduleTodo {
        required { todo_id: String [into] }
        optional { when: String [into], time_zone: String [into] }
        default { dry_run: bool = false }
    } -> types::TodoChangeData {
        types::Reply::TodoChange { change } => change,
    }

    /// Correct fields; the row is yours from then on. Returns
    /// `Reply::TodoChange`.
    UpdateTodo {
        required { todo_id: String [into], edits: Vec<types::TodoEditData> }
        optional { time_zone: String [into] }
        default { dry_run: bool = false }
    } -> types::TodoChangeData {
        types::Reply::TodoChange { change } => change,
    }

    /// Make a to-do from a message yourself. `kind` defaults to `other`;
    /// `due` is a phrase or RFC3339. Returns `Reply::TodoChange`.
    CreateTodo {
        required { message_id: types::MessageId, title: String [into] }
        optional { kind: String [into], due: String [into], time_zone: String [into] }
        default { dry_run: bool = false }
    } -> types::TodoChangeData {
        types::Reply::TodoChange { change } => change,
    }

    /// The first run's one-time catch-up batch. Returns
    /// `Reply::TodoCatchup`.
    GetTodoCatchup {
        optional { account_id: types::AccountId }
    } -> types::TodoCatchupData {
        types::Reply::TodoCatchup { catchup } => catchup,
    }

    /// Keep or let go in the catch-up; `let_go_all` takes every row still
    /// waiting. Returns `Reply::TodoChange`.
    SetTodoCatchup {
        required { decision: types::TodoCatchupDecisionData }
        optional { account_id: types::AccountId }
        default { dry_run: bool = false }
    } -> types::TodoChangeData {
        types::Reply::TodoChange { change } => change,
    }

    /// Every keyboard shortcut in every client, from the one definition
    /// with the person's `keys.toml` applied (blueprint chapter 35).
    /// Returns `Reply::Keymap`.
    GetKeymap {
    } -> types::KeymapData {
        types::Reply::Keymap { keymap } => keymap,
    }

    /// Change `keys.toml`: an action's keys, or the single-key switch.
    /// Nothing is written on a dry run or when the change has problems
    /// (a key another action has). Returns `Reply::KeysUpdate`.
    UpdateKeys {
        required { change: types::KeysChangeData }
        default { dry_run: bool = false }
    } -> types::KeysUpdateData {
        types::Reply::KeysUpdate { update } => update,
    }

    /// How a mode explains itself: header, empty states, why template,
    /// keys, the `?` explanation and its hints with whether each was
    /// dismissed. `mode: None` returns every shipped mode. Returns
    /// `Reply::ModeGuides`.
    GetModeGuide {
        optional { mode: String [into] }
    } -> Vec<types::ModeGuideData> {
        types::Reply::ModeGuides { guides } => guides,
    }

    /// Dismiss a hint on this profile, so it never shows again in any
    /// client; `seen: false` brings it back. Returns
    /// `Reply::ModeGuides` with every mode the hint attaches in, or
    /// `Reply::HintSeen` for a "Next time" hint
    /// (`next-time.<action id>`, D171).
    SetHintSeen {
        required { hint: String [into] }
        default { seen: bool = true }
    } -> replies::HintReply {
        types::Reply::ModeGuides { guides } => replies::HintReply::Guides(guides),
        types::Reply::HintSeen { hint, newly_seen } => replies::HintReply::Seen { hint, newly_seen },
    }

    /// Mark only the exact Todos or Notices row revision that was opened or
    /// peeked. Does not read the source email or complete/let go of the row.
    /// Returns `Ack`; dry runs validate without writing.
    SetModeRowSeen {
        required { account_id: types::AccountId, mode: types::ModeKindData, row_id: String [into], revision: String [into] }
        default { dry_run: bool = false }
    } -> () {
        types::Reply::Ack => (),
    }

    /// Now, the front page: People, Due soon, one Notices card and an
    /// evening newsletter pick, at most three items each, with "and N more"
    /// lines and the clear state. Local reads only. Returns
    /// `Reply::Now`.
    GetNow {
        optional { account_id: types::AccountId }
    } -> types::NowData {
        types::Reply::Now { now } => now,
    }

    /// The rail: Now, the five modes and Inbox in order, each with its
    /// key, count, badge (work only: Now) and whether it is built or an
    /// early version on an existing view, plus the pages under More.
    /// Returns `Reply::Rail`.
    GetRail {
        optional { account_id: types::AccountId }
    } -> types::RailData {
        types::Reply::Rail { rail } => rail,
    }

    /// Which modes hold a thread and why, computed from the desk's lanes,
    /// open to-dos, the sender classifier and per-mode done marks. Name
    /// the thread by `thread_id`, by one of its messages, or many at once
    /// in `thread_ids` (at most 100). Returns `Reply::ModeMembership`.
    GetModeMembership {
        optional { message_id: types::MessageId, thread_id: types::ThreadId, limit: u32 }
        default { thread_ids: Vec<types::ThreadId> = Default::default() }
    } -> Vec<types::ThreadModesData> {
        types::Reply::ModeMembership { threads } => threads,
    }

    /// One preview per thread in `thread_ids` (at most 100): subject, the
    /// latest sender, date and snippet, counts and an attachment flag, with
    /// no bodies. Unknown ids are left out. Returns
    /// `Reply::ThreadPreviews`.
    GetThreadPreviews {
        required { thread_ids: Vec<types::ThreadId> }
    } -> Vec<types::ThreadPreviewData> {
        types::Reply::ThreadPreviews { previews } => previews,
    }

    /// Now's arrivals line (D119): every inbound email first seen since Now
    /// was last opened (at most 24 hours back), counted once by where it
    /// went, plus "Not sure" questions and the weekly track record.
    /// `mark_seen` starts a visit: the window then runs from the visit
    /// before. `since` is the window start of the visit a client already
    /// has open (the `since` it was answered): a read that doesn't mark
    /// then keeps that window instead of working one out again, so a Now
    /// that stays open polls the same window all visit. Returns
    /// `Reply::Arrivals`.
    GetArrivals {
        optional { account_id: types::AccountId, since: chrono::DateTime<chrono::Utc> }
        default { mark_seen: bool = false }
    } -> types::ArrivalsData {
        types::Reply::Arrivals { arrivals } => arrivals,
    }

    /// The emails behind one count of the arrivals line, newest first:
    /// exactly as many as the count. `since`/`until` default to the line's
    /// window; `bucket` omitted lists every arrival. Returns
    /// `Reply::ArrivalList`.
    ListArrivals {
        optional { account_id: types::AccountId, bucket: types::ArrivalBucketData, since: chrono::DateTime<chrono::Utc>, until: chrono::DateTime<chrono::Utc> }
        default { limit: u32 = 100 }
    } -> types::ArrivalListData {
        types::Reply::ArrivalList { list } => list,
    }

    /// Where each email went when it arrived and where it is now, for
    /// Inbox's mode chips. At most 200; emails older than the ledger are
    /// left out. Returns `Reply::ArrivalModes`.
    GetArrivalModes {
        required { message_ids: Vec<types::MessageId> }
    } -> Vec<types::ArrivalItemData> {
        types::Reply::ArrivalModes { items } => items,
    }

    /// Move one email to a mode (`X`), or with `sender` set the sender's
    /// mode for all their mail (`K`). Messages, Notices and Newsletters move
    /// it; Todos and Records add it there (a to-do, a record). Takes effect
    /// in every client at once and is stored as a correction. `source:
    /// "not_sure"` answers a Not-sure question. Returns
    /// `Reply::MessageMoved` with the id `UndoMove` takes.
    MoveMessage {
        required { message_id: types::MessageId, mode: types::ModeKindData }
        optional { source: String [into] }
        default { sender: bool = false, dry_run: bool = false }
    } -> types::MoveOutcomeData {
        types::Reply::MessageMoved { outcome } => outcome,
    }

    /// Put a move back exactly as it was. Undoing twice changes nothing.
    /// Returns `Reply::MoveUndone`.
    UndoMove {
        required { correction_id: i64 }
    } -> replies::MoveUndone {
        types::Reply::MoveUndone { correction_id, copy } => replies::MoveUndone { correction_id, copy },
    }

    /// Every move, sender mode and Not-sure answer, newest first. Returns
    /// `Reply::Corrections`.
    ListCorrections {
        optional { account_id: types::AccountId }
        default { limit: u32 = 50 }
    } -> Vec<types::CorrectionData> {
        types::Reply::Corrections { corrections } => corrections,
    }

    /// Done here: the thread leaves `mode` until a new message arrives
    /// (Todos ticks its open rows off). When no other mode holds the
    /// thread and `modes.archive_on_last_done` is on, it is archived at
    /// the provider too. Each outcome carries the handoff copy. `dry_run`
    /// returns the same plan without changing anything; the real run
    /// returns one `mutation_id` for `UndoMutation`. Records has no done.
    /// In Todos, `todo_ids` ticks off only those rows; Todos lets go of a
    /// thread only once none of its to-dos is open. `sender` adds every
    /// thread of that sender's in the mode (Notices or Newsletters), resolved
    /// here so the preview and the run cover the same set. Returns
    /// `Reply::ModeDone`.
    SetModeDone {
        required { mode: types::ModeKindData }
        optional { sender: types::ModeDoneSenderData }
        default { thread_ids: Vec<types::ThreadId> = Default::default(), dry_run: bool = false, todo_ids: Vec<String> = Default::default() }
    } -> replies::ModeDone {
        types::Reply::ModeDone { items, dry_run, mutation_id, undo_unavailable } => replies::ModeDone { items, dry_run, mutation_id, undo_unavailable },
    }

    DismissImportance {
        default { message_ids: Vec<types::MessageId> = Default::default(), thread_ids: Vec<types::ThreadId> = Default::default() }
    } -> () {
        types::Reply::Ack => (),
    }

    /// Messages: people you talk with, one row each, in four bands (Your
    /// turn, Pinned, Recent, Quiet), each row with its topics, a preview
    /// of what they asked and your usual pace. Your turn shares the one
    /// owed rule with Now. `filter` keeps only rows matching its turn,
    /// unread and past-pace settings; `limit` caps Recent and Quiet
    /// (totals count everything). The top-level `turn` is the older
    /// spelling of `filter.turn`; when both are given, the filter's wins.
    /// Local reads only. Returns `Reply::Messages`.
    ListMessages {
        optional { account_id: types::AccountId, turn: types::MessagesTurnData }
        default { filter: types::MessagesFilterData = Default::default(), limit: u32 = 50 }
    } -> types::MessagesData {
        types::Reply::Messages { messages } => messages,
    }

    /// One person's page (or a group's): the relationship line, every
    /// topic, and the selected topic as a conversation of new texts.
    /// `person` is a row id (`person:<email>`, `group:<thread_id>`) or an
    /// address. `topic` picks the conversation; by default the one whose
    /// turn it is, else the latest. Returns `Reply::PersonPage`.
    GetPerson {
        required { person: String [into] }
        optional { account_id: types::AccountId, topic: types::ThreadId }
        default { conversation: bool = true }
    } -> types::PersonPageData {
        types::Reply::PersonPage { page } => page,
    }

    /// Got it: a short acknowledgement on `thread_id`, in your usual
    /// greeting and sign-off for that person, built from a template with
    /// no model. A preview (the default) returns the exact plan and a
    /// `preview_token`. A send (`dry_run: false`) needs that token, issued
    /// within the last minute, and the previewed text: it goes only when
    /// the recipient, sender, target message and text all still match,
    /// and never twice for the same message. Returns
    /// `Reply::MessagesAck`.
    AckMessage {
        required { thread_id: types::ThreadId }
        optional { expect_text: String [into], preview_token: String [into] }
        default { dry_run: bool = true }
    } -> types::AckPlanData {
        types::Reply::MessagesAck { ack } => ack,
    }

    /// Merge addresses into one person, by hand (D117): `into` becomes the
    /// person's primary address. `dry_run` shows the result without
    /// storing it. Returns `Reply::PersonMerge`.
    MergePeople {
        required { account_id: types::AccountId, into: String [into], addresses: Vec<String> }
        default { dry_run: bool = false }
    } -> types::PersonMergeData {
        types::Reply::PersonMerge { merge } => merge,
    }

    /// Take an address back out of its person. Returns
    /// `Reply::PersonMerge`.
    SplitPerson {
        required { account_id: types::AccountId, address: String [into] }
        default { dry_run: bool = false }
    } -> types::PersonMergeData {
        types::Reply::PersonMerge { merge } => merge,
    }

    /// Merges mxr suggests: the same name on addresses you've written to.
    /// It never merges on its own. Returns `Reply::MergeSuggestions`.
    ListMergeSuggestions {
        optional { account_id: types::AccountId }
    } -> Vec<types::MergeSuggestionData> {
        types::Reply::MergeSuggestions { suggestions } => suggestions,
    }

    /// Records' ledger: records newest first by transaction date, one page
    /// of `limit` from `offset`, with month counts and totals, facet counts
    /// and the "coming up" strip over every matching record. Local reads
    /// only. Returns `Reply::RecordLedger`.
    ListRecords {
        optional { account_id: types::AccountId }
        default { filter: types::RecordFilterData = Default::default(), limit: u32 = 200, offset: u32 = 0 }
    } -> types::RecordLedgerData {
        types::Reply::RecordLedger { ledger } => ledger,
    }

    /// Subscriptions: receipts and invoices from one issuer for one
    /// product at a steady cadence, with their history, price changes,
    /// next charge, status and totals per currency. Worked out from the
    /// records on each call; local reads only. Returns
    /// `Reply::RecordSubscriptions`.
    ListRecordSubscriptions {
        optional { account_id: types::AccountId }
    } -> types::RecordSubscriptionsData {
        types::Reply::RecordSubscriptions { subscriptions } => subscriptions,
    }

    /// One record's card: every field with its provenance, its documents
    /// and its source emails. Takes a full id or a unique prefix. Returns
    /// `Reply::Record`.
    GetRecord {
        required { record_id: String [into] }
    } -> types::RecordData {
        types::Reply::Record { record } => record,
    }

    /// The answer box. A query that matches record fields returns the field
    /// asked for, with no model; only when no record matches does it fall
    /// back to `ArchiveAsk` (when `fallback`), and says so. Returns
    /// `Reply::RecordAnswer`.
    AnswerFromRecords {
        required { query: String [into] }
        optional { account_id: types::AccountId }
        default { fallback: bool = true, limit: u32 = 4, list: bool = false, offset: u32 = 0, list_limit: u32 = 200 }
    } -> types::RecordAnswerData {
        types::Reply::RecordAnswer { answer } => answer,
    }

    /// Correct a record's field, confirm it, or confirm the whole card. A
    /// correction is yours from then on and wins over every re-run.
    /// `apply_to_sender` with an issuer name renames this sender's issuer
    /// on every record, now and later. Returns `Reply::RecordChange`.
    SetRecordField {
        required { record_id: String [into], edit: types::RecordEditData }
        default { apply_to_sender: bool = false, dry_run: bool = false }
    } -> types::RecordChangeData {
        types::Reply::RecordChange { change } => change,
    }

    /// "Not a record" (or back again with `restore`). The email is never
    /// touched, and a dismissed record is never filed again. Returns
    /// `Reply::RecordChange`.
    DismissRecord {
        required { record_ids: Vec<String> }
        default { restore: bool = false, dry_run: bool = false }
    } -> types::RecordChangeData {
        types::Reply::RecordChange { change } => change,
    }

    /// File an email as a record by hand, as `kind` when given. The dry run
    /// returns the card that would be filed, from the same plan the real
    /// filing writes. Returns `Reply::RecordChange`.
    FileRecord {
        required { message_id: types::MessageId }
        optional { kind: types::RecordKindData }
        default { dry_run: bool = false }
    } -> types::RecordChangeData {
        types::Reply::RecordChange { change } => change,
    }

    /// Always or never file mail from this message's sender (`verdict:
    /// None` clears it). "Always" also files the sender's mail already
    /// here. Returns `Reply::RecordChange`.
    SetRecordSender {
        required { message_id: types::MessageId }
        optional { verdict: String [into], kind: types::RecordKindData }
        default { dry_run: bool = false }
    } -> types::RecordChangeData {
        types::Reply::RecordChange { change } => change,
    }

    /// Export the matching records as CSV, and their PDFs to
    /// `attachments_dir` when given. The dry run reports the row count,
    /// totals, unchecked rows and missing PDFs for the same rows. Returns
    /// `Reply::RecordExport`.
    ExportRecords {
        optional { account_id: types::AccountId, attachments_dir: String [into] }
        default { filter: types::RecordFilterData = Default::default(), dry_run: bool = false }
    } -> types::RecordExportData {
        types::Reply::RecordExport { export } => export,
    }

    /// The edition: Newsletters' items in three bands (since your last visit,
    /// earlier, fading), ranked inside by how much you read each source,
    /// plus Later and the sources. Items past their source's window are
    /// marked done in Newsletters on the way (never archived at the provider).
    /// `mark_visit` records that Newsletters was opened, so the next visit's
    /// "since you were last here" starts from this one. Returns
    /// `Reply::ReadingEdition`.
    GetReadingEdition {
        optional { account_id: types::AccountId }
        default { mark_visit: bool = false }
    } -> types::ReadingEditionData {
        types::Reply::ReadingEdition { edition } => edition,
    }

    /// One item as the reader shows it: the issue as reader text, the
    /// saved article, highlights and minutes left. Local only: it never
    /// fetches. Returns `Reply::ReadingItem`.
    GetReadingItem {
        required { item_key: String [into] }
    } -> types::ReadingItemDetailData {
        types::Reply::ReadingItem { item } => item,
    }

    /// Put items on Later (`later: true`, which also answers "Still want
    /// it?" with keep) or take them off. A link put on Later has its article
    /// fetched by the client with `FetchArticle`, so it reads offline.
    /// Returns `Reply::ReadingLater`.
    SetReadingLater {
        required { item_keys: Vec<String> }
        default { later: bool = true, dry_run: bool = false }
    } -> replies::ReadingLater {
        types::Reply::ReadingLater { items, dry_run, later_count, copy } => replies::ReadingLater { items, dry_run, later_count, copy },
    }

    /// Local engagement for ranking and unsubscribe evidence: opened,
    /// seconds read, how far. Never leaves the machine; with
    /// `MXR_ACTIVITY=off` nothing is written. Returns
    /// `Reply::ReadingEngagement`.
    RecordReadingEngagement {
        required { item_key: String [into] }
        default { opened: bool = Default::default(), dwell_ms: u64 = Default::default(), progress: f64 = Default::default() }
    } -> replies::ReadingEngagement {
        types::Reply::ReadingEngagement { item_key, recorded, finished } => replies::ReadingEngagement { item_key, recorded, finished },
    }

    /// Fetch and save the article an item links to, contacting the link's
    /// site (and any site it redirects to). Only ever on an explicit
    /// request; private addresses, redirects into them and pages over the
    /// size cap are refused. A saved copy is served unless `refresh`.
    /// Returns `Reply::ReadingArticle`.
    FetchArticle {
        required { item_key: String [into] }
        default { refresh: bool = false }
    } -> types::ReadingFetchData {
        types::Reply::ReadingArticle { fetch } => fetch,
    }

    /// Save a passage from an item, with an optional note. Highlights are
    /// found by search and exported with `ExportReadingHighlights`. Returns
    /// `Reply::ReadingHighlight`.
    SaveHighlight {
        required { item_key: String [into], quote: String [into] }
        optional { note: String [into], view: String [into], paragraph: u32 }
    } -> types::ReadingHighlightData {
        types::Reply::ReadingHighlight { highlight } => highlight,
    }

    /// Change a highlight's note. An empty note (after trimming) clears it;
    /// the field is required, so a missing or null note is an error rather
    /// than a quiet clear. Refused for a highlight made elsewhere
    /// (`origin` other than `mxr`, such as Marginalia's). `dry_run` names
    /// the highlight it would change without changing it. The real run
    /// returns a `mutation_id` for `UndoMutation`, which brings the old
    /// note back. Returns `Reply::ReadingHighlightChanged`.
    UpdateHighlight {
        required { highlight_id: String [into], note: String [into] }
        default { dry_run: bool = false }
    } -> types::ReadingHighlightChangeData {
        types::Reply::ReadingHighlightChanged { change } => change,
    }

    /// Remove a highlight. Refused for one made elsewhere, as for
    /// `UpdateHighlight`. `dry_run` names the highlight it would remove
    /// without removing it, by the same lookup. The real run returns a
    /// `mutation_id` for `UndoMutation`, which puts it back. Returns
    /// `Reply::ReadingHighlightChanged`.
    RemoveHighlight {
        required { highlight_id: String [into] }
        default { dry_run: bool = false }
    } -> types::ReadingHighlightChangeData {
        types::Reply::ReadingHighlightChanged { change } => change,
    }

    /// Every highlight, oldest first, with the same as one Markdown
    /// document. Returns `Reply::ReadingHighlights`.
    ExportReadingHighlights {
        optional { account_id: types::AccountId }
    } -> replies::ReadingHighlights {
        types::Reply::ReadingHighlights { highlights, markdown } => replies::ReadingHighlights { highlights, markdown },
    }

    /// Per-source reading settings: show the sender's own layout (`R`), or
    /// stop offering to unsubscribe. Returns `Reply::ReadingSource`.
    SetReadingSource {
        required { account_id: types::AccountId, sender_email: String [into] }
        optional { original_layout: bool }
        default { dismiss_unsubscribe_offer: bool = false }
    } -> types::ReadingSourceData {
        types::Reply::ReadingSource { source } => source,
    }

    /// Whether Marginalia is connected, and where. Returns
    /// `Reply::MarginaliaStatus`.
    GetMarginaliaStatus {
    } -> types::MarginaliaStatusData {
        types::Reply::MarginaliaStatus { status } => status,
    }

    /// Connect Marginalia with its site and a personal token, checked with
    /// Marginalia before it is saved, or disconnect with `None`. The token
    /// goes to the secrets file, the site to config. Returns
    /// `Reply::MarginaliaStatus`.
    SetMarginaliaConnection {
        optional { connection: types::MarginaliaConnectionData }
    } -> types::MarginaliaStatusData {
        types::Reply::MarginaliaStatus { status } => status,
    }

    /// Send an item to Marginalia: the saved article when there is one
    /// (fetching a digest link's first), else the issue. An item sent
    /// before isn't sent again. `dry_run` names what would be sent and
    /// where, and contacts nothing. Returns `Reply::MarginaliaSend`.
    SendReadingToMarginalia {
        required { item_key: String [into] }
        default { dry_run: bool = false }
    } -> types::MarginaliaSendData {
        types::Reply::MarginaliaSend { send } => send,
    }

    /// Read back the highlights made in Marginalia on one sent item, or on
    /// every sent item: new ones are added, ones deleted there are
    /// removed, and highlights made in mxr are never touched. Returns
    /// `Reply::MarginaliaSync`.
    SyncMarginaliaHighlights {
        optional { item_key: String [into] }
    } -> types::MarginaliaSyncData {
        types::Reply::MarginaliaSync { sync } => sync,
    }

    /// Whether the assistant can run and on which model. Returns
    /// `Reply::AssistantAvailability`.
    GetAssistantAvailability {
    } -> types::AssistantAvailabilityData {
        types::Reply::AssistantAvailability { availability } => availability,
    }

    /// The models the assistant can be set to and the one it uses now.
    /// Returns `Reply::AssistantModels`.
    GetAssistantModels {
    } -> types::AssistantModelsData {
        types::Reply::AssistantModels { models } => models,
    }

    /// The models available to compose under its own routing and privacy policy.
    /// Returns `Reply::ComposeModels`.
    GetComposeModels {
    } -> types::AssistantModelsData {
        types::Reply::ComposeModels { models } => models,
    }

    /// Set the model the assistant's next turn uses, for every conversation.
    /// Refused for a model that isn't in the list, has no key, or would send
    /// mail off this machine without `llm.allow_cloud_relationship_data`.
    /// With `dry_run` nothing is written. Returns
    /// `Reply::AssistantModelChange`.
    SetAssistantModel {
        required { model: String [into] }
        default { dry_run: bool = false }
    } -> types::AssistantModelChangeData {
        types::Reply::AssistantModelChange { change } => change,
    }

    /// Send the user's message, starting a conversation when
    /// `conversation_id` is `None`. Returns as soon as the turn starts, with
    /// the conversation `running`; `AssistantUpdated` events follow until it
    /// settles. Calls still waiting for the user are declined first. Returns
    /// `Reply::AssistantConversation`.
    AssistantSend {
        required { message: String [into] }
        optional { conversation_id: String [into] }
        default { context: types::AssistantViewContextData = Default::default() }
    } -> types::AssistantConversationData {
        types::Reply::AssistantConversation { conversation } => conversation,
    }

    /// Approve, reject or answer waiting calls. Approving runs exactly the
    /// call that was shown. The turn continues once nothing waits. Returns
    /// `Reply::AssistantConversation`.
    AssistantDecide {
        required { conversation_id: String [into], decisions: Vec<types::AssistantDecisionData> }
    } -> types::AssistantConversationData {
        types::Reply::AssistantConversation { conversation } => conversation,
    }

    /// Stop a running turn. Calls not yet run are recorded as cancelled.
    /// Returns `Reply::AssistantConversation`.
    AssistantCancel {
        required { conversation_id: String [into] }
    } -> types::AssistantConversationData {
        types::Reply::AssistantConversation { conversation } => conversation,
    }

    /// Let reversible changes run without asking in this conversation, or
    /// stop. Sending, deleting, trash, spam and rules always ask. Returns
    /// `Reply::AssistantConversation`.
    SetAssistantAutoApprove {
        required { conversation_id: String [into], enabled: bool }
    } -> types::AssistantConversationData {
        types::Reply::AssistantConversation { conversation } => conversation,
    }

    /// Most recently active first. Returns
    /// `Reply::AssistantConversations`.
    ListAssistantConversations {
        optional { limit: u32 }
    } -> Vec<types::AssistantConversationSummaryData> {
        types::Reply::AssistantConversations { conversations } => conversations,
    }

    /// Returns `Reply::AssistantConversation`.
    GetAssistantConversation {
        required { conversation_id: String [into] }
    } -> types::AssistantConversationData {
        types::Reply::AssistantConversation { conversation } => conversation,
    }

    /// Every row a step's stored result lists, up to 500, for a client that
    /// shows the rest of a step's "and N more". A call id can repeat across
    /// a conversation, so `seq` names the assistant message that declared
    /// the call (the step's `seq`). An unknown conversation or step is an
    /// error; a step with no stored result has no rows. Returns
    /// `Reply::AssistantStepRows`.
    GetAssistantStepRows {
        required { conversation_id: String [into], call_id: String [into], seq: i64 }
    } -> replies::AssistantStepRows {
        types::Reply::AssistantStepRows { rows, listed, total } => replies::AssistantStepRows { rows, listed, total },
    }

    /// Delete a conversation and its transcript; `dry_run` says what would
    /// go. A running turn must be stopped first. Returns
    /// `Reply::AssistantDelete`.
    DeleteAssistantConversation {
        required { conversation_id: String [into] }
        default { dry_run: bool = false }
    } -> types::AssistantDeleteData {
        types::Reply::AssistantDelete { delete } => delete,
    }

    /// One-time codes from mail received in the last day, at most `limit`
    /// (default 10): the current ones first, then expired ones, each newest
    /// first. Found by rules in the subject and body, any folder but
    /// Trash and Spam. Read only. Returns `Reply::OneTimeCodes`.
    ListOneTimeCodes {
        optional { account_id: types::AccountId, limit: u32 }
    } -> Vec<types::OneTimeCodeData> {
        types::Reply::OneTimeCodes { codes } => codes,
    }

    /// The Notices briefing (blueprint 22, phase 4): everything that
    /// arrived by the cut (`cut`, else the latest one) and wasn't let go,
    /// one line per source in Needs a look, Changed and Routine, plus what
    /// arrived since. Rules only; deltas are computed, never written by a
    /// model. `mark_seen` records that Notices was opened, so the expired
    /// count starts again and the mute question counts as asked;
    /// `expired` lists every update past its window. Returns
    /// `Reply::UpdatesDigest`.
    GetUpdatesDigest {
        optional { account_id: types::AccountId, cut: chrono::DateTime<chrono::Utc> }
        default { mark_seen: bool = false, expired: bool = false }
    } -> types::UpdatesDigestData {
        types::Reply::UpdatesDigest { digest } => digest,
    }

    /// Let go of a digest: every update in the cut leaves Notices, shown or
    /// hidden by tuning or expiry, and nothing that arrived after it. A
    /// thread no other mode holds is archived at the provider when
    /// `modes.archive_on_last_done` is on. `source_key` lets go of one
    /// source only. `dry_run` returns the same selection; pass its
    /// `selection_token` back and the run refuses if the cut changed in
    /// between. Returns `Reply::UpdatesLetGo`.
    LetGoDigest {
        optional { account_id: types::AccountId, cut: chrono::DateTime<chrono::Utc>, source_key: String [into], line_id: String [into], selection_token: String [into] }
        default { dry_run: bool = false }
    } -> types::UpdatesLetGoData {
        types::Reply::UpdatesLetGo { result } => result,
    }

    /// Tune a source: every digest, changes only, muted, or breakthrough
    /// (every message at the top of Needs a look with a suggested to-do). `source` is a source key
    /// ("github.com/acme/api") or a sender address. Returns
    /// `Reply::UpdateSource`.
    SetUpdateSource {
        required { source: String [into], setting: types::UpdateSourceSettingData }
        optional { account_id: types::AccountId }
        default { dry_run: bool = false }
    } -> types::UpdateSourceChangeData {
        types::Reply::UpdateSource { change } => change,
    }

    /// A place (Newsletters or Notices): inbox mail of that kind grouped by
    /// sender, newest bundle first, each with the reason it is there.
    /// `account_id: None` covers every enabled account.
    ListPlace {
        required { place: types::MailPlaceData }
        optional { account_id: types::AccountId, sender_email: String [into] }
        default { limit: u32 = 50, offset: u32 = 0, messages_per_bundle: u32 = 20, message_offset: u32 = 0 }
    } -> replies::Place {
        types::Reply::Place { place, account_id, bundles, total_bundles, total_messages, generated_at } => replies::Place { place, account_id, bundles, total_bundles, total_messages, generated_at },
    }

    /// Why one message is where it is: its kind, rule and reason.
    GetMessageKind {
        required { message_id: types::MessageId }
    } -> replies::MessageKind {
        types::Reply::MessageKind { assessment, account_id, message_id, sender_email, mail_kind } => replies::MessageKind { assessment, account_id, message_id, sender_email, mail_kind },
    }

    /// Move a sender to a kind for this and all future mail, or with
    /// `kind: None` return it to automatic. Stored as the sender's screener
    /// decision (People: allow, Newsletters: feed, Notices: paper_trail,
    /// Screened out: deny).
    SetSenderKind {
        required { account_id: types::AccountId, sender_email: String [into] }
        optional { kind: types::SenderKindData }
    } -> replies::SenderKindSet {
        types::Reply::SenderKindSet { account_id, sender_email, sender_kind, previous } => replies::SenderKindSet { account_id, sender_email, sender_kind, previous },
    }

    /// Pin or unpin messages: a pinned message stays put when its bundle
    /// or place is swept. Local to this machine.
    PinMessages {
        required { message_ids: Vec<types::MessageId>, pinned: bool }
    } -> replies::MessagesPinned {
        types::Reply::MessagesPinned { changed, pinned } => replies::MessagesPinned { changed, pinned },
    }

    /// Archive every unpinned message in a place, or in one sender's bundle.
    /// `dry_run` returns what would be archived and a `preview_token`. The
    /// real sweep needs that token and archives only what the preview
    /// listed that is still in the place and still unpinned, never mail
    /// that arrived or moved in since, as an undoable archive job.
    SweepPlace {
        required { place: types::MailPlaceData }
        optional { account_id: types::AccountId, sender_email: String [into], preview_token: String [into] }
        default { dry_run: bool = false }
    } -> replies::PlaceSwept {
        types::Reply::PlaceSwept { preview, dry_run, job } => replies::PlaceSwept { preview, dry_run, job },
    }

    /// The desk's Done: nothing for me to do here, put it away. You owe and
    /// New from people rows are archived, marked read and kept off the desk
    /// until someone writes in the conversation again; Waiting on rows are
    /// marked read and done waiting; a Due promise is resolved and its
    /// conversation marked read. `dry_run` returns the same plan per item
    /// without changing anything. The real run returns one `mutation_id`
    /// for `UndoMutation`, which puts messages, dismissals and promises
    /// back as they were. Returns `Reply::DeskItemsResolved`.
    ResolveDeskItems {
        required { items: Vec<types::DeskDoneItemData> }
        default { dry_run: bool = false }
    } -> replies::DeskItemsResolved {
        types::Reply::DeskItemsResolved { items, dry_run, mutation_id, undo_unavailable } => replies::DeskItemsResolved { items, dry_run, mutation_id, undo_unavailable },
    }

    /// Gists for list rows, many conversations at once. Returns the cached
    /// gists that still match each conversation at once, without calling a
    /// model. With `generate`, conversations from people that have none are
    /// queued for a background writer, in the order given (put the rows on
    /// screen first); each gist arrives as `DaemonEvent::ThreadGistReady`.
    /// With `automated`, conversations from automated senders (receipts,
    /// alerts: what Notices shows) are queued too, and written with the
    /// notification prompt. A newer request goes ahead of older ones, and
    /// asking again for a queued conversation never queues it twice. At
    /// most 100 ids. Returns `Reply::ThreadGists`.
    GetThreadGists {
        required { thread_ids: Vec<types::ThreadId> }
        default { generate: bool = false, automated: bool = false }
    } -> types::ThreadGistBatchData {
        types::Reply::ThreadGists { batch } => batch,
    }

    /// Reply later, or wait, until `until`, per conversation by who wrote
    /// last: when they did, reply later (off the desk and out of the reply
    /// queue until then, back in both at the time); when you did, bring it
    /// back if nobody replies (off Waiting on until then; at the time,
    /// unless someone replied, back on Waiting on and in the reply queue).
    /// `until` is the instant the client previewed, never a phrase, and
    /// must be in the future. `dry_run` returns the same plan without
    /// changing anything. The real run returns one `mutation_id` for
    /// `UndoMutation`, which puts the flags and reminders back as they
    /// were. Returns `Reply::ThreadsDeferred`.
    DeferThreads {
        required { thread_ids: Vec<types::ThreadId>, until: chrono::DateTime<chrono::Utc> }
        default { dry_run: bool = false }
    } -> replies::ThreadsDeferred {
        types::Reply::ThreadsDeferred { items, until, dry_run, mutation_id, undo_unavailable } => replies::ThreadsDeferred { items, until, dry_run, mutation_id, undo_unavailable },
    }
}
