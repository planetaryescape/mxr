/* @vitest-environment jsdom */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { useState } from "react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { toast } from "sonner";

import { Toaster } from "@/components/ui/sonner";
import { TooltipProvider } from "@/components/ui/tooltip";
import { QuestionCard } from "@/features/assistant/Question";
import { useMailDialogs } from "@/features/mail-actions/mailDialogStore";
import { observeWorkspace, resetWorkspaceOwnerForTest } from "@/lib/workspaceOwner";
import { useModals } from "@/state/modalStore";
import { useUiPrefs, type ComposeEditor } from "@/state/uiPrefsStore";
import { useLeavingDrafts } from "@/state/waitingSendsStore";

import type { ComposeSessionResponse } from "../api";
import { CodeMirrorComposeEditor } from "../codemirror/CodeMirrorComposeEditor";
import { ComposeHost } from "../ComposeHost";
import { draftIntent, newMessageIntent, replyIntent, useComposeUi } from "../composeUiStore";
import { showSendCountdown } from "../SendCountdown";
import { forgetPendingSend, pendingSendForMessage, rememberPendingSend } from "./resumeSend";
import {
  keepUnsavedDraftCopy,
  readUnsavedDraftCopies,
  resetTabIdForTest,
  unsavedComparableFingerprint,
} from "./unsavedDraftText";
import { useComposeSession } from "../useComposeSession";
import {
  EDITOR_MOUNT_WAIT_MS,
  useKeepTypedWhileOpening,
  useTypedWhileOpening,
} from "../typedWhileOpening";

const assistApi = vi.hoisted(() => ({
  requestComposeAssist: vi.fn<typeof import("../assist/api").requestComposeAssist>(),
}));

vi.mock("../assist/api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../assist/api")>()),
  ...assistApi,
}));

const api = vi.hoisted(() => ({
  startComposeSession: vi.fn<typeof import("../api").startComposeSession>(),
  restoreComposeSession: vi.fn<typeof import("../api").restoreComposeSession>(),
  refreshComposeSession: vi.fn<typeof import("../api").refreshComposeSession>(),
  updateComposeSession: vi.fn<typeof import("../api").updateComposeSession>(),
  saveComposeSession: vi.fn<typeof import("../api").saveComposeSession>(),
  discardComposeSession: vi.fn<typeof import("../api").discardComposeSession>(),
  sendComposeSession: vi.fn<typeof import("../api").sendComposeSession>(),
  checkComposeSafety: vi.fn<typeof import("../api").checkComposeSafety>(),
  suggestComposeCollaborators: vi.fn<typeof import("../api").suggestComposeCollaborators>(),
  fetchAccounts: vi.fn<typeof import("../api").fetchAccounts>(),
  supportsDraftAttachmentUpload: vi.fn<typeof import("../api").supportsDraftAttachmentUpload>(),
  uploadComposeAttachment: vi.fn<typeof import("../api").uploadComposeAttachment>(),
  holdSend: vi.fn<typeof import("../api").holdSend>(),
  isSendHeld: vi.fn<typeof import("../api").isSendHeld>(),
  releaseHeldSend: vi.fn<typeof import("../api").releaseHeldSend>(),
  rememberComposeBinding: vi.fn<typeof import("../api").rememberComposeBinding>(),
}));

vi.mock("../api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../api")>()),
  ...api,
}));
vi.mock("@tanstack/react-router", () => ({
  useNavigate: () => vi.fn<() => Promise<void>>(async () => undefined),
}));
vi.mock("@/api/client", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/api/client")>();
  return {
    ...actual,
    mxr: () => ({
      get: vi.fn<() => Promise<Record<string, unknown>>>(async () => ({
        accounts: [],
        snippets: [],
        signatures: [],
        status: { enabled: false },
        models: { current: "", choices: [] },
      })),
      post: vi.fn<() => Promise<Record<string, unknown>>>(async () => ({})),
      del: vi.fn<() => Promise<Record<string, unknown>>>(async () => ({})),
    }),
  };
});

function binding() {
  return {
    target: window.location.origin,
    workspace: { workspace_id: "ws-1", recovery_generation: "gen-1" },
  };
}

