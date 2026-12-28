import { useMutation } from "@tanstack/react-query";
import type { Dispatch, MutableRefObject, SetStateAction } from "react";
import { toast } from "sonner";

import { rememberActiveDraft } from "./activeDrafts";
import { acceptedDraftRevision } from "./acceptedDraftRevision";
import { BridgeRequestError } from "@/api/client";
import { requestCoordinator } from "@/lib/requestCoordinator";
import {
  refreshComposeSession,
  rememberComposeBinding,
  restoreComposeSession,
  saveComposeSession,
  updateComposeSession,
} from "../api";
import {
  composeQueueKey,
  draftFingerprint,
  draftFromSession,
  keepTyped,
  withFinishedAddresses,
  errorMessage,
  type ComposeDraftState,
  OTHER_TEXT_SAVED,
  type ComposeIntent,
} from "./composeDraft";
import { SentElsewhereError } from "./goneDraft";
import { forgetUnsavedDraftCopy, unsavedComparableFingerprint } from "./unsavedDraftText";

const CHANGED_ELSEWHERE = "draft_revision_conflict";

interface DraftSaveActionsInput {
  intent: ComposeIntent;
  draftRef: MutableRefObject<ComposeDraftState | null>;
  setDraft: Dispatch<SetStateAction<ComposeDraftState | null>>;
  setDirty: Dispatch<SetStateAction<boolean>>;
  saveCurrentDraft: () => Promise<unknown>;
  carryOnIfGone?: (error: unknown) => Promise<boolean>;
  isCurrentDraftSaved: (draft: ComposeDraftState) => boolean;
  setSaveError: Dispatch<SetStateAction<string | null>>;
  setLastSavedAt: Dispatch<SetStateAction<Date | null>>;
  focusEditor: () => void;
  lastSavedFingerprintRef: MutableRefObject<string | null>;
}

