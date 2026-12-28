import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

import { runLatestUndo, useUndo } from "@/state/undoStore";

import { claimUndo, registerUndo, resumeUndo } from "./mailUndo";
import { recallUndo, rememberPendingUndo, rememberSnoozeUndo, rememberUndo } from "./undoMemory";

const undone = vi.fn<(url: string, body: string) => void>();

beforeEach(() => {
  sessionStorage.clear();
  localStorage.setItem("mxr.bridgeToken", "synthetic-test-token");
  useUndo.getState().clear();
  undone.mockClear();
  vi.stubGlobal("fetch", async (input: RequestInfo | URL, init?: RequestInit) => {
    undone(String(input), String(init?.body));
    return Response.json({ ok: true });
  });
});
afterEach(() => vi.unstubAllGlobals());

function reloadPage(): void {
  useUndo.getState().clear();
  resumeUndo();
}

describe("undo after the page reloads", () => {
  test("u reverses every part of the last change", async () => {
    registerUndo(async () => true, { undoIds: ["part-1", "part-2"] });

    reloadPage();
    expect(runLatestUndo()).toBe("mail");

    await vi.waitFor(() =>
      expect(undone.mock.calls.filter(([path]) => path.endsWith("/undo"))).toHaveLength(2),
    );
    const bodies = undone.mock.calls.map(([, body]) => body).join(" ");
    expect(bodies).toContain("part-1");
    expect(bodies).toContain("part-2");
  });

  test("u says there is nothing to undo after the minute has passed", () => {
    rememberUndo(["part-1"], Date.now() - 1);
    reloadPage();
    expect(runLatestUndo()).toBeNull();
  });

  test("a change that was undone does not come back", async () => {
    const undo = registerUndo(async () => true, { mutationId: "mut-1" });
    expect(recallUndo()?.ids).toEqual(["mut-1"]);
    await undo();
    reloadPage();
    expect(runLatestUndo()).toBeNull();
  });

  test("a newer change replaces the one that was kept", () => {
    registerUndo(async () => true, { mutationId: "mut-1" });
    claimUndo();
    reloadPage();
    expect(runLatestUndo()).toBeNull();
  });

  test("snooze undo persists across reload and restores prior wake times", async () => {
    const priorWake = "2027-02-01T09:00:00Z";
    rememberSnoozeUndo(["msg-1", "msg-2"], new Map([["msg-1", priorWake]]), Date.now() + 60_000);

    reloadPage();
    expect(runLatestUndo()).toBe("mail");

    await vi.waitFor(() => expect(undone).toHaveBeenCalledTimes(2));
    const paths = undone.mock.calls.map(([path]) => path);
    expect(paths.some((path) => path.endsWith("/snooze"))).toBe(true);
    expect(paths.some((path) => path.includes("/snoozed/msg-2/wake"))).toBe(true);
  });

  test("an archive or trash reloaded before its response resolves undo via activity", async () => {
    vi.stubGlobal("fetch", async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      undone(url, String(init?.body ?? ""));
      if (url.includes("/admin/activity")) {
        return Response.json({
          entries: [{ id: 1, action: "mail.trash", mutation_id: "mut-trash-fast", ts: Date.now() }],
        });
      }
      return Response.json({ ok: true });
    });
    rememberPendingUndo("trash", Date.now(), Date.now() + 60_000);

    reloadPage();
    expect(runLatestUndo()).toBe("mail");

    await vi.waitFor(() =>
      expect(undone.mock.calls.some(([path]) => path.endsWith("/undo"))).toBe(true),
    );
    const undoCall = undone.mock.calls.find(([path]) => path.endsWith("/undo"));
    expect(undoCall?.[1]).toContain("mut-trash-fast");
  });
});
