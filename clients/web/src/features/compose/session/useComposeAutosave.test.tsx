import { resetWorkspaceOwnerForTest } from "@/lib/workspaceOwner";
/* @vitest-environment jsdom */
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, renderHook, waitFor } from "@testing-library/react";
import { useRef, useState, type ReactNode } from "react";
import { beforeEach, expect, test, vi } from "vitest";
import type { ComposeSessionResponse } from "../api";
import { draftFromSession, type ComposeDraftState } from "./composeDraft";
import { useComposeAutosave } from "./useComposeAutosave";

const update = vi.hoisted(() => vi.fn<typeof import("../api").updateComposeSession>());
vi.mock("../api", () => ({
  updateComposeSession: update,
  rememberComposeBinding: vi.fn<typeof import("../api").rememberComposeBinding>(),
}));

function session(path: string, revision: number, body: string): ComposeSessionResponse {
  return {
    session: {
      binding: {
        target: window.location.origin,
        workspace: { workspace_id: "owner", recovery_generation: "generation" },
      },
      draftPath: path,
      draftId: path,
      revision,
      accountId: "account",
      rawContent: body,
      bodyMarkdown: body,
      previewHtml: "",
      frontmatter: {
        to: "alice@example.com",
        cc: "",
        bcc: "",
        subject: "test",
        from: "me@example.com",
        attach: [],
      },
      issues: [],
    },
  };
}
function deferred() {
  let resolve!: (value: ComposeSessionResponse) => void;
  const promise = new Promise<ComposeSessionResponse>((accept) => {
    resolve = accept;
  });
  return { promise, resolve };
}
function setup(
  path: string,
  uploads: Promise<void> | null = null,
  options: { operationPaused?: boolean; recoveryPaused?: boolean } = {},
) {
  const client = new QueryClient({ defaultOptions: { mutations: { retry: false } } });
  const wrapper = ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={client}>{children}</QueryClientProvider>
  );
  return renderHook(
    () => {
      const [draft, setDraft] = useState<ComposeDraftState | null>(
        draftFromSession(session(path, 1, "first").session),
      );
      const draftRef = useRef(draft);
      draftRef.current = draft;
      const [dirty, setDirty] = useState(false);
      const uploadsRef = useRef(uploads);
      const autosave = useComposeAutosave({
        intentKey: path,
        queryClient: client,
        draft,
        draftRef,
        operationPaused: options.operationPaused,
        recoveryPaused: options.recoveryPaused,
        setDraft,
        dirty,
        setDirty,
        uploadsRef,
      });
      return { ...autosave, draft, draftRef, setDraft };
    },
    { wrapper },
  );
}

beforeEach(() => {
  resetWorkspaceOwnerForTest();
  update.mockReset();
});

test("a save waits for the files that upload, then sends their version and their names", async () => {
  let uploaded!: () => void;
  const hook = setup(
    "/tmp/uploading-draft.md",
    new Promise<void>((resolve) => (uploaded = resolve)),
  );
  const saved = session("/tmp/uploading-draft.md", 3, "first");
  saved.session.frontmatter.attach = ["mxr-resource:one/notes.bin"];
  update.mockResolvedValue(saved);
  let saving!: ReturnType<typeof hook.result.current.saveCurrentDraft>;
  act(() => {
    saving = hook.result.current.saveCurrentDraft();
  });
  expect(update).not.toHaveBeenCalled();
  act(() =>
    hook.result.current.setDraft((current) =>
      current
        ? {
            ...current,
            revision: 2,
            frontmatter: { ...current.frontmatter, attach: ["mxr-resource:one/notes.bin"] },
          }
        : current,
    ),
  );
  await act(async () => {
    uploaded();
    await saving;
  });
  expect(update.mock.calls[0]?.[0]).toMatchObject({
    expectedRevision: 2,
    frontmatter: { attach: ["mxr-resource:one/notes.bin"] },
  });
});

test("queued own saves advance the token even when the first UI result is stale", async () => {
  const first = deferred();
  const second = deferred();
  update.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);
  const hook = setup("/tmp/overlapping-draft.md");
  let savingFirst!: ReturnType<typeof hook.result.current.saveCurrentDraft>;
  act(() => {
    savingFirst = hook.result.current.saveCurrentDraft();
  });
  await waitFor(() => expect(update).toHaveBeenCalledTimes(1));
  act(() =>
    hook.result.current.setDraft((current) =>
      current ? { ...current, bodyMarkdown: "latest text" } : current,
    ),
  );
  let savingSecond!: ReturnType<typeof hook.result.current.saveCurrentDraft>;
  act(() => {
    savingSecond = hook.result.current.saveCurrentDraft();
  });
  await act(async () => first.resolve(session("/tmp/overlapping-draft.md", 2, "first")));
  await waitFor(() => expect(update).toHaveBeenCalledTimes(2));
  expect(update.mock.calls[1]?.[0].expectedRevision).toBe(2);
  expect(update.mock.calls[1]?.[0].body).toBe("latest text");
  await act(async () => {
    second.resolve(session("/tmp/overlapping-draft.md", 3, "latest text"));
    await Promise.all([savingFirst, savingSecond]);
  });
  expect(hook.result.current.draftRef.current?.revision).toBe(3);
  expect(hook.result.current.draft?.bodyMarkdown).toBe("latest text");
  hook.result.current.markSessionFinished();
  hook.unmount();
});

