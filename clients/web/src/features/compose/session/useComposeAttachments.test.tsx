import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { MutableRefObject, SetStateAction } from "react";
import type { components } from "@/api/generated";
import type { ComposeDraftState } from "./composeDraft";
import { toast } from "sonner";

import { droppedFiles, useComposeAttachments } from "./useComposeAttachments";

interface UploadFixtureRequest {
  operation: "begin" | "chunk" | "finalize";
  offset?: number;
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
  const draftRef: MutableRefObject<ComposeDraftState | null> = { current: fixture() };
  const setDraft = vi.fn<(value: SetStateAction<ComposeDraftState | null>) => void>((value) => {
    draftRef.current = typeof value === "function" ? value(draftRef.current) : value;
  });
  const setDirty = vi.fn<(value: SetStateAction<boolean>) => void>();
  const hook = renderHook(() => useComposeAttachments({ draftRef, setDraft, setDirty }));
  return { ...hook, draftRef, setDraft, setDirty };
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
      state.draftRef.current = { ...fixture(), draftId: "draft-2", draftPath: "/compose/two.md" };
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
  expect(state.draftRef.current?.draftId).toBe("draft-2");
  expect(state.draftRef.current?.frontmatter.attach).toEqual([]);
  expect(state.setDraft).not.toHaveBeenCalled();
  expect(state.setDirty).not.toHaveBeenCalled();
});

test("a file that fails leaves the files after it alone, and is named", async () => {
  const state = setup();
  const [first, second, third] = ["a.txt", "b.txt", "c.txt"].map((name) => clientFile(3, name));
  second!.read.mockRejectedValue(new Error("disk full"));
  await act(() => state.result.current.addFiles([first!.file, second!.file, third!.file]));
  expect(state.draftRef.current?.frontmatter.attach).toHaveLength(2);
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
  expect(state.draftRef.current?.frontmatter.attach).toHaveLength(1);
  expect(toast.error).toHaveBeenCalledExactlyOnceWith(
    "Couldn't attach 2 of 3 files",
    expect.objectContaining({
      description: "Photos: It is a folder. Attach the files in it. b.txt: Disk full.",
    }),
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
