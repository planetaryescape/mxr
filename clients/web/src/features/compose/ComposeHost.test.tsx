import { observeWorkspace, resetWorkspaceOwnerForTest } from "@/lib/workspaceOwner";
/* @vitest-environment jsdom */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { useEffect, useRef, type ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

import { BridgeRequestError, DaemonUnavailableError } from "@/api/client";
import { TooltipProvider } from "@/components/ui/tooltip";
import { useModals } from "@/state/modalStore";
import { useUiPrefs } from "@/state/uiPrefsStore";
import { useConnectionStore } from "@/state/connectionStore";
import { runLatestUndo, useUndo } from "@/state/undoStore";
import { useLeavingDrafts, useWaitingSends } from "@/state/waitingSendsStore";
import type { ComposeSessionResponse, DraftSafetyReport } from "./api";
import { ComposeHost } from "./ComposeHost";
import { draftIntent, newMessageIntent, useComposeUi } from "./composeUiStore";
import { useKeepTypedWhileOpening, useTypedWhileOpening } from "./typedWhileOpening";

const router = vi.hoisted(() => ({
  navigate: vi.fn<(options: unknown) => Promise<void>>(),
  location: { pathname: "/m/inbox", search: {} },
}));

const api = vi.hoisted(() => ({
  rememberComposeBinding: vi.fn<typeof import("./api").rememberComposeBinding>(),
  setAutoReminder: vi.fn<(sentMessageId: string, remindAt: Date) => Promise<unknown>>(),
  cancelAutoReminder: vi.fn<(sentMessageId: string) => Promise<unknown>>(),
  cancelScheduledSend: vi.fn<(draftId: string) => Promise<unknown>>(),
  holdSend: vi.fn<(input: unknown) => Promise<unknown>>(),
  isSendHeld: vi.fn<(draftId: string) => Promise<boolean>>(),
  releaseHeldSend: vi.fn<(draftId: string) => Promise<unknown>>(),
  checkComposeSafety:
    vi.fn<(draftPath: string, accountId: string) => Promise<{ report: DraftSafetyReport }>>(),
  discardComposeSession: vi.fn<(draftPath: string) => Promise<unknown>>(),
  fetchAccounts: vi.fn<() => Promise<unknown>>(),
  fetchContactsAutocomplete: vi.fn<(query: string) => Promise<unknown[]>>(),
  refreshComposeSession: vi.fn<(draftPath: string) => Promise<unknown>>(),
  restoreComposeSession: vi.fn<(draftId: string) => Promise<unknown>>(),
  saveComposeSession:
    vi.fn<(draftPath: string, accountId: string, draftId?: string) => Promise<unknown>>(),
  scheduleComposeSession: vi.fn<
    (input: { draftPath: string; accountId: string; draftId?: string; sendAt: Date }) => Promise<{
      ok: boolean;
      draft_id: string;
      send_at: string;
    }>
  >(),
  sendComposeSession: vi.fn<typeof import("./api").sendComposeSession>(),
  startComposeSession:
    vi.fn<(kind: string, messageId?: string) => Promise<ComposeSessionResponse>>(),
  suggestComposeCollaborators:
    vi.fn<(draftPath: string, accountId: string) => Promise<{ suggestions: unknown[] }>>(),
  updateComposeSession: vi.fn<(input: unknown) => Promise<ComposeSessionResponse>>(),
  uploadComposeAttachment: vi.fn<(input: unknown) => Promise<unknown>>(),
}));

const rawApi = vi.hoisted(() => ({
  fetch: vi.fn<(path: string, init?: unknown) => Promise<unknown>>(),
}));
const accountAddresses = vi.hoisted(() => ({ addresses: [{ email: "" }] }));

const toasts = vi.hoisted(() => {
  const base = vi.fn<(message: string, options?: unknown) => string>(() => "toast-id");
  return Object.assign(base, {
    error: vi.fn<(message: string, options?: unknown) => void>(),
    success: vi.fn<(message: string, options?: unknown) => void>(),
    info: vi.fn<(message: string, options?: unknown) => void>(),
    warning: vi.fn<(message: string, options?: unknown) => void>(),
    dismiss: vi.fn<(id?: string) => void>(),
  });
});

vi.mock("@tanstack/react-router", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@tanstack/react-router")>();
  return {
    ...actual,
    useNavigate: () => router.navigate,
    useRouterState: ({
      select,
    }: {
      select: (state: { location: typeof router.location }) => unknown;
    }) => select({ location: router.location }),
  };
});

vi.mock("@/api/client", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/api/client")>()),
  ...(await import("@/test/bridge")).mockBridge(rawApi.fetch),
}));
vi.mock("@/features/accounts/api", () => ({
  fetchAccountAddresses: () => Promise.resolve({ addresses: accountAddresses.addresses }),
}));
vi.mock("./api", () => api);
vi.mock("@/features/time/api", async (importOriginal) => {
  const { fakeResolvedTime } = await import("@/features/time/testing");
  return {
    ...(await importOriginal<typeof import("@/features/time/api")>()),
    resolveTime: (input: string) => Promise.resolve(fakeResolvedTime(input)),
  };
});
vi.mock("sonner", () => ({ toast: toasts }));

function MockEditor({
  value,
  onChange,
  onSend,
  focusNonce = 0,
}: {
  value: string;
  onChange: (value: string) => void;
  onSend: () => void;
  focusNonce?: number;
}) {
  const text = useRef<HTMLTextAreaElement>(null);
  useEffect(() => {
    if (focusNonce > 0) text.current?.focus();
  }, [focusNonce]);
  return (
    <div>
      <textarea
        ref={text}
        aria-label="Message body"
        value={value}
        onChange={(event) => onChange(event.currentTarget.value)}
      />
      <button type="button" onClick={onSend}>
        Editor send hotkey
      </button>
    </div>
  );
}
vi.mock("@/features/llm/useLlmStatus", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/features/llm/useLlmStatus")>()),
  useLlmStatus: () => ({ enabled: true }),
}));
vi.mock("./tiptap/TiptapComposeEditor", () => ({ TiptapComposeEditor: MockEditor }));
vi.mock("./codemirror/CodeMirrorComposeEditor", () => ({ CodeMirrorComposeEditor: MockEditor }));

function savedSubjects(): string[] {
  return api.updateComposeSession.mock.calls.map(
    ([input]) => (input as { frontmatter: { subject: string } }).frontmatter.subject,
  );
}

const cleanReport: DraftSafetyReport = { allowed: true, verdict: "safe", issues: [] };

function originalBinding() {
  return {
    target: window.location.origin,
    workspace: {
      workspace_id: "00000000-0000-7000-8000-000000000001",
      recovery_generation: "00000000-0000-7000-8000-000000000002",
    },
  };
}
function session(overrides: Partial<ComposeSessionResponse["session"]> = {}) {
  return {
    session: {
      binding: originalBinding(),
      draftPath: "/tmp/mxr-compose.md",
      draftId: "draft-1",
      revision: 1,
      rawContent: "",
      frontmatter: {
        to: "alice@example.com",
        cc: "",
        bcc: "",
        subject: "Quarterly plan",
        from: "me@example.com",
        attach: [],
      },
      bodyMarkdown: "Numbers attached.",
      issues: [],
      accountId: "account-1",
      kind: "new",
      ...overrides,
      previewHtml: overrides.previewHtml ?? "",
    },
  } satisfies ComposeSessionResponse;
}

function renderHost(children: ReactNode = <ComposeHost />) {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  });
  return render(
    <QueryClientProvider client={queryClient}>
      <TooltipProvider>{children}</TooltipProvider>
    </QueryClientProvider>,
  );
}

function openNewMessage() {
  act(() => useComposeUi.getState().openCompose(newMessageIntent(), "overlay"));
}

const cursor = () => document.activeElement as HTMLElement | null;

async function openSendLater() {
  fireEvent.keyDown(await screen.findByRole("button", { name: "More send options" }), {
    key: "Enter",
  });
  fireEvent.click(await screen.findByRole("menuitem", { name: /Send later/ }));
}

beforeEach(() => {
  accountAddresses.addresses = [];
  resetWorkspaceOwnerForTest();
  observeWorkspace(originalBinding());
  rawApi.fetch.mockResolvedValue({ snippets: [] });
  api.holdSend.mockResolvedValue({});
  api.isSendHeld.mockResolvedValue(true);
  api.releaseHeldSend.mockResolvedValue({});
  api.fetchContactsAutocomplete.mockResolvedValue([]);
  api.suggestComposeCollaborators.mockResolvedValue({ suggestions: [] });
  api.fetchAccounts.mockResolvedValue({
    accounts: [
      {
        account_id: "account-1",
        name: "Work",
        email: "me@example.com",
        provider_kind: "fake",
        enabled: true,
        is_default: true,
        capabilities: { supports_send: true, supports_local_drafts: true },
      },
    ],
  });
  api.startComposeSession.mockResolvedValue(session());
  api.discardComposeSession.mockResolvedValue({ ok: true });
  api.checkComposeSafety.mockResolvedValue({ report: cleanReport });
  api.sendComposeSession.mockResolvedValue({
    ok: true,
    draft_id: "draft-1",
    operation_id: "draft-1:1",
    state: "accepted",
  });
  useUiPrefs.setState({ undoSendSeconds: 5 });
});

