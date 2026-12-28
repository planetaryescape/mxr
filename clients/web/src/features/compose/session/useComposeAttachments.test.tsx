import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { useRef, useState } from "react";
import type { components } from "@/api/generated";
import { NoAnswerError } from "@/api/client";
import { requestCoordinator } from "@/lib/requestCoordinator";
import { composeQueueKey, type ComposeDraftState } from "./composeDraft";
import { toast } from "sonner";

import { droppedFiles, useComposeAttachments } from "./useComposeAttachments";

interface UploadFixtureRequest {
  operation: "begin" | "chunk" | "finalize";
  offset?: number;
  signal?: AbortSignal;
  metadata?: { filename: string };
}
type UploadFixtureResponse = components["schemas"]["ComposeAttachmentResponse"];

const api = vi.hoisted(() => ({
  upload: vi.fn<(input: UploadFixtureRequest) => Promise<UploadFixtureResponse>>(),
  supports: vi.fn<() => Promise<boolean>>(),
}));
vi.mock("../api", () => ({
  uploadComposeAttachment: api.upload,
  supportsDraftAttachmentUpload: api.supports,
}));
vi.mock("sonner", () => ({
  toast: {
    error: vi.fn<typeof import("sonner").toast.error>(),
    success: vi.fn<typeof import("sonner").toast.success>(),
  },
}));

function fixture(): ComposeDraftState {
  return {
    draftId: "draft-1",
    revision: 1,
    draftPath: "/compose/one.md",
    rawContent: "",
    bodyMarkdown: "Please read the attachment.",
    frontmatter: {
      to: "alice@example.com",
      cc: "",
      bcc: "",
      from: "me@example.com",
      subject: "Notes",
      attach: [],
    },
    issues: [],
    accountId: "account-1",
    kind: "new",
  };
}
function setup() {
  return renderHook(() => {
    const [draft, setDraft] = useState<ComposeDraftState | null>(fixture);
    const draftRef = useRef(draft);
    draftRef.current = draft;
    const [dirty, setDirty] = useState(false);
    const uploadsRef = useRef<Promise<void> | null>(null);
    const attachments = useComposeAttachments({ draftRef, setDraft, setDirty, uploadsRef });
    return { ...attachments, draftRef, dirty, setDraft, uploadsRef };
  });
}
function clientFile(length: number, name = "notes.bin") {
  const bytes = new Uint8Array(length);
  const file = new File([bytes], name, { type: "application/octet-stream" });
  const read = vi.fn<() => Promise<ArrayBuffer>>(async () => bytes.buffer);
  Object.defineProperty(file, "arrayBuffer", { value: read });
  return { file, read };
}

beforeEach(() => {
  vi.mocked(toast.error).mockClear();
  api.upload.mockReset();
  api.supports.mockReset();
  api.supports.mockResolvedValue(true);
  vi.stubGlobal("crypto", {
    randomUUID: () => "resource-1",
    subtle: { digest: async () => new Uint8Array(32).buffer },
  });
  api.upload.mockImplementation(async (input) =>
    input.operation === "begin"
      ? { draft_id: "draft-1", revision: 1 }
      : input.operation === "chunk"
        ? { ok: true }
        : {
            draft_id: "draft-1",
            revision: 2,
            path: "mxr-resource:resource-1/notes.bin",
            filename: "notes.bin",
            size_bytes: 3,
          },
  );
});
afterEach(() => {
  vi.unstubAllGlobals();
});

test("an upload completed after switching drafts cannot attach to the new draft", async () => {
  const state = setup();
  const input = clientFile(3);
  api.upload.mockImplementation(async (request) => {
    if (request.operation === "finalize") {
      const other = { ...fixture(), draftId: "draft-2", draftPath: "/compose/two.md" };
      state.result.current.draftRef.current = other;
      state.result.current.setDraft(other);
      return {
        draft_id: "draft-1",
        revision: 2,
        path: "mxr-resource:resource-1/notes.bin",
        filename: "notes.bin",
        size_bytes: 3,
      };
    }
    return request.operation === "begin" ? { draft_id: "draft-1", revision: 1 } : { ok: true };
  });
  await act(async () => {
    await state.result.current.addFiles([input.file]);
  });
  expect(state.result.current.draftRef.current?.draftId).toBe("draft-2");
  expect(state.result.current.draftRef.current?.frontmatter.attach).toEqual([]);
  expect(state.result.current.dirty).toBe(false);
});

test("the draft takes the version of an upload as soon as it starts, and keeps it if it fails", async () => {
  const state = setup();
  api.upload.mockImplementation(async (request) => {
    if (request.operation === "begin") return { draft_id: "draft-1", revision: 7 };
    throw new Error("disk full");
  });
  await act(() => state.result.current.addFiles([clientFile(3).file]));
  expect(state.result.current.draftRef.current?.revision).toBe(7);
  expect(state.result.current.uploadsRef.current).toBeNull();
});

test("an upload waits for the save that runs, and a second drop waits for the first", async () => {
  const state = setup();
  let saved!: () => void;
  const save = requestCoordinator.queueComposeLatest(
    composeQueueKey(fixture().draftPath),
    () => new Promise<void>((resolve) => (saved = resolve)),
  );
  const names: string[] = [];
  api.upload.mockImplementation(async (request) => {
    names.push(request.operation);
    if (request.operation === "begin") return { draft_id: "draft-1", revision: 2 };
    if (request.operation === "chunk") return { ok: true };
    return {
      draft_id: "draft-1",
      revision: 3,
      path: "mxr-resource:resource-1/notes.bin",
      filename: "notes.bin",
      size_bytes: 3,
    };
  });
  await act(async () => {
    const first = state.result.current.addFiles([clientFile(3).file]);
    const second = state.result.current.addFiles([clientFile(3).file]);
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(names).toEqual([]);
    saved();
    await Promise.all([save, first, second]);
  });
  expect(names).toEqual(["begin", "chunk", "finalize", "begin", "chunk", "finalize"]);
  expect(state.result.current.draftRef.current?.frontmatter.attach).toHaveLength(2);
});

