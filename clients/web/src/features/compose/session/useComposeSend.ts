import { assertWorkspaceBinding, type WorkspaceBinding } from "@/lib/workspaceOwner";
import { prepareReviewedSend, retainSendReference } from "@/features/drafts/sendOutcomes";

import { useMutation, type QueryClient } from "@tanstack/react-query";
import type { useNavigate } from "@tanstack/react-router";
import {
  useEffect,
  useRef,
  useState,
  type Dispatch,
  type MutableRefObject,
  type SetStateAction,
} from "react";
import { toast } from "sonner";

import { UNDO_TOAST_DURATION_MS } from "@/components/ui/sonner";
import { hearOtherWindows, tellOtherWindows } from "@/state/sendNews";
import {
  markLeaving,
  notLeaving,
  useWaitingSends,
  wasStoppedHere,
  type Leaving,
} from "@/state/waitingSendsStore";
import { VERB_FEEDBACK } from "@/features/mail-actions/verbFeedback";
import { archiveMessages } from "@/features/mailbox/api";
import { detectComposePromises } from "@/features/promises/api";
import { offerPromises } from "@/features/promises/promiseOffers";
import { refuseWhileDaemonDown } from "@/lib/daemonAvailability";
import { requestCoordinator } from "@/lib/requestCoordinator";
import { beginOwnChange } from "@/state/ownChangeStore";
import { useUiPrefs } from "@/state/uiPrefsStore";
import { useUndo } from "@/state/undoStore";
import {
  cancelAutoReminder,
  cancelScheduledSend,
  checkComposeSafety,
  scheduleComposeSession,
  sendComposeSession,
  setAutoReminder,
  type ComposeSession,
  type DraftSafetyReport,
} from "../api";
import { showSendCountdown, type SendCountdown } from "../SendCountdown";
import { useComposeUi } from "../composeUiStore";
import { takeWordsForReturn, typeWhenOpen } from "../typedWhileOpening";
import { acceptedDraftRevision } from "./acceptedDraftRevision";
import { forgetActiveDraft } from "./activeDrafts";
import {
  asSentence,
  composeQueueKey,
  draftFingerprint,
  errorMessage,
  localComposeIssues,
  allRecipients,
  type ComposeDraftState,
  type ComposeIntent,
} from "./composeDraft";
import { savedDraftIsGone, SentElsewhereError } from "./goneDraft";
import {
  changedElsewhere,
  holdInDaemon,
  wasStopped,
  type HeldSend,
  type Released,
} from "./heldSend";
import {
  CHANGED_IN_ANOTHER_TAB,
  forgetPendingSend,
  isSearchOrPaletteOpen,
  isStopped,
  isTypingInSearch,
  rememberPendingSend,
  rememberStop,
  sayWhileStopping,
  showLostWords,
  STOPPED_ELSEWHERE,
  tellNotStopped,
  type PendingSend,
} from "./resumeSend";
import { forgetNotSent, notSentToast, setNotSentPending, showNotSentError } from "./notSent";
import { emitSendEvent } from "./sendEvents";
import { forgetAllUnsavedDraftCopies } from "./unsavedDraftText";

export interface ComposeSessionOptions {
  onLeaving?: (draftId: string, how: Leaving) => void;
  onSent?: () => void;
  onQueued?: () => void;
  onCancelled?: () => void;
  onDiscarded?: () => void;
  onClose?: () => void;
}

interface ComposeSendInput {
  intent: ComposeIntent;
  options: ComposeSessionOptions;
  navigate: ReturnType<typeof useNavigate>;
  queryClient: QueryClient;
  draftRef: MutableRefObject<ComposeDraftState | null>;
  setDraft: Dispatch<SetStateAction<ComposeDraftState | null>>;
  saveCurrentDraft: () => Promise<ComposeSession | undefined>;
  carryOnIfGone?: (error: unknown) => Promise<boolean>;
  isCurrentDraftSaved: (current: ComposeDraftState) => boolean;
  markSessionFinished: () => void;
  markSendAttempted: () => void;
  onValidationBlocked: () => void;
  uploadsRef: MutableRefObject<Promise<void> | null>;
}

