import { QueryClient } from "@tanstack/react-query";
import { beforeEach, describe, expect, test } from "vitest";

import { railKey } from "@/features/modes/rail";
import { setActiveQueryClient } from "@/lib/queryClient";
import { useUiPrefs } from "@/state/uiPrefsStore";

import { deskKey } from "./api";
import { isWaitingOn } from "./deskLater";

const desk = (waiting: string[]) => ({
  owed: { rows: [] },
  due: { rows: [] },
  waiting: { rows: waiting.map((thread_id) => ({ thread_id })) },
  people_new: { rows: [] },
});

describe("whether you wait on someone in a thread", () => {
  let queryClient: QueryClient;

  beforeEach(() => {
    queryClient = new QueryClient();
    setActiveQueryClient(queryClient);
    useUiPrefs.setState({ accountScope: null });
  });

  test("is known on every page, from the rail", () => {
    queryClient.setQueryData(railKey(null), { waiting_threads: ["asked"] });
    expect(isWaitingOn("asked")).toBe(true);
    expect(isWaitingOn("other")).toBe(false);
  });

  test("follows the rail, not a desk read earlier", () => {
    queryClient.setQueryData(deskKey(null), desk(["answered"]));
    queryClient.setQueryData(railKey(null), { waiting_threads: [] });
    expect(isWaitingOn("answered")).toBe(false);
  });

  test("comes from the desk when an older mxr sends no list", () => {
    queryClient.setQueryData(railKey(null), {});
    queryClient.setQueryData(deskKey(null), desk(["asked"]));
    expect(isWaitingOn("asked")).toBe(true);
  });
});
