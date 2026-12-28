import { act, renderHook, waitFor } from "@testing-library/react";
import { beforeEach, expect, test, vi } from "vitest";

import { useUiPrefs } from "@/state/uiPrefsStore";
import { SIDEBAR_ID, SIDEBAR_SIZE, useResizableSidebar } from "./useResizableSidebar";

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

function makeFrame(totalWidth: number): HTMLDivElement {
  const frame = document.createElement("div");
  const sidebar = document.createElement("div");
  sidebar.setAttribute("data-panel", "");
  Object.defineProperty(sidebar, "offsetWidth", { configurable: true, value: 300 });
  const body = document.createElement("div");
  body.setAttribute("data-panel", "");
  Object.defineProperty(body, "offsetWidth", { configurable: true, value: totalWidth - 300 });
  frame.append(sidebar, body);
  return frame;
}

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

test("resizing the window past the narrow limit and back preserves the saved sidebar width", async () => {
  localStorage.setItem("mxr:split:shell-sidebar", "300");
  useUiPrefs.setState({ sidebarCollapsed: false });
  const { result, rerender } = renderHook(({ narrow }) => useResizableSidebar(narrow), {
    initialProps: { narrow: false },
  });
  (result.current.frameRef as { current: HTMLDivElement | null }).current = makeFrame(1400);
  await waitFor(() => expect(panel.state.width).toBe("300px"));

  rerender({ narrow: true });
  (result.current.frameRef as { current: HTMLDivElement | null }).current = makeFrame(1100);
  act(() => {
    result.current.groupProps.onLayoutChanged({ [SIDEBAR_ID]: 18 });
  });

  rerender({ narrow: false });
  (result.current.frameRef as { current: HTMLDivElement | null }).current = makeFrame(1280);
  act(() => {
    result.current.groupProps.onLayoutChanged({ [SIDEBAR_ID]: 17 });
  });
  (result.current.frameRef as { current: HTMLDivElement | null }).current = makeFrame(1400);
  act(() => {
    result.current.groupProps.onLayoutChanged({ [SIDEBAR_ID]: 17 });
  });

  expect(localStorage.getItem("mxr:split:shell-sidebar")).toBe("300");
  await waitFor(() => expect(panel.state.width).toBe("300px"));
});

test("dragging the edge of a closed sidebar does not change its saved width", () => {
  localStorage.setItem("mxr:split:shell-sidebar", "280");
  useUiPrefs.setState({ sidebarCollapsed: true });
  const { result } = renderHook(() => useResizableSidebar(false));
  (result.current.frameRef as { current: HTMLDivElement | null }).current = makeFrame(1400);
  panel.state.width = "220px";

  expect(result.current.groupProps.disabled).toBe(true);
  act(() => {
    result.current.groupProps.onLayoutChanged({ [SIDEBAR_ID]: 25 });
  });

  expect(localStorage.getItem("mxr:split:shell-sidebar")).toBe("280");
});
