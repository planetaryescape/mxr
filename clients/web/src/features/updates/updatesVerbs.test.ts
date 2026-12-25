import { toast } from "sonner";
import { beforeEach, expect, test, vi } from "vitest";

import { letGoRequest, type UpdateLine, type UpdatesLetGo } from "./api";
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

const line = { id: "line", account_id: "account", source_key: "source" } as UpdateLine;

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
  useUpdatesHidden.setState({ leaving: new Set(), hidden: new Set() });
});

test("a small source goes at once and commits exactly what the dry run selected", async () => {
  vi.mocked(letGoRequest).mockResolvedValue(previewOf(20));
  const ask = vi.fn<() => void>();
  const done = letGoSmallSource(line, "cut", ask);
  const { leaving, hidden } = useUpdatesHidden.getState();
  expect([...leaving, ...hidden]).toEqual(["line"]);
  await done;
  expect(vi.mocked(letGoRequest).mock.calls.map(([input]) => input)).toEqual([
    expect.objectContaining({ account: "account", dryRun: true, sourceKey: "source", cut: "cut" }),
    expect.objectContaining({
      account: "account",
      dryRun: false,
      sourceKey: "source",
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
  await letGoSmallSource(line, "cut", ask);
  expect(letGoRequest).toHaveBeenCalledOnce();
  expect(ask).toHaveBeenCalledOnce();
  const { leaving, hidden } = useUpdatesHidden.getState();
  expect([...leaving, ...hidden]).toEqual([]);
});

test("letting go says what goes before the daemon answers", async () => {
  let answer!: (result: UpdatesLetGo) => void;
  vi.mocked(letGoRequest).mockReturnValue(new Promise((resolve) => (answer = resolve)));
  const preview = previewOf(74);
  const done = letGoSource(line, "cut", preview);
  await Promise.resolve();
  const shown = [toast.success, toast.info, toast].flatMap((show) => vi.mocked(show).mock.calls);
  expect(shown.map(([title]) => title)).toEqual([preview.line]);
  answer({ ...preview, mutation_id: "mutation" });
  await done;
});