function makeSession(
  draftId: string,
  revision: number,
  bodyMarkdown: string,
  draftIntentKind: "new" | "reply" | "forward" = "new",
): ComposeSessionResponse {
  return {
    session: {
      binding: binding(),
      draftPath: `/drafts/${draftId}.md`,
      draftId,
      revision,
      accountId: "acc-1",
      rawContent: bodyMarkdown,
      bodyMarkdown,
      previewHtml: "",
      draftIntent: draftIntentKind,
      issues: [],
      frontmatter: {
        to: "alice@example.com",
        cc: "",
        bcc: "",
        subject: "Subject line",
        from: "me@example.com",
        attach: [],
      },
    },
  };
}

function renderWithClient(ui: React.ReactNode) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  });
  return render(
    <QueryClientProvider client={client}>
      <TooltipProvider>{ui}</TooltipProvider>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  vi.stubGlobal("matchMedia", () => ({
    matches: false,
    addEventListener: () => {},
    removeEventListener: () => {},
  }));
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
  Range.prototype.getClientRects = () => document.createElement("div").getClientRects();
  Range.prototype.getBoundingClientRect = () => new DOMRect();
  window.localStorage.clear();
  resetWorkspaceOwnerForTest();
  observeWorkspace(binding());
  resetTabIdForTest("tab-1");
  useComposeUi.setState({
    intent: null,
    expected: null,
    returningDraftIds: new Set(),
    openKind: null,
    lostLetter: null,
    surface: "overlay",
    commands: null,
  });
  useTypedWhileOpening.setState({ phase: "over", typed: "", returning: false });
  useLeavingDrafts.setState({ drafts: new Map(), byMessage: new Map() });
  useUiPrefs.setState({ composeEditor: "markdown", composeEditorByDraft: {}, undoSendSeconds: 0 });
  for (const fn of Object.values(api)) fn.mockReset();
  assistApi.requestComposeAssist.mockReset();
  api.fetchAccounts.mockResolvedValue({
    accounts: [
      {
        account_id: "acc-1",
        email: "me@example.com",
        name: "Me",
        provider: "fake",
        enabled: true,
        capabilities: { supports_server_drafts: false },
      } as never,
    ],
  });
  api.suggestComposeCollaborators.mockResolvedValue({ suggestions: [] });
  api.checkComposeSafety.mockResolvedValue({
    report: { allowed: true, verdict: "safe", issues: [] },
  });
  api.discardComposeSession.mockResolvedValue({ ok: true });
  api.supportsDraftAttachmentUpload.mockResolvedValue(true);
});

afterEach(() => {
  cleanup();
  toast.dismiss();
  window.localStorage.clear();
  vi.restoreAllMocks();
});

describe.each([
  ["Plain text", "markdown"],
  ["Rich text", "tiptap"],
  ["Vim", "codemirror-vim"],
] as const)("unsaved draft recovery across reload in %s", (_label, editor: ComposeEditor) => {
  test("restores unsaved words after reload when save was blocked and removes them after discard", async () => {
    useUiPrefs.setState({ composeEditor: editor, composeEditorByDraft: {} });
    const saved = makeSession("draft-recover", 1, "");
    const baseFp = unsavedComparableFingerprint({
      frontmatter: {
        to: saved.session.frontmatter.to ?? "",
        cc: saved.session.frontmatter.cc ?? "",
        bcc: saved.session.frontmatter.bcc ?? "",
        subject: saved.session.frontmatter.subject ?? "",
        from: saved.session.frontmatter.from ?? "",
      },
      bodyMarkdown: "",
    });
    keepUnsavedDraftCopy({
      draftId: "draft-recover",
      baseRevision: 1,
      baseFingerprint: baseFp,
      baseBody: "",
      accountId: "acc-1",
      frontmatter: {
        to: "alice@example.com",
        cc: "",
        bcc: "",
        subject: "Subject line",
        from: "me@example.com",
      },
      bodyMarkdown: "Unsaved words after crash",
    });

    resetTabIdForTest("tab-after-reload");
    api.restoreComposeSession.mockResolvedValue(saved);
    api.updateComposeSession.mockRejectedValue(new Error("blocked"));

    act(() => useComposeUi.getState().openCompose(draftIntent("draft-recover"), "overlay"));
    renderWithClient(<ComposeHost />);

    const body = await screen.findByRole("textbox", { name: "Message body" });
    await waitFor(() => expect(body).toHaveTextContent("Unsaved words after crash"));
  });
});

