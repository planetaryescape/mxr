import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { createElement } from "react";
import { toast } from "sonner";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { TooltipProvider } from "@/components/ui/tooltip";
import { resetWorkspaceOwnerForTest } from "@/lib/workspaceOwner";
import {
  queryArchive,
  retainArchive,
  retainedArchives,
  submitArchive,
  type ArchiveOperation,
} from "./archiveRecovery";
import { ArchiveRecoveryPanel } from "./ArchiveRecoveryPanel";
import { useBulkProgress } from "@/state/bulkProgressStore";
import { runLatestUndo, useUndo } from "@/state/undoStore";

import { rememberBatch } from "./bulkMemory";
import { performMailAction, resumeBulkActions } from "./mailMutations";

const WAIT_LIMIT_MS = 60_000;

function operation(messageIds: string[] = [crypto.randomUUID()]): ArchiveOperation {
  return {
    identity: {
      operation_id: crypto.randomUUID(),
      caller_id: crypto.randomUUID(),
      workspace: { workspace_id: crypto.randomUUID(), recovery_generation: crypto.randomUUID() },
    },
    review_id: crypto.randomUUID(),
    mutation_id: crypto.randomUUID(),
    accepted: false,
    running: false,
    undo_available: false,
    started_at: 1,
    items: messageIds.map((messageId) => ({
      message_id: messageId,
      account_id: crypto.randomUUID(),
      provider_id: "fake-1",
      was_inbox: true,
      prior_flags_bits: 0,
      prior_label_provider_ids: ["INBOX"],
      state: "pending",
      reason: null,
    })),
  };
}
// Keep the storage contract stable on Node 26, which shadows jsdom storage.
beforeEach(() => {
  vi.spyOn(toast, "success").mockReturnValue(0);
  vi.spyOn(toast, "error").mockReturnValue(0);
  vi.spyOn(toast, "warning").mockReturnValue(0);
  vi.spyOn(toast, "info").mockReturnValue(0);
  vi.spyOn(toast, "dismiss").mockReturnValue(0);
  vi.spyOn(toast, "getToasts").mockReturnValue([]);
  const items = new Map<string, string>();
  const storage: Storage = {
    get length() {
      return items.size;
    },
    clear: () => items.clear(),
    getItem: (key) => items.get(key) ?? null,
    key: (index) => [...items.keys()][index] ?? null,
    removeItem: (key) => void items.delete(key),
    setItem: (key, value) => void items.set(key, String(value)),
  };
  vi.stubGlobal("localStorage", storage);
  localStorage.setItem("mxr.bridgeToken", "synthetic-test-token");
  resetWorkspaceOwnerForTest();
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.clearAllMocks();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

function neverAnswers(signal?: AbortSignal | null): Promise<Response> {
  return new Promise((_, reject) => {
    signal?.addEventListener("abort", () => reject(signal.reason), { once: true });
  });
}

function fakeBridge() {
  const { identity: owner } = operation();
  const reviews = new Map<string, ArchiveOperation>();
  const paths: string[] = [];
  let heldSignal: AbortSignal | null | undefined;
  const bridge = {
    held: null as string | null,
    disconnected: false,
    answer: (reviewed: ArchiveOperation): ArchiveOperation => ({
      ...reviewed,
      accepted: true,
      running: true,
    }),
    count: (suffix: string) => paths.filter((path) => path.endsWith(suffix)).length,
    heldRequestAborted: () => heldSignal?.aborted === true,
  };
  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const path = String(input);
      paths.push(path);
      if (bridge.disconnected && path.endsWith("/query")) {
        throw new TypeError("Fixture connection dropped");
      }
      if (bridge.held && path.endsWith(bridge.held)) {
        heldSignal = init?.signal;
        return neverAnswers(heldSignal);
      }
      if (path.endsWith("/archive-operations/workspace"))
        return Response.json({ workspace: owner.workspace });
      if (path.endsWith("/admin/status")) return Response.json({ workspace_owner_supported: true });
      if (path.endsWith("/mutations/read"))
        return Response.json({
          ok: true,
          result: { requested: 1, succeeded: 1, skipped: 0, failed: 0 },
        });
      if (path.endsWith("/mutations/undo")) return Response.json({ ok: true });
      const body = JSON.parse(String(init?.body));
      if (path.endsWith("/preview")) {
        const reviewed = {
          ...operation(body.mutation.message_ids as string[]),
          identity: body.identity,
        };
        reviews.set(reviewed.identity.operation_id, reviewed);
        return Response.json({ kind: "ArchiveOperation", operation: reviewed });
      }
      const reviewed = reviews.get(body.identity.operation_id);
      if (!reviewed) throw new Error(`no review for ${path}`);
      return Response.json({ kind: "ArchiveOperation", operation: bridge.answer(reviewed) });
    }),
  );
  return bridge;
}

