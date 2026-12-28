/* eslint-disable no-await-in-loop -- Sequential offsets and draft revision CAS require ordered upload requests. */

import { useRef, useState, type Dispatch, type MutableRefObject, type SetStateAction } from "react";
import { toast } from "sonner";

import { DaemonUnavailableError, NoAnswerError } from "@/api/client";
import { requestCoordinator } from "@/lib/requestCoordinator";
import { supportsDraftAttachmentUpload, uploadComposeAttachment } from "../api";
import { composeQueueKey, errorMessage, type ComposeDraftState } from "./composeDraft";

export interface ComposeUploadProgress {
  id: string;
  name: string;
}

interface ComposeAttachmentsInput {
  draftRef: MutableRefObject<ComposeDraftState | null>;
  setDraft: Dispatch<SetStateAction<ComposeDraftState | null>>;
  setDirty: Dispatch<SetStateAction<boolean>>;
  uploadsRef: MutableRefObject<Promise<void> | null>;
  onDraftEdited?: () => void;
}

interface FailedFile {
  name: string;
  reason: string;
}

export function droppedFiles(data: DataTransfer) {
  const files: File[] = [];
  const folders: string[] = [];
  for (const item of data.items) {
    const entry = item.kind === "file" ? item.webkitGetAsEntry() : null;
    const file = item.getAsFile();
    if (entry?.isDirectory) folders.push(entry.name);
    else if (file) files.push(file);
  }
  return { files, folders };
}

function sayNotAttached(failed: readonly FailedFile[], asked: number): void {
  const [first] = failed;
  if (!first) return;
  const sameReason = failed.every(({ reason }) => reason === first.reason);
  const names = failed.map(({ name }) => name).join(", ");
  toast.error(
    failed.length === 1
      ? `Couldn't attach ${first.name}`
      : `Couldn't attach ${failed.length} of ${asked} files`,
    {
      id: "attach-failed",
      duration: Infinity,
      description:
        failed.length === 1
          ? first.reason
          : sameReason
            ? `${names} · ${first.reason}`
            : failed.map(({ name, reason }) => `${name}: ${reason}`).join(" "),
    },
  );
}

function isStallError(error: unknown): boolean {
  return error instanceof NoAnswerError || error instanceof DaemonUnavailableError;
}

function createAbortError(): Error {
  const error = new Error("Upload stopped");
  error.name = "AbortError";
  return error;
}

function raceAbort<T>(promise: Promise<T>, signal: AbortSignal): Promise<T> {
  if (signal.aborted) return Promise.reject(createAbortError());
  return new Promise<T>((resolve, reject) => {
    const onAbort = () => reject(createAbortError());
    signal.addEventListener("abort", onAbort, { once: true });
    promise.then(
      (value) => {
        signal.removeEventListener("abort", onAbort);
        resolve(value);
      },
      (error: unknown) => {
        signal.removeEventListener("abort", onAbort);
        reject(error);
      },
    );
  });
}

const MB = 1024 * 1024;
const LARGEST_FILE_MB = 25;