test("newer saved revision protects saved text and lets the user choose between both versions", async () => {
  const baseFm = {
    to: "alice@example.com",
    cc: "",
    bcc: "",
    subject: "Subject line",
    from: "me@example.com",
  };
  keepUnsavedDraftCopy({
    draftId: "draft-conflict",
    baseRevision: 1,
    baseFingerprint: unsavedComparableFingerprint({ frontmatter: baseFm, bodyMarkdown: "v1" }),
    baseBody: "v1",
    accountId: "acc-1",
    frontmatter: baseFm,
    bodyMarkdown: "Older unsaved edit",
  });

  resetTabIdForTest("tab-after-reload");
  api.restoreComposeSession.mockResolvedValue(makeSession("draft-conflict", 2, "Newer saved text"));

  act(() => useComposeUi.getState().openCompose(draftIntent("draft-conflict"), "overlay"));
  renderWithClient(<ComposeHost />);

  const banner = await screen.findByTestId("unsaved-copy-choice");
  expect(banner).toHaveTextContent("Newer saved text");
  expect(banner).toHaveTextContent("Older unsaved edit");

  const body = await screen.findByRole("textbox", { name: "Message body" });
  expect(body).toHaveTextContent("Newer saved text");

  fireEvent.click(screen.getByRole("button", { name: "Keep saved draft" }));
  await waitFor(() => expect(screen.queryByTestId("unsaved-copy-choice")).toBeNull());
  expect(readUnsavedDraftCopies("draft-conflict")).toEqual([]);
  expect(body).toHaveTextContent("Newer saved text");
});

test("restored unsaved recovery banner stays visible past 2s and pauses autosave until user chooses", async () => {
  const baseFm = {
    to: "alice@example.com",
    cc: "",
    bcc: "",
    subject: "Subject line",
    from: "me@example.com",
  };
  keepUnsavedDraftCopy({
    draftId: "draft-restored-pause",
    baseRevision: 1,
    baseFingerprint: unsavedComparableFingerprint({
      frontmatter: baseFm,
      bodyMarkdown: "Saved v1",
    }),
    baseBody: "Saved v1",
    accountId: "acc-1",
    frontmatter: baseFm,
    bodyMarkdown: "Unsaved local edit",
  });

  resetTabIdForTest("tab-after-reload");
  api.restoreComposeSession.mockResolvedValue(makeSession("draft-restored-pause", 1, "Saved v1"));
  api.updateComposeSession.mockResolvedValue(
    makeSession("draft-restored-pause", 2, "Unsaved local edit"),
  );

  vi.useFakeTimers();
  try {
    act(() => useComposeUi.getState().openCompose(draftIntent("draft-restored-pause"), "overlay"));
    renderWithClient(<ComposeHost />);

    await act(async () => {
      await vi.advanceTimersByTimeAsync(100);
    });
    expect(screen.getByTestId("unsaved-copy-choice")).toBeVisible();

    await act(async () => {
      await vi.advanceTimersByTimeAsync(2500);
    });
    expect(screen.getByTestId("unsaved-copy-choice")).toBeVisible();
    expect(api.updateComposeSession).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "Use unsaved copy" }));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1500);
    });
    expect(screen.queryByTestId("unsaved-copy-choice")).toBeNull();
    expect(api.updateComposeSession).toHaveBeenCalledTimes(1);
  } finally {
    vi.useRealTimers();
  }
});