export function useDraftSaveActions({
  intent,
  draftRef,
  setDraft,
  setDirty,
  saveCurrentDraft,
  carryOnIfGone,
  isCurrentDraftSaved,
  setSaveError,
  setLastSavedAt,
  focusEditor,
  lastSavedFingerprintRef,
}: DraftSaveActionsInput) {
  const serverSave = useMutation({
    mutationFn: (target: ComposeDraftState) =>
      saveComposeSession(target.draftPath, target.accountId, target.draftId, target.revision),
  });

  function adoptRevision(
    target: ComposeDraftState,
    draftId: string | null | undefined,
    revision: number | null | undefined,
  ) {
    const latest = draftRef.current;
    if (
      revision == null ||
      draftId !== target.draftId ||
      latest?.draftPath !== target.draftPath ||
      (target.draftId != null && latest.draftId !== target.draftId)
    )
      return;
    draftRef.current = { ...latest, draftId: draftId ?? latest.draftId, revision };
    setDraft((active) =>
      active?.draftPath === target.draftPath &&
      (target.draftId == null || active.draftId === target.draftId)
        ? { ...active, draftId: draftId ?? active.draftId, revision }
        : active,
    );
  }

  async function saveRecovery(current: ComposeDraftState, replaceOther: boolean) {
    const mine = {
      accountId: current.accountId,
      frontmatter: withFinishedAddresses(current.frontmatter),
      body: current.bodyMarkdown,
    };
    try {
      return await updateComposeSession({
        ...mine,
        retryRecovery: true,
        draftPath: current.draftPath,
        expectedRevision: current.revision,
      });
    } catch (error) {
      if (!(error instanceof BridgeRequestError) || error.code !== CHANGED_ELSEWHERE) throw error;
      if (!current.draftId) throw error;
      if (!replaceOther) throw new Error("Choose which text to keep first.", { cause: error });
      const other = (await restoreComposeSession(current.draftId, current.binding)).session;
      return updateComposeSession({
        ...mine,
        draftPath: other.draftPath,
        expectedRevision: other.revision,
      });
    }
  }

  async function handleSaveClick(replaceOther = false) {
    const target = draftRef.current;
    if (!target) return;
    try {
      await saveCurrentDraft();
      const current = draftRef.current;
      if (!current) return;
      const moved =
        current.draftId !== target.draftId ||
        composeQueueKey(current.draftPath, current.recoverySourcePath) !==
          composeQueueKey(target.draftPath, target.recoverySourcePath);
      if (moved && !isCurrentDraftSaved(current)) return;
      if (current.recoverySourcePath) {
        const response = await requestCoordinator.queueComposeLatest(
          composeQueueKey(current.draftPath, current.recoverySourcePath),
          () => saveRecovery(current, replaceOther),
        );
        if (response.status !== "committed") return;
        const saved = response.value.session;
        if (saved.draftId !== current.draftId || saved.revision == null || saved.recoverySourcePath)
          throw new Error(
            "The retry has no confirmed canonical draft response; your edits stay preserved",
          );
        const latest = draftRef.current;
        if (
          latest?.draftPath !== current.draftPath ||
          latest.draftId !== current.draftId ||
          draftFingerprint(latest) !== draftFingerprint(current)
        )
          throw new Error(
            "Your edits changed during the retry and remain preserved. Open the saved draft to continue.",
          );
        const next = {
          ...keepTyped(
            draftFromSession(
              {
                ...saved,
                binding: current.binding,
                draftIntent: saved.draftIntent ?? current.draftIntent,
              },
              current.accountId,
            ),
            latest,
          ),
          preservedRecoveryPath: current.draftPath,
        };
        if (next.binding) rememberComposeBinding(next.draftPath, next.binding);
        draftRef.current = next;
        lastSavedFingerprintRef.current = draftFingerprint(next);
        rememberActiveDraft(intent.key, next);
        forgetUnsavedDraftCopy(next.draftId, undefined, unsavedComparableFingerprint(next));
        setDraft(next);
        setDirty(false);
        setSaveError(null);
        setLastSavedAt(new Date());
        focusEditor();
      }
      const saved = draftRef.current;
      if (!saved || !isCurrentDraftSaved(saved)) {
        toast.error("Latest edits are not saved", {
          description: "Save again to save the current edits.",
        });
        return;
      }
    } catch (error) {
      if (error instanceof SentElsewhereError || (await carryOnIfGone?.(error))) return;
      toast.error("Save failed", { description: errorMessage(error) });
      return;
    }
    setLastSavedAt(new Date());
    toast.success("Draft saved locally");
  }

  async function handleServerSaveClick() {
    const target = draftRef.current;
    if (!target) return;
    try {
      await saveCurrentDraft();
      const current = draftRef.current;
      if (
        current?.draftPath !== target.draftPath ||
        (target.draftId != null && current.draftId !== target.draftId)
      )
        return;
      if (!isCurrentDraftSaved(current)) {
        toast.error("Draft changed while saving", {
          description: "Save again before server draft.",
        });
        return;
      }
      await requestCoordinator.queueComposeLatest(
        composeQueueKey(current.draftPath, current.recoverySourcePath),
        async () => {
          const active = draftRef.current;
          const submitted =
            active?.draftPath === current.draftPath && active.draftId === current.draftId
              ? { ...current, revision: active.revision }
              : current;
          try {
            const response = await serverSave.mutateAsync(submitted);
            adoptRevision(current, response.draft_id, response.revision);
          } catch (error) {
            const accepted = acceptedDraftRevision(error);
            if (accepted) adoptRevision(current, accepted.draft_id, accepted.revision);
            throw error;
          }
        },
      );
    } catch (error) {
      toast.error("Server draft save failed", { description: errorMessage(error) });
      return;
    }
    if (draftRef.current?.draftPath !== target.draftPath) return;
    setLastSavedAt(new Date());
    toast.success("Draft copied to provider", {
      description: "The local mxr draft was preserved.",
    });
  }

  async function handleRefreshClick() {
    const opened = draftRef.current;
    if (!opened) return;
    await requestCoordinator.settleCompose(
      composeQueueKey(opened.draftPath, opened.recoverySourcePath),
    );
    const current = draftRef.current;
    if (!current) return;
    try {
      if (current.recoverySourcePath) {
        await saveCurrentDraft();
        if (draftRef.current && draftFingerprint(draftRef.current) !== draftFingerprint(current))
          throw new Error(
            "Your text changed while preserving it. Open the saved draft again after saving.",
          );
      }
      const response =
        current.recoverySourcePath && current.draftId
          ? await restoreComposeSession(current.draftId, current.binding)
          : await refreshComposeSession(current.draftPath);
      if (
        draftRef.current?.draftPath !== current.draftPath ||
        draftRef.current.draftId !== current.draftId ||
        draftFingerprint(draftRef.current) !== draftFingerprint(current)
      )
        throw new Error(
          "Your text changed while opening the draft. Save it before opening another version.",
        );
      const next = {
        ...draftFromSession(
          { ...response.session, draftIntent: response.session.draftIntent ?? current.draftIntent },
          current.accountId,
        ),
        preservedRecoveryPath: current.recoverySourcePath
          ? current.draftPath
          : current.preservedRecoveryPath,
      };
      draftRef.current = next;
      lastSavedFingerprintRef.current = next.recoverySourcePath ? null : draftFingerprint(next);
      rememberActiveDraft(intent.key, next);
      setDraft(next);
      setDirty(false);
      setSaveError(null);
      setLastSavedAt(new Date());
    } catch (error) {
      if (await carryOnIfGone?.(error)) return;
      toast.error("Couldn't open the saved draft", { description: errorMessage(error) });
      return;
    }
    if (current.recoverySourcePath) {
      focusEditor();
      toast.success("This is the saved draft", {
        description: "Your other text is kept.",
        action: { label: "Go back to it", onClick: () => void handleRecoveryClick() },
      });
    } else toast.success("Draft reloaded");
  }

  async function handleRecoveryClick() {
    const current = draftRef.current;
    if (!current?.preservedRecoveryPath) return;
    try {
      await saveCurrentDraft();
      if (
        draftRef.current?.draftPath !== current.draftPath ||
        draftFingerprint(draftRef.current) !== draftFingerprint(current)
      )
        return;
      const response = await refreshComposeSession(current.preservedRecoveryPath);
      if (
        draftRef.current?.draftPath !== current.draftPath ||
        draftRef.current.draftId !== current.draftId ||
        draftFingerprint(draftRef.current) !== draftFingerprint(current)
      )
        throw new Error(
          "Your text changed while opening preserved edits. Save it before opening another version.",
        );
      if (!response.session.recoverySourcePath || response.session.draftId !== current.draftId)
        throw new Error("The preserved session belongs to another draft");
      const next = draftFromSession(
        { ...response.session, draftIntent: response.session.draftIntent ?? current.draftIntent },
        current.accountId,
      );
      draftRef.current = next;
      lastSavedFingerprintRef.current = null;
      setDraft(next);
      setDirty(false);
      rememberActiveDraft(intent.key, next);
      setSaveError(OTHER_TEXT_SAVED);
      focusEditor();
    } catch (error) {
      toast.error("Couldn't open your other text", { description: errorMessage(error) });
    }
  }

  return { handleSaveClick, handleServerSaveClick, handleRefreshClick, handleRecoveryClick };
}
