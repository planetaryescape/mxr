import { mxr } from "@/api/client";
import type { components } from "@/api/generated";
import { inReaderClock } from "@/lib/readerClock";
export { downloadAttachment, openAttachment } from "./attachmentTransfer";
export type { AttachmentActionResult } from "./attachmentTransfer";

import type { MailboxResponse, MutationResponse, ShellResponse, ThreadResponse } from "./types";

export interface SnoozePreset {
  id?: string;
  name?: string;
  label?: string;
  wakeAt?: string;
  wake_at?: string;
  description?: string;
}

export interface MailboxLensParams {
  lens_kind:
    | "inbox"
    | "all_mail"
    | "starred"
    | "label"
    | "category"
    | "saved_search"
    | "subscription";
  label_id?: string;
  category_id?: string;
  saved_search?: string;
  sender_email?: string;
}

export interface MailboxQueryParams extends MailboxLensParams {
  limit?: number;
  offset?: number;
  view?: "threads" | "messages";
  account?: string | null;
}

export function mailboxKey(params: MailboxQueryParams) {
  return ["mailbox", params] as const;
}

const MAILBOX_PAGE_SIZE = 150;

export function mailboxPageParams(
  lens: MailboxQueryParams,
  view: MailboxQueryParams["view"],
  account: string | null,
): MailboxQueryParams {
  return { ...lens, view, limit: MAILBOX_PAGE_SIZE, account };
}

export const shellKey = ["shell"] as const;

export async function fetchShell(): Promise<ShellResponse> {
  return mxr().get("/api/v1/client/shell");
}

export async function fetchMailbox(params: MailboxQueryParams): Promise<MailboxResponse> {
  return mxr().get("/api/v1/mail/mailbox", {
    params: {
      query: {
        lens_kind: params.lens_kind,
        view: params.view ?? "threads",
        limit: params.limit ?? 200,
        offset: params.offset ?? 0,
        label_id: params.label_id || undefined,
        category_id: params.category_id || undefined,
        saved_search: params.saved_search || undefined,
        sender_email: params.sender_email || undefined,
        account: params.account || undefined,
      },
    },
  });
}

export const THREAD_PAGE_SIZE = 50;

export interface ThreadPageRequest {
  limit?: number;
  before?: string | null;
  after?: string | null;
  focus?: string | null;
}

export function fetchThread(threadId: string, page?: ThreadPageRequest): Promise<ThreadResponse> {
  return mxr().get("/api/v1/mail/threads/{thread_id}", {
    params: {
      path: { thread_id: threadId },
      query: page && {
        limit: page.limit ?? THREAD_PAGE_SIZE,
        before: page.before || undefined,
        after: page.after || undefined,
        focus: page.focus || undefined,
      },
    },
  });
}

const SUMMARY_TIMEOUT_MS = 125_000;

export async function summarizeThread(threadId: string): Promise<unknown> {
  const controller = new AbortController();
  const timeout = window.setTimeout(() => controller.abort(), SUMMARY_TIMEOUT_MS);
  try {
    return await mxr().post("/api/v1/mail/threads/{thread_id}/summarize", {
      params: { path: { thread_id: threadId } },
      signal: controller.signal,
    });
  } catch (error) {
    if (error instanceof DOMException && error.name === "AbortError") {
      throw new Error(
        "Summary timed out after 125 seconds. Check the local model or try a smaller thread.",
        {
          cause: error,
        },
      );
    }
    throw error;
  } finally {
    window.clearTimeout(timeout);
  }
}

export function fetchSenderProfile(input: { accountId: string; email: string }): Promise<unknown> {
  return mxr().get("/api/v1/mail/sender", {
    params: { query: { account_id: input.accountId, email: input.email } },
  });
}

export type CommitmentList = Extract<
  components["schemas"]["ResponseData"],
  { kind: "CommitmentList" }
>;

export function listCommitments(input: {
  accountId: string;
  email?: string;
  status?: "open" | "resolved" | "expired";
}): Promise<CommitmentList> {
  return mxr().get("/api/v1/mail/commitments", {
    params: {
      query: {
        account_id: input.accountId,
        email: input.email || undefined,
        status: input.status,
      },
    },
  });
}

