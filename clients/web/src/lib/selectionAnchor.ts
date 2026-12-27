import type { CSSProperties } from "react";

const EDGE = 8;

export function selectionAnchor(rect: DOMRect, halfWidth: number, below = false): CSSProperties {
  const above = !below && rect.top > 64;
  const middle = rect.left + rect.width / 2;
  return {
    position: "fixed",
    left: Math.min(Math.max(middle, halfWidth), window.innerWidth - halfWidth),
    top: above ? rect.top - EDGE : rect.bottom + EDGE,
    transform: above ? "translate(-50%, -100%)" : "translateX(-50%)",
  };
}