test("a save finishing after a session switch cannot copy identity or revision to the new draft", async () => {
  const first = deferred();
  update.mockReturnValueOnce(first.promise);
  const hook = setup("/tmp/old-session.md");
  let saving!: ReturnType<typeof hook.result.current.saveCurrentDraft>;
  act(() => {
    saving = hook.result.current.saveCurrentDraft();
  });
  await waitFor(() => expect(update).toHaveBeenCalledTimes(1));
  act(() =>
    hook.result.current.setDraft(
      draftFromSession(session("/tmp/new-session.md", 7, "new session text").session),
    ),
  );
  await act(async () => {
    first.resolve(session("/tmp/old-session.md", 2, "first"));
    await saving;
  });
  expect(hook.result.current.draftRef.current?.draftId).toBe("/tmp/new-session.md");
  expect(hook.result.current.draftRef.current?.revision).toBe(7);
  expect(hook.result.current.draft?.bodyMarkdown).toBe("new session text");
  hook.result.current.markSessionFinished();
  hook.unmount();
});

test("text typed just before the page is left is saved at once", async () => {
  update.mockResolvedValue(session("/tmp/leaving.md", 2, "last words"));
  const hook = setup("/tmp/leaving.md");
  act(() =>
    hook.result.current.setDraft((draft) => draft && { ...draft, bodyMarkdown: "last words" }),
  );
  act(() => void window.dispatchEvent(new Event("beforeunload")));
  await waitFor(() => expect(update.mock.calls[0]?.[0].body).toBe("last words"));
});

test.each(["Hi Alex,\n\n", "Thanks for the ", "\n\nBelow"])(
  "a save leaves %j as it was typed",
  async (typed) => {
    update.mockResolvedValue(session("/tmp/typed.md", 2, typed.trim()));
    const hook = setup("/tmp/typed.md");
    act(() =>
      hook.result.current.setDraft((current) =>
        current ? { ...current, bodyMarkdown: typed } : current,
      ),
    );
    await act(() => hook.result.current.saveCurrentDraft());
    expect(update.mock.calls[0]?.[0].body).toBe(typed);
    const { draft, isCurrentDraftSaved } = hook.result.current;
    expect(draft?.bodyMarkdown).toBe(typed);
    expect(draft?.revision).toBe(2);
    expect(draft && isCurrentDraftSaved(draft)).toBe(true);
    hook.result.current.markSessionFinished();
    hook.unmount();
  },
);

test("a letter is saved while a name in To has no address yet", async () => {
  update.mockResolvedValue(session("/tmp/unfinished.md", 2, "first"));
  const hook = setup("/tmp/unfinished.md");
  act(() =>
    hook.result.current.setDraft((current) =>
      current
        ? {
            ...current,
            frontmatter: { ...current.frontmatter, to: "alice@example.com, John Smith" },
          }
        : current,
    ),
  );
  await act(() => hook.result.current.saveCurrentDraft());
  expect(update.mock.calls[0]?.[0].frontmatter.to).toBe("alice@example.com");
  expect(hook.result.current.draft?.frontmatter.to).toBe("alice@example.com, John Smith");
  expect(hook.result.current.saveError).toBeNull();
  hook.result.current.markSessionFinished();
  hook.unmount();
});

test("recoveryPaused skips exit and unmount saves without overwriting the saved draft", async () => {
  update.mockResolvedValue(session("/tmp/recovery-paused.md", 2, "unsaved text"));
  const hook = setup("/tmp/recovery-paused.md", null, { recoveryPaused: true });
  act(() =>
    hook.result.current.setDraft((draft) => draft && { ...draft, bodyMarkdown: "unsaved text" }),
  );
  act(() => {
    window.dispatchEvent(new Event("beforeunload"));
    hook.unmount();
  });
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 20));
  });
  expect(update).not.toHaveBeenCalled();
});

test("unmounting during an attachment upload still saves typed text once the upload finishes", async () => {
  let finishUpload!: () => void;
  const upload = new Promise<void>((resolve) => {
    finishUpload = resolve;
  });
  update.mockResolvedValue(session("/tmp/upload-exit.md", 2, "typed while uploading"));
  const hook = setup("/tmp/upload-exit.md", upload, {
    operationPaused: true,
    recoveryPaused: false,
  });
  act(() =>
    hook.result.current.setDraft(
      (draft) => draft && { ...draft, bodyMarkdown: "typed while uploading" },
    ),
  );
  act(() => {
    hook.unmount();
  });
  expect(update).not.toHaveBeenCalled();
  await act(async () => {
    finishUpload();
    await upload;
  });
  await waitFor(() => expect(update).toHaveBeenCalledTimes(1));
  expect(update.mock.calls[0]?.[0].body).toBe("typed while uploading");
});
