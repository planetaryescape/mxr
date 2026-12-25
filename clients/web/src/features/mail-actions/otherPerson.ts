import { fetchThreadContext, threadContextQuery } from "@/features/thread/context/api";
import { parseAddress } from "@/lib/format";
import { getActiveQueryClient } from "@/lib/queryClient";

import type { MailTarget } from "./target";

export async function otherPersonEmail(target: MailTarget): Promise<string | null> {
  const lastSender = parseAddress(target.primary?.sender_detail ?? target.primary?.sender).email;
  if (!target.threadId) return lastSender;
  try {
    const client = getActiveQueryClient();
    const context = client
      ? await client.fetchQuery(threadContextQuery(target.threadId))
      : await fetchThreadContext(target.threadId);
    return context.counterparty?.email ?? lastSender;
  } catch {
    return lastSender;
  }
}
