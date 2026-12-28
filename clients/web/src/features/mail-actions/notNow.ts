import { deferThreadsAt, isWaitingOn } from "@/features/desk/deskLater";
import { setReplyLater } from "@/features/reply-queue/api";

import { rowMessageIds } from "./pendingMailOps";
import { announceChangeFailure } from "./changeFailure";
import { performMailAction } from "./mailMutations";
import { invalidateMailQueries } from "./mailQueryInvalidation";
import { claimUndo, offerUndo, sayUndone } from "./mailUndo";
import type { MailTarget } from "./target";
import { VERB_FEEDBACK } from "./verbFeedback";

export interface NotNowPicker {
  title: string;
  description: string;
  later?: { label: string; hint: string; run: () => Promise<unknown> | void };
  warn?: (until: string) => string | undefined;
  timeVerb: string;
  at: (until: string, label: string) => Promise<unknown> | void;
}

export async function replyLaterNow(messageId: string): Promise<void> {
  const claim = claimUndo({ about: null });
  try {
    await setReplyLater(messageId, true);
  } catch (error) {
    claim.settle(null);
    announceChangeFailure("Couldn't add it to your reply queue", error);
    return;
  }
  claim.settle(
    offerUndo(
      "reply-later",
      VERB_FEEDBACK["reply-later"].pastTense,
      `reply-later-${messageId}`,
      (_expiresAt, toastId) => leaveReplyQueue(messageId, toastId),
      claim.run,
    ),
  );
  await invalidateMailQueries().catch(() => undefined);
}

async function leaveReplyQueue(messageId: string, toastId?: string): Promise<boolean> {
  try {
    await setReplyLater(messageId, false);
    sayUndone(toastId);
    return true;
  } catch (error) {
    announceChangeFailure("Undo failed", error);
    return false;
  } finally {
    await invalidateMailQueries().catch(() => undefined);
  }
}

const REPLY_LATER = {
  label: "Reply later",
  hint: "No time to pick: it joins your Reply later list and stays in the inbox",
} as const;

function snooze(
  messageIds: string[],
  until: string,
  label: string,
  name?: string,
  conversations?: readonly (readonly string[])[],
) {
  return performMailAction("snooze", messageIds, {
    name,
    until,
    conversations,
    payload: { untilLabel: label },
  });
}

function conversationGroups(target: MailTarget): string[][] | undefined {
  if (target.conversations <= 1) return undefined;
  const groups = new Map<string, string[]>();
  for (const row of target.rows) {
    const existing = groups.get(row.thread_id) ?? [];
    for (const id of rowMessageIds(row)) {
      if (!existing.includes(id)) existing.push(id);
    }
    groups.set(row.thread_id, existing);
  }
  return [...groups.values()];
}

export function mailNotNow(
  target: MailTarget,
  subject: string,
  hooks: { onSnoozed?: () => void; onLater?: () => void; onDesk?: boolean } = {},
): NotNowPicker {
  const messageId = target.conversations === 1 ? target.primary?.id : undefined;
  const waiting = target.threadId ? isWaitingOn(target.threadId) : false;
  if (hooks.onDesk && target.threadId && target.conversations === 1) {
    return conversationNotNow({ threadId: target.threadId, messageId, subject, waiting });
  }
  return messageNotNow({
    messageIds: target.messageIds,
    replyLaterId: waiting ? undefined : messageId,
    subject,
    several: target.conversations > 1,
    conversations: conversationGroups(target),
    ...hooks,
  });
}

export function messageNotNow({
  messageIds,
  replyLaterId,
  subject,
  several = false,
  conversations,
  onSnoozed,
  onLater,
}: {
  messageIds: string[];
  replyLaterId?: string;
  subject: string;
  several?: boolean;
  conversations?: readonly (readonly string[])[];
  onSnoozed?: () => void;
  onLater?: () => void;
}): NotNowPicker {
  return {
    title: "Snooze",
    description: several
      ? `${subject} leave the inbox and come back at the time you pick.`
      : `${subject} leaves the inbox and comes back at the time you pick.`,
    later: replyLaterId
      ? {
          ...REPLY_LATER,
          run: () => {
            onLater?.();
            return replyLaterNow(replyLaterId);
          },
        }
      : undefined,
    timeVerb: "Snooze",
    at: (until, label) => {
      onSnoozed?.();
      return snooze(messageIds, until, label, several ? undefined : subject, conversations);
    },
  };
}

export function conversationNotNow({
  threadId,
  messageId,
  subject,
  waiting,
}: {
  threadId: string;
  messageId?: string;
  subject: string;
  waiting: boolean;
}): NotNowPicker {
  return {
    title: waiting ? "Bring back if nobody replies" : "Snooze",
    description: waiting
      ? `${subject} leaves Waiting on and comes back then, unless someone replies.`
      : `${subject} leaves the desk and comes back to You owe and Reply later then.`,
    later:
      !waiting && messageId ? { ...REPLY_LATER, run: () => replyLaterNow(messageId) } : undefined,
    timeVerb: "Snooze",
    at: (until, label) => deferThreadsAt([threadId], until, label),
  };
}

export const READING_LATER = {
  label: "Read later",
  hint: "No time: it stays on your Read later shelf",
} as const;
export const READING_KEEP = {
  label: "Keep it on Read later",
  hint: "No time: it stays on the shelf",
} as const;

export function readingNotNow({
  messageId,
  title,
  later,
}: {
  messageId: string;
  title: string;
  later: { label: string; hint: string; run: () => Promise<unknown> | void };
}): NotNowPicker {
  return {
    title: "Snooze",
    description: `${title}: keep it to read later, or pick a time for the email to come back.`,
    later,
    timeVerb: "Snooze",
    at: (until, label) => snooze([messageId], until, label, title),
  };
}
