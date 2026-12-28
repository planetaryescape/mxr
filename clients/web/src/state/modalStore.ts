import { create } from "zustand";

const boxClosers = new Set<() => void>();

export function registerBoxCloser(closer: () => void): () => void {
  boxClosers.add(closer);
  return () => boxClosers.delete(closer);
}

function dismissOpenPopovers(): void {
  if (typeof document === "undefined") return;
  const open = document.querySelectorAll<HTMLElement>(
    '[role="menu"][data-state="open"], [data-radix-popper-content-wrapper] [data-state="open"]',
  );
  for (const element of open) {
    element.dispatchEvent(
      new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }),
    );
  }
}

export interface ModalState {
  commandPaletteOpen: boolean;
  commandPaletteMode: "all" | "lens";
  searchPaletteOpen: boolean;
  searchPaletteText: string | null;
  composeLauncherOpen: boolean;
  rightRail: { kind: string; payload?: unknown } | null;
  helpOpen: boolean;
  moreSheetOpen: boolean;
  setMoreSheetOpen: (open: boolean) => void;
  setCommandPaletteOpen: (open: boolean) => void;
  openCommandPaletteAt: (mode: "all" | "lens") => void;
  setSearchPaletteOpen: (open: boolean) => void;
  openSearchPalette: (text: string) => void;
  setComposeLauncherOpen: (open: boolean) => void;
  openRightRail: (kind: string, payload?: unknown) => void;
  closeRightRail: () => void;
  setHelpOpen: (open: boolean) => void;
  closeBoxes: () => void;
}

export const useModals = create<ModalState>((set) => ({
  commandPaletteOpen: false,
  commandPaletteMode: "all",
  searchPaletteOpen: false,
  searchPaletteText: null,
  composeLauncherOpen: false,
  rightRail: null,
  helpOpen: false,
  moreSheetOpen: false,
  setMoreSheetOpen: (moreSheetOpen) => set({ moreSheetOpen }),
  setCommandPaletteOpen: (commandPaletteOpen) =>
    set(
      commandPaletteOpen
        ? { commandPaletteOpen }
        : { commandPaletteOpen, commandPaletteMode: "all" },
    ),
  openCommandPaletteAt: (commandPaletteMode) =>
    set({ commandPaletteOpen: true, commandPaletteMode }),
  setSearchPaletteOpen: (searchPaletteOpen) => set({ searchPaletteOpen, searchPaletteText: null }),
  openSearchPalette: (text) => set({ searchPaletteOpen: true, searchPaletteText: text || null }),
  setComposeLauncherOpen: (composeLauncherOpen) => set({ composeLauncherOpen }),
  openRightRail: (kind, payload) => set({ rightRail: { kind, payload } }),
  closeRightRail: () => set({ rightRail: null }),
  setHelpOpen: (helpOpen) => set({ helpOpen }),
  closeBoxes: () => {
    set({
      commandPaletteOpen: false,
      commandPaletteMode: "all",
      searchPaletteOpen: false,
      searchPaletteText: null,
      composeLauncherOpen: false,
      helpOpen: false,
      moreSheetOpen: false,
    });
    for (const close of boxClosers) close();
    dismissOpenPopovers();
  },
}));
