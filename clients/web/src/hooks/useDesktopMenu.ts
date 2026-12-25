import { useEffect } from "react";
import { toast } from "sonner";

import { desktopApp } from "@/features/desktop/desktopApp";
import { useRailQuery } from "@/features/modes/rail";
import { getRegistry, snapshotActionContext } from "@/lib/actions";
import { invokeAction, isAvailable, type ActionRegistry } from "@/lib/actions/registry";
import type { ActionContext } from "@/lib/actions/types";

import { shortcutsSuspended } from "./useKeyDispatcher";

export const MENU_ACTION_EVENT = "mxr:menu-action";

declare global {
  interface Window {
    mxrMenuReady?: boolean;
    mxrMenuTakesList?: boolean;
  }
}

export function runMenuAction(
  ids: readonly string[],
  registry: ActionRegistry = getRegistry(),
  context: () => ActionContext = snapshotActionContext,
  suspended: () => boolean = shortcutsSuspended,
): void {
  const actions = ids.flatMap((id) => registry.get(id) ?? []);
  const [first] = actions;
  if (!first || suspended()) return;
  const ctx = context();
  const action = actions.find((candidate) => isAvailable(candidate, ctx));
  if (!action) {
    toast(`${(first.shortLabel ?? first.label).replace(/…$/, "")} isn't available here`);
    return;
  }
  invokeAction(action, ctx, "pointer");
}

export function useDesktopMenu(): void {
  useEffect(() => {
    const run = (event: Event) => {
      if (event instanceof CustomEvent && Array.isArray(event.detail)) {
        runMenuAction(event.detail.map(String));
      }
    };
    window.addEventListener(MENU_ACTION_EVENT, run);
    window.mxrMenuReady = true;
    window.mxrMenuTakesList = true;
    return () => {
      window.removeEventListener(MENU_ACTION_EVENT, run);
      window.mxrMenuReady = false;
    };
  }, []);
}

export function useDesktopBadge(): void {
  const rail = useRailQuery();
  const badge = rail.data?.entries.find((entry) => entry.id === "now")?.badge;
  useEffect(() => {
    if (badge !== undefined) desktopApp()?.refreshBadge();
  }, [badge]);
}
