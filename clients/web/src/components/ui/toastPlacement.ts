export type ToastCorner = "top-left" | "top-right" | "bottom-right" | "bottom-left";

interface Box {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

export interface Spot {
  corner: ToastCorner;
  lift: number | null;
}

const TOAST_WIDTH = 356;
const GUTTER = 16;
const TALLEST_TOAST = 112;
const TOAST_GAP = 14;
const LIFT_GAP = 12;

interface Viewport {
  left: number;
  width: number;
  height: number;
  top: number;
  bottom: number;
}

function toastBox({ corner, lift }: Spot, view: Viewport, count: number): Box {
  const height = count * TALLEST_TOAST + (count - 1) * TOAST_GAP;
  const width = Math.min(TOAST_WIDTH, view.width - GUTTER * 2);
  const right = view.width - GUTTER;
  if (corner === "top-left" || corner === "top-right") {
    const left = corner === "top-left" ? view.left + GUTTER : right - width;
    return { left, right: left + width, top: view.top, bottom: view.top + height };
  }
  const bottom = view.height - (lift ?? view.bottom);
  const left = corner === "bottom-left" ? view.left + GUTTER : right - width;
  return { left, right: left + width, top: bottom - height, bottom };
}

const overlaps = (a: Box, b: Box) =>
  a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top;

export function toastSpot(
  preferred: ToastCorner,
  keepClear: {
    row: Box | null;
    controls: Box | null;
    tip?: Box | null;
    editor?: Box | null;
    header?: Box | null;
  },
  view: Viewport,
  now?: Spot,
  count = 1,
): Spot {
  const boxes = [
    keepClear.row,
    keepClear.controls,
    keepClear.tip,
    keepClear.editor,
    keepClear.header,
  ].filter((box) => box !== null && box !== undefined);
  const isFree = (spot: Spot) => {
    const box = toastBox(spot, view, count);
    return box.top >= view.top && !boxes.some((other) => overlaps(box, other));
  };
  const liftable = [keepClear.row, keepClear.controls, keepClear.tip].filter(
    (box) => box !== null && box !== undefined,
  );
  const above = liftable
    .map((box) => Math.round(view.height - box.top + LIFT_GAP))
    .filter((lift) => lift > view.bottom)
    .toSorted((a, b) => a - b);
  const lifts = [null, ...above];
  const corners = [...new Set<ToastCorner>([preferred, "bottom-right"])];
  const topCorner: ToastCorner = keepClear.editor ? "top-left" : "top-right";
  const spots = [
    ...(now ? [now] : []),
    ...(keepClear.controls
      ? corners.flatMap((corner) => lifts.map((lift): Spot => ({ corner, lift })))
      : lifts.flatMap((lift) => corners.map((corner): Spot => ({ corner, lift })))),
    { corner: topCorner, lift: null } satisfies Spot,
  ];
  const free = spots.find(isFree);
  if (free) return free;
  if (keepClear.editor) return { corner: "top-left", lift: null };
  return { corner: preferred, lift: null };
}