afterEach(async () => {
  cleanup();
  await act(async () => {
    for (const send of useUndo.getState().pendingSends) send.cancel();
    await new Promise((resolve) => setTimeout(resolve, 0));
  });
  act(() => useComposeUi.setState({ intent: null, expected: null, surface: "overlay" }));
  act(() => useConnectionStore.getState().setState({ daemonDown: false }));
  useUndo.setState({ lastUndo: null, earlier: [], pendingSends: [], sentAt: 0 });
  useWaitingSends.setState({ toastId: null, waiting: [], settled: [], askedFor: null });
  useLeavingDrafts.setState({ drafts: new Map() });
  vi.useRealTimers();
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 20));
  });
  vi.clearAllMocks();
});

describe("ComposeHost send safety", () => {
  test("pressing send again before the send is queued never sends twice", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    renderHost();
    openNewMessage();

    const send = await screen.findByRole("button", { name: /^Send(⌘↵|Ctrl\+Enter)$/ });
    fireEvent.click(send);
    fireEvent.keyDown(screen.getByLabelText("To"), { key: "Enter", metaKey: true });
    fireEvent.click(screen.getByRole("button", { name: "Editor send hotkey" }));
    fireEvent.click(screen.getByRole("button", { name: "Editor send hotkey" }));
    await waitFor(() =>
      expect(useWaitingSends.getState().waiting).toEqual([expect.objectContaining({ seconds: 5 })]),
    );

    await act(async () => {
      await vi.advanceTimersByTimeAsync(6000);
    });

    await waitFor(() => expect(api.sendComposeSession).toHaveBeenCalledTimes(1));
    expect(api.sendComposeSession).toHaveBeenCalledWith(
      "/tmp/mxr-compose.md",
      "account-1",
      undefined,
      1,
      "draft-1:1",
      true,
    );
    await waitFor(() => expect(toasts.success).toHaveBeenCalledWith("Message sent"));
    expect(toasts.error).not.toHaveBeenCalled();
    expect(api.checkComposeSafety).toHaveBeenCalledTimes(1);
    expect(toasts).toHaveBeenCalledTimes(1);
  });

  test("two presses in the same tick start one send", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    renderHost();
    openNewMessage();

    const editorSend = await screen.findByRole("button", { name: "Editor send hotkey" });
    act(() => {
      editorSend.click();
      editorSend.click();
    });

    await act(async () => {
      await vi.advanceTimersByTimeAsync(6000);
    });
    await waitFor(() => expect(api.sendComposeSession).toHaveBeenCalledTimes(1));
  });

  test("a key pressed while the send is checked does not change the letter", async () => {
    let checked!: () => void;
    api.checkComposeSafety.mockReturnValue(
      new Promise((resolve) => {
        checked = () => resolve({ report: cleanReport });
      }),
    );
    renderHost();
    openNewMessage();
    const subject = await screen.findByLabelText("Subject");
    expect(fireEvent.keyDown(subject, { key: "e" })).toBe(true);

    fireEvent.click(await screen.findByRole("button", { name: /^Send(⌘↵|Ctrl\+Enter)$/ }));
    await waitFor(() => expect(api.checkComposeSafety).toHaveBeenCalled());
    expect(fireEvent.keyDown(subject, { key: "e" })).toBe(false);
    expect(fireEvent.keyDown(subject, { key: "Backspace" })).toBe(false);
    expect(fireEvent.paste(subject)).toBe(false);
    expect(fireEvent.cut(subject)).toBe(false);
    expect(fireEvent.drop(subject)).toBe(false);
    expect(
      subject.dispatchEvent(
        new InputEvent("beforeinput", {
          bubbles: true,
          cancelable: true,
          inputType: "historyUndo",
        }),
      ),
    ).toBe(false);
    expect(fireEvent.click(screen.getByRole("button", { name: "Cc" }))).toBe(false);
    expect(fireEvent.keyDown(subject, { key: "Tab" })).toBe(true);

    await act(async () => checked());
    await waitFor(() => expect(useUndo.getState().pendingSends).not.toEqual([]));
    act(() => useUndo.getState().pendingSends.at(-1)?.cancel());
    await waitFor(() => expect(toasts.info).toHaveBeenCalledWith("Send cancelled"));
  });

  test("the daemon keeps its hold until the send claims it, and lets go when the send fails", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    api.sendComposeSession.mockRejectedValue(new Error("The provider said no"));
    renderHost();
    openNewMessage();
    fireEvent.click(await screen.findByRole("button", { name: /^Send(⌘↵|Ctrl\+Enter)$/ }));
    await waitFor(() => expect(useUndo.getState().pendingSends).not.toEqual([]));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(6000);
    });
    await waitFor(() => expect(api.releaseHeldSend).toHaveBeenCalledOnce());
    expect(api.sendComposeSession.mock.invocationCallOrder[0]).toBeLessThan(
      api.releaseHeldSend.mock.invocationCallOrder[0]!,
    );
    await waitFor(() =>
      expect(toasts.error).toHaveBeenCalledWith("Check if this was sent", {
        description: "The provider said no. Look in Drafts before you send it again.",
      }),
    );
  });

  test("a letter that another tab changed is not sent, and says so", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    api.sendComposeSession.mockRejectedValue(
      new BridgeRequestError(409, "expected Some(1)", "draft_revision_conflict"),
    );
    renderHost();
    openNewMessage();
    fireEvent.click(await screen.findByRole("button", { name: /^Send(⌘↵|Ctrl\+Enter)$/ }));
    await waitFor(() => expect(useUndo.getState().pendingSends).not.toEqual([]));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(6000);
    });
    await waitFor(() =>
      expect(toasts.warning).toHaveBeenCalledWith("Not sent", {
        description: "You changed this message in another tab. It is in Drafts.",
      }),
    );
    expect(toasts.error).not.toHaveBeenCalled();
  });

  test("the composer closes while the send waits, and undo brings the message back to send again", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    api.updateComposeSession.mockResolvedValue(session());
    renderHost();
    openNewMessage();

    const send = await screen.findByRole("button", { name: /^Send(⌘↵|Ctrl\+Enter)$/ });
    fireEvent.click(send);
    await waitFor(() => expect(useUndo.getState().pendingSends).not.toEqual([]));
    expect(screen.queryByRole("button", { name: /^Send(⌘↵|Ctrl\+Enter)$/ })).toBeNull();

    act(() => useUndo.getState().pendingSends.at(-1)?.cancel());
    await act(async () => {
      await vi.advanceTimersByTimeAsync(6000);
    });
    expect(api.sendComposeSession).not.toHaveBeenCalled();
    expect(toasts.info).toHaveBeenCalledWith("Send cancelled");

    const sendAgain = await screen.findByRole("button", { name: /^Send(⌘↵|Ctrl\+Enter)$/ });
    await waitFor(() => expect(sendAgain).toBeEnabled());
    fireEvent.click(sendAgain);
    await waitFor(() => expect(useUndo.getState().pendingSends).not.toEqual([]));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(6000);
    });
    await waitFor(() => expect(api.sendComposeSession).toHaveBeenCalledTimes(1));
  });

  test("a reply that is still sending does not open again, and Undo still opens it", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const reply = { key: "compose:reply:m1", title: "Reply", kind: "reply", messageId: "m1" };
    api.updateComposeSession.mockResolvedValue(session({ kind: "reply" }));
    api.startComposeSession.mockResolvedValue(session({ kind: "reply" }));
    const open = () =>
      act(() => useComposeUi.getState().openCompose({ ...reply, kind: "reply" }, "overlay"));
    renderHost();
    open();
    fireEvent.click(await screen.findByRole("button", { name: /^Send(⌘↵|Ctrl\+Enter)$/ }));
    await waitFor(() => expect(useUndo.getState().pendingSends).not.toEqual([]));

    const archiveBack = vi.fn<() => Promise<boolean>>(async () => true);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(10);
      useUndo.getState().recordUndo(archiveBack);
      await vi.advanceTimersByTimeAsync(10);
    });
    open();
    await waitFor(() => expect(useComposeUi.getState().intent).toBeNull());
    expect(useWaitingSends.getState().askedFor).toBe("draft-1");
    expect(useComposeUi.getState().lostLetter).toEqual({ typed: false, mayUndo: true });

    act(() => expect(runLatestUndo()).toBe("send"));
    expect(archiveBack).not.toHaveBeenCalled();
    const sendAgain = await screen.findByRole("button", { name: /^Send(⌘↵|Ctrl\+Enter)$/ });
    await waitFor(() => expect(sendAgain).toBeEnabled());
    fireEvent.click(sendAgain);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(6000);
    });
    await waitFor(() => expect(api.sendComposeSession).toHaveBeenCalledTimes(1));

    open();
    await waitFor(() =>
      expect(toasts.info).toHaveBeenCalledWith("That message was sent", expect.anything()),
    );
    expect(useComposeUi.getState().intent).toBeNull();
  });

  test("a send that only the page holds is cancelled when mxr is down, not sent once it is back", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    api.holdSend.mockRejectedValue(new BridgeRequestError(422, "not allowed"));
    renderHost();
    openNewMessage();

    fireEvent.click(await screen.findByRole("button", { name: /^Send(⌘↵|Ctrl\+Enter)$/ }));
    await waitFor(() => expect(useUndo.getState().pendingSends).not.toEqual([]));
    act(() => useConnectionStore.getState().setState({ daemonDown: true }));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(6000);
    });
    expect(toasts.warning).toHaveBeenCalledWith(
      "Can't send while mxr is unavailable",
      expect.anything(),
    );

    act(() => useConnectionStore.getState().setState({ daemonDown: false }));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(12_000);
    });
    expect(api.sendComposeSession).not.toHaveBeenCalled();
  });

  test.each([
    ["is already sending it", new BridgeRequestError(422, "too late"), "info", "mxr is sending it"],
    ["went down", new DaemonUnavailableError(), "warning", "mxr isn't running"],
  ] as const)(
    "a send the daemon holds is left to it when it %s",
    async (_when, error, tone, says) => {
      vi.useFakeTimers({ shouldAdvanceTime: true });
      api.isSendHeld.mockResolvedValue(false);
      api.releaseHeldSend.mockRejectedValue(error);
      renderHost();
      openNewMessage();

      fireEvent.click(await screen.findByRole("button", { name: /^Send(⌘↵|Ctrl\+Enter)$/ }));
      await waitFor(() => expect(useUndo.getState().pendingSends).not.toEqual([]));
      expect(api.holdSend).toHaveBeenCalledWith(
        expect.objectContaining({ draftId: "draft-1", expectedRevision: 1 }),
      );
      await act(async () => {
        await vi.advanceTimersByTimeAsync(6000);
      });
      await waitFor(() => expect(toasts[tone]).toHaveBeenCalledWith(says, expect.anything()));
      expect(api.sendComposeSession).not.toHaveBeenCalled();
    },
  );

  test("a letter left to mxr is not called sent, and opens once mxr no longer holds it", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    api.updateComposeSession.mockResolvedValue(session({ kind: "reply" }));
    api.startComposeSession.mockResolvedValue(session({ kind: "reply" }));
    const reply = { key: "compose:reply:m1", title: "Reply", kind: "reply", messageId: "m1" };
    const open = () =>
      act(() => useComposeUi.getState().openCompose({ ...reply, kind: "reply" }, "overlay"));
    renderHost();
    open();
    fireEvent.click(await screen.findByRole("button", { name: /^Send(⌘↵|Ctrl\+Enter)$/ }));
    await waitFor(() => expect(useUndo.getState().pendingSends).not.toEqual([]));
    api.isSendHeld.mockRejectedValue(new DaemonUnavailableError());
    api.releaseHeldSend.mockRejectedValue(new DaemonUnavailableError());
    await act(async () => {
      await vi.advanceTimersByTimeAsync(6000);
    });
    await waitFor(() =>
      expect(toasts.warning).toHaveBeenCalledWith("mxr isn't running", expect.anything()),
    );

    api.isSendHeld.mockResolvedValue(true);
    open();
    await waitFor(() =>
      expect(toasts.info).toHaveBeenCalledWith("That message is still sending", {
        id: "message-leaving",
        description: "To change it, cancel the send in Drafts.",
      }),
    );
    expect(useComposeUi.getState().intent).toBeNull();

    api.isSendHeld.mockResolvedValue(false);
    open();
    expect(await screen.findByRole("button", { name: /^Send(⌘↵|Ctrl\+Enter)$/ })).toBeTruthy();
    expect(toasts.info).not.toHaveBeenCalledWith("That message was sent", expect.anything());
  });

  test("undo stops the send the daemon holds before it says cancelled", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    let released!: () => void;
    api.releaseHeldSend.mockReturnValue(
      new Promise((resolve) => {
        released = () => resolve({ ok: true });
      }),
    );
    renderHost();
    openNewMessage();

    fireEvent.click(await screen.findByRole("button", { name: /^Send(⌘↵|Ctrl\+Enter)$/ }));
    await waitFor(() => expect(useUndo.getState().pendingSends).not.toEqual([]));
    act(() => useUndo.getState().pendingSends.at(-1)?.cancel());
    await waitFor(() => expect(api.releaseHeldSend).toHaveBeenCalledOnce());
    expect(toasts.info).not.toHaveBeenCalledWith("Send cancelled");
    await act(async () => released());
    await waitFor(() => expect(toasts.info).toHaveBeenCalledWith("Send cancelled"));
    expect(api.sendComposeSession).not.toHaveBeenCalled();
  });

  test("a send stopped outside the composer is neither sent nor called sent", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    api.isSendHeld.mockResolvedValue(false);
    api.releaseHeldSend.mockRejectedValue(new BridgeRequestError(404, "no send waiting"));
    renderHost();
    openNewMessage();
    fireEvent.click(await screen.findByRole("button", { name: /^Send(⌘↵|Ctrl\+Enter)$/ }));
    await waitFor(() => expect(useUndo.getState().pendingSends).not.toEqual([]));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(6000);
    });
    await waitFor(() => expect(toasts.warning).toHaveBeenCalledWith("Not sent", expect.anything()));
    expect(api.sendComposeSession).not.toHaveBeenCalled();
  });

  test("a stop that lands between the last check and the send says so, and is not undone", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    api.sendComposeSession.mockRejectedValue(
      new BridgeRequestError(404, "no send waiting", "send_not_scheduled"),
    );
    renderHost();
    openNewMessage();
    fireEvent.click(await screen.findByRole("button", { name: /^Send(⌘↵|Ctrl\+Enter)$/ }));
    await waitFor(() => expect(useUndo.getState().pendingSends).not.toEqual([]));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(6000);
    });
    await waitFor(() => expect(toasts.warning).toHaveBeenCalledWith("Not sent", expect.anything()));
    expect(toasts.error).not.toHaveBeenCalled();
    expect(toasts.success).not.toHaveBeenCalled();
  });

  test("an Undo that gets no answer says so, and the message goes when the answer comes", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    let answer!: () => void;
    api.releaseHeldSend.mockReturnValue(new Promise((resolve) => (answer = () => resolve({}))));
    renderHost();
    openNewMessage();
    fireEvent.click(await screen.findByRole("button", { name: /^Send(⌘↵|Ctrl\+Enter)$/ }));
    await waitFor(() => expect(useUndo.getState().pendingSends).not.toEqual([]));
    act(() => useUndo.getState().pendingSends.at(-1)!.cancel());
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1100);
    });
    expect(toasts.info).toHaveBeenCalledWith(
      "Stopping the send",
      expect.objectContaining({ description: "What you type goes into the letter." }),
    );
    const { id } = toasts.info.mock.calls.at(-1)![1] as { id: string };
    await act(async () => answer());
    await waitFor(() => expect(toasts.info).toHaveBeenCalledWith("Send cancelled"));
    expect(toasts.dismiss).toHaveBeenCalledWith(id);
  });

  test("a second press on Undo does not claim the send is under way", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    api.releaseHeldSend
      .mockResolvedValueOnce({})
      .mockRejectedValue(new BridgeRequestError(404, "no send waiting"));
    renderHost();
    openNewMessage();
    fireEvent.click(await screen.findByRole("button", { name: /^Send(⌘↵|Ctrl\+Enter)$/ }));
    await waitFor(() => expect(useUndo.getState().pendingSends).not.toEqual([]));
    const cancel = useUndo.getState().pendingSends.at(-1)!.cancel;
    act(() => {
      cancel();
      cancel();
    });
    await waitFor(() => expect(toasts.info).toHaveBeenCalledWith("Send cancelled"));
    expect(api.releaseHeldSend).toHaveBeenCalledOnce();
    expect(toasts.error).not.toHaveBeenCalled();
  });
});