export function resolveCommitment(commitmentId: string): Promise<unknown> {
  return mxr().post("/api/v1/mail/commitments/{commitment_id}/resolve", {
    params: { path: { commitment_id: commitmentId } },
  });
}

export async function reopenCommitment(commitmentId: string): Promise<void> {
  await mxr().post("/api/v1/mail/commitments/{commitment_id}/reopen", {
    params: { path: { commitment_id: commitmentId } },
  });
}

export type ThreadBriefing = components["schemas"]["ThreadBriefingData"];

export function getThreadBriefing(input: {
  threadId: string;
  refresh?: boolean;
}): Promise<{ briefing: ThreadBriefing }> {
  return mxr().get("/api/v1/mail/threads/{thread_id}/briefing", {
    params: {
      path: { thread_id: input.threadId },
      query: { refresh: input.refresh || undefined },
    },
  });
}

export function getRecipientBriefing(input: {
  accountId: string;
  email: string;
  refresh?: boolean;
}): Promise<{ briefing: ThreadBriefing }> {
  return mxr().get("/api/v1/mail/contacts/briefing", {
    params: {
      query: {
        account_id: input.accountId,
        email: input.email,
        refresh: input.refresh || undefined,
      },
    },
  });
}

export type ExpertSuggestion = components["schemas"]["ExpertSuggestionData"];

export function findExpert(input: { accountId: string; query: string; limit?: number }) {
  return mxr().get("/api/v1/mail/contacts/expert", {
    params: {
      query: {
        account_id: input.accountId,
        query: input.query,
        limit: input.limit || undefined,
      },
    },
  });
}

export function archiveMessages(messageIds: string[]): Promise<MutationResponse> {
  return mxr().post("/api/v1/mail/mutations/archive", {
    body: { message_ids: messageIds },
  });
}

export function trashMessages(messageIds: string[]): Promise<MutationResponse> {
  return mxr().post("/api/v1/mail/mutations/trash", {
    body: { message_ids: messageIds },
  });
}

export function spamMessages(messageIds: string[]): Promise<MutationResponse> {
  return mxr().post("/api/v1/mail/mutations/spam", {
    body: { message_ids: messageIds },
  });
}

export function starMessages(messageIds: string[], starred: boolean): Promise<MutationResponse> {
  return mxr().post("/api/v1/mail/mutations/star", {
    body: { message_ids: messageIds, starred },
  });
}

export function markReadMessages(messageIds: string[], read: boolean): Promise<MutationResponse> {
  return mxr().post("/api/v1/mail/mutations/read", {
    body: { message_ids: messageIds, read },
  });
}

export function modifyLabels(
  messageIds: string[],
  add: string[],
  remove: string[],
): Promise<MutationResponse> {
  return mxr().post("/api/v1/mail/mutations/labels", {
    body: { message_ids: messageIds, add, remove },
  });
}

export function createLabel(input: { name: string; accountId?: string }): Promise<unknown> {
  return mxr().post("/api/v1/mail/labels/create", {
    body: {
      name: input.name,
      ...(input.accountId ? { account_id: input.accountId } : {}),
    },
  });
}

export function renameLabel(input: {
  oldName: string;
  newName: string;
  accountId?: string;
}): Promise<unknown> {
  return mxr().post("/api/v1/mail/labels/rename", {
    body: {
      old: input.oldName,
      new: input.newName,
      ...(input.accountId ? { account_id: input.accountId } : {}),
    },
  });
}

export function deleteLabel(input: { name: string; accountId?: string }): Promise<unknown> {
  return mxr().post("/api/v1/mail/labels/delete", {
    body: {
      name: input.name,
      ...(input.accountId ? { account_id: input.accountId } : {}),
    },
  });
}

export interface PersonalCategoryView {
  id: string;
  name: string;
  unread_count: number;
  total_count: number;
}
export interface CategoryMembershipPreview {
  effects?: {
    message_id: string;
    category_id: string;
    before: boolean;
    after: boolean;
    reason: string;
  }[];
  category_ids: string[];
  message_count: number;
  added: number;
  removed: number;
  preview_token: string;
}
export type CategoryDeletePreview = components["schemas"]["CategoryDeletePreview"];
export interface CategoryNamePreview {
  normalized_name: string;
  available: boolean;
}

