import { renderHook, waitFor } from "@testing-library/react";
import { beforeEach, expect, test, vi } from "vitest";

import { useUiPrefs } from "@/state/uiPrefsStore";
import { SIDEBAR_SIZE, useResizableSidebar } from "./useResizableSidebar";

const panel = vi.hoisted(() => {
  const icons = "56px";
  const state = { width: "232px" };
  return {
    state,
    ref: {
      current: {
        isCollapsed: () => state.width === icons,
        collapse: () => void (state.width = icons),
        resize: (width: string) => void (state.width = width),
      },
    },
  };
});

vi.mock("react-resizable-panels", () => ({ usePanelRef: () => panel.ref }));

beforeEach(() => {
  localStorage.clear();
  panel.state.width = SIDEBAR_SIZE.defaultSize;
});

test.each([
  ["comes back when the person left it open", false, SIDEBAR_SIZE.defaultSize],
  ["stays closed when the person closed it", true, SIDEBAR_SIZE.collapsedSize],
])("after a narrow window, the side list %s", async (_, closed, width) => {
  useUiPrefs.setState({ sidebarCollapsed: closed });
  const { rerender } = renderHook(({ narrow }) => useResizableSidebar(narrow), {
    initialProps: { narrow: true },
  });
  panel.state.width = closed ? SIDEBAR_SIZE.defaultSize : SIDEBAR_SIZE.collapsedSize;

  rerender({ narrow: false });

  await waitFor(() => expect(panel.state.width).toBe(width));
  expect(useUiPrefs.getState().sidebarCollapsed).toBe(closed);
});
