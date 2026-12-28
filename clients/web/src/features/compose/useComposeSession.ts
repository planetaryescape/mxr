import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { useEffect, useEffectEvent, useRef, useState, type KeyboardEvent } from "react";
import { flushSync } from "react-dom";
import { toast } from "sonner";

import { mxr } from "@/api/client";
import { requestCoordinator } from "@/lib/requestCoordinator";
import {
  discardComposeSession,
  isSendHeld,
  setComposeAudience,
  type ComposeFrontmatter,
  type ComposeSessionResponse,
} from "./api";
import { formatRelativeAge } from "@/lib/utils";
import {
  forgetActiveDraft,
  loadInitialComposeSession,
  UnownedPrivateDraftError,
  readActiveDraft,
  rememberActiveDraft,
} from "./session/activeDrafts";
import {
  applyPrefill,
  countRecipients,
  draftFingerprint,
  composeQueueKey,
  draftFromSession,
  errorMessage,
  expandSnippet,
  localComposeIssues,
  unfinishedAddressIssues,
  allRecipients,
  isUntouchedReply,
  OTHER_TEXT_SAVED,
  splitAddresses,
  type ComposeDraftState,
  type ComposeIntent,
} from "./session/composeDraft";
import { addToOwnText, originalOffset } from "./assist/textRegion";
import { forgetNotSent } from "./session/notSent";
import { pendingSendForMessage } from "./session/resumeSend";
import { forgetUnfinished, withUnfinished } from "./session/unfinishedRecipients";
import {
  forgetAllUnsavedDraftCopies,
  keepUnsavedDraftCopy,
  readUnsavedDraftCopies,
  unsavedComparableFingerprint,
  type UnsavedDraftCopy,
} from "./session/unsavedDraftText";
import type {
  ComposeController,
  EditorCursorTarget,
  LocalCopyChoice,
} from "./session/composeController";
import { handleComposeShortcut } from "./session/composeShortcuts";
import { useCollaboratorSuggestions } from "./session/useCollaboratorSuggestions";
import { useComposeAttachments } from "./session/useComposeAttachments";
import { useComposeAutofocus } from "./session/useComposeAutofocus";
import {
  discardDraftOrItsTrace,
  replaceGoneDraft,
  savedDraftIsGone,
  SentElsewhereError,
} from "./session/goneDraft";
import { useComposeAutosave } from "./session/useComposeAutosave";
import { useComposeSend, type ComposeSessionOptions } from "./session/useComposeSend";
import { useDraftAssist } from "./session/useDraftAssist";
import { useOpenElsewhere } from "./session/useOpenElsewhere";
import { WorkspaceConflictError, type WorkspaceBinding } from "@/lib/workspaceOwner";
import { leavingAs, leavingForMessage, notLeaving, type Leaving } from "@/state/waitingSendsStore";
import { mapModelSpans, NO_SPANS } from "./assist/modelSpans";
import { useDraftSaveActions } from "./session/useDraftSaveActions";
import { useSenderAccounts } from "./session/useSenderAccounts";

export type { ComposeDraftState, ComposeIntent, Snippet } from "./session/composeDraft";
export type { ComposeController, Signature } from "./session/composeController";
export type { ComposeUploadProgress } from "./session/useComposeAttachments";
export type { ComposeSessionOptions } from "./session/useComposeSend";

function audienceIdentity(value: ComposeDraftState) {
  return JSON.stringify({
    draftPath: value.draftPath,
    draftId: value.draftId,
    accountId: value.accountId,
    revision: value.revision,
    to: value.frontmatter.to.trim(),
    cc: value.frontmatter.cc.trim(),
    bcc: value.frontmatter.bcc.trim(),
  });
}

