/* @vitest-environment jsdom */
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, renderHook, waitFor } from "@testing-library/react";
import { useRef, useState, type ReactNode } from "react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { toast } from "sonner";
import { observeWorkspace, resetWorkspaceOwnerForTest } from "@/lib/workspaceOwner";
import { hearOtherWindows, type SendNews } from "@/state/sendNews";
import { useUiPrefs } from "@/state/uiPrefsStore";
import { archiveMessages } from "@/features/mailbox/api";
import { draftFromSession, type ComposeDraftState } from "./composeDraft";
import { useComposeSend } from "./useComposeSend";
import {
  cancelScheduledSend,
  checkComposeSafety,
  scheduleComposeSession,
  sendComposeSession,
} from "../api";
import { emitSendEvent } from "./sendEvents";

vi.mock("../api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../api")>()),
  cancelScheduledSend: vi.fn<typeof import("../api").cancelScheduledSend>(),
  checkComposeSafety: vi
    .fn<typeof import("../api").checkComposeSafety>()
    .mockResolvedValue({ report: { allowed: true, verdict: "safe", issues: [] } }),
  scheduleComposeSession: vi.fn<typeof import("../api").scheduleComposeSession>(),
  sendComposeSession: vi.fn<typeof import("../api").sendComposeSession>(),
}));
vi.mock("@/features/drafts/sendOutcomes", () => ({
  prepareReviewedSend: vi.fn<typeof import("@/features/drafts/sendOutcomes").prepareReviewedSend>(
    async (reference: import("@/features/drafts/sendOutcomes").SendReference) => reference,
  ),
  retainSendReference: vi.fn<typeof import("@/features/drafts/sendOutcomes").retainSendReference>(),
}));
vi.mock("@/features/promises/api", () => ({
  detectComposePromises: vi
    .fn<typeof import("@/features/promises/api").detectComposePromises>()
    .mockRejectedValue(new Error("no model needed")),
}));
vi.mock("@/features/mailbox/api", () => ({
  archiveMessages: vi.fn<typeof import("@/features/mailbox/api").archiveMessages>(),
}));
vi.mock("./sendEvents", async (importOriginal) => ({
  ...(await importOriginal<typeof import("./sendEvents")>()),
  emitSendEvent: vi.fn<typeof import("./sendEvents").emitSendEvent>(),
}));
vi.mock("sonner", () => ({
  toast: {
    info: vi.fn<typeof import("sonner").toast.info>(),
    success: vi.fn<typeof import("sonner").toast.success>(),
    error: vi.fn<typeof import("sonner").toast.error>(),
    dismiss: vi.fn<typeof import("sonner").toast.dismiss>(),
  },
}));

beforeEach(() => {
  resetWorkspaceOwnerForTest();
  useUiPrefs.setState({ undoSendSeconds: 0 });
});
afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

function approvedDraft() {
  const binding = {
    target: window.location.origin,
    workspace: { workspace_id: "send-owner", recovery_generation: "send-generation" },
  };
  observeWorkspace(binding);
  return draftFromSession({
    binding,
    draftPath: "/isolated/waiting.md",
    draftId: "waiting-draft",
    revision: 2,
    accountId: "synthetic-account",
    rawContent: "",
    bodyMarkdown: "Approved reply",
    previewHtml: "",
    issues: [],
    frontmatter: {
      from: "me@example.com",
      to: "synthetic@example.com",
      cc: "",
      bcc: "",
      subject: "Approved",
      attach: [],
    },
  });
}