test("a file that fails leaves the files after it alone, and is named", async () => {
  const state = setup();
  const [first, second, third] = ["a.txt", "b.txt", "c.txt"].map((name) => clientFile(3, name));
  second!.read.mockRejectedValue(new Error("disk full"));
  await act(() => state.result.current.addFiles([first!.file, second!.file, third!.file]));
  expect(state.result.current.draftRef.current?.frontmatter.attach).toHaveLength(2);
  expect(toast.error).toHaveBeenCalledExactlyOnceWith(
    "Couldn't attach b.txt",
    expect.objectContaining({ description: "disk full", duration: Infinity }),
  );
});

test("every file and folder that was not attached is named", async () => {
  const state = setup();
  const [first, second] = ["a.txt", "b.txt"].map((name) => clientFile(3, name));
  second!.read.mockRejectedValue(new Error("Disk full."));
  await act(() => state.result.current.addFiles([first!.file, second!.file], ["Photos"]));
  expect(state.result.current.draftRef.current?.frontmatter.attach).toHaveLength(1);
  expect(toast.error).toHaveBeenCalledExactlyOnceWith(
    "Couldn't attach 2 of 3 files",
    expect.objectContaining({
      description: "Photos: It is a folder. Attach the files in it. b.txt: Disk full.",
    }),
  );
});

test("a file over the limit leaves the small files beside it alone", async () => {
  const state = setup();
  const [small, huge] = [clientFile(3, "a.txt"), clientFile(3, "huge.bin")];
  Object.defineProperty(huge.file, "size", { value: 25.5 * 1024 * 1024 });
  await act(() => state.result.current.addFiles([huge.file, small.file]));
  expect(state.result.current.draftRef.current?.frontmatter.attach).toHaveLength(1);
  expect(huge.read).not.toHaveBeenCalled();
  expect(toast.error).toHaveBeenCalledExactlyOnceWith(
    "Couldn't attach huge.bin",
    expect.objectContaining({ description: "It is 26 MB. The limit is 25 MB." }),
  );
});

test("a dropped folder is told from the files beside it", () => {
  const file = new File(["x"], "a.txt");
  const item = (name: string, isDirectory: boolean) => ({
    kind: "file",
    webkitGetAsEntry: () => ({ name, isDirectory }),
    getAsFile: () => (isDirectory ? new File([], name) : file),
  });
  const data = { items: [item("a.txt", false), item("Photos", true)] };
  // SAFETY: the function reads only the items of the transfer.
  expect(droppedFiles(data as unknown as DataTransfer)).toEqual({
    files: [file],
    folders: ["Photos"],
  });
});

test("stopping one upload keeps the text and other files, and frees the letter immediately", async () => {
  const state = setup();
  const [first, second] = [clientFile(3, "slow.bin"), clientFile(3, "fast.txt")];
  let abortedFirst = false;
  api.upload.mockImplementation(async (request) => {
    if (request.operation === "begin" && request.metadata?.filename === "slow.bin") {
      return await new Promise((_resolve, reject) => {
        request.signal?.addEventListener("abort", () => {
          abortedFirst = true;
          reject(new Error("aborted"));
        });
      });
    }
    if (request.operation === "begin") return { draft_id: "draft-1", revision: 2 };
    if (request.operation === "chunk") return { ok: true };
    return {
      draft_id: "draft-1",
      revision: 3,
      path: "mxr-resource:resource-1/fast.txt",
      filename: "fast.txt",
      size_bytes: 3,
    };
  });

  let uploading!: Promise<void>;
  act(() => {
    uploading = state.result.current.addFiles([first.file, second.file]);
  });
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 10));
  });
  expect(state.result.current.uploadProgress.map((p) => p.name)).toEqual(["slow.bin", "fast.txt"]);

  const slowId = state.result.current.uploadProgress[0]!.id;
  act(() => state.result.current.cancelUpload(slowId));

  await act(async () => {
    await uploading;
  });

  expect(abortedFirst).toBe(true);
  expect(state.result.current.uploading).toBe(0);
  expect(state.result.current.uploadsRef.current).toBeNull();
  expect(state.result.current.draftRef.current?.bodyMarkdown).toBe("Please read the attachment.");
  expect(state.result.current.draftRef.current?.frontmatter.attach).toEqual([
    "mxr-resource:resource-1/fast.txt",
  ]);
  expect(toast.error).not.toHaveBeenCalled();
});

test("when one upload gets no answer, remaining queued files stop right away", async () => {
  const state = setup();
  const [first, second, third] = [
    clientFile(3, "a.bin"),
    clientFile(3, "b.bin"),
    clientFile(3, "c.bin"),
  ];
  api.upload.mockRejectedValue(new NoAnswerError());

  await act(() => state.result.current.addFiles([first.file, second.file, third.file]));

  expect(api.upload).toHaveBeenCalledTimes(1);
  expect(second.read).not.toHaveBeenCalled();
  expect(third.read).not.toHaveBeenCalled();
  expect(state.result.current.uploading).toBe(0);
  expect(state.result.current.uploadsRef.current).toBeNull();
  expect(toast.error).toHaveBeenCalledExactlyOnceWith(
    "Couldn't attach 3 of 3 files",
    expect.objectContaining({
      description: "a.bin, b.bin, c.bin · mxr didn't answer in time.",
    }),
  );
});