export function useComposeSession(
  intent: ComposeIntent,
  options: ComposeSessionOptions = {},
): ComposeController {
  const navigate = useNavigate();
  const queryClient = useQueryClient();

  const snippets = useQuery({
    queryKey: ["snippets"],
    queryFn: () => mxr().get("/api/v1/mail/snippets"),
    staleTime: 60_000,
  });
  const canonicalReopenRef = useRef(false);
  const audienceOperationRef = useRef(0);
  const audienceOperationLockedRef = useRef(false);
  const [opening, setOpening] = useState(() => crypto.randomUUID());
  const waitingReply =
    (intent.kind === "reply" || intent.kind === "reply_all") && intent.messageId
      ? (() => {
          const leaving = leavingForMessage(intent.messageId);
          if (leaving && leaving.how !== "handed") return leaving;
          const pending = pendingSendForMessage(intent.messageId);
          return pending ? { draftId: pending.draftId, how: "sending" as Leaving } : undefined;
        })()
      : undefined;
  const sessionQuery = useQuery({
    queryKey: ["compose-session", intent.key, opening],
    queryFn: () => loadInitialComposeSession(intent, canonicalReopenRef.current),
    enabled: !waitingReply,
    retry: false,
    staleTime: Infinity,
    gcTime: 0,
    meta: { keepThroughGaps: true },
  });

  const sayLeaving = useEffectEvent((draftId: string, how: Leaving) =>
    options.onLeaving?.(draftId, how),
  );
  const [checks, setChecks] = useState(0);
  const openUnlessHeld = useEffectEvent(
    async (draftId: string, binding: WorkspaceBinding | undefined, isCurrent: () => boolean) => {
      const held = await isSendHeld(draftId, binding).catch(() => true);
      if (!isCurrent()) return;
      if (held) {
        sayLeaving(draftId, "handed");
        return;
      }
      notLeaving(draftId);
      const opened = await sessionQuery.refetch();
      if (!opened.isError) setChecks((count) => count + 1);
    },
  );
  const [draft, setDraft] = useState<ComposeDraftState | null>(null);
  const draftRef = useRef<ComposeDraftState | null>(null);
  draftRef.current = draft;
  const [dirty, setDirty] = useState(false);
  const [snippetPickerOpen, setSnippetPickerOpen] = useState(false);
  const [signaturePickerOpen, setSignaturePickerOpen] = useState(false);
  const [signatureFoldOpen, setSignatureFoldOpen] = useState(false);
  const signatures = useQuery({
    queryKey: ["signatures"],
    queryFn: () => mxr().get("/api/v1/mail/signatures"),
    enabled: signaturePickerOpen || signatureFoldOpen,
    staleTime: 60_000,
  });
  const [showCc, setShowCc] = useState(false);
  const [showBcc, setShowBcc] = useState(false);
  const [headersOpen, setHeadersOpen] = useState(false);
  const [cursorTarget, setCursorTarget] = useState<EditorCursorTarget | null>(null);
  const [localCopyChoice, setLocalCopyChoice] = useState<LocalCopyChoice | null>(null);
  const localCopyChoiceRef = useRef<LocalCopyChoice | null>(null);
  localCopyChoiceRef.current = localCopyChoice;
  const [discardConfirmOpen, setDiscardConfirmOpen] = useState(false);
  const [changingAudience, setChangingAudience] = useState(false);
  const [audiencePreview, setAudiencePreview] = useState<ComposeSessionResponse | null>(null);
  const audiencePreviewFingerprintRef = useRef<string | null>(null);
  const [sendAttempted, setSendAttempted] = useState(false);
  const [recipientsTouched, setRecipientsTouched] = useState(false);
  const confirmedBaseRef = useRef<{
    draftId: string;
    revision: number | null;
    fingerprint: string;
    bodyMarkdown: string;
  } | null>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);
  const toInputRef = useRef<HTMLInputElement>(null);
  const ccInputRef = useRef<HTMLInputElement>(null);
  const bccInputRef = useRef<HTMLInputElement>(null);

  function placeCursorAt(offset: number) {
    setCursorTarget((previous) => ({ offset, nonce: (previous?.nonce ?? 0) + 1 }));
  }

  const discardSession = useMutation({
    mutationFn: async (opened: ComposeDraftState) => {
      await requestCoordinator.settleCompose(
        composeQueueKey(opened.draftPath, opened.recoverySourcePath),
      );
      await discardDraftOrItsTrace(draftRef.current ?? opened);
    },
  });

  const uploadsRef = useRef<Promise<void> | null>(null);
  const attachments = useComposeAttachments({ draftRef, setDraft, setDirty, uploadsRef });
  const autosave = useComposeAutosave({
    intentKey: intent.key,
    queryClient,
    draft,
    draftRef,
    operationLockRef: audienceOperationLockedRef,
    operationPaused: changingAudience || discardSession.isPending || attachments.uploading > 0,
    recoveryPaused: localCopyChoice !== null,
    uploadsRef,
    setDraft,
    dirty,
    setDirty,
    dropUntouched: () => {
      const current = draftRef.current;
      if (!current || !nothingToKeep()) return false;
      dropUntouched(current);
      return true;
    },
    replaceGone: (current, evenIfSent) => replaceGoneDraft(current, intent, evenIfSent),
    onSavedBase: (saved) => {
      if (!saved.draftId) return;
      confirmedBaseRef.current = {
        draftId: saved.draftId,
        revision: saved.revision ?? null,
        fingerprint: unsavedComparableFingerprint(saved),
        bodyMarkdown: saved.bodyMarkdown,
      };
      setLocalCopyChoice(null);
    },
  });
  const openElsewhere = useOpenElsewhere(draft?.draftId);
  const {
    saveCurrentDraft,
    carryOnIfGone,
    isCurrentDraftSaved,
    lastSavedFingerprintRef,
    lastSavedAt,
    setLastSavedAt,
    saveError,
    setSaveError,
  } = autosave;
  const send = useComposeSend({
    intent,
    options,
    navigate,
    queryClient,
    draftRef,
    setDraft,
    saveCurrentDraft,
    carryOnIfGone,
    isCurrentDraftSaved,
    markSessionFinished: autosave.markSessionFinished,
    markSendAttempted: () => setSendAttempted(true),
    onValidationBlocked: () => {
      const current = draftRef.current;
      if (current && !current.frontmatter.to.trim()) toInputRef.current?.focus();
    },
    uploadsRef,
  });
  const assist = useDraftAssist({
    intent,
    draftRef,
    setDraft,
    setDirty,
    onCursorTarget: placeCursorAt,
  });

  const { handleSaveClick, handleServerSaveClick, handleRefreshClick, handleRecoveryClick } =
    useDraftSaveActions({
      intent,
      draftRef,
      setDraft,
      setDirty,
      saveCurrentDraft,
      carryOnIfGone,
      isCurrentDraftSaved,
      lastSavedFingerprintRef,
      setSaveError,
      setLastSavedAt,
      focusEditor: assist.focusEditor,
    });
  useEffect(() => {
    if (!waitingReply) return;
    sayLeaving(waitingReply.draftId, waitingReply.how);
  }, [waitingReply]);

  useEffect(() => {
    const session = sessionQuery.data?.session;
    if (!session) return;
    const leaving = leavingAs(session.draftId);
    if (session.draftId && leaving === "handed") {
      let current = true;
      void openUnlessHeld(session.draftId, session.binding, () => current);
      return () => {
        current = false;
      };
    }
    if (session.draftId && leaving) {
      sayLeaving(session.draftId, leaving);
      return;
    }
    if (session.draftId) forgetNotSent(session.draftId);
    const baseDraft = withUnfinished(draftFromSession(session));
    const { draft: loaded, changed } = applyPrefill(baseDraft, intent);
    let next: ComposeDraftState = {
      ...loaded,
      preservedRecoveryPath: sessionQuery.data?.preservedRecoveryPath,
    };
    const savedComparable = unsavedComparableFingerprint(baseDraft);
    confirmedBaseRef.current = baseDraft.draftId
      ? {
          draftId: baseDraft.draftId,
          revision: baseDraft.revision ?? null,
          fingerprint: savedComparable,
          bodyMarkdown: baseDraft.bodyMarkdown,
        }
      : null;

    let restoredDirty = false;
    let choice: LocalCopyChoice | null = null;
    if (!sessionQuery.data?.retainedSnapshot && !next.recoverySourcePath && baseDraft.draftId) {
      const copies = readUnsavedDraftCopies(baseDraft.draftId).filter(
        (copy) => unsavedComparableFingerprint(copy) !== savedComparable,
      );
      if (copies.length > 0) {
        const [latestCopy] = copies;
        const sameBase =
          copies.length === 1 &&
          latestCopy != null &&
          latestCopy.baseRevision === (baseDraft.revision ?? null) &&
          latestCopy.baseFingerprint === savedComparable &&
          !openElsewhere();
        if (sameBase) {
          next = {
            ...next,
            bodyMarkdown: latestCopy.bodyMarkdown,
            frontmatter: {
              ...next.frontmatter,
              to: latestCopy.frontmatter.to,
              cc: latestCopy.frontmatter.cc,
              bcc: latestCopy.frontmatter.bcc,
              subject: latestCopy.frontmatter.subject,
              from: latestCopy.frontmatter.from,
            },
          };
          restoredDirty = true;
          if (
            baseDraft.bodyMarkdown.trim() !== "" &&
            baseDraft.bodyMarkdown !== latestCopy.bodyMarkdown
          ) {
            choice = { mode: "restored", saved: baseDraft, copies };
          }
        } else {
          choice = { mode: "conflict", saved: baseDraft, copies };
        }
      }
    }

    setLocalCopyChoice(choice);
    setDraft(next);
    setDirty(changed || restoredDirty || Boolean(sessionQuery.data?.retainedSnapshot));
    setSaveError(next.recoverySourcePath ? OTHER_TEXT_SAVED : null);
    setLastSavedAt(null);
    lastSavedFingerprintRef.current =
      sessionQuery.data?.retainedSnapshot || next.recoverySourcePath
        ? null
        : changed || restoredDirty
          ? draftFingerprint(baseDraft)
          : draftFingerprint(next);
    setShowCc(Boolean(next.frontmatter.cc.trim()));
    setShowBcc(Boolean(next.frontmatter.bcc.trim()));
    rememberActiveDraft(intent.key, next);
  }, [
    intent,
    checks,
    openElsewhere,
    sessionQuery.data?.session,
    sessionQuery.data?.retainedSnapshot,
    sessionQuery.data?.preservedRecoveryPath,
    lastSavedFingerprintRef,
    setLastSavedAt,
    setSaveError,
  ]);

  useEffect(() => {
    if (!draft) return;
    if (!rememberActiveDraft(intent.key, draft))
      setSaveError(
        "Browser storage cannot retain private edits across reload. Keep this editor open until they are saved or copied.",
      );
    if (!dirty || !draft.draftId || draft.recoverySourcePath || localCopyChoice !== null) return;
    const base =
      confirmedBaseRef.current?.draftId === draft.draftId ? confirmedBaseRef.current : null;
    keepUnsavedDraftCopy({
      draftId: draft.draftId,
      baseRevision: base ? base.revision : (draft.revision ?? null),
      baseFingerprint: base ? base.fingerprint : "",
      baseBody: base ? base.bodyMarkdown : "",
      accountId: draft.accountId,
      frontmatter: {
        to: draft.frontmatter.to,
        cc: draft.frontmatter.cc,
        bcc: draft.frontmatter.bcc,
        subject: draft.frontmatter.subject,
        from: draft.frontmatter.from,
      },
      bodyMarkdown: draft.bodyMarkdown,
    });
  }, [draft, dirty, intent.key, localCopyChoice, setSaveError]);

  const persistUnsavedOnLeave = useEffectEvent(() => {
    const current = draftRef.current;
    if (!dirty || !current?.draftId || current.recoverySourcePath || localCopyChoice !== null)
      return;
    const base =
      confirmedBaseRef.current?.draftId === current.draftId ? confirmedBaseRef.current : null;
    keepUnsavedDraftCopy({
      draftId: current.draftId,
      baseRevision: base ? base.revision : (current.revision ?? null),
      baseFingerprint: base ? base.fingerprint : "",
      baseBody: base ? base.bodyMarkdown : "",
      accountId: current.accountId,
      frontmatter: {
        to: current.frontmatter.to,
        cc: current.frontmatter.cc,
        bcc: current.frontmatter.bcc,
        subject: current.frontmatter.subject,
        from: current.frontmatter.from,
      },
      bodyMarkdown: current.bodyMarkdown,
    });
  });

  useEffect(() => {
    window.addEventListener("beforeunload", persistUnsavedOnLeave);
    window.addEventListener("pagehide", persistUnsavedOnLeave);
    return () => {
      window.removeEventListener("beforeunload", persistUnsavedOnLeave);
      window.removeEventListener("pagehide", persistUnsavedOnLeave);
    };
  }, []);

  const hasUnsavedWork =
    dirty ||
    autosave.saving ||
    send.pendingSends > 0 ||
    send.checkingSafety ||
    send.sendLocked ||
    attachments.uploading > 0;
  useEffect(() => {
    if (!hasUnsavedWork) return;
    const warn = (event: BeforeUnloadEvent) => {
      event.preventDefault();
    };
    window.addEventListener("beforeunload", warn);
    return () => window.removeEventListener("beforeunload", warn);
  }, [hasUnsavedWork]);

  useComposeAutofocus(draft?.draftPath, draftRef, toInputRef);

  const collaboratorSuggestions = useCollaboratorSuggestions(draft, dirty || autosave.saving);
  const { runtimeAccounts, selectedAccount, accountAddresses } = useSenderAccounts(draft);
  const saveStatus = saveStatusLabel({
    saving: autosave.saving,
    dirty,
    lastSavedAt,
    recovery: Boolean(draft?.recoverySourcePath),
  });
  const visibleIssues = !draft
    ? []
    : sendAttempted
      ? dirty || unfinishedAddressIssues(draft).length > 0
        ? localComposeIssues(draft)
        : draft.issues
      : recipientsTouched
        ? unfinishedAddressIssues(draft)
        : [];
  const recipientCount = draft ? countRecipients(draft.frontmatter) : 0;
  const canServerSave =
    !draft?.recoverySourcePath && Boolean(selectedAccount?.capabilities?.supports_server_drafts);
  const locked =
    changingAudience || send.sendLocked || send.sendPending || discardSession.isPending;
  const busy = locked || attachments.uploading > 0;

  useEffect(() => {
    audienceOperationRef.current += 1;
    audienceOperationLockedRef.current = false;
    setChangingAudience(false);
    setAudiencePreview(null);
    audiencePreviewFingerprintRef.current = null;
    return () => {
      audienceOperationRef.current += 1;
      audienceOperationLockedRef.current = false;
    };
  }, [intent.key]);

  function beginAudienceOperation() {
    if (audienceOperationLockedRef.current) return null;
    audienceOperationLockedRef.current = true;
    const token = ++audienceOperationRef.current;
    setChangingAudience(true);
    return token;
  }

  function finishAudienceOperation(token: number) {
    if (audienceOperationRef.current !== token) return;
    audienceOperationLockedRef.current = false;
    setChangingAudience(false);
  }

  async function requestReplyAudience(replyAll: boolean) {
    const token = beginAudienceOperation();
    if (token == null) return;
    const current = draftRef.current;
    if (!current?.draftId || current.revision == null || current.recoverySourcePath) {
      finishAudienceOperation(token);
      toast.error("Reply audience is not ready", {
        description: "Save or reopen the canonical reply before changing its audience.",
      });
      return;
    }
    try {
      if (dirty) await saveCurrentDraft();
      await requestCoordinator.settleCompose(
        composeQueueKey(current.draftPath, current.recoverySourcePath),
      );
      const saved = draftRef.current;
      if (!saved?.draftId || saved.revision == null || saved.recoverySourcePath) return;
      const preview = await setComposeAudience({
        draftPath: saved.draftPath,
        draftId: saved.draftId,
        replyAll,
        expectedRevision: saved.revision,
        dryRun: true,
      });
      if (
        audienceOperationRef.current === token &&
        draftRef.current?.draftPath === saved.draftPath &&
        draftRef.current.draftId === saved.draftId
      ) {
        setAudiencePreview(preview);
        audiencePreviewFingerprintRef.current = audienceIdentity(saved);
      }
    } catch (error) {
      if (audienceOperationRef.current === token)
        toast.error("Could not preview the reply audience", { description: errorMessage(error) });
    } finally {
      finishAudienceOperation(token);
    }
  }

  async function confirmReplyAudience() {
    const requested = audiencePreview?.session.kind === "reply_all";
    const current = draftRef.current;
    if (!audiencePreview || requested == null || !current?.draftId || current.revision == null)
      return;
    const displayedFingerprint = audiencePreviewFingerprintRef.current;
    const token = beginAudienceOperation();
    if (token == null) return;
    try {
      if (displayedFingerprint !== audienceIdentity(current)) {
        const fresh = await setComposeAudience({
          draftPath: current.draftPath,
          draftId: current.draftId,
          replyAll: requested,
          expectedRevision: current.revision,
          dryRun: true,
        });
        if (audienceOperationRef.current === token) {
          setAudiencePreview(fresh);
          audiencePreviewFingerprintRef.current = audienceIdentity(current);
        }
        return;
      }
      if (dirty) await saveCurrentDraft();
      await requestCoordinator.settleCompose(
        composeQueueKey(current.draftPath, current.recoverySourcePath),
      );
      const saved = draftRef.current;
      if (!saved?.draftId || saved.revision == null || saved.recoverySourcePath) return;
      const preview = await setComposeAudience({
        draftPath: saved.draftPath,
        draftId: saved.draftId,
        replyAll: requested,
        expectedRevision: saved.revision,
        dryRun: true,
      });
      const displayedAudience = audienceFingerprint(audiencePreview.session.frontmatter);
      const currentAudience = audienceFingerprint(preview.session.frontmatter);
      if (
        displayedFingerprint !== audienceIdentity(saved) ||
        displayedAudience !== currentAudience
      ) {
        if (audienceOperationRef.current === token) {
          setAudiencePreview(preview);
          audiencePreviewFingerprintRef.current = audienceIdentity(saved);
        }
        return;
      }
      const applied = await setComposeAudience({
        draftPath: saved.draftPath,
        draftId: saved.draftId,
        replyAll: requested,
        expectedRevision: preview.session.revision ?? saved.revision,
        dryRun: false,
      });
      const latest = draftRef.current;
      if (
        audienceOperationRef.current !== token ||
        !latest ||
        latest.draftPath !== saved.draftPath ||
        latest.draftId !== saved.draftId
      )
        return;
      const next = {
        ...draftFromSession(applied.session),
        bodyMarkdown: latest.bodyMarkdown,
        modelSpans: latest.modelSpans,
      };
      draftRef.current = next;
      setDraft(next);
      setDirty(false);
      lastSavedFingerprintRef.current = draftFingerprint(next);
      setAudiencePreview(null);
      audiencePreviewFingerprintRef.current = null;
    } catch (error) {
      if (audienceOperationRef.current === token)
        toast.error("Reply audience was not changed", {
          description: `${errorMessage(error)} Your draft text remains available here.`,
        });
    } finally {
      finishAudienceOperation(token);
    }
  }

  function updateFrontmatter<K extends keyof ComposeFrontmatter>(
    field: K,
    value: ComposeFrontmatter[K],
  ) {
    if (audienceOperationLockedRef.current || localCopyChoiceRef.current?.mode === "conflict")
      return;
    const current = draftRef.current;
    if (!current || current.frontmatter[field] === value) return;
    if (localCopyChoiceRef.current?.mode === "restored") {
      localCopyChoiceRef.current = null;
      setLocalCopyChoice(null);
    }
    setDraft((prev) =>
      prev ? { ...prev, frontmatter: { ...prev.frontmatter, [field]: value } } : prev,
    );
    setDirty(true);
  }

  function updateBody(value: string) {
    if (audienceOperationLockedRef.current || localCopyChoiceRef.current?.mode === "conflict")
      return;
    const expanded = expandSnippet(value, snippets.data?.snippets ?? []);
    const current = draftRef.current;
    if (!current || current.bodyMarkdown === expanded) return;
    if (localCopyChoiceRef.current?.mode === "restored") {
      localCopyChoiceRef.current = null;
      setLocalCopyChoice(null);
    }
    setDraft((prev) =>
      prev
        ? {
            ...prev,
            bodyMarkdown: expanded,
            modelSpans: mapModelSpans(prev.modelSpans ?? NO_SPANS, prev.bodyMarkdown, expanded),
          }
        : prev,
    );
    setDirty(true);
  }

  function updateAccount(accountId: string) {
    if (audienceOperationLockedRef.current || localCopyChoiceRef.current?.mode === "conflict")
      return;
    if (draftRef.current?.revision != null || autosave.saving) {
      toast.error("Saved drafts keep their account", {
        description: "Start a new draft to use another account.",
      });
      return;
    }
    if (localCopyChoiceRef.current?.mode === "restored") {
      localCopyChoiceRef.current = null;
      setLocalCopyChoice(null);
    }
    const account = runtimeAccounts.find((item) => item.account_id === accountId);
    setDraft((current) =>
      current
        ? {
            ...current,
            accountId,
            frontmatter: {
              ...current.frontmatter,
              from: account?.email ?? current.frontmatter.from,
            },
          }
        : current,
    );
    setDirty(true);
  }

  function handleAttachShortcut() {
    if (audienceOperationLockedRef.current || localCopyChoiceRef.current?.mode === "conflict")
      return;
    if (attachments.uploading > 0) return;
    fileInputRef.current?.click();
  }

  function handleComposeKeyDown(event: KeyboardEvent<HTMLDivElement>) {
    handleComposeShortcut(event, {
      busy,
      locked,
      canServerSave,
      revealCc,
      revealBcc,
      handleAttachShortcut,
      requestSendLater: send.requestSendLater,
      openSignaturePicker: () => setSignaturePickerOpen(true),
      handleRefreshClick,
      handleServerSaveClick,
      openSnippetPicker: () => setSnippetPickerOpen(true),
      openDraftHelp: assist.openHelp,
      handleSaveClick,
      requestSendAndArchive: send.requestSendAndArchive,
      requestSend: send.requestSend,
      requestDiscard,
    });
  }

  function addCc(email: string) {
    if (audienceOperationLockedRef.current || localCopyChoiceRef.current?.mode === "conflict")
      return;
    const current = draftRef.current;
    if (!current) return;
    const everyone = allRecipients(current.frontmatter);
    if (everyone.some((chip) => chip.toLowerCase().includes(email.toLowerCase()))) return;
    updateFrontmatter("cc", [...splitAddresses(current.frontmatter.cc), email].join(", "));
    setShowCc(true);
  }

  function insertSnippet(body: string) {
    if (audienceOperationLockedRef.current || localCopyChoiceRef.current?.mode === "conflict")
      return;
    const current = draftRef.current;
    if (!current) return;
    const end =
      current.draftIntent === "forward"
        ? originalOffset(current.bodyMarkdown)
        : current.bodyMarkdown.length;
    const own = current.bodyMarkdown.slice(0, end).replace(/\n*$/, "");
    const inserted = own.trim() ? `${own}\n\n${body}` : body;
    updateBody(addToOwnText(current, () => inserted));
    placeCursorAt(inserted.length);
    setSnippetPickerOpen(false);
  }

  function insertSignature(body: string) {
    if (audienceOperationLockedRef.current || localCopyChoiceRef.current?.mode === "conflict")
      return;
    const current = draftRef.current;
    if (!current) return;
    const end =
      current.draftIntent === "forward"
        ? originalOffset(current.bodyMarkdown)
        : current.bodyMarkdown.length;
    const own = current.bodyMarkdown.slice(0, end).replace(/\n*$/, "");
    const inserted = `${own}\n\n--\n${body}`;
    updateBody(addToOwnText(current, () => inserted));
    placeCursorAt(inserted.length);
    setSignaturePickerOpen(false);
  }

  function revealCc() {
    flushSync(() => {
      setHeadersOpen(true);
      setShowCc(true);
    });
    if (ccInputRef.current) ccInputRef.current.focus();
    else requestAnimationFrame(() => ccInputRef.current?.focus());
  }

  function revealBcc() {
    flushSync(() => {
      setHeadersOpen(true);
      setShowBcc(true);
    });
    if (bccInputRef.current) bccInputRef.current.focus();
    else requestAnimationFrame(() => bccInputRef.current?.focus());
  }

  function chooseSavedDraft() {
    const choice = localCopyChoiceRef.current;
    if (!choice) return;
    forgetAllUnsavedDraftCopies(choice.saved.draftId);
    if (choice.mode === "restored") {
      draftRef.current = choice.saved;
      setDraft(choice.saved);
      setDirty(false);
      lastSavedFingerprintRef.current = draftFingerprint(choice.saved);
      rememberActiveDraft(intent.key, choice.saved);
    }
    localCopyChoiceRef.current = null;
    setLocalCopyChoice(null);
    assist.focusEditor();
  }

  function chooseUnsavedCopy(copy: UnsavedDraftCopy) {
    const current = draftRef.current;
    if (!current) return;
    const choice = localCopyChoiceRef.current;
    const next: ComposeDraftState =
      choice?.mode === "restored"
        ? current
        : {
            ...current,
            bodyMarkdown: copy.bodyMarkdown,
            frontmatter: {
              ...current.frontmatter,
              to: copy.frontmatter.to,
              cc: copy.frontmatter.cc,
              bcc: copy.frontmatter.bcc,
              subject: copy.frontmatter.subject,
              from: copy.frontmatter.from,
            },
          };
    forgetAllUnsavedDraftCopies(current.draftId);
    draftRef.current = next;
    setDraft(next);
    setDirty(true);
    localCopyChoiceRef.current = null;
    setLocalCopyChoice(null);
    setShowCc(Boolean(next.frontmatter.cc.trim()));
    setShowBcc(Boolean(next.frontmatter.bcc.trim()));
    rememberActiveDraft(intent.key, next);
    assist.focusEditor();
  }

  function copyStaleText() {
    const text = draftRef.current?.bodyMarkdown ?? "";
    if (!text) return;
    void navigator.clipboard
      ?.writeText(text)
      .then(() => toast.success("Text copied"))
      .catch(() => toast.error("Couldn't copy the text"));
  }

  function startAgain() {
    const current = draftRef.current;
    autosave.markSessionFinished();
    if (current) {
      forgetActiveDraft(intent.key, current.binding);
      forgetAllUnsavedDraftCopies(current.draftId);
      forgetUnfinished(current.draftId);
    }
    canonicalReopenRef.current = false;
    setDraft(null);
    setDirty(false);
    setSaveError(null);
    setLocalCopyChoice(null);
    setOpening(crypto.randomUUID());
  }

  function nothingToKeep(): boolean {
    const current = draftRef.current;
    if (!current || dirty || lastSavedAt || current.recoverySourcePath || send.isSending())
      return false;
    return current.revision == null || isUntouchedReply(intent, current);
  }

  function dropUntouched(untouched: ComposeDraftState) {
    if (openElsewhere()) return;
    forgetActiveDraft(intent.key, untouched.binding);
    forgetAllUnsavedDraftCopies(untouched.draftId);
    void discardComposeSession(untouched.draftPath, untouched.revision)
      .then(() => queryClient.invalidateQueries({ queryKey: ["drafts"] }))
      .catch(() => undefined);
  }

  const dropOnLeave = useRef<() => void>(() => undefined);
  dropOnLeave.current = () => {
    const current = draftRef.current;
    if (current && nothingToKeep()) dropUntouched(current);
  };
  useEffect(() => {
    const leave = (event: PageTransitionEvent) => {
      if (!event.persisted) dropOnLeave.current();
    };
    window.addEventListener("pagehide", leave);
    return () => window.removeEventListener("pagehide", leave);
  }, []);

  function requestDiscard() {
    if (uploadsRef.current) {
      toast.info("Not discarded yet", {
        id: "files-still-uploading",
        description: "Your files are still uploading. Stop them or wait until they are attached.",
      });
      return;
    }
    if (!nothingToKeep()) {
      setDiscardConfirmOpen(true);
      return;
    }
    void discardDraft();
  }

  async function discardDraft() {
    const current = draftRef.current;
    if (!current) return;
    if (uploadsRef.current) {
      toast.info("Not discarded yet", {
        id: "files-still-uploading",
        description: "Your files are still uploading. Stop them or wait until they are attached.",
      });
      return;
    }
    audienceOperationLockedRef.current = true;
    send.setNotSentPending(true);
    try {
      if (!autosave.staleWorkspace) await discardSession.mutateAsync(current);
    } catch (error) {
      if (!(error instanceof WorkspaceConflictError)) {
        audienceOperationLockedRef.current = false;
        send.setNotSentPending(false);
        toast.error("Discard failed", { description: errorMessage(error) });
        return;
      }
    }
    send.takeNotSentAway();
    autosave.markSessionFinished();
    forgetActiveDraft(intent.key, current.binding);
    forgetAllUnsavedDraftCopies(current.draftId);
    forgetUnfinished(current.draftId);
    setDiscardConfirmOpen(false);
    toast.success("Draft discarded");
    if (options.onDiscarded) {
      options.onDiscarded();
    } else {
      await navigate({ to: "/m/$mailbox", params: { mailbox: "inbox" } });
    }
  }

  async function closeDeletedDraft() {
    const current = draftRef.current;
    autosave.markSessionFinished();
    send.takeNotSentAway();
    if (current) {
      forgetActiveDraft(intent.key, current.binding);
      forgetAllUnsavedDraftCopies(current.draftId);
    }
    setDiscardConfirmOpen(false);
    if (options.onDiscarded) {
      options.onDiscarded();
    } else if (options.onClose) {
      options.onClose();
    } else {
      await navigate({ to: "/m/$mailbox", params: { mailbox: "inbox" } });
    }
  }

  function closeLetter() {
    send.takeNotSentAway();
    options.onClose?.();
  }

  async function requestClose() {
    const preparing = send.prepared();
    if (preparing) {
      await preparing;
      return;
    }
    const current = draftRef.current;
    if (localCopyChoiceRef.current !== null) {
      if (current) forgetActiveDraft(intent.key, current.binding);
      closeLetter();
      return;
    }
    if (current && nothingToKeep()) {
      autosave.markSessionFinished();
      closeLetter();
      dropUntouched(current);
      return;
    }
    const alreadyApart = Boolean(current?.recoverySourcePath);
    if (uploadsRef.current)
      toast.info("This closes when your files are attached", { id: "closes-after-upload" });
    try {
      const saved = await saveCurrentDraft();
      const latest = draftRef.current;
      if (latest && !saved && !alreadyApart && !latest.recoverySourcePath) {
        closeLetter();
        await tellHowItWasLeft(latest);
        return;
      }
      const gone = latest && alreadyApart && (await savedDraftIsGone(latest));
      if (gone && latest.recoverySourcePath) await keepAndTell();
      else if (latest?.recoverySourcePath) {
        if (!alreadyApart) return;
        toast.info("Your text is kept, but the saved draft has other text", {
          description: "Open the draft to choose which one to keep.",
        });
      } else if (current) saySaved(current);
    } catch (error) {
      const kept =
        error instanceof SentElsewhereError &&
        (await keepAndTell().then(
          () => true,
          () => false,
        ));
      if (!kept) {
        toast.error("Draft not saved, composer kept open", {
          description:
            error instanceof WorkspaceConflictError
              ? "This reply belongs to earlier mail data."
              : errorMessage(error),
        });
        return;
      }
    }
    closeLetter();
  }

  async function tellHowItWasLeft(unchanged: ComposeDraftState) {
    if (!(await savedDraftIsGone(unchanged))) saySaved(unchanged);
    else if (readActiveDraft(intent.key)?.snapshot?.draftId === unchanged.draftId)
      forgetActiveDraft(intent.key, unchanged.binding);
  }

  async function keepAndTell() {
    await autosave.keepAsNewDraft();
    toast.success("Your text is in a new draft", {
      description: "The draft it came from is gone.",
    });
  }

  function keepAsNewDraft() {
    keepAndTell().catch((error: unknown) =>
      toast.error("Save failed", { description: errorMessage(error) }),
    );
  }

  function retrySave() {
    void handleSaveClick();
  }

  function keepThisText() {
    void handleSaveClick(true);
  }

  function removeAttachment(path: string) {
    if (audienceOperationLockedRef.current || localCopyChoiceRef.current?.mode === "conflict")
      return;
    const current = draftRef.current;
    if (!current) return;
    updateFrontmatter(
      "attach",
      current.frontmatter.attach.filter((item) => item !== path),
    );
  }

  return {
    intent,
    sessionLoading: sessionQuery.isLoading,
    sessionError: sessionQuery.isError ? sessionQuery.error : null,
    reopenSavedDraft:
      intent.draftId && sessionQuery.error instanceof UnownedPrivateDraftError
        ? () => {
            canonicalReopenRef.current = true;
            void sessionQuery.refetch();
          }
        : null,
    retrySession: () => {
      canonicalReopenRef.current = false;
      void sessionQuery.refetch();
    },

    draft,
    dirty,
    saveStatus,
    saveError,
    visibleIssues,
    markRecipientsTouched: () => setRecipientsTouched(true),
    recipientCount,
    runtimeAccounts,
    selectedAccount,
    accountAddresses,
    canServerSave,
    busy,
    locked,
    sendLocked: send.sendLocked,
    uploading: attachments.uploading,
    sending: send.sendPending || autosave.saving,
    discarding: discardSession.isPending,
    changingAudience,
    audiencePreview,
    requestReplyAudience,
    confirmReplyAudience,
    cancelReplyAudience: () => {
      setAudiencePreview(null);
      audiencePreviewFingerprintRef.current = null;
    },

    showCc,
    setShowCc,
    showBcc,
    setShowBcc,
    headersOpen,
    setHeadersOpen,
    revealCc,
    revealBcc,
    cursorTarget,

    toInputRef,
    ccInputRef,
    bccInputRef,
    fileInputRef,

    sendConfirmOpen: send.sendConfirmOpen,
    setSendConfirmOpen: send.setSendConfirmOpen,
    discardConfirmOpen,
    setDiscardConfirmOpen,

    updateFrontmatter,
    updateBody,
    updateAccount,
    handleSaveClick,
    handleServerSaveClick,
    handleRefreshClick,
    handleRecoveryClick,
    handleAttachShortcut,
    handleComposeKeyDown,
    requestSend: send.requestSend,
    confirmSend: send.confirmSend,
    snippetPickerOpen,
    setSnippetPickerOpen,
    snippetList: snippets.data?.snippets ?? [],
    insertSnippet,
    signaturePickerOpen,
    setSignaturePickerOpen,
    signatureFoldOpen,
    setSignatureFoldOpen,
    signatureList: signatures.data?.signatures ?? [],
    insertSignature,
    collaboratorSuggestions,
    addCc,
    remindDialogOpen: send.remindDialogOpen,
    setRemindDialogOpen: send.setRemindDialogOpen,
    requestSendAndRemind: send.requestSendAndRemind,
    requestSendAndArchive: send.requestSendAndArchive,
    sendLaterOpen: send.sendLaterOpen,
    setSendLaterOpen: send.setSendLaterOpen,
    requestSendLater: send.requestSendLater,
    scheduleSend: send.scheduleSend,
    scheduling: send.scheduling,
    safetyReport: send.safetyReport,
    safetyCheckError: send.safetyCheckError,
    checkingSafety: send.checkingSafety,
    requestDiscard,
    discardDraft,
    closeDeletedDraft,
    requestClose,
    retrySave,
    keepThisText,
    sentElsewhere: autosave.sentElsewhere,
    staleWorkspace: autosave.staleWorkspace,
    copyStaleText,
    startAgain,
    localCopyChoice,
    chooseSavedDraft,
    chooseUnsavedCopy,
    keepAsNewDraft,
    addFiles: attachments.addFiles,
    cancelUpload: attachments.cancelUpload,
    uploadProgress: attachments.uploadProgress,
    removeAttachment,

    ...assist,
  };
}