test("a deferred approved send shows waiting without claiming sent, archiving, or closing", async () => {
  const initial = approvedDraft();
  const retryAt = "2026-10-26T12:15:00Z";
  vi.mocked(sendComposeSession).mockResolvedValue({
    ok: true,
    draft_id: "waiting-draft",
    state: "waiting",
    operation_id: "waiting-draft:2",
    retry_at: retryAt,
  });
  const finished = vi.fn<() => void>();
  const onSent = vi.fn<() => void>();
  const navigate = vi.fn<() => Promise<void>>(async () => undefined);
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  });
  const wrapper = ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={client}>{children}</QueryClientProvider>
  );
  const hook = renderHook(
    () => {
      const [draft, setDraft] = useState<ComposeDraftState | null>(initial);
      const draftRef = useRef(draft);
      return useComposeSend({
        intent: { key: "reply:source", kind: "reply", title: "Reply", messageId: "source" },
        options: { onSent },
        navigate,
        queryClient: client,
        draftRef,
        setDraft,
        saveCurrentDraft: async () => undefined,
        isCurrentDraftSaved: () => true,
        markSessionFinished: finished,
        markSendAttempted: vi.fn<() => void>(),
        onValidationBlocked: vi.fn<() => void>(),
        uploadsRef: { current: null },
      });
    },
    { wrapper },
  );
  act(() => hook.result.current.requestSendAndArchive());
  await waitFor(() =>
    expect(toast.info).toHaveBeenCalledWith(
      "Waiting for the mail provider",
      expect.objectContaining({ description: expect.stringContaining(retryAt) }),
    ),
  );
  expect(sendComposeSession).toHaveBeenCalledTimes(1);
  expect(toast.success).not.toHaveBeenCalled();
  expect(archiveMessages).not.toHaveBeenCalled();
  expect(finished).not.toHaveBeenCalled();
  expect(onSent).not.toHaveBeenCalled();
  expect(navigate).not.toHaveBeenCalled();
  expect(emitSendEvent).not.toHaveBeenCalledWith(expect.objectContaining({ kind: "sent" }));
});

test("a save that fails sends nothing, gives the reason once, and offers Retry", async () => {
  const initial = approvedDraft();
  let diskFull = true;
  const saved = vi.fn<() => Promise<undefined>>(async () => {
    if (diskFull) throw new Error("disk full");
    return undefined;
  });
  vi.mocked(sendComposeSession).mockResolvedValue({
    ok: true,
    draft_id: "waiting-draft",
    state: "waiting",
    operation_id: "waiting-draft:2",
  });
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  });
  const hook = renderHook(
    () => {
      const [draft, setDraft] = useState<ComposeDraftState | null>(initial);
      const draftRef = useRef(draft);
      return useComposeSend({
        intent: { key: "reply:source", kind: "reply", title: "Reply", messageId: "source" },
        options: { onSent: () => undefined },
        navigate: async () => undefined,
        queryClient: client,
        draftRef,
        setDraft,
        saveCurrentDraft: saved,
        isCurrentDraftSaved: () => !diskFull,
        markSessionFinished: () => undefined,
        markSendAttempted: () => undefined,
        onValidationBlocked: () => undefined,
        uploadsRef: { current: null },
      });
    },
    {
      wrapper: ({ children }: { children: ReactNode }) => (
        <QueryClientProvider client={client}>{children}</QueryClientProvider>
      ),
    },
  );
  act(() => hook.result.current.requestSend());
  await waitFor(() => expect(toast.error).toHaveBeenCalledOnce());
  expect(toast.error).toHaveBeenCalledWith(
    "Not sent, because it isn't saved",
    expect.objectContaining({ description: "disk full" }),
  );
  expect(sendComposeSession).not.toHaveBeenCalled();

  diskFull = false;
  const action = vi.mocked(toast.error).mock.calls[0]?.[1]?.action;
  await act(async () => {
    if (action && typeof action === "object" && "onClick" in action)
      action.onClick(new MouseEvent("click") as never);
  });
  await waitFor(() => expect(sendComposeSession).toHaveBeenCalledOnce());
});

