import { useEffect, useState } from "react";

import { ownsKeyboard } from "@/lib/keys/dispatcher";
import type { OtherKey } from "@/state/pageKeysStore";

function wayOut(target: EventTarget | null): OtherKey | null {
  if (!(target instanceof Element) || !ownsKeyboard(target)) return null;
  const letter = target.closest("[data-compose-surface]");
  if (!letter) return null;
  if (target.closest("[data-vim-keys]")) return { key: "Tab", label: "leave the text" };
  return {
    key: "Escape",
    label: letter.hasAttribute("data-stays-on-escape") ? "leave the text" : "save and close",
  };
}

export function useLetterWayOut(): OtherKey | null {
  const [way, setWay] = useState<OtherKey | null>(() => wayOut(document.activeElement));
  useEffect(() => {
    const enter = (event: FocusEvent) => setWay(wayOut(event.target));
    const leave = (event: FocusEvent) => {
      if (!event.relatedTarget) setWay(null);
    };
    document.addEventListener("focusin", enter);
    document.addEventListener("focusout", leave);
    return () => {
      document.removeEventListener("focusin", enter);
      document.removeEventListener("focusout", leave);
    };
  }, []);
  return way;
}
