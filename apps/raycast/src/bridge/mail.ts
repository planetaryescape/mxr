import { setTimeout as delay } from "node:timers/promises";
import { BridgeError, request } from "./client";
import type { Reply, Schemas } from "./types";

export type Account = Schemas["AccountSummaryData"];
export type OneTimeCode = Schemas["OneTimeCodeData"];

export interface Address {
  name?: string | null;
  email: string;
}

export interface MailRow {
  id: string;
  account_id?: string;
  thread_id: string;
  sender: string;
  sender_detail?: string | null;
  subject: string;
  snippet: string;
  date: string;
  unread: boolean;
  starred: boolean;
  has_attachments: boolean;
  message_count?: number | null;
}

export interface MailPage {
  rows: MailRow[];
  total?: number;
  nextOffset?: number;
}

interface Groups {
  groups: { rows: MailRow[] }[];
  has_more?: boolean;
  next_offset?: number | null;
}

export interface MessageBody {
  message_id: string;
  text_plain?: string | null;
  text_html?: string | null;
  attachments?: { id: string; filename: string; size_bytes: number; content_id?: string | null }[];
}

export interface ThreadLabel {
  id: string;
  name: string;
  kind: "system" | "folder" | "user";
  color?: string | null;
}

export interface Thread {
  thread: { id: string; account_id: string; subject: string; message_count: number };
  messages: (MailRow & { to?: Address[]; cc?: Address[]; labels?: ThreadLabel[] })[];
  bodies: MessageBody[];
}

export const PAGE_SIZE = 50;

export async function getAccounts(): Promise<Account[]> {
  const { accounts } = await request<Reply<"Accounts">>("/api/v1/platform/accounts");
  return accounts.filter((account) => account.enabled);
}

function page(result: Groups, total?: number): MailPage {
  return {
    rows: result.groups.flatMap((group) => group.rows),
    total,
    nextOffset: result.has_more ? (result.next_offset ?? undefined) : undefined,
  };
}

export async function getInbox(account: string | undefined, offset: number): Promise<MailPage> {
  const query = new URLSearchParams({
    lens_kind: "inbox",
    view: "threads",
    limit: String(PAGE_SIZE),
    offset: String(offset),
  });
  if (account) query.set("account", account);
  const { mailbox } = await request<{ mailbox: Groups & { counts?: { total?: number } } }>(
    `/api/v1/mail/mailbox?${query}`,
  );
  return page(mailbox, mailbox.counts?.total);
}

export async function searchMail(
  q: string,
  account: string | undefined,
  offset: number,
): Promise<MailPage> {
  const query = new URLSearchParams({
    q,
    mode: "lexical",
    sort: "newest",
    scope: "threads",
    limit: String(PAGE_SIZE),
    offset: String(offset),
  });
  if (account) query.set("account", account);
  const result = await request<Groups & { total: number }>(`/api/v1/mail/search?${query}`);
  return page(result, result.total);
}

export function getThread(threadId: string): Promise<Thread> {
  return request<Thread>(`/api/v1/mail/threads/${encodeURIComponent(threadId)}`);
}

export async function setRead(messageIds: string[], read: boolean): Promise<void> {
  await request("/api/v1/mail/mutations/read", { body: { message_ids: messageIds, read } });
}

export async function getCodes(
  account?: string,
  limit = 5,
  signal?: AbortSignal,
): Promise<OneTimeCode[]> {
  const query = new URLSearchParams({ limit: String(limit) });
  if (account) query.set("account", account);
  return (await request<Reply<"OneTimeCodes">>(`/api/v1/mail/codes?${query}`, { signal })).codes;
}

export async function getFreshCodes(): Promise<OneTimeCode[]> {
  const startedAt = Date.now();
  const signal = AbortSignal.timeout(30_000);
  try {
    const { results } = await request<{ results: Schemas["SyncAccountResult"][] }>(
      "/api/v1/mail/sync/all",
      { method: "POST", signal },
    );
    if (results.length === 0) throw new Error("No enabled mail accounts are available to sync.");

    const failures = results
      .filter((account) => account.result === "failed")
      .map((account) => `${account.account_name}: ${account.error ?? "sync could not start"}`);
    let pending = results.filter((account) => account.result !== "failed");
    if (pending.length === 0) throw new Error(failures.join(", "));
    const refreshed = new Set<string>();

    while (true) {
      const statuses = await Promise.all(
        pending.map(async (account) => {
          const { sync } = await request<Reply<"SyncStatus">>(
            `/api/v1/mail/sync/status?account_id=${encodeURIComponent(account.account_id)}`,
            { signal },
          );
          return { account, sync };
        }),
      );
      const refreshedBefore = refreshed.size;
      pending = [];
      for (const { account, sync } of statuses) {
        if (sync.sync_in_progress) pending.push(account);
        else if (sync.last_error) failures.push(`${account.account_name}: ${sync.last_error}`);
        else refreshed.add(account.account_id);
      }

      if (pending.length === 0 && failures.length === 0) {
        return await getCodes(undefined, 1, signal);
      }
      if (refreshed.size > refreshedBefore) {
        const codes = await getCodes(undefined, 1, signal);
        const [latest] = codes;
        if (latest?.current && refreshed.has(latest.account_id)) {
          const receivedAt = Date.parse(latest.received_at);
          if (receivedAt >= startedAt - 30_000 && receivedAt <= Date.now()) return codes;
        }
      }
      if (pending.length === 0) throw new Error(failures.join(", "));
      await delay(250, undefined, { signal });
    }
  } catch (error) {
    if (signal.aborted) {
      throw new BridgeError("Mail did not finish refreshing in time. Try Copy Latest Code again.");
    }
    throw new BridgeError(
      `Could not refresh mail: ${error instanceof Error ? error.message : String(error)}`,
      error instanceof BridgeError ? error.status : undefined,
    );
  }
}

export function codeSender(code: OneTimeCode): string {
  return code.sender_host && code.sender_host.toLowerCase() !== code.sender_name.toLowerCase()
    ? `${code.sender_name} (${code.sender_host})`
    : code.sender_name;
}