const KEPT_WHILE_DOWN = "Your message stays here. Send it when mxr is running again.";

const SAVE_TRIES = 3;

const waitingSends = new Set<() => void>();

function warnBeforeUnload(event: BeforeUnloadEvent) {
  if (waitingSends.size > 0) event.preventDefault();
}

export function useComposeSend({
  intent,
  options,
  navigate,
  queryClient,
  draftRef,
  setDraft,
  saveCurrentDraft,
  carryOnIfGone,
  isCurrentDraftSaved,
  markSessionFinished,
  markSendAttempted,
  onValidationBlocked,
  uploadsRef,
}: ComposeSendInput) {
  const [sendConfirmOpen, setSendConfirmOpen] = useState(false);
  const [sendLaterOpen, setSendLaterOpen] = useState(false);
  const [pendingSends, setPendingSends] = useState(0);
  const [safetyReport, setSafetyReport] = useState<DraftSafetyReport | null>(null);
  const [safetyCheckError, setSafetyCheckError] = useState<string | null>(null);
  const [checkingSafety, setCheckingSafety] = useState(false);
  const archiveAfterSendRef = useRef(false);
  const remindAfterSendRef = useRef<{ at: Date; label: string } | null>(null);
  const [remindDialogOpen, setRemindDialogOpen] = useState(false);
  const sendLockRef = useRef(false);
  const preparingRef = useRef<Promise<void> | null>(null);
  const openRef = useRef(true);
  useEffect(() => {
    openRef.current = true;
    return () => {
      openRef.current = false;
    };
  }, []);
  const notSentRef = useRef<string | null>(null);
  const leavingRef = useRef<string | null>(null);
  const [sendLocked, setSendLocked] = useState(false);
  const pendingCancelsRef = useRef(new Set<() => void>());
  const checkedFingerprintRef = useRef<string | null>(null);

  useEffect(() => {
    if (!checkingSafety && !sendLocked) return;
    const warn = (event: BeforeUnloadEvent) => {
      event.preventDefault();
    };
    window.addEventListener("beforeunload", warn);
    return () => window.removeEventListener("beforeunload", warn);
  }, [checkingSafety, sendLocked]);

  const sendSession = useMutation({
    mutationFn: ({
      draftPath,
      accountId,
      overrideToken,
      expectedRevision,
      operationId,
      onlyIfHeld,
    }: {
      draftPath: string;
      accountId: string;
      overrideToken?: string;
      expectedRevision?: number | null;
      operationId: string;
      onlyIfHeld: boolean;
    }) =>
      sendComposeSession(
        draftPath,
        accountId,
        overrideToken,
        expectedRevision,
        operationId,
        onlyIfHeld,
      ),
  });
  const scheduleSession = useMutation({
    mutationFn: async (at: Date) => {
      const current = draftRef.current;
      if (!current) throw new Error("No draft is open");
      let scheduledId: string | undefined;
      await requestCoordinator.queueComposeLatest(
        composeQueueKey(current.draftPath, current.recoverySourcePath),
        async () => {
          const active = draftRef.current;
          const revision =
            active?.draftPath === current.draftPath && active.draftId === current.draftId
              ? active.revision
              : current.revision;
          try {
            const response = await scheduleComposeSession({
              draftPath: current.draftPath,
              accountId: current.accountId,
              draftId: current.draftId,
              expectedRevision: revision,
              sendAt: at,
            });
            scheduledId = response.draft_id;
          } catch (error) {
            const accepted = acceptedDraftRevision(error);
            const latest = draftRef.current;
            if (
              accepted &&
              accepted.draft_id === current.draftId &&
              latest?.draftPath === current.draftPath &&
              latest.draftId === current.draftId
            ) {
              draftRef.current = { ...latest, revision: accepted.revision };
              setDraft((value) =>
                value?.draftPath === current.draftPath && value.draftId === current.draftId
                  ? { ...value, revision: accepted.revision }
                  : value,
              );
            }
            throw error;
          }
        },
      );
      if (!scheduledId) throw new Error("Scheduling returned no draft identity");
      return scheduledId;
    },
  });

  function requestSend() {
    startSendPipeline(false);
  }

  function requestSendAndArchive() {
    startSendPipeline(true);
  }

  function refuseWhileUploading(step: "sent" | "scheduled"): boolean {
    if (!uploadsRef.current) return false;
    toast.info(`Not ${step} yet`, {
      id: "files-still-uploading",
      description: "Your files are still uploading. Try again when they are attached.",
    });
    return true;
  }

  function stayNotSent() {
    const letter = draftRef.current?.draftId ?? intent.key;
    notSentRef.current = letter;
    return { id: notSentToast(letter), duration: Infinity };
  }

  function takeNotSentAway() {
    if (notSentRef.current) forgetNotSent(notSentRef.current);
    notSentRef.current = null;
    const draftId = draftRef.current?.draftId;
    if (draftId) forgetNotSent(draftId);
  }

  function setNotSentPendingState(locked: boolean) {
    if (notSentRef.current) setNotSentPending(notSentRef.current, locked);
    const draftId = draftRef.current?.draftId;
    if (draftId && draftId !== notSentRef.current) setNotSentPending(draftId, locked);
  }

  function acquireSendLock(): boolean {
    if (sendLockRef.current) return false;
    takeNotSentAway();
    sendLockRef.current = true;
    setSendLocked(true);
    return true;
  }

  function releaseSendLock() {
    if (leavingRef.current) notLeaving(leavingRef.current);
    leavingRef.current = null;
    sendLockRef.current = false;
    setSendLocked(false);
  }

  function prepare(work: () => Promise<void>): Promise<void> {
    const preparing = work().finally(() => {
      if (preparingRef.current === preparing) preparingRef.current = null;
    });
    preparingRef.current = preparing;
    return preparing;
  }

  function requestSendAndRemind(at: Date, label: string) {
    setRemindDialogOpen(false);
    startSendPipeline(false, { at, label });
  }

  function startSendPipeline(
    archiveAfterSend: boolean,
    remind: { at: Date; label: string } | null = null,
  ) {
    const current = draftRef.current;
    if (!current) return;
    if (sendLockRef.current) return;
    if (refuseWhileDaemonDown("send", KEPT_WHILE_DOWN)) return;
    if (refuseWhileUploading("sent")) return;
    markSendAttempted();
    if (hasBlockingIssues(current)) {
      onValidationBlocked();
      return;
    }
    if (!acquireSendLock()) return;
    archiveAfterSendRef.current = archiveAfterSend;
    remindAfterSendRef.current = remind;
    void prepare(runSendPipeline);
  }

  async function savedBefore(step: "send" | "schedule", retry: () => void): Promise<boolean> {
    let failure = "The last save did not finish.";
    const before = draftRef.current;
    const needsSave = Boolean(before && !isCurrentDraftSaved(before));
    const savingToastId = `saving-before-send-${intent.key}`;
    let showedSaving = false;
    const showSaving = () => {
      if (showedSaving) return;
      showedSaving = true;
      toast.info("Saving…", { id: savingToastId, duration: Infinity });
    };
    const savingTimer =
      step === "send" && needsSave
        ? !openRef.current
          ? (showSaving(), undefined)
          : window.setTimeout(showSaving, 300)
        : undefined;
    try {
      await saveUntilSaved();
    } catch (error) {
      if (error instanceof SentElsewhereError) {
        toast.error("Already sent", { description: "Another window sent this message." });
        return false;
      }
      failure = errorMessage(error);
    } finally {
      if (savingTimer !== undefined) window.clearTimeout(savingTimer);
      if (showedSaving) toast.dismiss(savingToastId);
    }
    const current = draftRef.current;
    if (current && isCurrentDraftSaved(current)) return true;
    if (current?.recoverySourcePath) {
      const gone = await savedDraftIsGone(current);
      toast.error("Not sent yet", {
        description: gone
          ? "This draft was deleted in another tab. Keep it as a new draft before sending."
          : "Choose which text to keep first.",
      });
      return false;
    }
    const letter = draftRef.current?.draftId ?? intent.key;
    notSentRef.current = letter;
    showNotSentError(
      letter,
      step === "send"
        ? "Not sent, because it isn't saved"
        : "Not scheduled, because it isn't saved",
      failure,
      retry,
    );
    return false;
  }

  async function saveUntilSaved(triesLeft = SAVE_TRIES): Promise<void> {
    await saveCurrentDraft();
    const current = draftRef.current;
    if (!current || current.recoverySourcePath || isCurrentDraftSaved(current)) return;
    if (triesLeft > 1) await saveUntilSaved(triesLeft - 1);
  }

  function askBeforeSend() {
    if (openRef.current) {
      setSendConfirmOpen(true);
      return;
    }
    releaseSendLock();
    toast.warning("Not sent yet", {
      description: "mxr has a question about this message. Open it in Drafts and send it again.",
      ...stayNotSent(),
    });
  }

  async function runSendPipeline() {
    const retry = () => startSendPipeline(archiveAfterSendRef.current, remindAfterSendRef.current);
    const saved = await savedBefore("send", retry);
    const current = draftRef.current;
    if (!saved || !current) {
      releaseSendLock();
      return;
    }
    setCheckingSafety(true);
    setSafetyCheckError(null);
    checkedFingerprintRef.current = draftFingerprint(current);
    try {
      const { report } = await checkComposeSafety(
        current.draftPath,
        current.accountId,
        current.revision,
      );
      if (report.allowed && report.issues.length === 0) {
        setSafetyReport(null);
        dispatchSend();
        return;
      }
      setSafetyReport(report);
      askBeforeSend();
    } catch (error) {
      setSafetyReport(null);
      if (await carryOnIfGone?.(error)) {
        const next = draftRef.current;
        if (next && next.draftId !== current.draftId && isCurrentDraftSaved(next))
          await runSendPipeline();
        else releaseSendLock();
        return;
      }
      setSafetyCheckError(errorMessage(error));
      askBeforeSend();
    } finally {
      setCheckingSafety(false);
    }
  }

  function requestSendLater() {
    const current = draftRef.current;
    if (!current) return;
    if (sendLockRef.current) return;
    if (refuseWhileDaemonDown("schedule a send", KEPT_WHILE_DOWN)) return;
    if (refuseWhileUploading("scheduled")) return;
    markSendAttempted();
    if (hasBlockingIssues(current)) {
      onValidationBlocked();
      return;
    }
    setSendLaterOpen(true);
  }

  async function scheduleSend(at: Date, label?: string) {
    if (refuseWhileDaemonDown("schedule a send", KEPT_WHILE_DOWN)) return;
    if (refuseWhileUploading("scheduled")) return;
    if (!draftRef.current || hasBlockingIssues(draftRef.current)) return;
    if (!acquireSendLock()) return;
    try {
      await prepare(() => runScheduleSend(at, label));
    } finally {
      releaseSendLock();
    }
  }

  async function runScheduleSend(at: Date, label?: string) {
    if (!(await savedBefore("schedule", () => void scheduleSend(at, label)))) return;
    const current = draftRef.current;
    let scheduledDraftId: string;
    try {
      scheduledDraftId = await scheduleSession.mutateAsync(at);
    } catch (error) {
      toast.error("Schedule failed", { description: errorMessage(error) });
      return;
    }
    setSendLaterOpen(false);
    markSessionFinished();
    forgetActiveDraft(intent.key, current?.binding);
    forgetAllUnsavedDraftCopies(current?.draftId);
    toast.success(label ? `Send scheduled for ${label}` : "Send scheduled", {
      duration: 10_000,
      action: {
        label: "Cancel",
        onClick: () => {
          cancelScheduledSend(scheduledDraftId)
            .then(() => {
              toast.success("Scheduled send cancelled", {
                description: "The message is kept in Drafts.",
              });
              void queryClient.invalidateQueries({ queryKey: ["drafts"] });
            })
            .catch((error: unknown) =>
              toast.error("Couldn't cancel the scheduled send", {
                description: errorMessage(error),
              }),
            );
        },
      },
    });
    void queryClient.invalidateQueries({ queryKey: ["drafts"] });
    if (options.onSent) {
      options.onSent();
    } else {
      await navigate({ to: "/m/$mailbox", params: { mailbox: "sent" } });
    }
  }

  const setSendConfirmOpenFromUi: Dispatch<SetStateAction<boolean>> = (value) => {
    const next = typeof value === "function" ? value(sendConfirmOpen) : value;
    setSendConfirmOpen(next);
    if (!next) {
      setSafetyReport(null);
      setSafetyCheckError(null);
      releaseSendLock();
    }
  };

  async function confirmSend(override: boolean) {
    const blocked = Boolean(safetyReport && !safetyReport.allowed);
    const overrideToken =
      blocked && override
        ? (safetyReport?.issues.find((issue) => issue.override_token)?.override_token ?? undefined)
        : undefined;
    if (blocked && !overrideToken) return;
    if (refuseWhileDaemonDown("send", KEPT_WHILE_DOWN)) return;
    setSendConfirmOpen(false);
    setSafetyReport(null);
    setSafetyCheckError(null);
    const current = draftRef.current;
    if (current && draftFingerprint(current) !== checkedFingerprintRef.current) {
      void prepare(runSendPipeline);
      return;
    }
    dispatchSend(overrideToken);
  }

  function dispatchSend(overrideToken?: string) {
    const current = draftRef.current;
    if (
      !current ||
      refuseWhileDaemonDown("send", KEPT_WHILE_DOWN) ||
      refuseWhileUploading("sent")
    ) {
      releaseSendLock();
      return;
    }
    const accountId = current.accountId;
    const draftPath = current.draftPath;
    const expectedRevision = current.revision;
    if (!current.draftId || expectedRevision == null) {
      releaseSendLock();
      toast.error("Save and review the draft before sending");
      return;
    }
    const sendReference = {
      binding: current.binding,
      operationId: `${current.draftId}:${expectedRevision}`,
      accountId,
      draftId: current.draftId,
    };
    const replyToMessageId =
      intent.kind === "reply" || intent.kind === "reply_all" ? intent.messageId : undefined;
    leavingRef.current = sendReference.draftId;
    markLeaving(sendReference.draftId, "sending", replyToMessageId);
    const windowSeconds = useUiPrefs.getState().undoSendSeconds;
    const archiveSourceId =
      archiveAfterSendRef.current && intent.messageId ? intent.messageId : undefined;
    archiveAfterSendRef.current = false;
    const remind = remindAfterSendRef.current;
    remindAfterSendRef.current = null;
    let askedAt = Date.now();
    const sendEvent = { intentKey: intent.key, sendId: `${intent.key}@${askedAt}` };

    const archiveSource = async () => {
      if (!archiveSourceId) return;
      const change = beginOwnChange({ messageIds: [archiveSourceId] });
      try {
        if (sendReference.binding) assertWorkspaceBinding(sendReference.binding);
        await archiveMessages([archiveSourceId]);
        void queryClient.invalidateQueries({ queryKey: ["mailbox"] });
        void queryClient.invalidateQueries({ queryKey: ["thread"] });
        toast.success("Conversation archived");
      } catch (error) {
        toast.error("Archive after send failed", { description: errorMessage(error) });
      } finally {
        change.end();
      }
    };
    const afterSend = async (response: Awaited<ReturnType<typeof sendComposeSession>>) => {
      if (!sendReference.binding)
        throw new Error("Send owner is missing; retain this outcome for explicit recovery");
      assertWorkspaceBinding(sendReference.binding);
      if (response.state === "waiting") {
        toast.info("Waiting for the mail provider", {
          description: `Your approved message is retained and will retry automatically${response.retry_at ? ` at ${response.retry_at}` : ""}. Check Send outcomes in Drafts; do not resend.`,
        });
        void queryClient.invalidateQueries({ queryKey: ["send-outcome"] });
        return;
      }
      markSessionFinished();
      markLeaving(sendReference.draftId, "sent", replyToMessageId);
      forgetActiveDraft(intent.key, sendReference.binding);
      forgetAllUnsavedDraftCopies(sendReference.draftId);
      useUndo.getState().noteSent(askedAt);
      emitSendEvent({
        kind: "sent",
        ...sendEvent,
        sentMessageId: response.message_id ?? undefined,
      });
      if (!tellBesideOthers?.("sent")) toast.success(VERB_FEEDBACK.send.pastTense);
      if (remind)
        await setReminderAfterSend(response.message_id ?? undefined, remind, sendReference.binding);
      await archiveSource();
      if (options.onSent) {
        options.onSent();
      } else {
        await navigate({ to: "/m/$mailbox", params: { mailbox: "sent" } });
      }
    };
    let tellBesideOthers: SendCountdown["tellBesideOthers"] | undefined;
    let held: HeldSend | null = null;
    let cancelAsked = false;
    const refreshWaiting = () => {
      void queryClient.invalidateQueries({ queryKey: ["drafts"] });
      void queryClient.invalidateQueries({ queryKey: ["scheduled-sends"] });
      tellOtherWindows({});
    };
    const stoppedElsewhere = () => {
      if (cancelAsked) return;
      releaseSendLock();
      emitSendEvent({ kind: "cancelled", ...sendEvent });
      if (!wasStoppedHere(sendReference.draftId))
        toast.warning("Not sent", { description: STOPPED_ELSEWHERE });
    };
    const fire = async (onlyIfHeld: boolean) => {
      let reviewedReference;
      try {
        if (sendReference.binding) assertWorkspaceBinding(sendReference.binding);
        reviewedReference = await prepareReviewedSend(sendReference);
        retainSendReference(reviewedReference);
      } catch (error) {
        await held?.release();
        setPendingSends((count) => Math.max(0, count - 1));
        releaseSendLock();
        emitSendEvent({ kind: "failed", ...sendEvent });
        options.onCancelled?.();
        toast.error("Not sent", { description: errorMessage(error) });
        return;
      }
      await sendSession
        .mutateAsync({
          draftPath,
          accountId,
          overrideToken,
          expectedRevision,
          operationId: reviewedReference.operationId,
          onlyIfHeld,
        })
        .then(
          (response) =>
            afterSend(response).catch((error: unknown) =>
              toast.error("Sent, but something after the send failed", {
                description: errorMessage(error),
              }),
            ),
          async (error: unknown) => {
            if (onlyIfHeld && wasStopped(error)) {
              stoppedElsewhere();
              return;
            }
            await held?.release();
            emitSendEvent({ kind: "failed", ...sendEvent });
            if (changedElsewhere(error)) {
              toast.warning("Not sent", { description: CHANGED_IN_ANOTHER_TAB });
              return;
            }
            toast.error("Check if this was sent", {
              description: `${asSentence(errorMessage(error))} Look in Drafts before you send it again.`,
            });
          },
        )
        .finally(() => {
          setPendingSends((count) => Math.max(0, count - 1));
          releaseSendLock();
          refreshWaiting();
        });
    };

    setPendingSends((count) => count + 1);
    emitSendEvent({ kind: "queued", ...sendEvent });
    void detectComposePromises(draftPath, accountId)
      .then((detection) => offerPromises(sendEvent.sendId, detection))
      .catch(() => undefined);
    if (windowSeconds === 0) {
      void fire(false);
      return;
    }

    held = overrideToken
      ? null
      : holdInDaemon({
          draftId: current.draftId,
          expectedRevision,
          windowSeconds,
          binding: current.binding,
        });
    let cancelled = false;
    const cancelThis = () => {
      if (cancelled) return;
      cancelled = true;
      stopHearing();
      window.clearTimeout(timer);
      waitingSends.delete(cancelThis);
      pendingCancelsRef.current.delete(cancelThis);
      setPendingSends((count) => Math.max(0, count - 1));
      countdown.close();
    };
    const stopped = () => {
      releaseSendLock();
      emitSendEvent({ kind: "cancelled", ...sendEvent });
      refreshWaiting();
    };
    const backToEditor = () => {
      stopped();
      options.onCancelled?.();
    };
    const forgetOnLeave = () => {
      forgetActiveDraft(intent.key, sendReference.binding);
      forgetAllUnsavedDraftCopies(sendReference.draftId);
    };
    const daemonHasIt = () => {
      markSessionFinished();
      forgetOnLeave();
      refreshWaiting();
      releaseSendLock();
      markLeaving(sendReference.draftId, "handed", replyToMessageId);
      emitSendEvent({ kind: "sent", ...sendEvent });
    };
    const settleUndo = (released: Released, kept: string, late: boolean) => {
      const wasLast = useComposeUi.getState().finishReturning(sendReference.draftId);
      forgetPendingSend(sendReference.draftId);
      if (!isStopped(released)) {
        const typed = wasLast ? takeWordsForReturn() : "";
        daemonHasIt();
        tellNotStopped(released);
        showLostWords(kept || typed);
        return;
      }
      if (countdown.tellBesideOthers("stopped")) {
        const typed = wasLast ? takeWordsForReturn() : "";
        stopped();
        showLostWords(kept || typed);
        return;
      }
      const anotherIsOpen = useComposeUi.getState().intent !== null;
      const keepInDrafts = anotherIsOpen || isTypingInSearch() || (late && isSearchOrPaletteOpen());
      if (keepInDrafts) {
        const typed = wasLast ? takeWordsForReturn() : "";
        stopped();
        showLostWords(kept || typed);
        toast.info("Send cancelled", { description: "The message is in Drafts." });
        return;
      }
      backToEditor();
      if (kept && !typeWhenOpen(kept)) showLostWords(kept);
      toast.info("Send cancelled");
    };
    const undo = async () => {
      let kept = "";
      let late = false;
      const done = sayWhileStopping(
        sendReference.draftId,
        () => (letterWillReturn() ? "What you type goes into the letter." : undefined),
        () => {
          late = true;
          kept = takeWordsForReturn();
        },
      );
      const released = (await held?.stop()) ?? "here";
      done();
      settleUndo(released, kept, late);
    };
    const cancel = () => {
      if (cancelled) return;
      cancelAsked = true;
      if (held && sendReference.binding) rememberStop(pendingSend(sendReference.binding));
      else forgetPendingSend(sendReference.draftId);
      for (const pending of pendingCancelsRef.current) pending();
      window.removeEventListener("pagehide", forgetOnLeave);
      useUndo.getState().dropPendingSend(cancel);
      if (!useComposeUi.getState().intent)
        useComposeUi.getState().startReturning(sendReference.draftId);
      void undo();
    };
    const summary = sendSummary(current);
    const label = sendLabel(current);
    const deadline = Date.now() + windowSeconds * 1000;
    const pendingSend = (binding: WorkspaceBinding): PendingSend => ({
      ...sendReference,
      binding,
      replyToMessageId,
      draftPath,
      expectedRevision,
      summary,
      label,
      deadline,
    });
    const countdown = showSendCountdown({
      seconds: windowSeconds,
      summary,
      label,
      draftId: sendReference.draftId,
      replyToMessageId,
      onUndo: cancel,
      onAskedFor: () => {
        askedAt = Date.now();
        useUndo.getState().addPendingSend(cancel, askedAt);
      },
    });
    ({ tellBesideOthers } = countdown);
    const keepHere = () => {
      setPendingSends((count) => Math.max(0, count - 1));
      backToEditor();
    };
    const sendNow = async () => {
      forgetPendingSend(sendReference.draftId);
      const released = (await held?.claim()) ?? "here";
      window.removeEventListener("pagehide", forgetOnLeave);
      if (released === "here" || released === "held") {
        if (!refuseWhileDaemonDown("send", KEPT_WHILE_DOWN)) await fire(released === "held");
        else {
          await held?.release();
          keepHere();
        }
        return;
      }
      if (released === "unsure") {
        toast.warning("Not sent: mxr isn't running", { description: KEPT_WHILE_DOWN });
        keepHere();
        void held?.releaseWhenBack().then((later) => {
          if (later !== "daemon") return;
          daemonHasIt();
          toast.warning("It was sent after all", {
            description: "mxr already had the send. Do not send it again.",
          });
          void archiveSource();
        });
        return;
      }
      setPendingSends((count) => Math.max(0, count - 1));
      if (released === "stopped") {
        stoppedElsewhere();
        refreshWaiting();
        return;
      }
      daemonHasIt();
      if (released === "unreachable") {
        toast.warning("mxr isn't running", {
          description: "It sends your message when it is back.",
        });
        return;
      }
      useUndo.getState().noteSent(askedAt);
      toast.info("mxr is sending it", {
        description: remind ? "No reminder was set." : undefined,
      });
      await archiveSource();
    };
    const stopHearing = hearOtherWindows(({ stoppedDraftId }) => {
      if (cancelled || stoppedDraftId !== sendReference.draftId) return;
      cancelThis();
      forgetPendingSend(sendReference.draftId);
      window.removeEventListener("pagehide", forgetOnLeave);
      useUndo.getState().dropPendingSend(cancel);
      stoppedElsewhere();
      refreshWaiting();
    });
    const timer = window.setTimeout(() => {
      if (cancelled) return;
      stopHearing();
      pendingCancelsRef.current.delete(cancelThis);
      useUndo.getState().dropPendingSend(cancel);
      countdown.close();
      void sendNow().finally(() => waitingSends.delete(cancelThis));
    }, windowSeconds * 1000);
    void held?.ready.then((state) => {
      if (state === "held") refreshWaiting();
      if (state === "refused" || !waitingSends.has(cancelThis)) return;
      window.addEventListener("pagehide", forgetOnLeave);
      if (state === "held" && sendReference.binding)
        rememberPendingSend(pendingSend(sendReference.binding));
      if (state === "held" && !archiveSourceId && !remind) waitingSends.delete(cancelThis);
    });
    pendingCancelsRef.current.add(cancelThis);
    waitingSends.add(cancelThis);
    window.addEventListener("beforeunload", warnBeforeUnload);
    useUndo.getState().addPendingSend(cancel, askedAt);
    options.onQueued?.();
  }

  return {
    remindDialogOpen,
    setRemindDialogOpen,
    requestSendAndRemind,
    sendConfirmOpen,
    setSendConfirmOpen: setSendConfirmOpenFromUi,
    sendLocked,
    sendLaterOpen,
    setSendLaterOpen,
    pendingSends,
    safetyReport,
    safetyCheckError,
    checkingSafety,
    requestSend,
    requestSendAndArchive,
    requestSendLater,
    scheduleSend,
    scheduling: scheduleSession.isPending || sendLocked,
    confirmSend,
    sendPending: sendSession.isPending,
    isSending: () => sendLockRef.current,
    prepared: () => preparingRef.current,
    takeNotSentAway,
    setNotSentPending: setNotSentPendingState,
  };
}