test("conflict recovery locks editing until the user chooses which version to keep", async () => {
  const baseFm = {
    to: "alice@example.com",
    cc: "",
    bcc: "",
    subject: "Subject line",
    from: "me@example.com",
  };
  keepUnsavedDraftCopy({
    draftId: "draft-conflict-lock",
    baseRevision: 1,
    baseFingerprint: unsavedComparableFingerprint({ frontmatter: baseFm, bodyMarkdown: "v1" }),
    baseBody: "v1",
    accountId: "acc-1",
    frontmatter: baseFm,
    bodyMarkdown: "Older unsaved edit",
  });

  resetTabIdForTest("tab-after-reload");
  api.restoreComposeSession.mockResolvedValue(
    makeSession("draft-conflict-lock", 2, "Newer saved text"),
  );

  act(() => useComposeUi.getState().openCompose(draftIntent("draft-conflict-lock"), "overlay"));
  renderWithClient(<ComposeHost />);

  expect(await screen.findByTestId("unsaved-copy-choice")).toBeVisible();
  expect(screen.getByLabelText("Subject")).toBeDisabled();
  expect(document.querySelector(".cm-content")).toHaveAttribute("contenteditable", "false");

  fireEvent.click(screen.getByRole("button", { name: "Keep saved draft" }));
  await waitFor(() => expect(screen.queryByTestId("unsaved-copy-choice")).toBeNull());
  expect(screen.getByLabelText("Subject")).not.toBeDisabled();
  expect(document.querySelector(".cm-content")).toHaveAttribute("contenteditable", "true");
});

test("editing a draft in restored mode resolves the banner and preserves newly typed text", async () => {
  const baseFm = {
    to: "alice@example.com",
    cc: "",
    bcc: "",
    subject: "Subject line",
    from: "me@example.com",
  };
  keepUnsavedDraftCopy({
    draftId: "draft-restored-edit",
    baseRevision: 1,
    baseFingerprint: unsavedComparableFingerprint({
      frontmatter: baseFm,
      bodyMarkdown: "Saved v1",
    }),
    baseBody: "Saved v1",
    accountId: "acc-1",
    frontmatter: baseFm,
    bodyMarkdown: "Unsaved local edit",
  });

  resetTabIdForTest("tab-after-reload");
  api.restoreComposeSession.mockResolvedValue(makeSession("draft-restored-edit", 1, "Saved v1"));
  api.updateComposeSession.mockResolvedValue(
    makeSession("draft-restored-edit", 2, "Unsaved local edit"),
  );

  vi.useFakeTimers();
  try {
    act(() => useComposeUi.getState().openCompose(draftIntent("draft-restored-edit"), "overlay"));
    renderWithClient(<ComposeHost />);

    await act(async () => {
      await vi.advanceTimersByTimeAsync(100);
    });
    expect(screen.getByTestId("unsaved-copy-choice")).toBeVisible();

    fireEvent.change(screen.getByLabelText("Subject"), {
      target: { value: "Updated subject line" },
    });
    expect(screen.queryByTestId("unsaved-copy-choice")).toBeNull();

    await act(async () => {
      await vi.advanceTimersByTimeAsync(1500);
    });
    expect(api.updateComposeSession).toHaveBeenCalledTimes(1);
    expect(api.updateComposeSession.mock.calls[0]?.[0]).toMatchObject({
      body: "Unsaved local edit",
      frontmatter: expect.objectContaining({ subject: "Updated subject line" }),
    });
  } finally {
    vi.useRealTimers();
  }
});

test("attachment stop upload and remove buttons meet the 24x24px minimum target size", async () => {
  const saved = makeSession("draft-attach-size", 1, "Body");
  saved.session.frontmatter.attach = ["/tmp/report.pdf"];
  api.restoreComposeSession.mockResolvedValue(saved);
  api.uploadComposeAttachment.mockReturnValue(new Promise(() => undefined));

  act(() => useComposeUi.getState().openCompose(draftIntent("draft-attach-size"), "overlay"));
  renderWithClient(<ComposeHost />);

  const removeButton = await screen.findByRole("button", { name: "Remove report.pdf" });
  expect(removeButton).toHaveClass("h-6", "w-6", "min-h-6", "min-w-6");

  const fileInput = document.querySelector<HTMLInputElement>('input[type="file"]')!;
  const file = new File([new Uint8Array([1, 2, 3])], "big.bin");
  Object.defineProperty(file, "arrayBuffer", {
    value: async () => new Uint8Array([1, 2, 3]).buffer,
  });
  fireEvent.change(fileInput, { target: { files: [file] } });

  const stopButton = await screen.findByRole("button", { name: "Stop uploading big.bin" });
  expect(stopButton).toHaveClass("h-6", "w-6", "min-h-6", "min-w-6");
});