test("no way to send leaves while a file uploads, and each says why", async () => {
  const saved = vi.fn<() => Promise<undefined>>(async () => undefined);
  const uploadsRef = { current: Promise.resolve() as Promise<void> | null };
  const client = new QueryClient();
  const hook = renderHook(
    () => {
      const [draft, setDraft] = useState<ComposeDraftState | null>(approvedDraft);
      return useComposeSend({
        intent: { key: "reply:source", kind: "reply", title: "Reply", messageId: "source" },
        options: {},
        navigate: async () => undefined,
        queryClient: client,
        draftRef: useRef(draft),
        setDraft,
        saveCurrentDraft: saved,
        isCurrentDraftSaved: () => true,
        markSessionFinished: () => undefined,
        markSendAttempted: () => undefined,
        onValidationBlocked: () => undefined,
        uploadsRef,
      });
    },
    {
      wrapper: ({ children }: { children: ReactNode }) => (
        <QueryClientProvider client={client}>{children}</QueryClientProvider>
      ),
    },
  );
  const tomorrow = new Date(Date.now() + 86_400_000);
  const { requestSend, requestSendAndArchive, requestSendAndRemind, requestSendLater } =
    hook.result.current;
  const ways = [
    requestSend,
    requestSendAndArchive,
    () => requestSendAndRemind(tomorrow, "tomorrow"),
    requestSendLater,
    () => void hook.result.current.scheduleSend(tomorrow),
  ];
  for (const send of ways) {
    vi.mocked(toast.info).mockClear();
    act(send);
    expect(toast.info).toHaveBeenCalledExactlyOnceWith(
      expect.stringMatching(/^Not (sent|scheduled) yet$/),
      expect.objectContaining({ description: expect.stringContaining("still uploading") }),
    );
  }
  expect(saved).not.toHaveBeenCalled();
  expect(hook.result.current.sendLaterOpen).toBe(false);
  expect(hook.result.current.sendLocked).toBe(false);

  uploadsRef.current = null;
  act(() => hook.result.current.requestSend());
  await waitFor(() => expect(saved).toHaveBeenCalledOnce());
});

test("beforeunload warns while safety check runs after Send", async () => {
  let finishCheck!: (value: { report: { allowed: boolean; verdict: string; issues: [] } }) => void;
  vi.mocked(checkComposeSafety).mockReturnValueOnce(
    new Promise((resolve) => {
      finishCheck = resolve;
    }) as never,
  );
  vi.mocked(sendComposeSession).mockResolvedValue({
    ok: true,
    draft_id: "waiting-draft",
    state: "waiting",
    operation_id: "waiting-draft:2",
  });
  const client = new QueryClient();
  const hook = renderHook(
    () => {
      const [draft, setDraft] = useState<ComposeDraftState | null>(approvedDraft);
      return useComposeSend({
        intent: { key: "reply:source", kind: "reply", title: "Reply", messageId: "source" },
        options: {},
        navigate: async () => undefined,
        queryClient: client,
        draftRef: useRef(draft),
        setDraft,
        saveCurrentDraft: async () => undefined,
        isCurrentDraftSaved: () => true,
        markSessionFinished: () => undefined,
        markSendAttempted: () => undefined,
        onValidationBlocked: () => undefined,
        uploadsRef: { current: null },
      });
    },
    {
      wrapper: ({ children }: { children: ReactNode }) => (
        <QueryClientProvider client={client}>{children}</QueryClientProvider>
      ),
    },
  );

  act(() => hook.result.current.requestSend());
  await waitFor(() => expect(hook.result.current.checkingSafety).toBe(true));

  const unload = new Event("beforeunload", { cancelable: true });
  window.dispatchEvent(unload);
  expect(unload.defaultPrevented).toBe(true);

  await act(async () => {
    finishCheck({ report: { allowed: true, verdict: "safe", issues: [] } });
  });
});