describe("ComposeHost keeps what is typed while it opens", () => {
  test("typed letters run no shortcut and land in the field that gets focus", async () => {
    let open!: (value: ComposeSessionResponse) => void;
    api.startComposeSession.mockReturnValue(
      new Promise<ComposeSessionResponse>((resolve) => {
        open = resolve;
      }),
    );
    const shortcut = vi.fn<(event: KeyboardEvent) => void>();
    window.addEventListener("keydown", shortcut);
    function Shell() {
      useKeepTypedWhileOpening();
      return <ComposeHost />;
    }
    renderHost(<Shell />);
    openNewMessage();

    for (const key of ["e", "v", "a", "x", "Backspace"]) {
      fireEvent.keyDown(document.body, { key });
    }
    expect(shortcut).not.toHaveBeenCalled();
    expect(await screen.findByRole("status")).toHaveTextContent("eva");

    await act(async () => {
      const started = session();
      open({
        session: { ...started.session, frontmatter: { ...started.session.frontmatter, to: "" } },
      });
    });
    await waitFor(() => expect(screen.getByLabelText("To")).toHaveFocus());
    await waitFor(() => expect(screen.getByLabelText("To")).toHaveValue("eva"));

    fireEvent.keyDown(document.body, { key: "j" });
    expect(shortcut).toHaveBeenCalledOnce();
    window.removeEventListener("keydown", shortcut);
  });
});