function saySaved(draft: ComposeDraftState) {
  const [issue] = unfinishedAddressIssues(draft);
  if (issue)
    toast.success("Saved as draft", {
      description: `${issue.message}. Only this computer keeps it with the draft.`,
    });
  else toast.success("Saved as draft");
}

export function saveStatusLabel({
  saving,
  dirty,
  lastSavedAt,
  recovery = false,
}: {
  saving: boolean;
  dirty: boolean;
  lastSavedAt: Date | null;
  recovery?: boolean;
}): string {
  if (saving) return recovery ? "Keeping your text…" : "Saving…";
  if (dirty) return "Unsaved changes";
  if (recovery) return "Your text is kept";
  return lastSavedAt ? savedLabel(lastSavedAt) : "";
}

export function savedLabel(at: Date, now = Date.now()): string {
  if (now - at.getTime() < 60_000) return "Saved just now";
  return `Saved ${formatRelativeAge(at)} ago`;
}

function audienceFingerprint(
  frontmatter: Pick<Partial<ComposeFrontmatter>, "to" | "cc" | "bcc">,
): string {
  return JSON.stringify(
    [frontmatter.to, frontmatter.cc, frontmatter.bcc].map((value) =>
      (value ?? "")
        .split(/[;,]/)
        .map((address) => address.trim().toLowerCase())
        .filter(Boolean),
    ),
  );
}