function onlyRetained(): ArchiveOperation {
  const [retained, ...others] = retainedArchives();
  if (!retained || others.length > 0) throw new Error("expected one retained operation");
  return retained;
}

function useFakeWaits(): void {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
}
describe("Archive consuming client recovery", () => {
  test("a lost submit response retains the identity before dispatch and query uses it without submitting", async () => {
    const reviewed = operation();
    let submissions = 0;
    let queries = 0;
    const retainedAtDispatch: ArchiveOperation[] = [];
    const submittedBodies: string[] = [];
    vi.stubGlobal(
      "fetch",
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        if (String(input).endsWith("/submit")) {
          submissions += 1;
          retainedAtDispatch.push(...retainedArchives());
          submittedBodies.push(String(init?.body));
          throw new Error("reply lost after acceptance");
        }
        queries += 1;
        expect(String(input)).toContain("/query");
        expect(JSON.parse(String(init?.body)).identity).toEqual(reviewed.identity);
        return Response.json({
          kind: "ArchiveOperation",
          operation: {
            ...reviewed,
            accepted: true,
            items: reviewed.items.map((item) => ({ ...item, state: "unknown" })),
          },
        });
      }),
    );
    await expect(submitArchive(reviewed)).rejects.toThrow("mxr isn't running");
    const retained = retainedArchives()[0];
    expect(retained).toEqual(reviewed);
    if (!retained) throw new Error("retained operation missing");
    const recovered = await queryArchive(retained);
    expect(recovered.items[0]?.state).toBe("unknown");
    expect(retainedAtDispatch).toEqual([reviewed]);
    expect(JSON.parse(submittedBodies[0] ?? "{}").identity).toEqual(reviewed.identity);
    expect(submissions).toBe(1);
    expect(queries).toBe(1);
    expect(retainedArchives()[0]?.identity).toEqual(reviewed.identity);
  });
  test("failed client persistence prevents submit and preserves an existing review", async () => {
    const reviewed = operation();
    const fetcher = vi.fn<() => Promise<Response>>();
    vi.stubGlobal("fetch", fetcher);
    vi.spyOn(localStorage, "setItem").mockImplementation(() => {
      throw new Error("storage unavailable");
    });
    await expect(submitArchive(reviewed)).rejects.toThrow("storage unavailable");
    expect(fetcher).not.toHaveBeenCalled();
  });
});

test("Archive recovery signals a journal error without opening the dialog", () => {
  const key = "mxr.archive.operation.fixture";
  localStorage.setItem(key, "{}");
  render(createElement(ArchiveRecoveryPanel));

  expect(screen.getByRole("alert")).toHaveTextContent("Archive recovery needs attention");
  fireEvent.click(screen.getByRole("button", { name: "Archive recovery needs attention" }));
  expect(screen.getByRole("alert")).toHaveTextContent("record of an earlier archive is damaged");

  localStorage.removeItem(key);
  fireEvent(window, new StorageEvent("storage", { key }));
  expect(screen.queryByRole("button", { name: /Archive recovery/ })).not.toBeInTheDocument();
  expect(screen.queryByRole("alert")).not.toBeInTheDocument();
});

