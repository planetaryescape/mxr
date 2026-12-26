export type ToastCorner = "top-right" | "bottom-right" | "bottom-left";

interface Box {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

const TOAST_WIDTH = 356;
const GUTTER = 16;
const TOAST_HEIGHT = 72;
const LIFT_GAP = 12;

interface Viewport {
  left: number;
  width: number;
  height: number;
  top: number;
  bottom: number;
}

function toastBox(corner: ToastCorner, view: Viewport): Box {
  const width = Math.min(TOAST_WIDTH, view.width - GUTTER * 2);
  const right = view.width - GUTTER;
  if (corner === "top-right") {
    return { left: right - width, right, top: view.top, bottom: view.top + TOAST_HEIGHT };
  }
  const bottom = view.height - view.bottom;
  if (corner === "bottom-left") {
    const left = view.left + GUTTER;
    return { left, right: left + width, top: bottom - TOAST_HEIGHT, bottom };
  }
  return { left: right - width, right, top: bottom - TOAST_HEIGHT, bottom };
}

export function liftAbove(
  corner: ToastCorner,
  controls: Box | null,
  view: Viewport,
): number | null {
  if (!controls || corner === "top-right" || !overlaps(toastBox(corner, view), controls))
    return null;
  return Math.round(view.height - controls.top + LIFT_GAP);
}

const overlaps = (a: Box, b: Box) =>
  a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top;

export function cornerAvoiding(
  preferred: ToastCorner,
  litRow: Box | null,
  view: Viewport,
): ToastCorner {
  if (!litRow || !overlaps(toastBox(preferred, view), litRow)) return preferred;
  const other = preferred === "bottom-right" ? "top-right" : "bottom-right";
  return overlaps(toastBox(other, view), litRow) ? preferred : other;
}
