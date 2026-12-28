import { useMutation, type QueryClient } from "@tanstack/react-query";
import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type Dispatch,
  type MutableRefObject,
  type SetStateAction,
} from "react";
import { toast } from "sonner";

import { assertWorkspaceBinding, WorkspaceConflictError } from "@/lib/workspaceOwner";
import { rememberComposeBinding } from "../api";
import { DaemonUnavailableError } from "@/api/client";
import { useDaemonDown } from "@/lib/daemonAvailability";
import { requestCoordinator } from "@/lib/requestCoordinator";
import { updateComposeSession, type ComposeSessionResponse, type ComposeFrontmatter } from "../api";
import { acceptedDraftRevision, recoveredComposeSession } from "./acceptedDraftRevision";
import { forgetActiveDraft, rememberActiveDraft } from "./activeDrafts";
import {
  captureSaveSnapshot,
  composeQueueKey,
  draftFingerprint,
  draftFromSession,
  keepTyped,
  withFinishedAddresses,
  errorMessage,
  type ComposeDraftState,
} from "./composeDraft";
import { keepUnfinished } from "./unfinishedRecipients";
import { forgetUnsavedDraftCopy, unsavedComparableFingerprint } from "./unsavedDraftText";
import { isGoneDraft, SentElsewhereError } from "./goneDraft";

const SAVE_DELAY_MS = 1000;
const DAEMON_DOWN_NOTE = "mxr is unavailable. Your text stays here and saves when it reconnects.";

interface ComposeAutosaveInput {
  intentKey: string;
  queryClient: QueryClient;
  draft: ComposeDraftState | null;
  draftRef: MutableRefObject<ComposeDraftState | null>;
  operationLockRef?: MutableRefObject<boolean>;
  operationPaused?: boolean;
  recoveryPaused?: boolean;
  uploadsRef?: MutableRefObject<Promise<void> | null>;
  setDraft: Dispatch<SetStateAction<ComposeDraftState | null>>;
  dirty: boolean;
  setDirty: Dispatch<SetStateAction<boolean>>;
  dropUntouched?: () => boolean;
  replaceGone?: (draft: ComposeDraftState, evenIfSent: boolean) => Promise<ComposeDraftState>;
  onSavedBase?: (saved: ComposeDraftState) => void;
}