function letterWillReturn(): boolean {
  const alone = useWaitingSends.getState().waiting.length === 0;
  return alone && useComposeUi.getState().expected === "returning";
}

function hasBlockingIssues(draft: ComposeDraftState): boolean {
  return localComposeIssues(draft).some((issue) => issue.severity === "error");
}

function sendRecipients(draft: ComposeDraftState): string {
  const recipients = allRecipients(draft.frontmatter);
  const more = recipients.length > 1 ? ` and ${recipients.length - 1} more` : "";
  return `${recipients[0] ?? "no one"}${more}`;
}

function sendSummary(draft: ComposeDraftState): string {
  const from = draft.frontmatter.from.trim();
  return `To ${sendRecipients(draft)}${from ? `, from ${from}` : ""}.`;
}

function sendLabel(draft: ComposeDraftState): string {
  return `${sendRecipients(draft)} · ${draft.frontmatter.subject.trim() || "No subject"}`;
}

async function setReminderAfterSend(
  sentMessageId: string | undefined,
  remind: { at: Date; label: string },
  binding: import("@/lib/workspaceOwner").WorkspaceBinding,
) {
  if (!sentMessageId) {
    toast.warning("Sent, but no reminder was set", {
      description: "The mxr bridge did not return the sent message id.",
    });
    return;
  }
  try {
    await setAutoReminder(sentMessageId, remind.at, binding);
  } catch (error) {
    toast.error("Sent, but the reminder failed", { description: errorMessage(error) });
    return;
  }
  toast.success(`Reminder set for ${remind.label} if no reply`, {
    duration: UNDO_TOAST_DURATION_MS,
    action: {
      label: "Cancel",
      onClick: () => {
        cancelAutoReminder(sentMessageId, binding)
          .then(() => toast.success("Reminder cancelled"))
          .catch((error: unknown) =>
            toast.error("Couldn't cancel the reminder", { description: errorMessage(error) }),
          );
      },
    },
  });
}