test.each([
  ["wait for the letter that comes back", true, { opens: true, typed: "Z e", lost: null }],
  ["go nowhere when it is too late", false, { opens: false, typed: "", lost: {} }],
])("words typed after Undo of a send, a second click and Escape %s", async (_, inTime, outcome) => {
  useComposeUi.setState({ lostLetter: null });
  let answer!: () => void;
  const answered = new Promise<void>((resolve) => {
    answer = resolve;
  });
  api.releaseHeldSend.mockImplementation(() =>
    answered.then(() => {
      if (!inTime) throw new BridgeRequestError(422, "the send has started");
      return {};
    }),
  );
  const shortcut = vi.fn<(event: KeyboardEvent) => void>();
  window.addEventListener("keydown", shortcut);
  function Shell() {
    useKeepTypedWhileOpening();
    return <ComposeHost />;
  }
  renderHost(<Shell />);
  openNewMessage();
  fireEvent.click(await screen.findByRole("button", { name: /^Send(⌘↵|Ctrl\+Enter)$/ }));
  await waitFor(() => expect(useUndo.getState().pendingSends).not.toEqual([]));

  act(() => useUndo.getState().pendingSends.at(-1)?.cancel());
  fireEvent.pointerDown(document.body);
  fireEvent.keyDown(document.body, { key: "Escape" });
  fireEvent.keyDown(document.body, { key: "k", metaKey: true });
  for (const key of ["Z", " ", "e"]) fireEvent.keyDown(document.body, { key });
  expect(shortcut).not.toHaveBeenCalled();
  expect(useTypedWhileOpening.getState().typed).toBe("Z e");
  api.startComposeSession.mockReturnValue(new Promise<ComposeSessionResponse>(() => undefined));
  await act(async () => answer());

  await waitFor(() => expect(useComposeUi.getState().expected).toBeNull());
  const { intent, lostLetter } = useComposeUi.getState();
  const { typed } = useTypedWhileOpening.getState();
  expect({ opens: intent !== null, typed, lost: lostLetter }).toEqual(outcome);
  window.removeEventListener("keydown", shortcut);
});

describe("words typed while an Undo of a send gets no answer", () => {
  let answer!: (error?: Error) => void;
  const shortcut = vi.fn<(event: KeyboardEvent) => void>();
  const typeWords = (words: string) => {
    for (const key of words) fireEvent.keyDown(document.body, { key });
  };
  const waited = (milliseconds: number) =>
    act(async () => {
      await vi.advanceTimersByTimeAsync(milliseconds);
    });

  async function undoWithoutAnswer(waitsFor: "holdSend" | "releaseHeldSend") {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    useComposeUi.setState({ lostLetter: null });
    api[waitsFor].mockReturnValueOnce(
      new Promise((resolve, reject) => {
        answer = (error) => (error ? reject(error) : resolve({}));
      }),
    );
    function Shell() {
      useKeepTypedWhileOpening();
      return <ComposeHost />;
    }
    renderHost(<Shell />);
    openNewMessage();
    fireEvent.click(await screen.findByRole("button", { name: /^Send(⌘↵|Ctrl\+Enter)$/ }));
    await waitFor(() => expect(useUndo.getState().pendingSends).not.toEqual([]));
    api.startComposeSession.mockReturnValue(new Promise<ComposeSessionResponse>(() => undefined));
    shortcut.mockClear();
    window.addEventListener("keydown", shortcut);
    act(() => useUndo.getState().pendingSends.at(-1)?.cancel());
  }
  afterEach(() => {
    window.removeEventListener("keydown", shortcut);
    useWaitingSends.setState({ toastId: null, waiting: [], settled: [] });
  });

  test.each(["holdSend", "releaseHeldSend"] as const)(
    "wait for the letter, and the keys come back after 20 seconds (%s)",
    async (waitsFor) => {
      await undoWithoutAnswer(waitsFor);
      typeWords("bring it");
      expect(shortcut).not.toHaveBeenCalled();
      await waited(20_100);
      expect(useComposeUi.getState()).toMatchObject({ expected: null, lostLetter: {} });
      typeWords("j");
      expect(shortcut).toHaveBeenCalledOnce();

      await act(async () => answer());
      await waitFor(() => expect(useComposeUi.getState().intent).not.toBeNull());
      expect(useTypedWhileOpening.getState().typed).toBe("bring it");
      expect(useTypedWhileOpening.getState().phase).not.toBe("over");
      expect(toasts.warning).not.toHaveBeenCalled();
    },
  );

  test("wait through a refused answer that is asked for again", async () => {
    await undoWithoutAnswer("releaseHeldSend");
    typeWords("bring ");
    await act(async () => answer(new BridgeRequestError(500, "no answer")));
    typeWords("it");
    await waited(2_100);
    await waitFor(() => expect(useComposeUi.getState().intent).not.toBeNull());
    expect(useTypedWhileOpening.getState().typed).toBe("bring it");
    expect(shortcut).not.toHaveBeenCalled();
  });

  test("are shown when it was too late to stop the send", async () => {
    await undoWithoutAnswer("releaseHeldSend");
    typeWords("bring it");
    await waited(1_100);
    await act(async () => answer(new BridgeRequestError(422, "the send has started")));
    await waitFor(() =>
      expect(toasts.warning).toHaveBeenCalledWith(
        "These words are not in the letter",
        expect.objectContaining({ description: "bring it" }),
      ),
    );
  });

  test("are not promised to the letter, and are shown, when another send still waits", async () => {
    await undoWithoutAnswer("releaseHeldSend");
    act(() =>
      useWaitingSends.setState({
        toastId: "waiting",
        waiting: [
          {
            id: 99,
            summary: "To sam@example.com.",
            draftId: "other",
            seconds: 10,
            deadline: Date.now() + 10_000,
            onUndo: () => undefined,
            onAskedFor: () => undefined,
          },
        ],
      }),
    );
    typeWords("bring it");
    await waited(1_100);
    expect(toasts.info).toHaveBeenLastCalledWith(
      "Stopping the send",
      expect.objectContaining({ description: undefined }),
    );
    await act(async () => answer());
    await waitFor(() =>
      expect(toasts.warning).toHaveBeenCalledWith(
        "These words are not in the letter",
        expect.objectContaining({ description: "bring it" }),
      ),
    );
    expect(useComposeUi.getState().intent).toBeNull();
  });

  test("are shown when another letter is open by the time the answer comes", async () => {
    await undoWithoutAnswer("releaseHeldSend");
    typeWords("bring it");
    await waited(20_100);
    act(() => useComposeUi.getState().openCompose(newMessageIntent()));
    const open = useComposeUi.getState().intent;
    await act(async () => answer());
    await waitFor(() =>
      expect(toasts.info).toHaveBeenCalledWith("Send cancelled", {
        description: "The message is in Drafts.",
      }),
    );
    expect(toasts.warning).toHaveBeenCalledWith(
      "These words are not in the letter",
      expect.objectContaining({ description: "bring it" }),
    );
    expect(useComposeUi.getState().intent).toBe(open);
    expect(useTypedWhileOpening.getState().typed).toBe("");
  });
});

test("a letter that comes back after Undo of a send closes the box that was opened", async () => {
  let answer!: () => void;
  api.releaseHeldSend.mockReturnValue(new Promise((resolve) => (answer = () => resolve({}))));
  renderHost();
  openNewMessage();
  fireEvent.click(await screen.findByRole("button", { name: /^Send(⌘↵|Ctrl\+Enter)$/ }));
  await waitFor(() => expect(useUndo.getState().pendingSends).not.toEqual([]));
  act(() => useUndo.getState().pendingSends.at(-1)?.cancel());
  act(() => useModals.getState().openCommandPaletteAt("lens"));
  await act(async () => answer());

  await waitFor(() => expect(useComposeUi.getState().intent).not.toBeNull());
  expect(useModals.getState()).toMatchObject({
    commandPaletteOpen: false,
    commandPaletteMode: "all",
  });
});

test("Escape that closes a letter just back from Undo of a send protects mail from the next words", async () => {
  useComposeUi.setState({ lostLetter: null });
  function Shell() {
    useKeepTypedWhileOpening();
    return <ComposeHost />;
  }
  renderHost(<Shell />);
  openNewMessage();
  fireEvent.click(await screen.findByRole("button", { name: /^Send(⌘↵|Ctrl\+Enter)$/ }));
  await waitFor(() => expect(useUndo.getState().pendingSends).not.toEqual([]));
  api.startComposeSession.mockReturnValue(new Promise<ComposeSessionResponse>(() => undefined));
  act(() => useUndo.getState().pendingSends.at(-1)?.cancel());
  await waitFor(() => expect(useComposeUi.getState().intent).not.toBeNull());

  fireEvent.keyDown(document.body, { key: "Escape" });

  expect(useComposeUi.getState()).toMatchObject({ intent: null, lostLetter: {} });
});

test("a character typed with Option on a Mac is kept, and a shortcut with Command is not", async () => {
  vi.spyOn(navigator, "platform", "get").mockReturnValue("MacIntel");
  api.startComposeSession.mockReturnValue(new Promise<ComposeSessionResponse>(() => undefined));
  const shortcut = vi.fn<(event: KeyboardEvent) => void>();
  window.addEventListener("keydown", shortcut);
  function Shell() {
    useKeepTypedWhileOpening();
    return <ComposeHost />;
  }
  renderHost(<Shell />);
  openNewMessage();
  fireEvent.keyDown(document.body, { key: "#", altKey: true });
  fireEvent.keyDown(document.body, { key: "7" });
  fireEvent.keyDown(document.body, { key: "€", altKey: true });
  expect(shortcut).not.toHaveBeenCalled();
  expect(await screen.findByRole("status")).toHaveTextContent("#7€");
  fireEvent.keyDown(document.body, { key: "k", metaKey: true });
  expect(shortcut).toHaveBeenCalledOnce();
  window.removeEventListener("keydown", shortcut);
  vi.restoreAllMocks();
});

