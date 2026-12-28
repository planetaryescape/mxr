import { targetName } from "@/features/mail-actions/undoNotice";
import { toast } from "sonner";

import { cancelAutoReminder } from "@/features/compose/api";
import { newMessageIntent, replyIntent, useComposeUi } from "@/features/compose/composeUiStore";
import { sayNoLetter } from "@/features/compose/noLetter";
import {
  cancelInviteResponse,
  respondToInvite,
  type InviteAction,
} from "@/features/invites/inviteResponse";
import { openInviteComment } from "@/features/invites/useInviteResponse";
import { answerPendingSenderAsk, openMovePicker } from "@/features/arrivals/moves";
import { fetchSenderProfile, getThreadBriefing } from "@/features/mailbox/api";
import { isWaitingOn } from "@/features/desk/deskLater";
import { mxr } from "@/api/client";
import { refuseWhileDaemonDown } from "@/lib/daemonAvailability";
import type { ScopeController } from "@/lib/keys/controllers";
import { plural } from "@/lib/format";
import { useModals } from "@/state/modalStore";

import { openMailDialog } from "./mailDialogStore";
import { performMailAction, refuseMailActionWhileDaemonDown } from "./mailMutations";
import type { MailMutationOutcome } from "./mailMutations";
import { rowMessageIds, type MailAction } from "./pendingMailOps";
import { otherPersonEmail, otherPersonFirstName } from "./otherPerson";
import { ensureThread, type MailTarget } from "./target";

export interface MailVerbHooks {
  getTarget: () => MailTarget | null;
  afterLeave?: (action: MailAction) => void;
  afterArchive?: (run: () => Promise<MailMutationOutcome>) => void;
  composeSurface: (target: MailTarget) => "inline" | "overlay";
  intercept?: (action: MailAction, target: MailTarget) => InterceptedVerb;
}

export interface InterceptedVerb {
  rest: MailTarget | null;
  commit?: () => void;
}

const CONFIRM_THRESHOLD = 20;

function needsConfirm(action: MailAction, target: MailTarget): boolean {
  const count = target.messageIds.length;
  if (count > CONFIRM_THRESHOLD) return true;
  return (action === "trash" || action === "spam") && target.conversations > 1;
}

function single(target: MailTarget | null, what: string): MailTarget | null {
  if (!target) return null;
  if (!target.threadId || !target.primary) {
    toast.info(`${what} works on one conversation at a time`);
    return null;
  }
  return target;
}

export function toggleStar(target: MailTarget): void {
  if (target.conversations <= 1 && target.anyStarred) {
    void performMailAction("unstar", target.unstarIds, { name: targetName(target) });
  } else {
    void performMailAction("star", target.messageIds, { name: targetName(target) });
  }
}