export function useComposeAttachments({
  draftRef,
  setDraft,
  setDirty,
  uploadsRef,
  onDraftEdited,
}: ComposeAttachmentsInput) {
  const [uploading, setUploading] = useState(0);
  const [uploadProgress, setUploadProgress] = useState<ComposeUploadProgress[]>([]);
  const nextUploadIdRef = useRef(0);
  const activeIdsRef = useRef(new Set<string>());
  const controllersRef = useRef(new Map<string, AbortController>());
  const cancelledIdsRef = useRef(new Set<string>());
  const stallReasonRef = useRef<string | null>(null);

  function finishUploadSlot(id: string) {
    controllersRef.current.delete(id);
    if (activeIdsRef.current.delete(id)) {
      setUploading(activeIdsRef.current.size);
    }
    setUploadProgress((items) => items.filter((item) => item.id !== id));
    if (activeIdsRef.current.size === 0) uploadsRef.current = null;
  }

  function cancelUpload(id: string) {
    cancelledIdsRef.current.add(id);
    const controller = controllersRef.current.get(id);
    finishUploadSlot(id);
    controller?.abort();
  }

  function changeDraft(
    draftPath: string,
    change: (draft: ComposeDraftState) => ComposeDraftState,
  ): boolean {
    if (draftRef.current?.draftPath !== draftPath) return false;
    draftRef.current = change(draftRef.current);
    setDraft((latest) => (latest?.draftPath === draftPath ? change(latest) : latest));
    return true;
  }

  function afterEarlierUploads(work: () => Promise<void>): Promise<void> {
    const mine = (uploadsRef.current ?? Promise.resolve()).then(work).finally(() => {
      if (uploadsRef.current === mine) uploadsRef.current = null;
    });
    uploadsRef.current = mine;
    return mine;
  }

  async function addFiles(files: FileList | File[], folders: readonly string[] = []) {
    const current = draftRef.current;
    if (!current) return;
    const given = Array.from(files);
    const fits = (file: File) => file.size <= LARGEST_FILE_MB * MB;
    const fileList = given.filter(fits);
    const asked = given.length + folders.length;
    const failed: FailedFile[] = [
      ...folders.map((name) => ({
        name,
        reason: "It is a folder. Attach the files in it.",
      })),
      ...given
        .filter((file) => !fits(file))
        .map(({ name, size }) => ({
          name,
          reason: `It is ${Math.ceil(size / MB)} MB. The limit is ${LARGEST_FILE_MB} MB.`,
        })),
    ];
    if (fileList.length === 0) {
      sayNotAttached(failed, asked);
      return;
    }
    const { draftId } = current;
    if (!draftId) {
      toast.error("Save this draft before uploading attachments");
      return;
    }
    const batch = fileList.map((file) => {
      const id = `upload-${++nextUploadIdRef.current}`;
      const controller = new AbortController();
      activeIdsRef.current.add(id);
      controllersRef.current.set(id, controller);
      return { id, file, controller };
    });
    setUploading(activeIdsRef.current.size);
    setUploadProgress((items) => [
      ...items,
      ...batch.map((entry) => ({ id: entry.id, name: entry.file.name })),
    ]);
    let revision = current.revision;
    const upload = async (id: string, file: File, signal: AbortSignal): Promise<boolean> => {
      if (signal.aborted || cancelledIdsRef.current.has(id)) return true;
      const bytes = await raceAbort(file.arrayBuffer(), signal);
      if (signal.aborted || cancelledIdsRef.current.has(id)) return true;
      const digest = await raceAbort(crypto.subtle.digest("SHA-256", bytes), signal);
      if (signal.aborted || cancelledIdsRef.current.has(id)) return true;
      const sha256 = Array.from(new Uint8Array(digest), (byte) =>
        byte.toString(16).padStart(2, "0"),
      ).join("");
      const resourceId = crypto.randomUUID();
      const declared = await raceAbort(
        uploadComposeAttachment({
          draftPath: current.draftPath,
          accountId: current.accountId,
          signal,
          operation: "begin",
          metadata: {
            id: resourceId,
            draft_id: draftId,
            account_id: current.accountId,
            filename: file.name,
            mime_type: file.type || "application/octet-stream",
            length_bytes: bytes.byteLength,
            sha256,
          },
        }),
        signal,
      );
      revision = declared.revision;
      changeDraft(current.draftPath, (latest) => ({ ...latest, revision: declared.revision }));
      for (let offset = 0; offset < bytes.byteLength; offset += 256 * 1024) {
        if (signal.aborted || cancelledIdsRef.current.has(id)) return true;
        const chunk = new Uint8Array(bytes.slice(offset, offset + 256 * 1024));
        let binary = "";
        for (const byte of chunk) binary += String.fromCharCode(byte);
        await raceAbort(
          uploadComposeAttachment({
            draftPath: current.draftPath,
            accountId: current.accountId,
            signal,
            operation: "chunk",
            resourceId,
            offset,
            contentBase64: btoa(binary),
          }),
          signal,
        );
      }
      if (signal.aborted || cancelledIdsRef.current.has(id)) return true;
      const uploaded = await raceAbort(
        uploadComposeAttachment({
          draftPath: current.draftPath,
          accountId: current.accountId,
          signal,
          operation: "finalize",
          resourceId,
          expectedRevision: revision,
        }),
        signal,
      );
      revision = uploaded.revision;
      if (signal.aborted || cancelledIdsRef.current.has(id)) return true;
      const attached = changeDraft(current.draftPath, (latest) => ({
        ...latest,
        revision: uploaded.revision,
        frontmatter: {
          ...latest.frontmatter,
          attach: [...latest.frontmatter.attach, uploaded.path],
        },
      }));
      if (!attached) return false;
      onDraftEdited?.();
      setDirty(true);
      finishUploadSlot(id);
      return true;
    };
    const uploadAll = async () => {
      if (batch.every((entry) => cancelledIdsRef.current.has(entry.id))) return;
      if (stallReasonRef.current) {
        const reason = stallReasonRef.current;
        for (const entry of batch) {
          if (cancelledIdsRef.current.has(entry.id)) continue;
          failed.push({ name: entry.file.name, reason });
          finishUploadSlot(entry.id);
        }
        return;
      }
      if (!(await supportsDraftAttachmentUpload()))
        throw new Error("This version of mxr cannot store attachments. Update mxr first.");
      await requestCoordinator.settleCompose(
        composeQueueKey(current.draftPath, current.recoverySourcePath),
      );
      for (let index = 0; index < batch.length; index += 1) {
        const entry = batch[index];
        if (!entry || cancelledIdsRef.current.has(entry.id)) continue;
        try {
          if (!(await upload(entry.id, entry.file, entry.controller.signal))) return;
        } catch (error) {
          if (cancelledIdsRef.current.has(entry.id)) continue;
          const reason = errorMessage(error);
          failed.push({ name: entry.file.name, reason });
          finishUploadSlot(entry.id);
          if (isStallError(error)) {
            stallReasonRef.current = reason;
            for (const remaining of batch.slice(index + 1)) {
              if (cancelledIdsRef.current.has(remaining.id)) continue;
              remaining.controller.abort();
              failed.push({ name: remaining.file.name, reason });
              finishUploadSlot(remaining.id);
            }
            for (const [otherId, otherController] of controllersRef.current.entries()) {
              if (!batch.some((item) => item.id === otherId)) otherController.abort();
            }
            return;
          }
        }
      }
    };
    try {
      await afterEarlierUploads(uploadAll);
    } catch (error) {
      const reason = errorMessage(error);
      for (const entry of batch) {
        if (!cancelledIdsRef.current.has(entry.id)) failed.push({ name: entry.file.name, reason });
      }
    } finally {
      for (const entry of batch) {
        cancelledIdsRef.current.delete(entry.id);
        finishUploadSlot(entry.id);
      }
      if (activeIdsRef.current.size === 0) stallReasonRef.current = null;
      sayNotAttached(failed, asked);
    }
  }

  return { uploading, uploadProgress, addFiles, cancelUpload };
}