test("words typed before a letter is on its way stay for it, and Escape or a click cancels it", async () => {
  api.startComposeSession.mockReturnValue(new Promise<ComposeSessionResponse>(() => undefined));
  const shortcut = vi.fn<(event: KeyboardEvent) => void>();
  window.addEventListener("keydown", shortcut);
  function Shell() {
    useKeepTypedWhileOpening();
    return <ComposeHost />;
  }
  renderHost(<Shell />);
  const cancel = vi.fn<() => void>();
  const announce = () => act(() => useComposeUi.getState().expectLetter(cancel));

  announce();
  fireEvent.keyDown(document.body, { key: "Escape" });
  expect(cancel).toHaveBeenCalledOnce();
  announce();
  fireEvent.keyDown(document.body, { key: "e" });
  fireEvent.pointerDown(document.body);
  expect(cancel).toHaveBeenCalledTimes(2);
  expect(shortcut).not.toHaveBeenCalled();
  fireEvent.keyDown(document.body, { key: "j" });
  expect(shortcut).toHaveBeenCalledOnce();

  announce();
  fireEvent.keyDown(document.body, { key: "H" });
  fireEvent.keyDown(document.body, { key: "i" });
  openNewMessage();
  fireEvent.keyDown(document.body, { key: "e" });
  expect(await screen.findByRole("status")).toHaveTextContent("Hie");
  expect(shortcut).toHaveBeenCalledOnce();
  expect(cancel).toHaveBeenCalledTimes(2);
  window.removeEventListener("keydown", shortcut);
});

test("a composer that opened itself, as in Focus, leaves the page its keys", () => {
  const shortcut = vi.fn<(event: KeyboardEvent) => void>();
  window.addEventListener("keydown", shortcut);
  function Shell() {
    useKeepTypedWhileOpening();
    return <ComposeHost />;
  }
  renderHost(<Shell />);
  act(() => {
    useComposeUi
      .getState()
      .openCompose({ key: "focus", title: "Reply", kind: "new", opensItself: true }, "inline");
  });
  fireEvent.keyDown(document.body, { key: "j" });
  expect(shortcut).toHaveBeenCalledOnce();
  window.removeEventListener("keydown", shortcut);
});