export function useComposeAutosave({
  intentKey,
  queryClient,
  draft,
  draftRef,
  operationLockRef,
  operationPaused = false,
  recoveryPaused = false,
  uploadsRef,
  setDraft,
  dirty,
  setDirty,
  dropUntouched,
  replaceGone,
  onSavedBase,
}: ComposeAutosaveInput) {
  const defaultOperationLockRef = useRef(false);
  const activeOperationLockRef = operationLockRef ?? defaultOperationLockRef;
  const operationPausedRef = useRef(operationPaused);
  operationPausedRef.current = operationPaused;
  const recoveryPausedRef = useRef(recoveryPaused);
  recoveryPausedRef.current = recoveryPaused;
  const recoveryTargetRef = useRef<
    | {
        sourcePath: string;
        draftPath: string;
        draftId?: string;
        revision?: number | null;
        attachmentPaths?: Map<string, string>;
      }
    | undefined
  >(undefined);
  const pendingSavesRef = useRef(0);
  const currentIntentKeyRef = useRef(intentKey);
  currentIntentKeyRef.current = intentKey;
  const lastSavedFingerprintRef = useRef<string | null>(null);
  const preservedFingerprintRef = useRef<string | null>(null);
  const attemptedFingerprintRef = useRef<string | null>(null);
  const [lastSavedAt, setLastSavedAt] = useState<Date | null>(null);
  const [saveError, setSaveError] = useState<string | null>(null);
  const updateSession = useMutation({ mutationFn: updateComposeSession });
  const sessionFinishedRef = useRef(false);

  const [sentDraftId, setSentDraftId] = useState<string | null>(null);
  const [staleWorkspace, setStaleWorkspace] = useState(false);
  const sentDraftIdRef = useRef<string | null>(null);
  const replacingRef = useRef<Promise<void> | null>(null);
  const replaceGoneRef = useRef(replaceGone);
  replaceGoneRef.current = replaceGone;
  const onSavedBaseRef = useRef(onSavedBase);
  onSavedBaseRef.current = onSavedBase;

  const moveToNewDraft = useCallback(
    async (from: ComposeDraftState, evenIfSent: boolean) => {
      const next = await replaceGoneRef.current?.(from, evenIfSent);
      const latest = draftRef.current;
      if (!next || !latest || latest.draftPath !== from.draftPath) return;
      if (next.draftPath === from.draftPath) return;
      if (next.draftId !== from.draftId) forgetActiveDraft(intentKey, from.binding);
      const move = (current: ComposeDraftState): ComposeDraftState => ({
        ...next,
        bodyMarkdown: current.bodyMarkdown,
        modelSpans: current.modelSpans,
        frontmatter: { ...current.frontmatter, attach: next.frontmatter.attach },
      });
      const moved = move(latest);
      lastSavedFingerprintRef.current = null;
      preservedFingerprintRef.current = null;
      attemptedFingerprintRef.current = null;
      recoveryTargetRef.current = undefined;
      draftRef.current = moved;
      rememberActiveDraft(intentKey, moved);
      setDraft((current) => (current?.draftPath === from.draftPath ? move(current) : current));
      setDirty(true);
      setSaveError(null);
      if (from.frontmatter.attach.length > next.frontmatter.attach.length)
        toast.info("Add the attachments again", {
          description: "They belonged to the draft that is gone.",
        });
    },
    [draftRef, intentKey, setDirty, setDraft],
  );

  const replaceDraft = useCallback(
    async (from: ComposeDraftState, evenIfSent = false) => {
      replacingRef.current ??= moveToNewDraft(from, evenIfSent).finally(() => {
        replacingRef.current = null;
      });
      try {
        await replacingRef.current;
      } catch (error) {
        if (error instanceof SentElsewhereError) {
          sentDraftIdRef.current = from.draftId ?? null;
          setSentDraftId(from.draftId ?? null);
          setSaveError(error.message);
        }
        throw error;
      }
    },
    [moveToNewDraft],
  );

  const saveOnce = useCallback(async () => {
    if (uploadsRef?.current) await uploadsRef.current;
    const current = draftRef.current;
    if (!current) return undefined;
    const snapshot = captureSaveSnapshot(current);
    const queueKey = composeQueueKey(snapshot.draftPath, snapshot.recoverySourcePath);
    const sourcePath = snapshot.recoverySourcePath ?? snapshot.draftPath;
    const unchanged = current.recoverySourcePath
      ? preservedFingerprintRef.current === `${current.draftPath}:${snapshot.fingerprint}`
      : snapshot.fingerprint === lastSavedFingerprintRef.current;
    if (unchanged && pendingSavesRef.current === 0) {
      setDirty(false);
      if (!current.recoverySourcePath) setSaveError(null);
      return undefined;
    }
    if (!current.recoverySourcePath) setSaveError(null);
    attemptedFingerprintRef.current = `${snapshot.draftPath}:${snapshot.fingerprint}`;
    pendingSavesRef.current += 1;
    try {
      if (!rememberActiveDraft(intentKey, current))
        throw new Error(
          "Browser storage could not retain your private edits. Keep this editor open until they are saved or copied.",
        );
      const binding = snapshot.binding;
      if (!binding)
        throw new Error(
          "Retained editor has no workspace owner; your private text stays preserved. Reopen explicitly.",
        );
      const result = await requestCoordinator.queueComposeLatest(
        queueKey,
        async () => {
          const activeDraft = draftRef.current;
          const sameSession =
            activeDraft != null &&
            composeQueueKey(activeDraft.draftPath, activeDraft.recoverySourcePath) === queueKey &&
            (snapshot.draftId == null || activeDraft.draftId === snapshot.draftId);
          const recoveryTarget =
            recoveryTargetRef.current?.sourcePath === sourcePath &&
            recoveryTargetRef.current.draftId === snapshot.draftId
              ? recoveryTargetRef.current
              : undefined;
          const submittedPath = sameSession
            ? activeDraft.draftPath
            : recoveryTarget
              ? recoveryTarget.draftPath
              : snapshot.draftPath;
          const expectedRevision = sameSession
            ? (activeDraft.revision ?? snapshot.revision)
            : recoveryTarget
              ? recoveryTarget.revision
              : snapshot.revision;
          const submittedAttachments = snapshot.frontmatter.attach.map(
            (path) => recoveryTarget?.attachmentPaths?.get(path) ?? path,
          );
          rememberComposeBinding(submittedPath, binding);
          const response = await (async () => {
            try {
              return await updateSession.mutateAsync({
                accountId: snapshot.accountId,
                draftPath: submittedPath,
                frontmatter: {
                  ...withFinishedAddresses(snapshot.frontmatter),
                  attach: submittedAttachments,
                },
                body: snapshot.body,
                expectedRevision,
              });
            } catch (error) {
              assertWorkspaceBinding(binding);
              const accepted = acceptedDraftRevision(error);
              const recovery = recoveredComposeSession(error);
              const latest = draftRef.current;
              if (
                recovery &&
                recovery.attachment_paths.length === snapshot.frontmatter.attach.length &&
                recovery.draft_id === snapshot.draftId &&
                recovery.revision ===
                  (accepted && accepted.draft_id === snapshot.draftId
                    ? accepted.revision
                    : expectedRevision) &&
                recovery.draft_path !== submittedPath
              ) {
                const attachmentPaths = new Map(recoveryTarget?.attachmentPaths);
                snapshot.frontmatter.attach.forEach((path, index) => {
                  const preserved = recovery.attachment_paths[index];
                  if (preserved != null) attachmentPaths.set(path, preserved);
                });
                recoveryTargetRef.current = {
                  attachmentPaths,
                  sourcePath,
                  draftPath: recovery.draft_path,
                  draftId: snapshot.draftId,
                  revision: recovery.revision,
                };
                const recovered = {
                  ...snapshot,
                  frontmatter: remapAttachments(snapshot.frontmatter, attachmentPaths),
                  draftPath: recovery.draft_path,
                  recoverySourcePath: sourcePath,
                  bodyMarkdown: snapshot.body,
                  rawContent: "",
                  kind: "recovery",
                  issues: [],
                  revision: recovery.revision,
                };
                const belongsToActive =
                  latest != null &&
                  composeQueueKey(latest.draftPath, latest.recoverySourcePath) === queueKey &&
                  latest.draftId === snapshot.draftId;
                if (belongsToActive) {
                  lastSavedFingerprintRef.current = null;
                  draftRef.current = {
                    ...latest,
                    frontmatter: remapAttachments(latest.frontmatter, attachmentPaths),
                    draftPath: recovery.draft_path,
                    recoverySourcePath: sourcePath,
                    revision: recovery.revision,
                  };
                  setDraft((value) =>
                    value != null &&
                    composeQueueKey(value.draftPath, value.recoverySourcePath) === queueKey &&
                    value.draftId === snapshot.draftId
                      ? {
                          ...value,
                          frontmatter: remapAttachments(value.frontmatter, attachmentPaths),
                          draftPath: recovery.draft_path,
                          recoverySourcePath: sourcePath,
                          revision: recovery.revision,
                        }
                      : value,
                  );
                }
                if (snapshot.binding) rememberComposeBinding(recovery.draft_path, snapshot.binding);
                if (belongsToActive || currentIntentKeyRef.current !== intentKey)
                  rememberActiveDraft(
                    intentKey,
                    belongsToActive && latest
                      ? {
                          ...recovered,
                          bodyMarkdown: latest.bodyMarkdown,
                          frontmatter: remapAttachments(latest.frontmatter, attachmentPaths),
                        }
                      : recovered,
                  );
                if (belongsToActive) setSaveError(errorMessage(error));
                const preserved: ComposeSessionResponse = {
                  session: {
                    draftPath: recovery.draft_path,
                    draftId: recovery.draft_id,
                    revision: recovery.revision,
                    recoverySourcePath: sourcePath,
                    accountId: snapshot.accountId,
                    rawContent: "",
                    frontmatter: remapAttachments(snapshot.frontmatter, attachmentPaths),
                    bodyMarkdown: snapshot.body,
                    previewHtml: "",
                    issues: [],
                    kind: "recovery",
                  },
                };
                return preserved;
              } else if (
                accepted &&
                accepted.draft_id === snapshot.draftId &&
                latest != null &&
                composeQueueKey(latest.draftPath, latest.recoverySourcePath) === queueKey &&
                latest.draftId === snapshot.draftId
              ) {
                draftRef.current = { ...latest, revision: accepted.revision };
                setDraft((value) =>
                  value != null &&
                  composeQueueKey(value.draftPath, value.recoverySourcePath) === queueKey &&
                  value.draftId === snapshot.draftId
                    ? { ...value, revision: accepted.revision }
                    : value,
                );
              }
              throw error;
            }
          })();
          assertWorkspaceBinding(binding);
          if (snapshot.draftId != null && response.session.draftId !== snapshot.draftId)
            throw new Error("The saved response belongs to another draft; your text stays here");
          const receivedAttachments = response.session.frontmatter.attach ?? [];
          if (receivedAttachments.length !== snapshot.frontmatter.attach.length)
            throw new Error("The saved response does not confirm this snapshot's attachments");
          const knownTarget = recoveryTargetRef.current;
          const attachmentPaths = new Map(
            knownTarget?.sourcePath === sourcePath && knownTarget.draftId === snapshot.draftId
              ? knownTarget.attachmentPaths
              : undefined,
          );
          snapshot.frontmatter.attach.forEach((path, index) => {
            const preserved = receivedAttachments[index];
            if (preserved != null) attachmentPaths.set(path, preserved);
          });
          recoveryTargetRef.current = {
            attachmentPaths,
            sourcePath,
            draftPath: response.session.draftPath,
            draftId: response.session.draftId ?? snapshot.draftId,
            revision: response.session.revision,
          };
          const latest = draftRef.current;
          if (
            latest != null &&
            composeQueueKey(latest.draftPath, latest.recoverySourcePath) === queueKey &&
            (snapshot.draftId == null || latest.draftId === snapshot.draftId)
          ) {
            draftRef.current = {
              ...latest,
              frontmatter: remapAttachments(latest.frontmatter, attachmentPaths),
              draftId: response.session.draftId ?? undefined,
              revision: response.session.revision,
            };
            rememberActiveDraft(intentKey, {
              ...draftRef.current,
              draftPath: response.session.draftPath,
              recoverySourcePath:
                response.session.recoverySourcePath ?? draftRef.current.recoverySourcePath,
            });
            setDraft((active) =>
              active != null &&
              composeQueueKey(active.draftPath, active.recoverySourcePath) === queueKey &&
              (snapshot.draftId == null || active.draftId === snapshot.draftId)
                ? {
                    ...active,
                    frontmatter: remapAttachments(active.frontmatter, attachmentPaths),
                    draftId: response.session.draftId ?? undefined,
                    revision: response.session.revision,
                  }
                : active,
            );
          }
          return response;
        },
        () => {
          assertWorkspaceBinding(binding);
        },
      );
      if (result.status !== "committed") return undefined;
      const response = result.value;
      if (
        draftRef.current == null ||
        composeQueueKey(draftRef.current.draftPath, draftRef.current.recoverySourcePath) !==
          queueKey ||
        (snapshot.draftId != null && draftRef.current.draftId !== snapshot.draftId)
      )
        return undefined;
      const savedFingerprint = draftFingerprint({
        ...draftRef.current,
        accountId: snapshot.accountId,
        bodyMarkdown: snapshot.body,
        frontmatter: { ...snapshot.frontmatter, attach: response.session.frontmatter.attach ?? [] },
      });
      const recoverySource =
        response.session.recoverySourcePath ?? draftRef.current.recoverySourcePath;
      if (recoverySource)
        preservedFingerprintRef.current = `${response.session.draftPath}:${savedFingerprint}`;
      else lastSavedFingerprintRef.current = savedFingerprint;
      if (snapshot.binding) assertWorkspaceBinding(snapshot.binding);
      keepUnfinished(response.session.draftId ?? snapshot.draftId, snapshot.frontmatter);
      const latest = draftRef.current;
      const savedSession = {
        ...response.session,
        binding: snapshot.binding,
        draftIntent: response.session.draftIntent ?? latest?.draftIntent,
      };
      const confirmed = draftFromSession(savedSession, snapshot.accountId);
      if (!recoverySource && confirmed.draftId) {
        onSavedBaseRef.current?.(confirmed);
        if (latest && draftFingerprint(latest) === savedFingerprint) {
          forgetUnsavedDraftCopy(
            confirmed.draftId,
            undefined,
            unsavedComparableFingerprint(confirmed),
          );
        }
      }
      if (latest && draftFingerprint(latest) === savedFingerprint) {
        const next = keepTyped(confirmed, latest);
        next.recoverySourcePath = recoverySource;
        next.preservedRecoveryPath = latest.preservedRecoveryPath;
        setDraft(next);
        if (recoverySource)
          preservedFingerprintRef.current = `${next.draftPath}:${draftFingerprint(next)}`;
        else lastSavedFingerprintRef.current = draftFingerprint(next);
        setDirty(false);
        rememberActiveDraft(intentKey, next);
      } else if (latest) {
        setDraft({
          ...latest,
          draftId: response.session.draftId ?? undefined,
          revision: response.session.revision,
          issues: response.session.issues,
        });
      }
      setLastSavedAt(recoverySource ? null : new Date());
      void queryClient.invalidateQueries({ queryKey: ["drafts"] });
      return response.session;
    } catch (error) {
      if (error instanceof WorkspaceConflictError) setStaleWorkspace(true);
      const message =
        error instanceof WorkspaceConflictError
          ? "This reply belongs to earlier mail data."
          : errorMessage(error);
      if (
        draftRef.current &&
        composeQueueKey(draftRef.current.draftPath, draftRef.current.recoverySourcePath) ===
          queueKey &&
        !(replaceGoneRef.current && isGoneDraft(error))
      )
        setSaveError(message);
      throw error;
    } finally {
      pendingSavesRef.current -= 1;
    }
  }, [draftRef, intentKey, queryClient, setDirty, setDraft, updateSession, uploadsRef]);

  const saveCurrentDraft = useCallback(async () => {
    const target = draftRef.current;
    if (target?.draftId && target.draftId === sentDraftIdRef.current)
      throw new SentElsewhereError();
    try {
      return await saveOnce();
    } catch (error) {
      if (!target || !replaceGoneRef.current || !isGoneDraft(error)) throw error;
      if (draftRef.current?.draftPath === target.draftPath) await replaceDraft(target);
      return saveOnce();
    }
  }, [draftRef, replaceDraft, saveOnce]);

  async function keepAsNewDraft() {
    const current = draftRef.current;
    if (!current) return;
    await replaceDraft(current, true);
    await saveCurrentDraft();
  }

  async function carryOnIfGone(error: unknown): Promise<boolean> {
    const current = draftRef.current;
    if (!current || !replaceGoneRef.current || !isGoneDraft(error)) return false;
    try {
      await replaceDraft(current);
      await saveCurrentDraft();
      return true;
    } catch (failure) {
      return failure instanceof SentElsewhereError;
    }
  }

  const daemonDown = useDaemonDown();
  useEffect(() => {
    if (!daemonDown) {
      attemptedFingerprintRef.current = null;
      setSaveError((shown) => (shown === DAEMON_DOWN_NOTE ? null : shown));
    }
  }, [daemonDown]);

  useEffect(() => {
    if (
      !dirty ||
      !draft ||
      operationPaused ||
      recoveryPaused ||
      activeOperationLockRef.current ||
      uploadsRef?.current
    )
      return;
    if (draft.draftId && draft.draftId === sentDraftId) return;
    if (daemonDown) {
      if (!draft.recoverySourcePath) setSaveError(DAEMON_DOWN_NOTE);
      return;
    }
    if (`${draft.draftPath}:${draftFingerprint(draft)}` === attemptedFingerprintRef.current) return;
    const handle = window.setTimeout(() => {
      if (
        operationPausedRef.current ||
        recoveryPausedRef.current ||
        activeOperationLockRef.current ||
        uploadsRef?.current
      )
        return;
      void saveCurrentDraft().catch((error: Error) => {
        if (error instanceof DaemonUnavailableError || error instanceof SentElsewhereError) return;
        toast.error("Autosave failed", { description: error.message });
      });
    }, SAVE_DELAY_MS);
    return () => window.clearTimeout(handle);
  }, [
    daemonDown,
    dirty,
    draft,
    operationPaused,
    recoveryPaused,
    activeOperationLockRef,
    saveCurrentDraft,
    sentDraftId,
    uploadsRef,
  ]);

  useEffect(() => {
    const save = () => {
      if (recoveryPausedRef.current || activeOperationLockRef.current) return;
      if (!draftRef.current) return;
      void saveCurrentDraft().catch(() => {});
    };
    const saveWhenHidden = () => {
      if (document.visibilityState === "hidden") save();
    };
    document.addEventListener("visibilitychange", saveWhenHidden);
    window.addEventListener("beforeunload", save);
    return () => {
      document.removeEventListener("visibilitychange", saveWhenHidden);
      window.removeEventListener("beforeunload", save);
    };
  }, [draftRef, activeOperationLockRef, saveCurrentDraft]);

  const saveOnUnmountRef = useRef<() => Promise<unknown>>(saveCurrentDraft);
  saveOnUnmountRef.current = () =>
    saveCurrentDraft().catch((error: unknown) => {
      if (!(error instanceof SentElsewhereError)) throw error;
      const current = draftRef.current;
      return current && isCurrentDraftSaved(current) ? undefined : keepAsNewDraft();
    });
  const dropUntouchedRef = useRef(dropUntouched);
  dropUntouchedRef.current = dropUntouched;
  useEffect(
    () => () => {
      if (sessionFinishedRef.current || recoveryPausedRef.current || activeOperationLockRef.current)
        return;
      if (dropUntouchedRef.current?.()) return;
      void saveOnUnmountRef.current().catch((error: Error) => {
        toast.error("Couldn't save your last edits", { description: error.message });
      });
    },
    [activeOperationLockRef],
  );

  function markSessionFinished() {
    sessionFinishedRef.current = true;
  }

  function isCurrentDraftSaved(current: ComposeDraftState): boolean {
    return (
      !current.recoverySourcePath && draftFingerprint(current) === lastSavedFingerprintRef.current
    );
  }

  return {
    saveCurrentDraft,
    isCurrentDraftSaved,
    lastSavedFingerprintRef,
    lastSavedAt,
    setLastSavedAt,
    saveError,
    setSaveError,
    saving: updateSession.isPending,
    markSessionFinished,
    sentElsewhere: draft?.draftId !== undefined && draft.draftId === sentDraftId,
    staleWorkspace,
    keepAsNewDraft,
    carryOnIfGone,
  };
}

function remapAttachments(
  frontmatter: ComposeFrontmatter,
  paths: ReadonlyMap<string, string>,
): ComposeFrontmatter {
  return { ...frontmatter, attach: frontmatter.attach.map((path) => paths.get(path) ?? path) };
}