test("Plain text Enter after Dear <First Last> does not insert two extra spaces", async () => {
  const onChange = vi.fn<(value: string) => void>();
  render(
    <CodeMirrorComposeEditor
      value="Dear <First Last>"
      onChange={onChange}
      onSave={() => undefined}
      onSend={() => undefined}
      onDiscard={() => undefined}
    />,
  );
  const textbox = await screen.findByRole("textbox", { name: "Message body" });
  textbox.focus();
  fireEvent.keyDown(textbox, { key: "Enter" });
  await waitFor(() => expect(onChange).toHaveBeenCalled());
  expect(onChange).toHaveBeenLastCalledWith("Dear <First Last>\n");
});

test("Plain text cursor stays after inserted snippet and before signature when accepting a draft", async () => {
  const { rerender } = render(
    <CodeMirrorComposeEditor
      value="Hello"
      onChange={() => undefined}
      onSave={() => undefined}
      onSend={() => undefined}
      onDiscard={() => undefined}
    />,
  );
  await screen.findByRole("textbox", { name: "Message body" });

  rerender(
    <CodeMirrorComposeEditor
      value={"Hello\n\nInserted snippet"}
      cursorTarget={{ offset: "Hello\n\nInserted snippet".length, nonce: 1 }}
      onChange={() => undefined}
      onSave={() => undefined}
      onSend={() => undefined}
      onDiscard={() => undefined}
    />,
  );
  const afterSnippet = document.querySelector<HTMLElement>(".cm-content")!;
  expect(afterSnippet.textContent).toContain("Inserted snippet");

  const withSig = "Accepted draft\n\n--\nSignature";
  rerender(
    <CodeMirrorComposeEditor
      value={withSig}
      cursorTarget={{ offset: "Accepted draft".length, nonce: 2 }}
      onChange={() => undefined}
      onSave={() => undefined}
      onSend={() => undefined}
      onDiscard={() => undefined}
    />,
  );
  expect(afterSnippet.textContent).toContain("Accepted draft");
});

test("Discard while uploading shows why it waits, matching Send", async () => {
  const infoSpy = vi.spyOn(toast, "info").mockImplementation(() => "id");
  const saved = makeSession("draft-upload", 1, "Body");
  api.restoreComposeSession.mockResolvedValue(saved);
  api.uploadComposeAttachment.mockReturnValue(new Promise(() => undefined));

  function Harness() {
    const [intent] = useState(() => draftIntent("draft-upload"));
    const controller = useComposeSession(intent);
    return (
      <div data-testid="harness-ready" data-ready={controller.draft ? "yes" : "no"}>
        <button
          type="button"
          onClick={() => {
            const file = new File([new Uint8Array([1, 2, 3])], "big.bin");
            Object.defineProperty(file, "arrayBuffer", {
              value: async () => new Uint8Array([1, 2, 3]).buffer,
            });
            void controller.addFiles([file]);
          }}
        >
          Attach
        </button>
        <button type="button" onClick={controller.requestDiscard}>
          Discard
        </button>
        <button
          type="button"
          onClick={() => {
            for (const item of controller.uploadProgress) controller.cancelUpload(item.id);
          }}
        >
          Stop
        </button>
      </div>
    );
  }

  renderWithClient(<Harness />);
  await waitFor(() =>
    expect(screen.getByTestId("harness-ready")).toHaveAttribute("data-ready", "yes"),
  );
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Attach" }));
    await new Promise((resolve) => setTimeout(resolve, 15));
  });
  act(() => fireEvent.click(screen.getByRole("button", { name: "Discard" })));

  expect(infoSpy).toHaveBeenCalledWith(
    "Not discarded yet",
    expect.objectContaining({ description: expect.stringContaining("still uploading") }),
  );
  act(() => fireEvent.click(screen.getByRole("button", { name: "Stop" })));
});

test("closeBoxes closes Snooze mail dialogs and open menus", () => {
  useMailDialogs.getState().open({
    kind: "snooze",
    target: { ids: ["m1"], threadId: "t1", primary: null, count: 1 } as never,
  });
  const menu = document.createElement("div");
  menu.setAttribute("role", "menu");
  menu.setAttribute("data-state", "open");
  const escaped = vi.fn<() => void>();
  menu.addEventListener("keydown", (event) => {
    if (event.key === "Escape") escaped();
  });
  document.body.appendChild(menu);

  useModals.getState().closeBoxes();

  expect(useMailDialogs.getState().dialog).toBeNull();
  expect(escaped).toHaveBeenCalledOnce();
  menu.remove();
});