describe("ComposeHost never loses typing on the way out", () => {
  beforeEach(() => {
    api.updateComposeSession.mockImplementation(async (input) => {
      const { frontmatter, body } = input as {
        frontmatter: ComposeSessionResponse["session"]["frontmatter"];
        body: string;
      };
      return session({ frontmatter, bodyMarkdown: body });
    });
  });

  test("closing inside the autosave window saves the last edit first", async () => {
    renderHost();
    openNewMessage();

    const subject = await screen.findByLabelText("Subject");
    fireEvent.change(subject, { target: { value: "Quarterly plan v2" } });
    fireEvent.click(screen.getByRole("button", { name: /close composer/i }));

    await waitFor(() => expect(screen.queryByLabelText("Subject")).not.toBeInTheDocument());
    expect(savedSubjects()).toEqual(["Quarterly plan v2"]);
    expect(toasts.success).toHaveBeenCalledWith("Saved as draft");
  });

  test("closing with a name that has no address says what the draft leaves out", async () => {
    renderHost();
    openNewMessage();
    const to = await screen.findByLabelText("To");
    fireEvent.change(to, { target: { value: "John Smith" } });
    fireEvent.keyDown(to, { key: "Tab" });
    fireEvent.click(screen.getByRole("button", { name: /close composer/i }));

    await waitFor(() => expect(screen.queryByLabelText("Subject")).not.toBeInTheDocument());
    expect(toasts.success).toHaveBeenCalledWith("Saved as draft", {
      description: "“John Smith” has no email address. Only this computer keeps it with the draft.",
    });
  });

  test("a message with nothing typed leaves no draft and says nothing", async () => {
    api.startComposeSession.mockResolvedValue(
      session({
        revision: undefined,
        bodyMarkdown: "",
        frontmatter: { to: "", cc: "", bcc: "", subject: "", from: "me@example.com", attach: [] },
      }),
    );
    renderHost();
    openNewMessage();
    await screen.findByLabelText("Subject");
    fireEvent.click(screen.getByRole("button", { name: /close composer/i }));
    await waitFor(() => expect(screen.queryByLabelText("Subject")).not.toBeInTheDocument());
    expect(savedSubjects()).toEqual([]);
    expect(api.discardComposeSession).toHaveBeenCalledTimes(1);
    expect(toasts.success).not.toHaveBeenCalled();
  });

  describe("a reply", () => {
    const replying = (kind: "reply" | "reply_all") =>
      act(() =>
        useComposeUi
          .getState()
          .openCompose(
            { key: `compose:${kind}:1`, title: "Reply", kind, messageId: "1" },
            "overlay",
          ),
      );
    const closeIt = async () => {
      fireEvent.click(screen.getByRole("button", { name: /close composer/i }));
      await waitFor(() => expect(screen.queryByLabelText("Subject")).not.toBeInTheDocument());
    };

    test.each(["reply", "reply_all"] as const)(
      "with nothing written leaves no draft: %s",
      async (kind) => {
        api.startComposeSession.mockResolvedValue(session({ kind, bodyMarkdown: "" }));
        renderHost();
        replying(kind);
        await screen.findByLabelText("Subject");
        await closeIt();
        expect(api.discardComposeSession).toHaveBeenCalledExactlyOnceWith("/tmp/mxr-compose.md", 1);
        expect(toasts.success).not.toHaveBeenCalled();
      },
    );

    test("with nothing written leaves no draft when the page goes away", async () => {
      api.startComposeSession.mockResolvedValue(session({ kind: "reply", bodyMarkdown: "" }));
      const view = renderHost();
      replying("reply");
      await screen.findByLabelText("Subject");
      view.unmount();
      expect(api.discardComposeSession).toHaveBeenCalledTimes(1);
    });

    test("with nothing written leaves no draft when the tab closes", async () => {
      api.startComposeSession.mockResolvedValue(session({ kind: "reply", bodyMarkdown: "" }));
      renderHost();
      replying("reply");
      await screen.findByLabelText("Subject");
      fireEvent(window, new Event("pagehide"));
      expect(api.discardComposeSession).toHaveBeenCalledTimes(1);
    });

    test.each([
      ["text", { bodyMarkdown: "Thanks, see you there." }],
      ["an earlier save", { bodyMarkdown: "", revision: 2 }],
    ])("with %s is kept", async (_, kept) => {
      api.startComposeSession.mockResolvedValue(session({ kind: "reply", ...kept }));
      renderHost();
      replying("reply");
      await screen.findByLabelText("Subject");
      await closeIt();
      expect(api.discardComposeSession).not.toHaveBeenCalled();
    });

    test("saved on purpose is kept, even with nothing written", async () => {
      api.startComposeSession.mockResolvedValue(session({ kind: "reply", bodyMarkdown: "" }));
      renderHost();
      replying("reply");
      fireEvent.keyDown(await screen.findByLabelText("To"), {
        key: "s",
        ctrlKey: true,
      });
      await waitFor(() => expect(toasts.success).toHaveBeenCalledWith("Draft saved locally"));
      await closeIt();
      expect(api.discardComposeSession).not.toHaveBeenCalled();
    });
  });

  test("a draft that another window changed asks which text to keep, and close says so", async () => {
    api.updateComposeSession.mockRejectedValue(
      new BridgeRequestError(
        409,
        "This draft was changed in another window",
        "draft_revision_conflict",
        {
          recovery_session: {
            draft_path: "/tmp/mxr-kept.md",
            draft_id: "draft-1",
            revision: 1,
            attachment_paths: [],
          },
        },
      ),
    );
    renderHost();
    openNewMessage();
    fireEvent.change(await screen.findByLabelText("Subject"), { target: { value: "Mine" } });
    fireEvent.click(screen.getByRole("button", { name: /close composer/i }));

    expect(await screen.findByRole("button", { name: "Keep this text" })).toBeVisible();
    expect(screen.getByRole("button", { name: "Open the saved draft" })).toBeVisible();
    expect(screen.queryByRole("button", { name: "Retry" })).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: /close composer/i }));
    await waitFor(() => expect(screen.queryByLabelText("Subject")).not.toBeInTheDocument());
    expect(toasts.success).not.toHaveBeenCalled();
    expect(toasts.info).toHaveBeenCalledWith(
      "Your text is kept, but the saved draft has other text",
      expect.anything(),
    );
  });

  describe("a draft that is gone", () => {
    const missing = (status: number, code: string) =>
      new BridgeRequestError(status, "This draft was closed in another window", code);
    const savedPaths = () =>
      api.updateComposeSession.mock.calls.map(
        ([input]) => (input as { draftPath: string }).draftPath,
      );
    const openReply = async (code: string) => {
      api.startComposeSession
        .mockResolvedValueOnce(session({ draftIntent: "reply", kind: "reply", bodyMarkdown: "" }))
        .mockResolvedValue(
          session({
            draftIntent: "reply",
            kind: "reply",
            bodyMarkdown: "",
            draftId: "draft-2",
            draftPath: "/tmp/mxr-second.md",
          }),
        );
      api.updateComposeSession.mockImplementation(async (input) => {
        const { draftPath, body } = input as { draftPath: string; body: string };
        if (draftPath !== "/tmp/mxr-second.md") throw missing(410, "draft_gone");
        return session({ draftPath, draftId: "draft-2", revision: 2, bodyMarkdown: body });
      });
      api.restoreComposeSession.mockRejectedValue(missing(404, code));
      renderHost();
      act(() => {
        useComposeUi
          .getState()
          .openCompose(
            { key: "compose:reply:m1", title: "Reply", kind: "reply", messageId: "m1" },
            "overlay",
          );
      });
      fireEvent.change(await screen.findByRole("textbox", { name: "Message body" }), {
        target: { value: "My answer" },
      });
    };
    const save = () => fireEvent.keyDown(screen.getByLabelText("To"), { key: "s", ctrlKey: true });

    test("goes on in a new draft with the text on the screen", async () => {
      await openReply("draft_not_found");
      save();
      await waitFor(() => expect(toasts.success).toHaveBeenCalledWith("Draft saved locally"));
      expect(savedPaths()).toEqual(["/tmp/mxr-compose.md", "/tmp/mxr-second.md"]);
      expect(api.startComposeSession).toHaveBeenLastCalledWith("reply", "m1", undefined);
      expect(screen.getByRole("textbox", { name: "Message body" })).toHaveValue("My answer");
      expect(toasts.error).not.toHaveBeenCalled();
    });

    test("says it was sent, sends nothing again, and keeps the text as a new draft", async () => {
      await openReply("draft_sent");
      save();
      const keep = await screen.findByRole("button", { name: "Keep as a new draft" });
      expect(screen.getByText(/already sent/)).toBeVisible();

      fireEvent.click(screen.getByRole("button", { name: "Editor send hotkey" }));
      await waitFor(() =>
        expect(toasts.error).toHaveBeenCalledWith("Already sent", expect.anything()),
      );
      expect(api.checkComposeSafety).not.toHaveBeenCalled();
      expect(api.sendComposeSession).not.toHaveBeenCalled();

      fireEvent.click(keep);
      await waitFor(() => expect(savedPaths()).toContain("/tmp/mxr-second.md"));
      await waitFor(() => expect(keep).not.toBeInTheDocument());
      expect(screen.getByRole("textbox", { name: "Message body" })).toHaveValue("My answer");
    });

    test("closing after it was sent keeps the text in a new draft", async () => {
      await openReply("draft_sent");
      fireEvent.click(screen.getByRole("button", { name: /close composer/i }));
      await waitFor(() => expect(screen.queryByLabelText("Subject")).not.toBeInTheDocument());
      expect(savedPaths()).toContain("/tmp/mxr-second.md");
      expect(toasts.success).toHaveBeenCalledWith("Your text is in a new draft", expect.anything());
    });
  });

  test("closing a saved reply that was not changed does not wait for the server", async () => {
    api.startComposeSession.mockResolvedValue(session({ kind: "reply", bodyMarkdown: "Saved" }));
    let answer: ((value: ComposeSessionResponse) => void) | undefined;
    api.restoreComposeSession.mockReturnValue(
      new Promise<ComposeSessionResponse>((resolve) => {
        answer = resolve;
      }),
    );
    renderHost();
    act(() => {
      useComposeUi
        .getState()
        .openCompose({ key: "compose:reply:m1", title: "Reply", kind: "reply" }, "overlay");
    });
    await screen.findByLabelText("To");
    fireEvent.click(screen.getByRole("button", { name: /close composer/i }));
    await waitFor(() => expect(screen.queryByLabelText("To")).not.toBeInTheDocument());
    expect(toasts.success).not.toHaveBeenCalled();
    answer?.(session({ kind: "reply", bodyMarkdown: "Saved" }));
    await waitFor(() => expect(toasts.success).toHaveBeenCalledWith("Saved as draft"));
  });

  test("an empty reply that another window has open is not deleted", async () => {
    api.startComposeSession.mockResolvedValue(session({ kind: "reply", bodyMarkdown: "" }));
    const otherWindow = new BroadcastChannel("mxr.openDrafts");
    otherWindow.addEventListener("message", ({ data }: MessageEvent<{ kind: string }>) => {
      if (data.kind === "open")
        // eslint-disable-next-line unicorn/require-post-message-target-origin -- a BroadcastChannel has no target origin
        otherWindow.postMessage({ draftId: "draft-1", editor: "other", kind: "here" });
    });
    renderHost();
    act(() => {
      useComposeUi
        .getState()
        .openCompose({ key: "compose:reply:m1", title: "Reply", kind: "reply" }, "overlay");
    });
    await screen.findByLabelText("To");
    await act(() => new Promise((resolve) => setTimeout(resolve, 30)));
    fireEvent.click(screen.getByRole("button", { name: /close composer/i }));
    await waitFor(() => expect(screen.queryByLabelText("To")).not.toBeInTheDocument());
    otherWindow.close();
    expect(api.discardComposeSession).not.toHaveBeenCalled();
  });

  test("Escape closes a reply below the email and keeps the text", async () => {
    vi.stubGlobal(
      "ResizeObserver",
      class {
        observe() {}
        disconnect() {}
      },
    );
    api.startComposeSession.mockResolvedValue(session({ kind: "reply", bodyMarkdown: "" }));
    api.updateComposeSession.mockResolvedValue(
      session({ kind: "reply", revision: 2, bodyMarkdown: "Half an answer" }),
    );
    const slot = document.createElement("div");
    slot.id = "inline-composer-slot";
    slot.scrollIntoView = () => undefined;
    document.body.append(slot);
    renderHost();
    act(() => {
      useComposeUi
        .getState()
        .openCompose({ key: "compose:reply:m1", title: "Reply", kind: "reply" }, "inline");
    });
    const body = await screen.findByRole("textbox", { name: "Message body" });
    fireEvent.change(body, { target: { value: "Half an answer" } });
    fireEvent.keyDown(body, { key: "Escape" });
    await waitFor(() => expect(body).not.toBeInTheDocument());
    slot.remove();
    vi.unstubAllGlobals();
    expect(api.updateComposeSession.mock.calls[0]?.[0]).toMatchObject({ body: "Half an answer" });
    expect(toasts.success).toHaveBeenCalledWith("Saved as draft");
  });

  test("in Focus, Escape leaves the letter and keeps it open", async () => {
    vi.stubGlobal(
      "ResizeObserver",
      class {
        observe() {}
        disconnect() {}
      },
    );
    api.startComposeSession.mockResolvedValue(session({ kind: "reply", bodyMarkdown: "" }));
    const slot = document.createElement("div");
    slot.id = "inline-composer-slot";
    slot.scrollIntoView = () => undefined;
    document.body.append(slot);
    renderHost();
    act(() => {
      useComposeUi
        .getState()
        .openCompose(
          { key: "compose:reply:m1", title: "Reply", kind: "reply", staysOnEscape: true },
          "inline",
        );
    });
    const body = await screen.findByRole("textbox", { name: "Message body" });
    act(() => body.focus());
    fireEvent.keyDown(body, { key: "Escape" });
    expect(body).not.toHaveFocus();
    expect(body).toBeInTheDocument();
    slot.remove();
    vi.unstubAllGlobals();
  });

  test("a failed save on close keeps the composer open with the text", async () => {
    api.updateComposeSession.mockRejectedValue(new Error("daemon unavailable"));
    renderHost();
    openNewMessage();

    const subject = await screen.findByLabelText("Subject");
    fireEvent.change(subject, { target: { value: "Keep me" } });
    fireEvent.click(screen.getByRole("button", { name: /close composer/i }));

    await waitFor(() =>
      expect(toasts.error).toHaveBeenCalledWith("Draft not saved, composer kept open", {
        description: "daemon unavailable",
      }),
    );
    expect(screen.getByLabelText("Subject")).toHaveValue("Keep me");
  });
});

function placeForReplies(threadId: string) {
  const slot = document.createElement("div");
  slot.id = "inline-composer-slot";
  slot.dataset.threadId = threadId;
  slot.scrollIntoView = () => undefined;
  document.body.append(slot);
  return slot;
}

