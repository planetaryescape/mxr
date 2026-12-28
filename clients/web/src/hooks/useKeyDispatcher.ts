import { useEffect } from "react";
import { toast } from "sonner";

import { useComposeUi } from "@/features/compose/composeUiStore";
import { LETTER_ACTIONS, sayNoLetter } from "@/features/compose/noLetter";
import { useMailDialogs } from "@/features/mail-actions/mailDialogStore";
import { getRegistry, snapshotActionContext } from "@/lib/actions";
import { isBoundKey } from "@/lib/actions/definition";
import { chordsOf } from "@/lib/actions/registry";
import type { Action } from "@/lib/actions/types";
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

const LETTER_COMMANDS: ReadonlySet<string> = new Set(["reply", "replyAll", "forward"]);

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

function letterFrom(token: string): keyof typeof LETTER_ACTIONS | undefined {
  const modes = ["single", "all", "forward"] as const;
  return modes.find((mode) => {
    const action = getRegistry().get(LETTER_ACTIONS[mode]);
    return action !== undefined && chordsOf(action, isMacPlatform()).includes(token);
  });
}

const startsALetter = (token: string) => letterFrom(token) !== undefined;

function startedNone({ command }: Action): boolean {
  if (command === undefined || !LETTER_COMMANDS.has(command)) return false;
  const { intent, expected } = useComposeUi.getState();
  return !intent && !expected && !emailIsOpening() && !shortcutsSuspended();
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
        allowWhileSuspended: (action) => {
          if (action.id !== "shell.command-palette") return false;
          const modals = useModals.getState();
          if (modals.commandPaletteOpen || modals.searchPaletteOpen || modals.helpOpen)
            return false;
          if (useMailDialogs.getState().dialog) return false;
          return true;
        },
        singleKeysOff: () => !useKeymapStore.getState().singleKeys,
        early: {
          ready: isKeyCatalogLoaded,
          load: bootActionCatalog,
          isBound: (token) => isBoundKey(token, isMacPlatform()),
          onLostWords: (words) =>
            toast.warning("These words are not in the letter", {
              description: words,
              duration: Infinity,
            }),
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
          onNoEmail: (key) => sayNoLetter(letterFrom(key) ?? "single"),
          startedNone,
          onLetterLost: (heard) =>
            useComposeUi.subscribe((now, before) => {
              if (now.lostLetter && now.lostLetter !== before.lostLetter) heard(now.lostLetter);
            }),
        },
      }),
    [],
  );
}