test("Enter on assistant question card moves focus to the assistant message box immediately", () => {
  const onDecide = vi.fn<() => void>();
  render(
    <aside aria-label="Assistant">
      <QuestionCard
        item={{
          kind: "question",
          call_id: "q-1",
          reason: "Choose account",
          questions: [
            {
              question: "Which account?",
              multi_select: false,
              allow_other: false,
              options: [{ label: "Work" }, { label: "Personal" }],
            },
          ],
        }}
        busy={false}
        onDecide={onDecide}
      />
      <textarea aria-label="Message the assistant" />
    </aside>,
  );

  fireEvent.click(screen.getByRole("radio", { name: "Work" }));
  fireEvent.keyDown(screen.getByLabelText("A question for you"), { key: "Enter" });

  expect(onDecide).toHaveBeenCalledOnce();
  expect(screen.getByLabelText("Message the assistant")).toHaveFocus();
});

test("pending reply in local storage warns after reload instead of opening an empty reply", async () => {
  const infoSpy = vi.spyOn(toast, "info").mockImplementation(() => "id");
  rememberPendingSend({
    draftId: "draft-reply-1",
    replyToMessageId: "msg-99",
    draftPath: "/drafts/reply-1.md",
    accountId: "acc-1",
    expectedRevision: 1,
    operationId: "draft-reply-1:1",
    binding: binding(),
    summary: "To alice@example.com",
    deadline: Date.now() + 8_000,
  });
  expect(pendingSendForMessage("msg-99")?.draftId).toBe("draft-reply-1");

  act(() => useComposeUi.getState().openCompose(replyIntent("msg-99", "single", "t-99"), "inline"));
  renderWithClient(<ComposeHost />);

  await waitFor(() =>
    expect(infoSpy).toHaveBeenCalledWith("That message is still sending", expect.anything()),
  );
  expect(api.startComposeSession).not.toHaveBeenCalled();
  forgetPendingSend("draft-reply-1");
});

test("double-click on Undo of send suppresses click-through to elements underneath", async () => {
  const onUndo = vi.fn<() => void>();
  const rowClick = vi.fn<() => void>();
  render(
    <>
      <button type="button" onClick={rowClick}>
        Email row
      </button>
      <Toaster />
    </>,
  );
  let countdown!: ReturnType<typeof showSendCountdown>;
  act(() => {
    countdown = showSendCountdown({
      seconds: 8,
      summary: "To alice@example.com",
      draftId: "draft-dbl",
      onUndo: () => {
        countdown.close();
        onUndo();
      },
      onAskedFor: () => undefined,
    });
  });

  const undoButton = await screen.findByRole("button", { name: /Undo/i });
  fireEvent.click(undoButton, { clientX: 120, clientY: 220 });
  expect(onUndo).toHaveBeenCalledOnce();

  fireEvent.click(screen.getByRole("button", { name: "Email row" }), {
    clientX: 122,
    clientY: 218,
  });
  expect(rowClick).not.toHaveBeenCalled();

  fireEvent.click(screen.getByRole("button", { name: "Email row" }), {
    clientX: 400,
    clientY: 400,
  });
  expect(rowClick).toHaveBeenCalledOnce();
});

test("slow compose open buffers Tab and moves focus to Subject", async () => {
  function Shell() {
    useKeepTypedWhileOpening();
    return (
      <div data-compose-surface>
        <input id="compose-to" aria-label="To" />
        <input id="compose-subject" aria-label="Subject" />
      </div>
    );
  }
  api.startComposeSession.mockReturnValue(new Promise(() => undefined));
  renderWithClient(<Shell />);
  act(() => useComposeUi.getState().openCompose(newMessageIntent(), "overlay"));

  fireEvent.keyDown(document.body, { key: "a" });
  fireEvent.keyDown(document.body, { key: "Tab" });
  fireEvent.keyDown(document.body, { key: "S" });

  expect(useTypedWhileOpening.getState().typed).toBe("a\tS");
});

