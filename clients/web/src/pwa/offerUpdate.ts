import { toast } from "sonner";

import { desktopApp } from "@/features/desktop/desktopApp";

const TOUCHES = ["keydown", "pointerdown", "wheel"] as const;

export function watchFirstTouch(): () => boolean {
  let touched = false;
  const note = () => {
    touched = true;
    for (const type of TOUCHES) window.removeEventListener(type, note, true);
  };
  for (const type of TOUCHES) window.addEventListener(type, note, { capture: true, passive: true });
  return () => touched;
}

function askToUpdate(apply: () => void): void {
  toast("An mxr update is ready", {
    description: "Reload when you have finished editing.",
    duration: Infinity,
    action: { label: "Update", onClick: apply },
  });
}

export function offerUpdate(apply: () => void, touched: () => boolean, ask = askToUpdate): void {
  if (desktopApp() && !touched()) apply();
  else ask(apply);
}
