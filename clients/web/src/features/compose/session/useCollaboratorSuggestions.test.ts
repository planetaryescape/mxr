/* @vitest-environment jsdom */

import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

import { suggestComposeCollaborators } from "../api";
import type { ComposeDraftState } from "./composeDraft";
import { useCollaboratorSuggestions } from "./useCollaboratorSuggestions";

vi.mock("../api", () => ({
  suggestComposeCollaborators: vi.fn<() => Promise<{ suggestions: never[] }>>(async () => ({
    suggestions: [],
  })),
}));

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

test("asks who else to include only once the recipient is saved", async () => {
  const draft = {
    draftPath: "/drafts/one.md",
    accountId: "work",
    frontmatter: { to: "sam@example.com", cc: "", bcc: "" },
  } as ComposeDraftState;
  const { rerender } = renderHook(
    ({ unsaved }: { unsaved: boolean }) => useCollaboratorSuggestions(draft, unsaved),
    { initialProps: { unsaved: true } },
  );
  await act(() => vi.advanceTimersByTimeAsync(5000));
  expect(suggestComposeCollaborators).not.toHaveBeenCalled();
  rerender({ unsaved: false });
  await act(() => vi.advanceTimersByTimeAsync(1000));
  expect(suggestComposeCollaborators).toHaveBeenCalledExactlyOnceWith("/drafts/one.md", "work");
});