describe("ComposeHost sends a letter that closes before its last save ends", () => {
  const slowSaves = () => {
    let finish!: () => void;
    const finished = new Promise<void>((resolve) => {
      finish = resolve;
    });
    let revision = 1;
    api.updateComposeSession.mockImplementation(async (input) => {
      const { frontmatter, body } = input as {
        frontmatter: ComposeSessionResponse["session"]["frontmatter"];
        body: string;
      };
      await finished;
      revision += 1;
      return session({ frontmatter, bodyMarkdown: body, revision });
    });
    return () => act(async () => finish());
  };
  const sendWithAnUnsavedWord = async () => {
    renderHost();
    openNewMessage();
    fireEvent.change(await screen.findByLabelText("Subject"), { target: { value: "One more" } });
    fireEvent.click(screen.getByRole("button", { name: /^Send(⌘↵|Ctrl\+Enter)$/ }));
    await waitFor(() => expect(api.updateComposeSession).toHaveBeenCalledOnce());
  };
  const openAnotherLetter = () => {
    api.startComposeSession.mockResolvedValue(
      session({ draftId: "draft-2", draftPath: "/tmp/mxr-compose-2.md" }),
    );
    act(() =>
      useComposeUi
        .getState()
        .openCompose({ key: "compose:new:other", title: "Other", kind: "new" }, "overlay"),
    );
  };

  test("Escape waits for the send, saves once, and does not call the letter a draft", async () => {
    const finishSaves = slowSaves();
    await sendWithAnUnsavedWord();
    fireEvent.keyDown(screen.getByLabelText("Subject"), { key: "Escape" });
    await finishSaves();
    await waitFor(() => expect(useUndo.getState().pendingSends).toHaveLength(1));
    expect(screen.queryByLabelText("Subject")).not.toBeInTheDocument();
    expect(savedSubjects()).toEqual(["One more"]);
    expect(toasts.success).not.toHaveBeenCalled();
    expect(toasts.error).not.toHaveBeenCalled();
  });

  test("another letter that opens does not stop the send", async () => {
    const finishSaves = slowSaves();
    await sendWithAnUnsavedWord();
    openAnotherLetter();
    await finishSaves();
    await waitFor(() => expect(useUndo.getState().pendingSends).toHaveLength(1));
    expect(toasts.error).not.toHaveBeenCalled();
    expect(useComposeUi.getState().intent?.key).toBe("compose:new:other");
  });

  test("a question about a letter that is gone from the page says that it was not sent", async () => {
    api.checkComposeSafety.mockResolvedValue({
      report: {
        allowed: false,
        verdict: "warn",
        issues: [{ code: "missing_attachment", severity: "warning", message: "No file" }],
      } as unknown as DraftSafetyReport,
    });
    const finishSaves = slowSaves();
    await sendWithAnUnsavedWord();
    openAnotherLetter();
    await finishSaves();
    await waitFor(() =>
      expect(toasts.warning).toHaveBeenCalledWith(
        "Not sent yet",
        expect.objectContaining({ description: expect.stringContaining("Open it in Drafts") }),
      ),
    );
    expect(useUndo.getState().pendingSends).toEqual([]);
  });

  test("a save that fails after Escape keeps the letter open and gives the reason", async () => {
    let fail!: () => void;
    api.updateComposeSession.mockReturnValue(
      new Promise((_, reject) => {
        fail = () => reject(new Error("disk full"));
      }),
    );
    await sendWithAnUnsavedWord();
    fireEvent.keyDown(screen.getByLabelText("Subject"), { key: "Escape" });
    await act(async () => fail());
    await waitFor(() =>
      expect(toasts.error).toHaveBeenCalledExactlyOnceWith(
        "Not sent, because it isn't saved",
        expect.objectContaining({ description: "disk full", duration: Infinity }),
      ),
    );
    expect(screen.getByLabelText("Subject")).toHaveValue("One more");
  });

  test("a reply never shows under the next email, and comes back when its save fails", async () => {
    vi.stubGlobal(
      "ResizeObserver",
      class {
        observe() {}
        disconnect() {}
      },
    );
    let fail!: () => void;
    api.updateComposeSession.mockReturnValue(
      new Promise((_, reject) => {
        fail = () => reject(new Error("disk full"));
      }),
    );
    api.startComposeSession.mockResolvedValue(session({ kind: "reply" }));
    const firstEmail = placeForReplies("t1");
    renderHost();
    act(() =>
      useComposeUi
        .getState()
        .openCompose({ key: "compose:reply:m1", title: "Reply", kind: "reply" }, "inline"),
    );
    fireEvent.change(await screen.findByRole("textbox", { name: "Message body" }), {
      target: { value: "Yes" },
    });
    fireEvent.click(screen.getByRole("button", { name: /^Send(⌘↵|Ctrl\+Enter)$/ }));
    await waitFor(() => expect(api.updateComposeSession).toHaveBeenCalledOnce());
    firstEmail.remove();
    const nextEmail = placeForReplies("t2");
    await waitFor(() =>
      expect(screen.queryByRole("textbox", { name: "Message body" })).not.toBeInTheDocument(),
    );
    expect(nextEmail).toBeEmptyDOMElement();
    await act(async () => fail());
    const body = await screen.findByRole("textbox", { name: "Message body" });
    expect(body).toHaveValue("Yes");
    expect(nextEmail).not.toContainElement(body);
    expect(body).toHaveFocus();
    nextEmail.remove();
    vi.unstubAllGlobals();
  });

  test("an empty reply that is being sent is not thrown away", async () => {
    let checked!: () => void;
    api.checkComposeSafety.mockReturnValue(
      new Promise((resolve) => {
        checked = () => resolve({ report: cleanReport });
      }),
    );
    api.startComposeSession.mockResolvedValue(session({ kind: "reply", bodyMarkdown: "" }));
    renderHost();
    act(() =>
      useComposeUi
        .getState()
        .openCompose(
          { key: "compose:reply:1", title: "Reply", kind: "reply", messageId: "1" },
          "overlay",
        ),
    );
    fireEvent.click(await screen.findByRole("button", { name: /^Send(⌘↵|Ctrl\+Enter)$/ }));
    await waitFor(() => expect(api.checkComposeSafety).toHaveBeenCalled());
    fireEvent.click(screen.getByRole("button", { name: /close composer/i }));
    await act(async () => checked());
    await waitFor(() => expect(useUndo.getState().pendingSends).toHaveLength(1));
    expect(api.discardComposeSession).not.toHaveBeenCalled();
  });
});

describe("ComposeHost after a send that mxr stopped", () => {
  const NOT_SENT = "Not sent, because it isn't saved";
  const saves = (fails: () => boolean) => {
    let revision = 1;
    api.updateComposeSession.mockImplementation(async (input) => {
      if (fails()) throw new Error("disk full");
      const { frontmatter, body } = input as {
        frontmatter: ComposeSessionResponse["session"]["frontmatter"];
        body: string;
      };
      revision += 1;
      return session({ frontmatter, bodyMarkdown: body, revision });
    });
  };
  const sendThatFailsToSave = async () => {
    let failing = true;
    saves(() => failing);
    renderHost();
    openNewMessage();
    fireEvent.change(await screen.findByLabelText("Subject"), { target: { value: "One more" } });
    fireEvent.click(screen.getByRole("button", { name: /^Send(⌘↵|Ctrl\+Enter)$/ }));
    await waitFor(() => expect(toasts.error).toHaveBeenCalledWith(NOT_SENT, expect.anything()));
    failing = false;
    const options = toasts.error.mock.calls.find(([message]) => message === NOT_SENT)?.[1];
    return (options as { id: string }).id;
  };

  test("the next Send takes the old message away", async () => {
    const id = await sendThatFailsToSave();
    expect(toasts.dismiss).not.toHaveBeenCalledWith(id);
    fireEvent.click(screen.getByRole("button", { name: /^Send(⌘↵|Ctrl\+Enter)$/ }));
    await waitFor(() => expect(useUndo.getState().pendingSends).toHaveLength(1));
    expect(toasts.dismiss).toHaveBeenCalledWith(id);
  });

  test("a discarded letter leaves no Retry", async () => {
    const id = await sendThatFailsToSave();
    fireEvent.keyDown(screen.getByRole("button", { name: "More compose actions" }), {
      key: "Enter",
    });
    fireEvent.click(await screen.findByRole("menuitem", { name: /Discard/ }));
    fireEvent.click(await screen.findByRole("button", { name: /^Discard/ }));
    await waitFor(() => expect(toasts.success).toHaveBeenCalledWith("Draft discarded"));
    expect(toasts.dismiss).toHaveBeenCalledWith(id);
  });

  test("a letter that closes as a saved draft leaves no Retry", async () => {
    const id = await sendThatFailsToSave();
    fireEvent.click(screen.getByRole("button", { name: /close composer/i }));
    await waitFor(() => expect(useComposeUi.getState().intent).toBeNull());
    expect(toasts.dismiss).toHaveBeenCalledWith(id);
  });

  test("the message stays while another letter is open, and goes when its own letter opens", async () => {
    const id = await sendThatFailsToSave();
    api.startComposeSession.mockResolvedValue(session({ draftId: "draft-2" }));
    act(() =>
      useComposeUi
        .getState()
        .openCompose({ key: "compose:new:other", title: "Other", kind: "new" }, "overlay"),
    );
    await screen.findByLabelText("Subject");
    expect(toasts.dismiss).not.toHaveBeenCalledWith(id);
    api.restoreComposeSession.mockResolvedValue(session());
    act(() => useComposeUi.getState().openCompose(draftIntent("draft-1"), "overlay"));
    await waitFor(() => expect(toasts.dismiss).toHaveBeenCalledWith(id));
  });

  test("the cursor goes back to the letter after a failed save", async () => {
    await sendThatFailsToSave();
    await waitFor(() =>
      expect(screen.getByRole("textbox", { name: "Message body" })).toHaveFocus(),
    );
  });

  test("the cursor goes back to the letter after a question that is closed", async () => {
    api.checkComposeSafety.mockResolvedValue({
      report: {
        allowed: true,
        verdict: "warn",
        issues: [
          { code: "missing_attachment", severity: "warning", message: "Mentions an attachment" },
        ],
      },
    });
    renderHost();
    openNewMessage();
    fireEvent.click(await screen.findByRole("button", { name: /^Send(⌘↵|Ctrl\+Enter)$/ }));
    fireEvent.keyDown(await screen.findByRole("alertdialog"), { key: "Escape" });
    await waitFor(() =>
      expect(screen.getByRole("textbox", { name: "Message body" })).toHaveFocus(),
    );
    expect(useUndo.getState().pendingSends).toEqual([]);
  });

  test.each(["Signature", "Browse signatures…"])(
    "Escape on %s closes the list of signatures, keeps the letter and puts the cursor back",
    async (name) => {
      renderHost();
      openNewMessage();
      const signatures = await screen.findByRole("button", { name: "Signature" });
      fireEvent.click(signatures);
      expect(signatures).toHaveAttribute("aria-expanded", "true");
      const inTheList = screen.getByRole("button", { name });
      inTheList.focus();
      fireEvent.keyDown(inTheList, { key: "Escape" });
      await waitFor(() => expect(signatures).toHaveAttribute("aria-expanded", "false"));
      expect(screen.getByRole("textbox", { name: "Message body" })).toHaveFocus();
      expect(useComposeUi.getState().intent).not.toBeNull();
    },
  );

  test("the cursor goes back to the letter after Send later is closed", async () => {
    renderHost();
    openNewMessage();
    await openSendLater();
    const time = await screen.findByLabelText("Or type a time");
    await waitFor(() => expect(time.closest("[role=dialog]")).toContainElement(cursor()));
    fireEvent.keyDown(time, { key: "Escape" });
    await waitFor(() =>
      expect(screen.getByRole("textbox", { name: "Message body" })).toHaveFocus(),
    );
  });
});