function targetConversations(target: MailTarget): string[][] | undefined {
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

export function createMailVerbs(hooks: MailVerbHooks): ScopeController {
  const mutate = (action: MailAction) => () => {
    const requested = hooks.getTarget();
    if (!requested || requested.messageIds.length === 0) return;
    if (refuseMailActionWhileDaemonDown(action)) return;
    const { rest: target, commit } = hooks.intercept?.(action, requested) ?? { rest: requested };
    if (!target || target.messageIds.length === 0) {
      commit?.();
      hooks.afterLeave?.(action);
      return;
    }
    const run = () => {
      commit?.();
      const operation = () =>
        performMailAction(action, target.messageIds, {
          name: targetName(target),
          conversations: targetConversations(target),
        });
      if (action === "archive" && hooks.afterArchive) {
        hooks.afterArchive(operation);
        return;
      }
      void operation();
      if (action !== "star" && action !== "unstar" && action !== "read" && action !== "unread") {
        hooks.afterLeave?.(action);
      }
    };
    if (needsConfirm(action, target)) {
      openMailDialog({ kind: "confirm", target, action, onConfirm: run });
    } else {
      run();
    }
  };

  const moveToMode = (sender: boolean) => {
    const primary = single(hooks.getTarget(), "Move")?.primary;
    if (!primary) return;
    openMovePicker(
      {
        messageId: primary.id,
        label: primary.subject || "(no subject)",
        senderLabel: primary.sender || undefined,
      },
      sender,
    );
  };

  const openReply = (mode: "single" | "all" | "forward") => () => {
    const chosen = hooks.getTarget();
    if (!chosen) {
      sayNoLetter(mode);
      return;
    }
    const target = single(chosen, mode === "forward" ? "Forward" : "Reply");
    if (!target?.primary) return;
    useComposeUi
      .getState()
      .openCompose(
        replyIntent(target.primary.id, mode, target.threadId),
        hooks.composeSurface(target),
      );
  };

  const rsvp = (action: InviteAction, withComment: boolean) => () => {
    const target = single(hooks.getTarget(), "RSVP");
    if (!target?.threadId || refuseWhileDaemonDown("answer the invite")) return;
    void ensureThread(target.threadId).then((thread) => {
      const invite = thread.bodies.findLast((body) => body.metadata?.calendar);
      if (!invite) {
        toast.info("This conversation has no calendar invite");
        return;
      }
      if (withComment) {
        openInviteComment(invite.message_id, action, hooks.composeSurface(target));
      } else {
        respondToInvite(invite.message_id, action);
      }
    });
  };

  return {
    archive: mutate("archive"),
    readArchive: mutate("read-and-archive"),
    trash: mutate("trash"),
    spam: mutate("spam"),
    markRead: mutate("read"),
    markUnread: mutate("unread"),
    toggleStar: () => {
      const target = hooks.getTarget();
      if (target) toggleStar(target);
    },
    label: () => {
      const target = hooks.getTarget();
      if (target && !refuseMailActionWhileDaemonDown("labels"))
        openMailDialog({ kind: "labels", target });
    },
    move: () => {
      const target = hooks.getTarget();
      if (target && !refuseMailActionWhileDaemonDown("move")) {
        openMailDialog({ kind: "move", target, onDone: () => hooks.afterLeave?.("move") });
      }
    },
    snooze: () => {
      const target = hooks.getTarget();
      if (target && !refuseMailActionWhileDaemonDown("snooze")) {
        openMailDialog({ kind: "snooze", target, onDone: () => hooks.afterLeave?.("snooze") });
      }
    },
    unsubscribe: () => {
      const target = single(hooks.getTarget(), "Unsubscribe");
      if (target && !refuseWhileDaemonDown("unsubscribe")) {
        openMailDialog({
          kind: "unsubscribe",
          target,
          onDone: () => hooks.afterLeave?.("archive"),
        });
      }
    },
    replyLater: () => {
      const target = single(hooks.getTarget(), "Reply later");
      if (!target?.primary || !target.threadId || refuseWhileDaemonDown("set reply later")) {
        return;
      }
      openMailDialog({
        kind: "reply-later",
        target,
        waiting: isWaitingOn(target.threadId),
      });
    },
    makeTodo: () => {
      const target = single(hooks.getTarget(), "Make a to-do");
      const primary = target?.primary;
      if (!primary || refuseWhileDaemonDown("add a to-do")) return;
      void otherPersonFirstName(target).then((name) =>
        openMailDialog({
          kind: "todo-make",
          messageId: primary.id,
          suggestion: name ? `Reply to ${name}` : "",
          subject: primary.subject || undefined,
        }),
      );
    },
    passToMode: () => {
      const target = single(hooks.getTarget(), "Pass to a mode");
      const primary = target?.primary;
      if (!primary || refuseWhileDaemonDown("file it")) return;
      openMailDialog({
        kind: "pass-to-mode",
        messageId: primary.id,
        subject: primary.subject || undefined,
      });
    },
    moveToMode: () => moveToMode(false),
    moveSenderToMode: () => {
      if (!answerPendingSenderAsk()) moveToMode(true);
    },
    reply: openReply("single"),
    replyAll: openReply("all"),
    forward: openReply("forward"),
    composeToSender: () => {
      const target = single(hooks.getTarget(), "Write to sender");
      if (!target) return;
      void otherPersonEmail(target).then((email) => {
        if (!email) return;
        useComposeUi
          .getState()
          .openCompose(
            { ...newMessageIntent(), key: `compose:new:${email}`, prefillTo: email },
            "overlay",
          );
      });
    },
    exportThread: () => {
      const target = single(hooks.getTarget(), "Export");
      if (!target?.threadId) return;
      mxr()
        .get("/api/v1/mail/threads/{thread_id}/export", {
          params: { path: { thread_id: target.threadId } },
        })
        .then(({ content }) => {
          downloadText(`${slug(target.primary?.subject ?? "thread")}.md`, content, "text/markdown");
          toast.success("Exported thread as Markdown");
        })
        .catch((error: Error) => toast.error("Export failed", { description: error.message }));
    },
    briefing: () => {
      const target = single(hooks.getTarget(), "Briefing");
      if (!target?.threadId) return;
      const toastId = toast.loading("Writing a summary…");
      getThreadBriefing({ threadId: target.threadId, refresh: false })
        .then((result) => {
          toast.dismiss(toastId);
          useModals.getState().openRightRail("thread-briefing", result.briefing);
        })
        .catch((error: Error) =>
          toast.error("Couldn't write a summary", { id: toastId, description: error.message }),
        );
    },
    senderProfile: () => {
      const target = single(hooks.getTarget(), "Sender profile");
      const accountId = target?.accountId;
      if (!target || !accountId) return;
      otherPersonEmail(target)
        .then(async (email) => {
          if (!email) return;
          const result = await fetchSenderProfile({ accountId, email });
          useModals.getState().openRightRail("sender-profile", result);
        })
        .catch((error: Error) =>
          toast.error("Couldn't load this sender", { description: error.message }),
        );
    },
    whois: () => {
      const target = single(hooks.getTarget(), "Whois");
      if (!target) return;
      void otherPersonEmail(target).then((email) => {
        if (!email) return;
        useModals.getState().openRightRail("whois", { entity: email, accountId: target.accountId });
      });
    },
    links: () => {
      const target = single(hooks.getTarget(), "Links");
      if (target) openMailDialog({ kind: "links", target });
    },
    attachments: () => {
      const target = single(hooks.getTarget(), "Attachments");
      if (!target?.threadId) return;
      void ensureThread(target.threadId).then((thread) => {
        const attachments = thread.bodies.flatMap((body) => body.attachments ?? []);
        if (attachments.length === 0) {
          toast.info("No attachments in this conversation");
          return;
        }
        useModals.getState().openRightRail("attachments", attachments);
      });
    },
    cancelReminder: () => {
      const target = single(hooks.getTarget(), "Cancel reminder");
      if (!target?.primary || refuseWhileDaemonDown("cancel the reminder")) return;
      cancelAutoReminder(target.primary.id)
        .then(() => toast.success("Reminder cancelled"))
        .catch((error: Error) =>
          toast.error("Couldn't cancel the reminder", { description: error.message }),
        );
    },
    inviteAccept: rsvp("accept", false),
    inviteTentative: rsvp("tentative", false),
    inviteDecline: rsvp("decline", false),
    inviteAcceptComment: rsvp("accept", true),
    inviteTentativeComment: rsvp("tentative", true),
    inviteDeclineComment: rsvp("decline", true),
    inviteCancel: () => {
      const target = hooks.getTarget();
      const cancelled = target?.messageIds.some((id) => cancelInviteResponse(id));
      if (!cancelled) toast.info("No RSVP waiting to send");
    },
  };
}

export function describeTarget(target: MailTarget): string {
  if (target.conversations === 1) return target.primary?.subject || "(no subject)";
  return plural(target.conversations, "conversation");
}

function downloadText(filename: string, content: string, type: string) {
  const url = URL.createObjectURL(new Blob([content], { type }));
  const anchor = document.createElement("a");
  anchor.href = url;
  anchor.download = filename;
  anchor.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

function slug(value: string): string {
  return (
    value
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/^-|-$/g, "")
      .slice(0, 60) || "thread"
  );
}
