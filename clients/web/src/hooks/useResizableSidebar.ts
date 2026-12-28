import { useCallback, useEffect, useLayoutEffect, useRef, useState, type MouseEvent } from "react";
import { usePanelRef, type Layout, type PanelSize } from "react-resizable-panels";

import { panesWidth, readPaneWidth, writePaneWidth } from "@/hooks/paneWidth";
import { useUiPrefs } from "@/state/uiPrefsStore";

const DEFAULT_PX = 232;
const MIN_PX = 200;
const MAX_PX = 400;
const WINDOW_RESIZE_SETTLE_MS = 200;
export const SIDEBAR_ID = "shell-sidebar";
const STORAGE_KEY = "mxr:split:shell-sidebar";

export const SIDEBAR_SIZE = {
  collapsedSize: "56px",
  minSize: `${MIN_PX}px`,
  defaultSize: `${DEFAULT_PX}px`,
  maxSize: `${MAX_PX}px`,
} as const;

export function useResizableSidebar(narrow: boolean) {
  const collapsedPref = useUiPrefs((s) => s.sidebarCollapsed);
  const panelRef = usePanelRef();
  const frameRef = useRef<HTMLDivElement>(null);
  const [saved] = useState(() => readPaneWidth(STORAGE_KEY));
  const width = useRef(saved ?? DEFAULT_PX);
  const narrowRef = useRef(narrow);
  const restoring = useRef(false);
  const windowResizing = useRef(false);
  const lastGroupWidth = useRef(0);

  useLayoutEffect(() => {
    narrowRef.current = narrow;
    if (narrow) {
      lastGroupWidth.current = 0;
      return;
    }
    restoring.current = true;
    let frame = requestAnimationFrame(() => {
      frame = requestAnimationFrame(() => {
        if (useUiPrefs.getState().sidebarCollapsed) panelRef.current?.collapse();
        else panelRef.current?.resize(`${width.current}px`);
        lastGroupWidth.current = panesWidth(frameRef.current);
        frame = requestAnimationFrame(() => {
          restoring.current = false;
        });
      });
    });
    return () => {
      cancelAnimationFrame(frame);
      restoring.current = false;
    };
  }, [narrow, panelRef]);

  useEffect(() => {
    const frame = frameRef.current;
    if (!frame || typeof ResizeObserver === "undefined") return;
    let observedWidth = frame.getBoundingClientRect().width;
    let settleTimer = 0;
    let releaseFrame = 0;
    const observer = new ResizeObserver(() => {
      const nextWidth = frame.getBoundingClientRect().width;
      if (Math.abs(nextWidth - observedWidth) < 0.5) return;
      observedWidth = nextWidth;
      windowResizing.current = true;
      window.clearTimeout(settleTimer);
      cancelAnimationFrame(releaseFrame);
      settleTimer = window.setTimeout(() => {
        if (!narrowRef.current && !useUiPrefs.getState().sidebarCollapsed) {
          panelRef.current?.resize(`${width.current}px`);
        }
        lastGroupWidth.current = panesWidth(frameRef.current);
        releaseFrame = requestAnimationFrame(() => {
          windowResizing.current = false;
        });
      }, WINDOW_RESIZE_SETTLE_MS);
    });
    observer.observe(frame);
    return () => {
      observer.disconnect();
      window.clearTimeout(settleTimer);
      cancelAnimationFrame(releaseFrame);
      windowResizing.current = false;
    };
  }, [panelRef]);

  const onResize = useCallback(
    (size: PanelSize, _id: string | number | undefined, previous: PanelSize | undefined) => {
      const panel = panelRef.current;
      if (!panel || narrowRef.current || restoring.current || windowResizing.current) return;
      const prefs = useUiPrefs.getState();
      const collapsed = panel.isCollapsed();
      if (!collapsed && !prefs.sidebarCollapsed) {
        frameRef.current?.style.setProperty("--shell-sidebar-w", `${size.inPixels}px`);
      }
      if (previous && collapsed !== prefs.sidebarCollapsed) prefs.setSidebarCollapsed(collapsed);
    },
    [panelRef],
  );

  useLayoutEffect(() => {
    const panel = panelRef.current;
    if (!panel) return;
    if (collapsedPref && !panel.isCollapsed()) panel.collapse();
    else if (!collapsedPref && panel.isCollapsed()) panel.resize(`${width.current}px`);
  }, [collapsedPref, panelRef]);

  const onLayoutChanged = useCallback(
    (layout: Layout) => {
      const share = layout[SIDEBAR_ID];
      const panel = panelRef.current;
      if (
        share === undefined ||
        !panel ||
        narrowRef.current ||
        restoring.current ||
        windowResizing.current
      )
        return;
      if (panel.isCollapsed() || useUiPrefs.getState().sidebarCollapsed) return;
      const groupPx = panesWidth(frameRef.current);
      if (groupPx <= 0) return;
      if (lastGroupWidth.current !== 0 && groupPx !== lastGroupWidth.current) {
        lastGroupWidth.current = groupPx;
        return;
      }
      lastGroupWidth.current = groupPx;
      const next = Math.round((share / 100) * groupPx);
      if (next < MIN_PX || next > MAX_PX || next === width.current) return;
      width.current = next;
      writePaneWidth(STORAGE_KEY, next);
    },
    [panelRef],
  );

  return {
    panelRef,
    frameRef,
    onResize,
    groupProps: { disabled: narrow || collapsedPref, onLayoutChanged },
    handleProps: {
      disableDoubleClick: true,
      onDoubleClick: (event: MouseEvent) => {
        event.preventDefault();
        panelRef.current?.resize(SIDEBAR_SIZE.defaultSize);
      },
    },
    defaultSize: saved === null ? SIDEBAR_SIZE.defaultSize : `${saved}px`,
  };
}
