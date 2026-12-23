import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { mxr } from "./client";
import {
  observeWorkspace,
  resetWorkspaceOwnerForTest,
  selectedWorkspace,
  WorkspaceConflictError,
} from "@/lib/workspaceOwner";
import { WebRequestCoordinator } from "@/lib/requestCoordinator";
import { tryLocalHandshake } from "@/lib/localHandshake";
const fixture = vi.hoisted(() => ({ target: "http://127.0.0.1:7777" }));
vi.mock("@/lib/tokenStorage", () => ({
  getBridgeBaseUrl: () => fixture.target,
  getToken: () => "fixture-token",
  clearToken: vi.fn<() => void>(),
}));
vi.mock("@/lib/localHandshake", () => ({ tryLocalHandshake: vi.fn<typeof tryLocalHandshake>() }));
const a = { workspace_id: "workspace-a", recovery_generation: "generation-a" };
const b = { workspace_id: "workspace-b", recovery_generation: "generation-b" };
function unresolved(): never {
  throw new Error("not initialized");
}
function deferred<T>() {
  let resolve: (value: T) => void = unresolved;
  const promise = new Promise<T>((done) => {
    resolve = done;
  });
  return { promise, resolve };
}
function response(owner = a) {
  return new Response("{}", {
    headers: { "content-type": "application/json", "x-mxr-workspace": JSON.stringify(owner) },
  });
}
beforeEach(() => {
  fixture.target = "http://127.0.0.1:7777";
  resetWorkspaceOwnerForTest();
  vi.clearAllMocks();
});
afterEach(() => {
  vi.unstubAllGlobals();
});

test("late same-target A read cannot replace selected B", async () => {
  observeWorkspace({ target: fixture.target, workspace: a });
  const late = deferred<Response>();
  vi.stubGlobal(
    "fetch",
    vi.fn<typeof globalThis.fetch>(() => late.promise),
  );
  const pending = mxr()
    .get("/api/v1/platform/accounts")
    .catch((error: unknown) => error);
  await Promise.resolve();
  observeWorkspace({ target: fixture.target, workspace: b });
  late.resolve(response(a));
  expect(await pending).toBeInstanceOf(WorkspaceConflictError);
  expect(selectedWorkspace()?.workspace).toEqual(b);
});

test("queued ordinary mutation does not invoke its callback after owner transition", async () => {
  observeWorkspace({ target: fixture.target, workspace: a });
  const coordinator = new WebRequestCoordinator();
  const held = deferred<void>();
  const started = vi.fn<() => Promise<void>>(() => held.promise);
  const first = coordinator.enqueueMutation(started);
  await vi.waitFor(() => expect(started).toHaveBeenCalledOnce());
  const mutate = vi.fn<() => Promise<string>>(async () => "applied");
  const pending = coordinator.enqueueMutation(mutate).catch((error: unknown) => error);
  observeWorkspace({ target: fixture.target, workspace: b });
  held.resolve();
  await first;
  expect(await pending).toBeInstanceOf(WorkspaceConflictError);
  expect(mutate).not.toHaveBeenCalled();
});

test("a client from the earlier target cannot send after the target moves", async () => {
  const earlier = mxr();
  fixture.target = "http://127.0.0.1:8888";
  const fetch = vi.fn<typeof globalThis.fetch>(async () => response(b));
  vi.stubGlobal("fetch", fetch);
  await expect(earlier.get("/api/v1/platform/accounts")).rejects.toBeInstanceOf(
    WorkspaceConflictError,
  );
  expect(fetch).not.toHaveBeenCalled();
});