export async function fetchCategories(accountId?: string): Promise<PersonalCategoryView[]> {
  const result = await mxr().get("/api/v1/mail/categories", {
    params: { query: { account_id: accountId || undefined } },
  });
  return result.categories;
}

export async function fetchCategoryMemberships(input: {
  accountId?: string;
  messageIds: string[];
  categoryIds: string[];
}): Promise<{ category_id: string; selected_messages: number; assigned_messages: number }[]> {
  const body = {
    message_ids: input.messageIds,
    category_ids: input.categoryIds,
    ...(input.accountId ? { account_id: input.accountId } : {}),
  };
  const result = await mxr().post("/api/v1/mail/categories/memberships", {
    body,
  });
  return result.states;
}

export async function previewCategoryName(
  name: string,
  categoryId?: string,
): Promise<CategoryNamePreview> {
  const body = { name, ...(categoryId ? { category_id: categoryId } : {}) };
  return mxr().post("/api/v1/mail/categories/name/preview", { body });
}

export async function createCategory(
  name: string,
): Promise<{ categories: PersonalCategoryView[] }> {
  const preview = await previewCategoryName(name);
  if (!preview.available) throw new Error("A category with that name already exists");
  return mxr().post("/api/v1/mail/categories", { body: { name } });
}

export async function renameCategory(
  categoryId: string,
  name: string,
): Promise<{ categories: PersonalCategoryView[] }> {
  const preview = await previewCategoryName(name, categoryId);
  if (!preview.available) throw new Error("A category with that name already exists");
  return mxr().post("/api/v1/mail/categories/rename", {
    body: { category_id: categoryId, name },
  });
}

export function previewCategoryMembership(input: {
  accountId?: string;
  messageIds: string[];
  addCategoryIds: string[];
  removeCategoryIds: string[];
}): Promise<CategoryMembershipPreview> {
  const body = {
    message_ids: input.messageIds,
    add_category_ids: input.addCategoryIds,
    remove_category_ids: input.removeCategoryIds,
    ...(input.accountId ? { account_id: input.accountId } : {}),
  };
  return mxr().post("/api/v1/mail/categories/assignment/preview", { body });
}

export function applyCategoryMembership(
  previewToken: string,
): Promise<{ mutation_id: string; added: number; removed: number }> {
  return mxr().post("/api/v1/mail/categories/assignment/apply", {
    body: { preview_token: previewToken },
  });
}

export async function previewDeleteCategory(categoryId: string): Promise<CategoryDeletePreview> {
  const preview = await mxr().post("/api/v1/mail/categories/delete", {
    body: { category_id: categoryId },
  });
  if (!("preview_token" in preview)) throw new Error("mxr did not return a deletion preview");
  return preview;
}

export function deleteCategory(
  previewToken: string,
): Promise<{ category_id: string; name: string }> {
  return mxr().post("/api/v1/mail/categories/delete", {
    body: { preview_token: previewToken },
  });
}

export function undoCategoryMembership(
  mutationId: string,
  expiresAt?: number,
): Promise<{ restored: number; skipped: number }> {
  return mxr().post("/api/v1/mail/categories/undo", {
    sendBefore: expiresAt,
    body: { mutation_id: mutationId },
  });
}

export function moveMessagesToLabel(
  messageIds: string[],
  targetLabel: string,
): Promise<MutationResponse> {
  return mxr().post("/api/v1/mail/mutations/move", {
    body: { message_ids: messageIds, target_label: targetLabel },
  });
}

export function routeMessages(input: {
  messageIds: string[];
  toLabel: string;
  fromQueueLabel: string;
  archive?: boolean;
  dryRun?: boolean;
}): Promise<MutationResponse> {
  return mxr().post("/api/v1/mail/mutations/route", {
    body: {
      message_ids: input.messageIds,
      to_label: input.toLabel,
      from_queue_label: input.fromQueueLabel,
      archive: input.archive ?? false,
      dry_run: input.dryRun ?? false,
    },
  });
}

export function readAndArchiveMessages(messageIds: string[]): Promise<MutationResponse> {
  return mxr().post("/api/v1/mail/mutations/read-and-archive", {
    body: { message_ids: messageIds },
  });
}

