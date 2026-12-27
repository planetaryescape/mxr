import { create } from "zustand";

interface HintSlotState {
  active: string | null;
  interactedOn: string | null;
  epoch: number;
  pressed: boolean;
  claim: (id: string) => void;
  release: (id: string) => void;
}

export const useHintSlot = create<HintSlotState>((set) => ({
  active: null,
  interactedOn: null,
  epoch: 0,
  pressed: false,
  claim: (id) => set((s) => (s.active === null ? { active: id } : s)),
  release: (id) => set((s) => (s.active === id ? { active: null, epoch: s.epoch + 1 } : s)),
}));

export function pageOf(pathname: string): string {
  return pathname.split("/")[1] ?? "";
}

export const PRESS_SETTLES_MS = 300;

let listening = false;
let settling: number | undefined;

export function listenForInteraction(): void {
  if (listening) return;
  listening = true;
  const note = () => {
    const page = pageOf(window.location.pathname);
    if (useHintSlot.getState().interactedOn !== page) useHintSlot.setState({ interactedOn: page });
  };
  window.addEventListener("keydown", note, true);
  const press = () => {
    window.clearTimeout(settling);
    useHintSlot.setState({ pressed: true });
  };
  const lift = () => {
    window.clearTimeout(settling);
    settling = window.setTimeout(() => useHintSlot.setState({ pressed: false }), PRESS_SETTLES_MS);
  };
  window.addEventListener("click", note, true);
  window.addEventListener("pointerdown", press, true);
  window.addEventListener("pointerup", lift, true);
  window.addEventListener("pointercancel", lift, true);
}
