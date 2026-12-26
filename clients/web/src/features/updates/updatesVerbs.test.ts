import { QueryClient } from "@tanstack/react-query";
import { toast } from "sonner";
import { beforeEach, expect, test, vi } from "vitest";

import { setActiveQueryClient } from "@/lib/queryClient";
import { useUndo } from "@/state/undoStore";

import { letGoRequest, type UpdateLine, type UpdatesLetGo } from "./api";
import { digestFixture } from "./testing";
import { letGoSmallSource, letGoSource, useUpdatesHidden } from "./updatesVerbs";

vi.mock("./api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("./api")>()),
  letGoRequest: vi.fn<typeof import("./api").letGoRequest>(),
}));
vi.mock("sonner", () => ({
  toast: Object.assign(vi.fn<() => void>(), {
    success: vi.fn<() => void>(),
    info: vi.fn<() => void>(),
    warning: vi.fn<() => void>(),
    error: vi.fn<() => void>(),
    dismiss: vi.fn<() => void>(),
  }),
}));

const line = {
  id: "line",
  account_id: "account",
  source_key: "source",
  source_name: "Stripe",
  fact: "Payout of R 4,210.00 failed",
} as UpdateLine;
const digest = digestFixture();

function previewOf(message_count: number): UpdatesLetGo {
  return {
    message_count,
    selection_token: "token",
    items: [],
    line: "Let go of it.",
  } as unknown as UpdatesLetGo;
}

beforeEach(() => {
  vi.resetAllMocks();
  useUndo.getState().clear();
  useUpdatesHidden.setState({ leaving: new Set(), hidden: new Set() });
});

test("a small source goes at once and commits exactly what the dry run selected", async () => {
  vi.mocked(letGoRequest).mockResolvedValue(previewOf(20));
  const ask = vi.fn<() => void>();
  const done = letGoSmallSource(line, digest, ask);
  const { leaving, hidden } = useUpdatesHidden.getState();
  expect([...leaving, ...hidden]).toEqual(["line"]);
  await done;
  expect(vi.mocked(letGoRequest).mock.calls.map(([input]) => input)).toEqual([
    expect.objectContaining({
      account: "account",
      dryRun: true,
      sourceKey: "source",
      lineId: "line",
      cut: digest.cut.at,
    }),
    expect.objectContaining({
      account: "account",
      dryRun: false,
      sourceKey: "source",
      lineId: "line",
      selectionToken: "token",
    }),
  ]);
  expect(ask).not.toHaveBeenCalled();
  const after = useUpdatesHidden.getState();
  expect([...after.leaving, ...after.hidden]).toEqual([]);
});

test("a source that turns out to be large is put back and asked about", async () => {
  vi.mocked(letGoRequest).mockResolvedValue(previewOf(21));
  const ask = vi.fn<() => void>();
  await letGoSmallSource(line, digest, ask);
  expect(letGoRequest).toHaveBeenCalledOnce();
  expect(ask).toHaveBeenCalledOnce();
  const { leaving, hidden } = useUpdatesHidden.getState();
  expect([...leaving, ...hidden]).toEqual([]);
});

test("letting go says what goes before the daemon answers", async () => {
  let answer!: (result: UpdatesLetGo) => void;
  vi.mocked(letGoRequest).mockReturnValue(new Promise((resolve) => (answer = resolve)));
  const preview = previewOf(74);
  const done = letGoSource(line, digest, preview);
  await Promise.resolve();
  const shown = [toast.success, toast.info, toast].flatMap((show) => vi.mocked(show).mock.calls);
  expect(shown.map(([title]) => title)).toEqual(["Let go of 74 notices from Stripe"]);
  answer({ ...preview, mutation_id: "mutation" });
  await done;
});

test("one notice is named, and a second press before the list reloads does nothing", async () => {
  vi.mocked(letGoRequest).mockResolvedValue({ ...previewOf(1), mutation_id: "mutation" });
  let reloaded!: () => void;
  const qc = new QueryClient();
  vi.spyOn(qc, "invalidateQueries").mockReturnValue(new Promise((resolve) => (reloaded = resolve)));
  setActiveQueryClient(qc);
  const first = letGoSource(line, digest, previewOf(1));
  await vi.waitFor(() => expect(useUndo.getState().lastMutationId).toBe("mutation"));
  expect(await letGoSource(line, digest, previewOf(0))).toBeNull();
  expect(toast.info).not.toHaveBeenCalledWith("Nothing to let go of.");
  reloaded();
  await first;
  const titles = [toast.success, toast.info, toast].flatMap((show) => vi.mocked(show).mock.calls);
  expect(new Set(titles.map(([title]) => title))).toEqual(
    new Set(["Let go: Payout of R 4,210.00 failed, Stripe"]),
  );
  expect(useUndo.getState().lastMutationId).toBe("mutation");
});

test("letting go of nothing keeps the Undo of the change before it", async () => {
  const before = vi.fn<() => Promise<boolean>>();
  useUndo.getState().recordUndo(before, "earlier");
  expect(await letGoSource(line, digest, previewOf(0))).toBeNull();
  expect(letGoRequest).not.toHaveBeenCalled();
  expect(useUndo.getState().lastUndo).toBe(before);
  vi.mocked(letGoRequest).mockResolvedValue(previewOf(0));
  await letGoSource(line, digest, previewOf(1));
  expect(useUndo.getState().lastUndo).toBe(before);
  expect(toast.info).toHaveBeenLastCalledWith("Nothing to let go of.");
});