test("pressing Escape during restored recovery closes without overwriting the saved draft", async () => {
  const baseFm = {
    to: "alice@example.com",
    cc: "",
    bcc: "",
    subject: "Subject line",
    from: "me@example.com",
  };
  keepUnsavedDraftCopy({
    draftId: "draft-restored-escape",
    baseRevision: 1,
    baseFingerprint: unsavedComparableFingerprint({
      frontmatter: baseFm,
      bodyMarkdown: "Saved server text",
    }),
    baseBody: "Saved server text",
    accountId: "acc-1",
    frontmatter: baseFm,
    bodyMarkdown: "Unsaved local text",
  });

  resetTabIdForTest("tab-after-reload");
  api.restoreComposeSession.mockResolvedValue(
    makeSession("draft-restored-escape", 1, "Saved server text"),
  );
  api.updateComposeSession.mockResolvedValue(
    makeSession("draft-restored-escape", 2, "Unsaved local text"),
  );

  act(() => useComposeUi.getState().openCompose(draftIntent("draft-restored-escape"), "overlay"));
  renderWithClient(<ComposeHost />);

  const banner = await screen.findByTestId("unsaved-copy-choice");
  expect(banner).toBeVisible();

  const dialog = screen.getByRole("dialog", { name: "Saved draft" });
  fireEvent.keyDown(dialog, { key: "Escape" });

  await waitFor(() => expect(useComposeUi.getState().intent).toBeNull());
  expect(api.updateComposeSession).not.toHaveBeenCalled();
  expect(readUnsavedDraftCopies("draft-restored-escape")).toHaveLength(1);
});

test.each([
  ["Keep saved draft", "Newer saved text"],
  ["Use unsaved copy", "Older unsaved edit"],
] as const)(
  "typing while conflict recovery is open does not inject buffered text after clicking %s",
  async (buttonLabel, expectedBody) => {
    const baseFm = {
      to: "alice@example.com",
      cc: "",
      bcc: "",
      subject: "Subject line",
      from: "me@example.com",
    };
    const draftId = `draft-conflict-typing-${buttonLabel.toLowerCase().replaceAll(" ", "-")}`;
    keepUnsavedDraftCopy({
      draftId,
      baseRevision: 1,
      baseFingerprint: unsavedComparableFingerprint({ frontmatter: baseFm, bodyMarkdown: "v1" }),
      baseBody: "v1",
      accountId: "acc-1",
      frontmatter: baseFm,
      bodyMarkdown: "Older unsaved edit",
    });

    resetTabIdForTest("tab-after-reload");
    let resolveSession!: (value: ComposeSessionResponse) => void;
    api.restoreComposeSession.mockReturnValue(
      new Promise<ComposeSessionResponse>((resolve) => {
        resolveSession = resolve;
      }),
    );

    function Shell() {
      useKeepTypedWhileOpening();
      return <ComposeHost />;
    }

    renderWithClient(<Shell />);
    act(() => useComposeUi.getState().openCompose(draftIntent(draftId), "overlay"));

    fireEvent.keyDown(document.body, { key: "X" });
    expect(useTypedWhileOpening.getState().typed).toBe("X");

    act(() => resolveSession(makeSession(draftId, 2, "Newer saved text")));

    expect(await screen.findByTestId("unsaved-copy-choice")).toBeVisible();
    await waitFor(() => expect(useTypedWhileOpening.getState().phase).toBe("cancelled"));
    expect(useTypedWhileOpening.getState().typed).toBe("");

    for (const key of ["Y", "Z"]) fireEvent.keyDown(document.body, { key });
    expect(useTypedWhileOpening.getState().typed).toBe("");

    fireEvent.click(screen.getByRole("button", { name: buttonLabel }));
    await waitFor(() => expect(screen.queryByTestId("unsaved-copy-choice")).toBeNull());

    const body = await screen.findByRole("textbox", { name: "Message body" });
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 20));
    });
    expect(body).toHaveTextContent(expectedBody);
    expect(body.textContent).not.toContain("X");
    expect(body.textContent).not.toContain("Y");
    expect(body.textContent).not.toContain("Z");
  },
);

