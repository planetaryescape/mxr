import { useRef, type MouseEvent } from "react";

export function useHoverChoice(): (choose: () => void) => (event: MouseEvent) => void {
  const last = useRef<{ x: number; y: number } | null>(null);
  return (choose) => (event) => {
    const before = last.current;
    last.current = { x: event.screenX, y: event.screenY };
    if (before && (before.x !== event.screenX || before.y !== event.screenY)) choose();
  };
}