export interface UnsubscribeResponse {
  ok: boolean;
  open_url?: string | null;
}

export function unsubscribeFromSender(input: { messageId: string }): Promise<UnsubscribeResponse> {
  return mxr().post("/api/v1/mail/actions/unsubscribe", {
    body: { message_id: input.messageId },
  });
}

export type UnsubscribePurgeResponse = components["schemas"]["UnsubscribePurgeResponse"];

export function unsubscribeAndClearSender(input: {
  address: string;
  accountId?: string;
  dryRun?: boolean;
  archiveOnNoMethod?: boolean;
  previewToken?: string;
}): Promise<UnsubscribePurgeResponse> {
  return mxr().post("/api/v1/mail/actions/unsubscribe-purge", {
    body: {
      address: input.address,
      account_id: input.accountId,
      dry_run: input.dryRun ?? false,
      archive_on_no_method: input.archiveOnNoMethod ?? false,
      preview_token: input.previewToken,
    },
  });
}

export function commitUnsubscribePreview(input: {
  address: string;
  accountId?: string;
  previewToken: string;
  archive: boolean;
}): Promise<UnsubscribePurgeResponse> {
  return mxr().post("/api/v1/mail/actions/unsubscribe-preview/commit", {
    body: {
      address: input.address,
      account_id: input.accountId,
      preview_token: input.previewToken,
      archive: input.archive,
    },
  });
}

export function undoMutation(mutationId: string, expiresAt: number, timeoutMs?: number) {
  return requestUndoMutation(mutationId, expiresAt, timeoutMs);
}

export function undoHistoryMutation(mutationId: string) {
  return requestUndoMutation(mutationId);
}

function requestUndoMutation(mutationId: string, expiresAt?: number, timeoutMs?: number) {
  return mxr().post("/api/v1/mail/mutations/undo", {
    sendBefore: expiresAt,
    timeoutMs,
    body: { mutation_id: mutationId },
  });
}

function presetInReaderClock(preset: SnoozePreset): SnoozePreset {
  const { description, wakeAt } = preset;
  const clock = description?.match(/\d{2}:\d{2}$/)?.[0];
  if (!description || !clock || !wakeAt) return preset;
  return { ...preset, description: inReaderClock(description, [{ text: clock, at: wakeAt }]) };
}

export async function fetchSnoozePresets(timeZone: string): Promise<{ presets: SnoozePreset[] }> {
  const answer: { presets: SnoozePreset[] } = await mxr().get(
    "/api/v1/mail/actions/snooze/presets",
    { params: { query: { time_zone: timeZone } } },
  );
  return { presets: answer.presets.map(presetInReaderClock) };
}

export function snoozeMessage(
  input: { messageId: string; until: string },
  expiresAt?: number,
): Promise<unknown> {
  return mxr().post("/api/v1/mail/actions/snooze", {
    sendBefore: expiresAt,
    body: { message_id: input.messageId, until: input.until },
  });
}

const WAKE_ANSWER_MS = 60_000;

export function unsnoozeMessage(messageId: string, expiresAt?: number): Promise<unknown> {
  return mxr().post("/api/v1/mail/snoozed/{message_id}/wake", {
    params: { path: { message_id: messageId } },
    sendBefore: expiresAt,
    timeoutMs: WAKE_ANSWER_MS,
  });
}

export interface SnoozedEntry {
  message_id: string;
  thread_id?: string;
  wake_at: string;
  sender?: string;
  subject?: string;
  snippet?: string;
  unread?: boolean;
  has_attachments?: boolean;
}

export function fetchSnoozed(): Promise<{ snoozed: SnoozedEntry[] }> {
  return mxr().get("/api/v1/mail/snoozed");
}

export function explainCategory(messageId: string, categoryId: string) {
  return mxr().get("/api/v1/mail/categories/why", {
    params: { query: { message_id: messageId, category_id: categoryId } },
  });
}

export function threadPageQuery(threadId: string, focusMessageId?: string) {
  return {
    queryKey: ["thread", threadId, "page", focusMessageId ?? ""],
    queryFn: () => fetchThread(threadId, focusMessageId ? { focus: focusMessageId } : {}),
  };
}
