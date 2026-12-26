import { useEffect } from "react";
import { toast } from "sonner";

import { useComposeUi } from "@/features/compose/composeUiStore";
import { useMailDialogs } from "@/features/mail-actions/mailDialogStore";
import { getRegistry, snapshotActionContext } from "@/lib/actions";
import { isBoundKey } from "@/lib/actions/definition";
import { chordsOf } from "@/lib/actions/registry";
import { bootActionCatalog, isKeyCatalogLoaded } from "@/lib/actions/servedKeymap";
import { isMacPlatform } from "@/lib/keys/chord";
import { getController } from "@/lib/keys/controllers";
import { installKeyDispatcher } from "@/lib/keys/dispatcher";
import type { Arrival } from "@/lib/keys/heldReply";
import { useKeyScope } from "@/state/keyScopeStore";
import { useKeymapStore } from "@/state/keymapStore";
import { useModals } from "@/state/modalStore";
import { useOpenThread } from "@/state/openThreadStore";

export function shortcutsSuspended(): boolean {
  const modals = useModals.getState();
  if (modals.commandPaletteOpen || modals.searchPaletteOpen || modals.helpOpen) return true;
  if (useMailDialogs.getState().dialog) return true;
  const compose = useComposeUi.getState();
  if (compose.intent && compose.surface !== "inline") return true;
  return window.location.pathname.startsWith("/compose");
}

const OPENS_A_LETTER = ["mail.reply", "mail.reply-all", "mail.forward"];

function emailIsOpening(): boolean {
  const { threadId, leaving } = useOpenThread.getState();
  return threadId !== null && (leaving === threadId || !getController("reader"));
}

const emailToOpen = () => {
  const { threadId, opening } = useOpenThread.getState();
  return opening ?? threadId;
};

function arrivalOf(email: string | null): Arrival {
  const { threadId, leaving } = useOpenThread.getState();
  if (threadId === null || threadId === leaving) return "coming";
  if (threadId !== email) return "another";
  return emailIsOpening() ? "coming" : "here";
}

function startsALetter(token: string): boolean {
  return OPENS_A_LETTER.some((id) => {
    const action = getRegistry().get(id);
    return action !== undefined && chordsOf(action, isMacPlatform()).includes(token);
  });
}

export function useKeyDispatcher(): void {
  useEffect(
    () =>
      installKeyDispatcher(window, {
        registry: getRegistry(),
        context: snapshotActionContext,
        onPendingChange: (prefix) => useKeyScope.getState().setPendingPrefix(prefix),
        onDeadEnd: (sequence) => useKeyScope.getState().showDeadEnd(sequence),
        onMoved: (action, key) =>
          useKeyScope
            .getState()
            .showMoved((action.shortLabel ?? action.label).replace(/…$/, ""), key),
        isSuspended: shortcutsSuspended,
        singleKeysOff: () => !useKeymapStore.getState().singleKeys,
        early: {
          ready: isKeyCatalogLoaded,
          load: bootActionCatalog,
          isBound: (token) => isBoundKey(token, isMacPlatform()),
        },
        opening: {
          startsALetter,
          holds: (token) => emailIsOpening() && startsALetter(token),
          email: emailToOpen,
          arrival: arrivalOf,
          onGiveUp: (key) =>
            toast.info("The email isn't open yet", {
              description: `Press ${key} again when you see it.`,
            }),
          onAnother: (key) =>
            toast.info("A different email opened, so no letter started", {
              description: `Press ${key} to write about this one.`,
            }),
          onStopped: (key) =>
            toast.info("No letter started", {
              description: `Press ${key} again when you see the email.`,
            }),
          onNoEmail: (key) =>
            toast.info("No email to answer here", {
              id: "no-letter",
              description: `Open one from Inbox or Search, then press ${key}.`,
            }),
        },
      }),
    [],
  );
}
