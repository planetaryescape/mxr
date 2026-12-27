import { fetchThreadContext, threadContextQuery } from "@/features/thread/context/api";
import { parseAddress } from "@/lib/format";
import { getActiveQueryClient } from "@/lib/queryClient";

import type { MailTarget } from "./target";

const lastSender = (target: MailTarget) =>
  parseAddress(target.primary?.sender_detail ?? target.primary?.sender);

async function counterparty(threadId: string) {
  const client = getActiveQueryClient();
  const context = client
    ? await client.fetchQuery(threadContextQuery(threadId))
    : await fetchThreadContext(threadId);
  return context.counterparty ?? null;
}

export async function otherPersonEmail(target: MailTarget): Promise<string | null> {
  const fallback = lastSender(target).email;
  if (!target.threadId) return fallback;
  try {
    return (await counterparty(target.threadId))?.email ?? fallback;
  } catch {
    return fallback;
  }
}

export async function otherPersonFirstName(target: MailTarget): Promise<string> {
  try {
    if (target.threadId) {
      const person = await counterparty(target.threadId);
      return firstWord(person?.display_name, person?.email);
    }
  } catch {
    return lastSenderFirstName(target);
  }
  return lastSenderFirstName(target);
}

function lastSenderFirstName(target: MailTarget): string {
  const { name, email } = lastSender(target);
  return firstWord(name, email);
}

function firstWord(name: string | null | undefined, email: string | null | undefined): string {
  return (name?.trim() || email || "").split(/[\s@]/)[0] ?? "";
}