test("Archive recovery shows a failed query beside an unreadable journal", async () => {
  retainArchive(operation());
  fakeBridge().disconnected = true;
  render(createElement(ArchiveRecoveryPanel));

  const key = "mxr.archive.operation.fixture";
  localStorage.setItem(key, "{}");
  fireEvent(window, new StorageEvent("storage", { key }));
  fireEvent.click(screen.getByRole("button", { name: "Archive recovery needs attention" }));
  fireEvent.click(screen.getByRole("button", { name: "Check again" }));

  expect(await screen.findByText(/mxr isn't running/)).toBeVisible();
  expect(screen.getByText(/record of an earlier archive is damaged/)).toBeVisible();
});

test("Archive recovery names the email and says in plain words how its archive stands", () => {
  const archive = {
    ...operation(["m-1", "m-2", "m-3"]),
    name: "Lease renewal, Sam Okafor",
    accepted: true,
  };
  archive.items[0]!.state = "completed";
  archive.items[2]!.state = "unknown";
  retainArchive(archive);
  render(createElement(ArchiveRecoveryPanel));
  fireEvent.click(screen.getByRole("button", { name: "Archive recovery (1)" }));
  const dialog = screen.getByRole("dialog", { name: "Archive recovery" });
  expect(dialog).toHaveTextContent("Lease renewal, Sam Okafor");
  expect(dialog).toHaveTextContent(
    "1 of 3 archived. 1 message did not change. The mail server didn't confirm 1 message.",
  );
  expect(screen.getByRole("button", { name: "Archive the rest" })).toBeVisible();
});

test("Archive recovery says what a check found, then archives and goes away", async () => {
  const bridge = fakeBridge();
  await performMailAction("read", ["m-3"]);
  bridge.answer = (reviewed) => reviewed;
  await performMailAction("archive", ["m-1"]);
  render(createElement(ArchiveRecoveryPanel));
  fireEvent.click(screen.getByRole("button", { name: "Archive recovery (1)" }));
  fireEvent.click(screen.getByRole("button", { name: "Check again" }));
  expect(await screen.findByText("Checked. This archive did not start.")).toBeVisible();

  let checks = 0;
  bridge.answer = (reviewed) => ({
    ...reviewed,
    accepted: true,
    undo_available: true,
    running: (checks += 1) < 3,
    items: reviewed.items.map((item) => ({ ...item, state: "completed" })),
  });
  fireEvent.click(screen.getByRole("button", { name: "Archive now" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument(), {
    timeout: 3_000,
  });
  expect(checks).toBe(3);
  expect(toast.info).toHaveBeenCalledWith(
    "Archived 1 message",
    expect.objectContaining({ action: expect.anything() }),
  );
  expect(useUndo.getState().lastUndo).toBeTypeOf("function");
  expect(runLatestUndo()).toBe("mail");
  await waitFor(() => expect(bridge.count("/mutations/undo")).toBe(1));
});

test("Archive recovery is one named icon in the narrow sidebar and still opens", () => {
  retainArchive(operation());
  render(
    createElement(TooltipProvider, null, createElement(ArchiveRecoveryPanel, { compact: true })),
  );

  const button = screen.getByRole("button", { name: "Archive recovery (1)" });
  expect(button.textContent).toBe("");
  fireEvent.click(button);
  expect(screen.getByRole("dialog", { name: "Archive recovery" })).toBeVisible();
});

test("Archive recovery stays away while mxr is still watching the Archive", async () => {
  const bridge = fakeBridge();
  useFakeWaits();
  render(createElement(ArchiveRecoveryPanel));
  const button = () => screen.queryByRole("button", { name: /Archive recovery/ });

  const archive = performMailAction("archive", ["m-1"]);
  await act(() => vi.advanceTimersByTimeAsync(1_000));
  expect(bridge.count("/query")).toBeGreaterThan(0);
  expect(retainedArchives()).toHaveLength(1);
  expect(button()).not.toBeInTheDocument();

  await act(() => vi.advanceTimersByTimeAsync(WAIT_LIMIT_MS));
  await expect(archive).resolves.toMatchObject({ ok: false });
  expect(button()).toHaveAccessibleName("Archive recovery (1)");
});

describe("Archive wait limit", () => {
  test("a still running Archive releases the next action and keeps its identity", async () => {
    const bridge = fakeBridge();
    useFakeWaits();

    const archive = performMailAction("archive", ["m-1", "m-2"]);
    const read = performMailAction("read", ["m-3"]);
    await vi.advanceTimersByTimeAsync(WAIT_LIMIT_MS - 1);
    expect(bridge.count("/mutations/read")).toBe(0);
    await vi.advanceTimersByTimeAsync(1);

    await expect(archive).resolves.toMatchObject({ ok: false });
    await expect(read).resolves.toMatchObject({ ok: true });
    expect(bridge.count("/mutations/read")).toBe(1);
    const retained = onlyRetained();
    expect(retained).toMatchObject({ accepted: true, running: true });
    const id = retained.identity.operation_id;
    expect(toast.warning).toHaveBeenCalledWith(
      "Archive not confirmed for 2 messages",
      expect.objectContaining({
        id,
        description: expect.stringMatching(/may still be running: 0 of 2 archived so far/),
      }),
    );
    expect(toast.error).not.toHaveBeenCalled();
    const queries = bridge.count("/query");
    await vi.advanceTimersByTimeAsync(1_000);
    expect(bridge.count("/query")).toBe(queries);
    vi.mocked(toast.getToasts).mockReturnValue([{ id }, { id: "other-toast" }]);
    render(createElement(ArchiveRecoveryPanel));
    fireEvent.click(screen.getByRole("button", { name: "Archive recovery (1)" }));
    expect(screen.getByRole("dialog", { name: "Archive recovery" })).toHaveTextContent(id);
    expect(toast.dismiss).toHaveBeenCalledWith(id);
    expect(toast.dismiss).not.toHaveBeenCalledWith("other-toast");
  });

  test.each(["/submit", "/query"])(
    "a stalled %s request releases the next action without claiming an outcome",
    async (held) => {
      const bridge = fakeBridge();
      bridge.held = held;
      useFakeWaits();

      const archive = performMailAction("archive", ["m-1"]);
      const read = performMailAction("read", ["m-3"]);
      await vi.advanceTimersByTimeAsync(WAIT_LIMIT_MS);

      await expect(archive).resolves.toMatchObject({ ok: false });
      await expect(read).resolves.toMatchObject({ ok: true });
      const retained = onlyRetained();
      expect(retained.accepted).toBe(held === "/query");
      expect(toast.warning).toHaveBeenCalledWith(
        "Archive not confirmed for 1 message",
        expect.objectContaining({
          description: expect.stringMatching(/stopped waiting after 60 seconds.*may/),
        }),
      );
    },
  );

  test("an Archive that keeps moving is waited for past the limit", async () => {
    const bridge = fakeBridge();
    let archived = 0;
    bridge.answer = (reviewed) => ({
      ...reviewed,
      accepted: true,
      running: archived < reviewed.items.length,
      items: reviewed.items.map((item, index) =>
        index < archived ? { ...item, state: "completed" } : item,
      ),
    });
    useFakeWaits();

    const archive = performMailAction("archive", ["m-1", "m-2"]);
    await vi.advanceTimersByTimeAsync(WAIT_LIMIT_MS - 1_000);
    archived = 1;
    await vi.advanceTimersByTimeAsync(WAIT_LIMIT_MS - 1_000);
    archived = 2;
    await vi.advanceTimersByTimeAsync(1_000);

    await expect(archive).resolves.toMatchObject({ ok: true });
    expect(toast.warning).not.toHaveBeenCalled();
  });

  test("a check that settles an unknown message counts as movement", async () => {
    const bridge = fakeBridge();
    let states: Array<ArchiveOperation["items"][number]["state"]> = ["unknown", "unknown"];
    bridge.answer = (reviewed) => ({
      ...reviewed,
      accepted: true,
      running: states.includes("unknown"),
      items: reviewed.items.map((item, index) => ({ ...item, state: states[index]! })),
    });
    useFakeWaits();

    const archive = performMailAction("archive", ["m-1", "m-2"]);
    await vi.advanceTimersByTimeAsync(WAIT_LIMIT_MS - 1_000);
    states = ["completed", "unknown"];
    await vi.advanceTimersByTimeAsync(WAIT_LIMIT_MS - 1_000);
    states = ["completed", "completed"];
    await vi.advanceTimersByTimeAsync(1_000);

    await expect(archive).resolves.toMatchObject({ ok: true });
    expect(toast.warning).not.toHaveBeenCalled();
  });

  test("a large Archive shows one progress toast that counts up", async () => {
    const bridge = fakeBridge();
    const ids = Array.from({ length: 400 }, (_, index) => `m-${index}`);
    let archived = 0;
    bridge.answer = (reviewed) => ({
      ...reviewed,
      accepted: true,
      running: archived < reviewed.items.length,
      items: reviewed.items.map((item, index) =>
        index < archived ? { ...item, state: "completed" } : item,
      ),
    });
    const loading = vi.spyOn(toast, "loading").mockReturnValue(0);
    useFakeWaits();

    const archive = performMailAction("archive", ids);
    await vi.advanceTimersByTimeAsync(100);
    archived = 150;
    await vi.advanceTimersByTimeAsync(1_000);
    expect(useBulkProgress.getState().batches).toEqual([
      expect.objectContaining({ title: "Archiving 400 messages", completed: 150, total: 400 }),
    ]);
    archived = 400;
    await vi.advanceTimersByTimeAsync(1_000);

    await expect(archive).resolves.toMatchObject({ ok: true });
    expect(loading).toHaveBeenCalledTimes(1);
    expect(toast.info).toHaveBeenCalledTimes(1);
    expect(useBulkProgress.getState().batches).toEqual([]);
  });

  test("a page that reloads during a large Archive shows it again and never archives twice", async () => {
    const bridge = fakeBridge();
    const ids = Array.from({ length: 140 }, (_, index) => `m-${index}`);
    const loading = vi.spyOn(toast, "loading").mockReturnValue(0);
    useFakeWaits();
    void performMailAction("archive", ids);
    await vi.advanceTimersByTimeAsync(100);
    const { identity } = onlyRetained();
    useBulkProgress.setState({ toastId: null, batches: [] });
    loading.mockClear();

    rememberBatch({
      id: "op-before-reload",
      action: "archive",
      ids,
      startedAt: Date.now(),
      work: { kind: "archive", id: identity.operation_id },
    });
    resumeBulkActions();
    expect(loading).toHaveBeenCalledWith("Archiving 140 messages", expect.anything());
    bridge.answer = (reviewed) => ({
      ...reviewed,
      accepted: true,
      running: false,
      undo_available: true,
      items: reviewed.items.map((item) => ({ ...item, state: "completed" })),
    });
    await vi.advanceTimersByTimeAsync(1_000);
    expect(bridge.count("/submit")).toBe(1);
    expect(toast.info).toHaveBeenCalledWith("Archived 140 messages", expect.anything());
  });

  test("a lost connection after submission keeps the Archive outcome unknown", async () => {
    const bridge = fakeBridge();
    bridge.disconnected = true;
    useFakeWaits();

    const archive = performMailAction("archive", ["m-1"]);
    await vi.advanceTimersByTimeAsync(100);

    await expect(archive).resolves.toMatchObject({ ok: false });
    const retained = onlyRetained();
    expect(retained).toMatchObject({ accepted: true, running: true });
    expect(toast.warning).toHaveBeenCalledWith(
      "Archive not confirmed for 1 message",
      expect.objectContaining({
        description: expect.stringContaining("because the connection dropped"),
      }),
    );
    expect(toast.error).not.toHaveBeenCalled();
  });

  test.each(["/archive-operations/workspace", "/preview"])(
    "a stalled %s request releases the next action and never submits",
    async (held) => {
      const bridge = fakeBridge();
      bridge.held = held;
      useFakeWaits();

      const archive = performMailAction("archive", ["m-1"]);
      const read = performMailAction("read", ["m-3"]);
      await vi.advanceTimersByTimeAsync(WAIT_LIMIT_MS);

      await expect(archive).resolves.toMatchObject({ ok: false });
      await expect(read).resolves.toMatchObject({ ok: true });
      expect(bridge.heldRequestAborted()).toBe(true);
      expect(bridge.count("/submit")).toBe(0);
      expect(retainedArchives()).toEqual([]);
      expect(toast.error).toHaveBeenCalledWith(
        "Couldn't archive 1 message",
        expect.objectContaining({
          description: expect.stringContaining("didn't start this archive"),
        }),
      );
    },
  );

  test("messages in an unsettled operation get no second Archive until the daemon settles it", async () => {
    const bridge = fakeBridge();
    useFakeWaits();
    const first = performMailAction("archive", ["m-1", "m-2"]);
    await vi.advanceTimersByTimeAsync(WAIT_LIMIT_MS);
    await first;

    await expect(performMailAction("archive", ["m-2", "m-4"])).resolves.toMatchObject({
      ok: false,
    });
    expect(toast.error).toHaveBeenLastCalledWith(
      "Couldn't archive 2 messages",
      expect.objectContaining({
        description: "1 of these is already being archived. Try again in a moment.",
      }),
    );

    bridge.held = "/query";
    const unchecked = performMailAction("archive", ["m-1"]);
    await vi.advanceTimersByTimeAsync(WAIT_LIMIT_MS);
    await expect(unchecked).resolves.toMatchObject({ ok: false });
    expect(toast.error).toHaveBeenLastCalledWith(
      "Couldn't archive 1 message",
      expect.objectContaining({
        description: expect.stringMatching(/couldn't check your last archive of it/),
      }),
    );
    expect(bridge.count("/preview")).toBe(1);

    bridge.held = null;
    bridge.answer = (reviewed) => ({
      ...reviewed,
      accepted: true,
      items: reviewed.items.map((item) => ({ ...item, state: "completed" })),
    });
    await expect(performMailAction("archive", ["m-1"])).resolves.toMatchObject({ ok: true });
    expect(bridge.count("/preview")).toBe(2);
  });

  test("a partial outcome that nobody confirmed does not say the rest failed", async () => {
    const bridge = fakeBridge();
    bridge.answer = (reviewed) => ({
      ...reviewed,
      accepted: true,
      items: reviewed.items.map((item, index) => ({
        ...item,
        state: index === 0 ? "completed" : "unknown",
      })),
    });

    await performMailAction("archive", ["m-1", "m-2"]);

    expect(toast.warning).toHaveBeenCalledWith(
      "Archived 1 of 2 messages",
      expect.objectContaining({
        description: expect.stringContaining("1 message may have changed"),
      }),
    );
  });

  test("a partial outcome inside the limit still offers Undo", async () => {
    const bridge = fakeBridge();
    let answers = 0;
    bridge.answer = (reviewed) => {
      answers += 1;
      if (answers < 3) return { ...reviewed, accepted: true, running: true };
      return {
        ...reviewed,
        accepted: true,
        undo_available: true,
        items: reviewed.items.map((item, index) => ({
          ...item,
          state: index === 0 ? "completed" : "not_executed",
        })),
      };
    };
    useFakeWaits();

    const archive = performMailAction("archive", ["m-1", "m-2"]);
    await vi.advanceTimersByTimeAsync(250);

    await expect(archive).resolves.toMatchObject({
      ok: false,
      response: { result: { succeeded: 1, failed: 1, mutation_id: expect.any(String) } },
    });
    expect(toast.warning).toHaveBeenCalledWith(
      "Archived 1 of 2 messages; the rest failed",
      expect.objectContaining({
        description: "1 message did not change. Press u to undo what changed.",
        action: expect.anything(),
      }),
    );
  });

  test("a finished Archive leaves the journal when the next one starts, so it never fills up", async () => {
    const bridge = fakeBridge();
    let state: ArchiveOperation["items"][number]["state"] = "completed";
    bridge.answer = (reviewed) => ({
      ...reviewed,
      accepted: true,
      running: false,
      items: reviewed.items.map((item) => ({ ...item, state })),
    });

    await performMailAction("archive", ["m-1"]);
    await performMailAction("archive", ["m-2"]);
    expect(onlyRetained().items.map((item) => item.message_id)).toEqual(["m-2"]);

    state = "not_executed";
    await performMailAction("archive", ["m-3"]);
    state = "completed";
    await performMailAction("archive", ["m-4"]);
    expect(
      retainedArchives()
        .flatMap((retained) => retained.items.map((item) => item.message_id))
        .toSorted(),
    ).toEqual(["m-3", "m-4"]);
  });
});
