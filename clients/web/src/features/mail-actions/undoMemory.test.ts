import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

import { runLatestUndo, useUndo } from "@/state/undoStore";

import { claimUndo, registerUndo, resumeUndo } from "./mailUndo";
import { recallUndo, rememberUndo } from "./undoMemory";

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
});
