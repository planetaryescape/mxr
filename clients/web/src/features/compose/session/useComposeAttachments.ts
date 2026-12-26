/* eslint-disable no-await-in-loop -- Sequential offsets and draft revision CAS require ordered upload requests. */

import { useState, type Dispatch, type MutableRefObject, type SetStateAction } from "react";
import { toast } from "sonner";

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

const MB = 1024 * 1024;
const LARGEST_FILE_MB = 25;

export function useComposeAttachments({
  draftRef,
  setDraft,
  setDirty,
  uploadsRef,
}: ComposeAttachmentsInput) {
  const [uploading, setUploading] = useState(0);
  const [uploadProgress, setUploadProgress] = useState<ComposeUploadProgress[]>([]);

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
    setUploading((value) => value + fileList.length);
    const batch = fileList.map((file) => ({
      id: crypto.randomUUID(),
      file,
    }));
    setUploadProgress((items) => [
      ...items,
      ...batch.map((entry) => ({ id: entry.id, name: entry.file.name })),
    ]);
    let revision = current.revision;
    const upload = async (id: string, file: File): Promise<boolean> => {
      const bytes = await file.arrayBuffer();
      const digest = await crypto.subtle.digest("SHA-256", bytes);
      const sha256 = Array.from(new Uint8Array(digest), (byte) =>
        byte.toString(16).padStart(2, "0"),
      ).join("");
      const resourceId = crypto.randomUUID();
      const declared = await uploadComposeAttachment({
        draftPath: current.draftPath,
        accountId: current.accountId,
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
      });
      revision = declared.revision;
      changeDraft(current.draftPath, (latest) => ({ ...latest, revision: declared.revision }));
      for (let offset = 0; offset < bytes.byteLength; offset += 256 * 1024) {
        const chunk = new Uint8Array(bytes.slice(offset, offset + 256 * 1024));
        let binary = "";
        for (const byte of chunk) binary += String.fromCharCode(byte);
        await uploadComposeAttachment({
          draftPath: current.draftPath,
          accountId: current.accountId,
          operation: "chunk",
          resourceId,
          offset,
          contentBase64: btoa(binary),
        });
      }
      const uploaded = await uploadComposeAttachment({
        draftPath: current.draftPath,
        accountId: current.accountId,
        operation: "finalize",
        resourceId,
        expectedRevision: revision,
      });
      revision = uploaded.revision;
      const attached = changeDraft(current.draftPath, (latest) => ({
        ...latest,
        revision: uploaded.revision,
        frontmatter: {
          ...latest.frontmatter,
          attach: [...latest.frontmatter.attach, uploaded.path],
        },
      }));
      if (!attached) return false;
      setDirty(true);
      setUploadProgress((items) => items.filter((item) => item.id !== id));
      return true;
    };
    const uploadAll = async () => {
      if (!(await supportsDraftAttachmentUpload()))
        throw new Error("This version of mxr cannot store attachments. Update mxr first.");
      await requestCoordinator.settleCompose(
        composeQueueKey(current.draftPath, current.recoverySourcePath),
      );
      for (const { id, file } of batch) {
        try {
          if (!(await upload(id, file))) return;
        } catch (error) {
          failed.push({ name: file.name, reason: errorMessage(error) });
          setUploadProgress((items) => items.filter((item) => item.id !== id));
        }
      }
    };
    try {
      await afterEarlierUploads(uploadAll);
    } catch (error) {
      failed.push(...fileList.map(({ name }) => ({ name, reason: errorMessage(error) })));
    } finally {
      sayNotAttached(failed, asked);
      setUploading((value) => Math.max(0, value - fileList.length));
      const batchIds = new Set<string>(batch.map((entry) => entry.id));
      setUploadProgress((items) => items.filter((item) => !batchIds.has(item.id)));
    }
  }

  return { uploading, uploadProgress, addFiles };
}