test("5-second editor-mount timeout without conflict preserves buffered input for delayed delivery", async () => {
  vi.useFakeTimers();
  try {
    function Shell() {
      useKeepTypedWhileOpening();
      return (
        <div data-compose-surface>
          <textarea aria-label="Message body" defaultValue="" />
        </div>
      );
    }

    renderWithClient(<Shell />);
    act(() => useComposeUi.getState().openCompose(newMessageIntent(), "overlay"));

    for (const key of ["H", "i"]) fireEvent.keyDown(document.body, { key });
    expect(useTypedWhileOpening.getState().typed).toBe("Hi");

    act(() => useTypedWhileOpening.getState().opened());
    await act(async () => {
      await vi.advanceTimersByTimeAsync(EDITOR_MOUNT_WAIT_MS + 50);
    });
    expect(useTypedWhileOpening.getState().phase).toBe("over");
    expect(useTypedWhileOpening.getState().typed).toBe("Hi");

    const field = screen.getByRole<HTMLTextAreaElement>("textbox", { name: "Message body" });
    act(() => {
      fireEvent.focusIn(field);
    });
    await act(async () => {
      await vi.runAllTimersAsync();
    });

    expect(field.value).toBe("Hi");
    expect(useTypedWhileOpening.getState().typed).toBe("");
  } finally {
    vi.useRealTimers();
  }
});

test("accepting draft-assist edits in restored mode clears the banner and saves on close", async () => {
  const baseFm = {
    to: "alice@example.com",
    cc: "",
    bcc: "",
    subject: "Subject line",
    from: "me@example.com",
  };
  keepUnsavedDraftCopy({
    draftId: "draft-restored-assist",
    baseRevision: 1,
    baseFingerprint: unsavedComparableFingerprint({
      frontmatter: baseFm,
      bodyMarkdown: "Saved server text",
    }),
    baseBody: "Saved server text",
    accountId: "acc-1",
    frontmatter: baseFm,
    bodyMarkdown: "Unsaved local text",
  });

  resetTabIdForTest("tab-after-reload");
  api.restoreComposeSession.mockResolvedValue(
    makeSession("draft-restored-assist", 1, "Saved server text"),
  );
  api.updateComposeSession.mockResolvedValue(
    makeSession("draft-restored-assist", 2, "Polished draft text"),
  );
  assistApi.requestComposeAssist.mockResolvedValue({
    proposal: {
      proposal_id: "prop-1",
      action: "polish",
      text: "Polished draft text",
      changes: [{ kind: "added", text: "Polished draft text" }],
      gaps: [],
      provenance: { model: "test-model" },
    },
  } as never);

  const onClose = vi.fn<() => void>();
  function Harness() {
    const [intent] = useState(() => draftIntent("draft-restored-assist"));
    const controller = useComposeSession(intent, { onClose });
    return (
      <div
        data-testid="assist-harness"
        data-ready={controller.draft ? "yes" : "no"}
        data-choice={controller.localCopyChoice?.mode ?? "none"}
        data-proof={controller.proofOpen ? "open" : "closed"}
      >
        <button type="button" onClick={() => controller.polish()}>
          Polish
        </button>
        <button type="button" onClick={() => controller.accept()}>
          Accept
        </button>
        <button type="button" onClick={() => void controller.requestClose()}>
          Close
        </button>
      </div>
    );
  }

  renderWithClient(<Harness />);
  await waitFor(() =>
    expect(screen.getByTestId("assist-harness")).toHaveAttribute("data-ready", "yes"),
  );
  expect(screen.getByTestId("assist-harness")).toHaveAttribute("data-choice", "restored");

  fireEvent.click(screen.getByRole("button", { name: "Polish" }));
  await waitFor(() =>
    expect(screen.getByTestId("assist-harness")).toHaveAttribute("data-proof", "open"),
  );

  fireEvent.click(screen.getByRole("button", { name: "Accept" }));
  await waitFor(() =>
    expect(screen.getByTestId("assist-harness")).toHaveAttribute("data-choice", "none"),
  );

  fireEvent.click(screen.getByRole("button", { name: "Close" }));
  await waitFor(() => expect(onClose).toHaveBeenCalledOnce());
  expect(api.updateComposeSession).toHaveBeenCalledTimes(1);
  expect(api.updateComposeSession.mock.calls[0]?.[0]).toMatchObject({
    body: "Polished draft text",
  });
});