describe("ComposeHost send confirmation", () => {
  const warnReport: DraftSafetyReport = {
    allowed: true,
    verdict: "warn",
    issues: [
      { code: "missing_attachment", severity: "warning", message: "Mentions an attachment" },
    ],
  };
  const blockedReport: DraftSafetyReport = {
    allowed: false,
    verdict: "blocked",
    issues: [
      {
        code: "wrong_recipient",
        severity: "blocker",
        message: "alice@example.com has never received this thread",
        override_token: "tok-1",
      },
    ],
  };

  beforeEach(() => {
    useUiPrefs.setState({ undoSendSeconds: 0 });
    api.updateComposeSession.mockImplementation(async (input) => {
      const { frontmatter, body } = input as {
        frontmatter: ComposeSessionResponse["session"]["frontmatter"];
        body: string;
      };
      return session({ frontmatter, bodyMarkdown: body });
    });
  });

  test("states recipients, sender and verdict before a warned send", async () => {
    api.startComposeSession.mockResolvedValue(
      session({
        frontmatter: {
          to: "alice@example.com",
          cc: "bob@example.com",
          bcc: "",
          subject: "Quarterly plan",
          from: "me@example.com",
          attach: [],
        },
      }),
    );
    api.checkComposeSafety.mockResolvedValue({ report: warnReport });
    renderHost();
    openNewMessage();

    fireEvent.click(await screen.findByRole("button", { name: /^Send(⌘↵|Ctrl\+Enter)$/ }));
    const dialog = await screen.findByRole("alertdialog");

    expect(dialog).toHaveTextContent("Warning");
    expect(dialog).toHaveTextContent("From me@example.com");
    const recipients = screen.getByLabelText("Recipients");
    expect(recipients).toHaveTextContent("Toalice@example.com");
    expect(recipients).toHaveTextContent("Ccbob@example.com");
    expect(dialog).toHaveTextContent("Mentions an attachment");

    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    await waitFor(() => expect(api.sendComposeSession).toHaveBeenCalledTimes(1));
    expect(api.sendComposeSession.mock.calls[0]?.[2]).toBeUndefined();
  });

  test("a blocked draft only sends after an explicit override", async () => {
    api.checkComposeSafety.mockResolvedValue({ report: blockedReport });
    renderHost();
    openNewMessage();

    fireEvent.click(await screen.findByRole("button", { name: /^Send(⌘↵|Ctrl\+Enter)$/ }));
    const dialog = await screen.findByRole("alertdialog");
    expect(dialog).toHaveTextContent("Blocked");

    const sendAnyway = screen.getByRole("button", { name: "Send anyway" });
    expect(sendAnyway).toBeDisabled();
    fireEvent.keyDown(dialog, { key: "Enter" });
    expect(api.sendComposeSession).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("checkbox", { name: /override the block/i }));
    fireEvent.click(sendAnyway);

    await waitFor(() => expect(api.sendComposeSession).toHaveBeenCalledTimes(1));
    expect(api.sendComposeSession.mock.calls[0]?.[2]).toBe("tok-1");
  });
});

describe("ComposeHost send later", () => {
  test("three rapid Enters schedule the message once", async () => {
    let finishSchedule: (() => void) | undefined;
    api.scheduleComposeSession.mockImplementation(
      () =>
        new Promise((resolve) => {
          finishSchedule = () =>
            resolve({ ok: true, draft_id: "stored-once", send_at: new Date().toISOString() });
        }),
    );
    renderHost();
    openNewMessage();

    await openSendLater();
    const field = await screen.findByLabelText("Or type a time");
    fireEvent.change(field, { target: { value: "in 2 hours" } });
    await waitFor(() => expect(screen.getByRole("status")).toHaveTextContent(/in 2 hours$/));

    fireEvent.keyDown(field, { key: "Enter" });
    fireEvent.keyDown(field, { key: "Enter" });
    fireEvent.keyDown(field, { key: "Enter" });

    await waitFor(() => expect(api.scheduleComposeSession).toHaveBeenCalledTimes(1));
    await act(async () => finishSchedule?.());
    await waitFor(() =>
      expect(toasts.success).toHaveBeenCalledWith(
        expect.stringMatching(/^Send scheduled for /),
        expect.anything(),
      ),
    );
    expect(api.scheduleComposeSession).toHaveBeenCalledTimes(1);
  });
});

describe("saved draft discard preview", () => {
  test("a clean restored draft waits for confirmation, and Cancel keeps it", async () => {
    api.restoreComposeSession.mockResolvedValue(
      session({ draftId: "confirmed-draft", revision: 1 }),
    );
    renderHost();
    act(() => useComposeUi.getState().openCompose(draftIntent("confirmed-draft"), "overlay"));
    await screen.findByLabelText("Subject");
    fireEvent.keyDown(screen.getByRole("button", { name: "More compose actions" }), {
      key: "Backspace",
      metaKey: true,
    });
    expect(
      await screen.findByText(/draft and its attachments, here and in your mail account/),
    ).toBeVisible();
    expect(api.discardComposeSession).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(api.discardComposeSession).not.toHaveBeenCalled();
    expect(screen.getByLabelText("Subject")).toBeVisible();
  });

  test.each([
    ["Cancel", () => fireEvent.click(screen.getByRole("button", { name: "Cancel" }))],
    ["Escape", () => fireEvent.keyDown(screen.getByRole("alertdialog"), { key: "Escape" })],
    ["n", () => fireEvent.keyDown(screen.getByRole("alertdialog"), { key: "n" })],
  ])("keeping the draft with %s puts the cursor back in the text", async (_name, keepDraft) => {
    api.restoreComposeSession.mockResolvedValue(session({ draftId: "kept-draft", revision: 1 }));
    renderHost();
    act(() => useComposeUi.getState().openCompose(draftIntent("kept-draft"), "overlay"));
    await screen.findByLabelText("Subject");
    fireEvent.keyDown(screen.getByRole("button", { name: "More compose actions" }), {
      key: "Backspace",
      metaKey: true,
    });
    await screen.findByText("Discard draft?");
    keepDraft();
    await waitFor(() =>
      expect(screen.getByRole("textbox", { name: "Message body" })).toHaveFocus(),
    );
  });

  test("nothing is saved again while mxr discards the draft", async () => {
    api.restoreComposeSession.mockResolvedValue(session({ draftId: "slow-discard", revision: 1 }));
    let answer!: (value: unknown) => void;
    api.discardComposeSession.mockReturnValue(
      new Promise((resolve) => {
        answer = resolve;
      }),
    );
    renderHost();
    act(() => useComposeUi.getState().openCompose(draftIntent("slow-discard"), "overlay"));
    fireEvent.change(await screen.findByLabelText("Subject"), { target: { value: "Last words" } });
    fireEvent.keyDown(screen.getByRole("button", { name: "More compose actions" }), {
      key: "Backspace",
      metaKey: true,
    });
    await screen.findByText("Discard draft?");
    fireEvent.click(screen.getByRole("button", { name: /^Discard/ }));
    await waitFor(() => expect(api.discardComposeSession).toHaveBeenCalledOnce());
    const saves = api.updateComposeSession.mock.calls.length;
    await act(() => new Promise((resolve) => setTimeout(resolve, 1_500)));
    expect(api.updateComposeSession.mock.calls).toHaveLength(saves);
    await act(async () => answer({ ok: true }));
    await waitFor(() => expect(screen.queryByLabelText("Subject")).not.toBeInTheDocument());
    expect(api.updateComposeSession.mock.calls).toHaveLength(saves);
  });

  test("editor deletion chords never ask to delete a saved draft", async () => {
    api.restoreComposeSession.mockResolvedValue(
      session({ draftId: "editing-delete", revision: 1 }),
    );
    renderHost();
    act(() => useComposeUi.getState().openCompose(draftIntent("editing-delete"), "overlay"));
    const subject = await screen.findByLabelText("Subject");
    fireEvent.keyDown(subject, { key: "Backspace", metaKey: true });
    fireEvent.keyDown(screen.getByRole("textbox", { name: "Message body" }), {
      key: "Backspace",
      ctrlKey: true,
    });
    expect(screen.queryByText("Discard draft?")).not.toBeInTheDocument();
    expect(api.discardComposeSession).not.toHaveBeenCalled();
  });
});