test("scheduling a send and cancelling from the toast both refresh drafts, scheduled sends, and other windows", async () => {
  const tomorrow = new Date(Date.now() + 86_400_000);
  vi.mocked(scheduleComposeSession).mockResolvedValue({
    ok: true,
    draft_id: "waiting-draft",
    send_at: tomorrow.toISOString(),
    cleanup_warnings: [],
  });
  vi.mocked(cancelScheduledSend).mockResolvedValue({ ok: true });
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  });
  const invalidateQueries = vi.spyOn(client, "invalidateQueries");
  const heard = vi.fn<(news: SendNews) => void>();
  const stopHearing = hearOtherWindows(heard);
  try {
    const onSent = vi.fn<() => void>();
    const hook = renderHook(
      () => {
        const [draft, setDraft] = useState<ComposeDraftState | null>(approvedDraft);
        return useComposeSend({
          intent: { key: "reply:source", kind: "reply", title: "Reply", messageId: "source" },
          options: { onSent },
          navigate: async () => undefined,
          queryClient: client,
          draftRef: useRef(draft),
          setDraft,
          saveCurrentDraft: async () => undefined,
          isCurrentDraftSaved: () => true,
          markSessionFinished: () => undefined,
          markSendAttempted: () => undefined,
          onValidationBlocked: () => undefined,
          uploadsRef: { current: null },
        });
      },
      {
        wrapper: ({ children }: { children: ReactNode }) => (
          <QueryClientProvider client={client}>{children}</QueryClientProvider>
        ),
      },
    );

    await act(async () => {
      await hook.result.current.scheduleSend(tomorrow, "tomorrow at 9:00");
    });

    expect(scheduleComposeSession).toHaveBeenCalledOnce();
    expect(onSent).toHaveBeenCalledOnce();
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: ["drafts"] });
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: ["scheduled-sends"] });
    await waitFor(() => expect(heard).toHaveBeenCalledTimes(1));
    expect(heard).toHaveBeenCalledWith({});

    const action = vi.mocked(toast.success).mock.calls[0]?.[1]?.action;
    expect(action).toEqual(expect.objectContaining({ label: "Cancel" }));

    invalidateQueries.mockClear();
    heard.mockClear();
    vi.mocked(toast.success).mockClear();

    await act(async () => {
      if (action && typeof action === "object" && "onClick" in action) {
        action.onClick(new MouseEvent("click") as never);
      }
    });

    await waitFor(() =>
      expect(toast.success).toHaveBeenCalledWith(
        "Scheduled send cancelled",
        expect.objectContaining({ description: "The message is kept in Drafts." }),
      ),
    );
    expect(cancelScheduledSend).toHaveBeenCalledExactlyOnceWith("waiting-draft");
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: ["drafts"] });
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: ["scheduled-sends"] });
    await waitFor(() => expect(heard).toHaveBeenCalledTimes(1));
    expect(heard).toHaveBeenCalledWith({});
  } finally {
    stopHearing();
  }
});

test("a failed cancel from the schedule toast still refreshes drafts, scheduled sends, and other windows", async () => {
  const tomorrow = new Date(Date.now() + 86_400_000);
  vi.mocked(scheduleComposeSession).mockResolvedValue({
    ok: true,
    draft_id: "waiting-draft",
    send_at: tomorrow.toISOString(),
    cleanup_warnings: [],
  });
  vi.mocked(cancelScheduledSend).mockRejectedValue(new Error("Send is not scheduled"));
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  });
  const invalidateQueries = vi.spyOn(client, "invalidateQueries");
  const heard = vi.fn<(news: SendNews) => void>();
  const stopHearing = hearOtherWindows(heard);
  try {
    const hook = renderHook(
      () => {
        const [draft, setDraft] = useState<ComposeDraftState | null>(approvedDraft);
        return useComposeSend({
          intent: { key: "reply:source", kind: "reply", title: "Reply", messageId: "source" },
          options: { onSent: () => undefined },
          navigate: async () => undefined,
          queryClient: client,
          draftRef: useRef(draft),
          setDraft,
          saveCurrentDraft: async () => undefined,
          isCurrentDraftSaved: () => true,
          markSessionFinished: () => undefined,
          markSendAttempted: () => undefined,
          onValidationBlocked: () => undefined,
          uploadsRef: { current: null },
        });
      },
      {
        wrapper: ({ children }: { children: ReactNode }) => (
          <QueryClientProvider client={client}>{children}</QueryClientProvider>
        ),
      },
    );

    await act(async () => {
      await hook.result.current.scheduleSend(tomorrow, "tomorrow at 9:00");
    });

    await waitFor(() => expect(heard).toHaveBeenCalledTimes(1));
    const action = vi.mocked(toast.success).mock.calls[0]?.[1]?.action;

    invalidateQueries.mockClear();
    heard.mockClear();

    await act(async () => {
      if (action && typeof action === "object" && "onClick" in action) {
        action.onClick(new MouseEvent("click") as never);
      }
    });

    await waitFor(() =>
      expect(toast.error).toHaveBeenCalledWith(
        "Couldn't cancel the scheduled send",
        expect.objectContaining({ description: "Send is not scheduled" }),
      ),
    );
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: ["drafts"] });
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: ["scheduled-sends"] });
    await waitFor(() => expect(heard).toHaveBeenCalledTimes(1));
    expect(heard).toHaveBeenCalledWith({});
  } finally {
    stopHearing();
  }
});
