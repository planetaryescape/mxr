import { CircleCheck, CircleX, Info, TriangleAlert } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { toast, Toaster as SonnerToaster, useSonner } from "sonner";

import { isNotSentToastId } from "@/features/compose/session/notSent";
import { useBulkProgress } from "@/state/bulkProgressStore";
import { useLetterControls } from "@/state/letterControlsStore";
import { useUiPrefs } from "@/state/uiPrefsStore";
import { useWaitingSends } from "@/state/waitingSendsStore";

import { toastSpot, type Spot, type ToastCorner } from "./toastPlacement";

export const TOAST_DURATION_MS = 5_000;
export const UNDO_TOAST_DURATION_MS = 8_000;

const BELOW_TOPBAR = "calc(var(--shell-topbar-h) + 0.75rem)";
const ABOVE_STATUSBAR = "calc(var(--shell-statusbar-h) + 0.75rem)";
const ABOVE_MOBILE_TABS = "calc(env(safe-area-inset-bottom, 0px) + 4.5rem)";

const BESIDE_ASSISTANT = "calc(var(--shell-assistant-w, 0px) + 24px)";

const ICONS = {
  success: <CircleCheck className="size-4" aria-hidden />,
  info: <Info className="size-4" aria-hidden />,
  warning: <TriangleAlert className="size-4" aria-hidden />,
  error: <CircleX className="size-4" aria-hidden />,
};

const KEY_HINT_ID = "key-hint";

const MOBILE_WIDTH = 600;
const TOAST_LEAVES_MS = 500;

function pxVar(name: string, fallback: number): number {
  const value = parseFloat(getComputedStyle(document.documentElement).getPropertyValue(name));
  return Number.isFinite(value) ? value : fallback;
}

function litRowBox(): DOMRect | null {
  return document.querySelector<HTMLElement>('[data-lit="true"]')?.getBoundingClientRect() ?? null;
}

function tipBox(): DOMRect | null {
  return (
    document.querySelector<HTMLElement>('[data-testid="hint"]')?.getBoundingClientRect() ?? null
  );
}

function letterEditorBox(): DOMRect | null {
  return (
    document
      .querySelector<HTMLElement>(
        '[data-compose-surface] [role="group"][aria-label="Message body"]',
      )
      ?.getBoundingClientRect() ?? null
  );
}

function letterHeaderActionsBox(): DOMRect | null {
  return (
    document
      .querySelector<HTMLElement>("[data-compose-surface] [data-compose-header-actions]")
      ?.getBoundingClientRect() ?? null
  );
}

function mainEdge(): number {
  return document.getElementById("main")?.getBoundingClientRect().left ?? 0;
}

function currentView() {
  const mobile = window.innerWidth < MOBILE_WIDTH;
  return {
    left: mainEdge(),
    width: window.innerWidth - pxVar("--shell-assistant-w", 0),
    height: window.innerHeight,
    top: pxVar("--shell-topbar-h", 48) + 12,
    bottom: mobile ? 72 : pxVar("--shell-statusbar-h", 28) + 12,
  };
}

interface ToastPlace extends Spot {
  left: number;
}

const KEPT_FAILURES = 2;

type ShownToast = ReturnType<typeof useSonner>["toasts"][number];

function failuresToKeep(toasts: readonly ShownToast[]): ReadonlySet<ShownToast["id"]> {
  const kept = new Set<ShownToast["id"]>();
  for (const { id } of toasts) {
    if (isNotSentToastId(id)) kept.add(id);
  }
  let regular = 0;
  for (const { id, type } of toasts) {
    if (kept.has(id)) continue;
    if (type !== "error" && type !== "warning") continue;
    kept.add(id);
    regular += 1;
    if (regular >= KEPT_FAILURES) break;
  }
  return kept;
}

function toastsInView(toasts: readonly ShownToast[]): number {
  const kept = failuresToKeep(toasts);
  return Math.max(1, toasts.findLastIndex(({ id }) => kept.has(id)) + 1);
}

function whenThePageMoves(measure: () => void): () => void {
  let frame = 0;
  const soon = () => {
    cancelAnimationFrame(frame);
    frame = requestAnimationFrame(measure);
  };
  const main = document.getElementById("main");
  const rows = new MutationObserver(soon);
  if (main)
    rows.observe(main, { subtree: true, childList: true, attributeFilter: ["data-lit", "style"] });
  window.addEventListener("resize", measure);
  main?.addEventListener("scroll", soon, true);
  main?.addEventListener("animationend", soon);
  return () => {
    cancelAnimationFrame(frame);
    rows.disconnect();
    window.removeEventListener("resize", measure);
    main?.removeEventListener("scroll", soon, true);
    main?.removeEventListener("animationend", soon);
  };
}

function useOneAtATime(preferred: ToastCorner): ToastPlace & { inView: number } {
  const all = useSonner().toasts;
  const toasts = all.filter((item) => item.id !== KEY_HINT_ID);
  const inView = toastsInView(all);
  const running = useBulkProgress((s) => s.toastId);
  const sending = useWaitingSends((s) => s.toastId);
  const [place, setPlace] = useState<ToastPlace>({ corner: preferred, left: 0, lift: null });
  const controls = useLetterControls((s) => s.element);
  const newest = toasts[0]?.id;
  useEffect(() => {
    const kept = failuresToKeep(toasts);
    for (const { id } of toasts.slice(1))
      if (id !== running && id !== sending && !kept.has(id)) toast.dismiss(id);
  }, [toasts, running, sending]);
  useEffect(() => {
    if (newest === undefined) {
      const gone = setTimeout(
        () => setPlace({ corner: preferred, left: mainEdge(), lift: null }),
        TOAST_LEAVES_MS,
      );
      return () => clearTimeout(gone);
    }
    let spot: Spot | undefined;
    const measure = () => {
      const view = currentView();
      const keepClear = {
        row: litRowBox(),
        controls: controls?.getBoundingClientRect() ?? null,
        tip: tipBox(),
        editor: letterEditorBox(),
        header: letterHeaderActionsBox(),
      };
      const next = toastSpot(preferred, keepClear, view, spot, inView);
      spot = next;
      setPlace((old) =>
        old.corner === next.corner && old.lift === next.lift && old.left === view.left
          ? old
          : { ...next, left: view.left },
      );
    };
    measure();
    const stop = whenThePageMoves(measure);
    const moved = controls ? new ResizeObserver(measure) : null;
    if (controls) moved?.observe(controls);
    return () => {
      stop();
      moved?.disconnect();
    };
  }, [newest, preferred, controls, inView]);
  return { ...place, inView };
}

export function Toaster({ position: preferred = "bottom-left" }: { position?: ToastCorner }) {
  const { corner: position, left, lift, inView } = useOneAtATime(preferred);
  const theme = useUiPrefs((s) => s.theme);
  const resolved =
    theme === "system" ? "system" : theme === "light" || theme === "paper" ? "light" : "dark";
  const bottom = lift ?? ABOVE_STATUSBAR;
  const container = useRef<HTMLDivElement>(null);
  useEffect(() => (container.current ? tendToasts(container.current) : undefined), []);
  const shortWindow = typeof window !== "undefined" && window.innerHeight <= 500;
  const topOffset = shortWindow ? "0.5rem" : BELOW_TOPBAR;
  return (
    <div ref={container} className="contents">
      <SonnerToaster
        theme={resolved}
        position={position}
        richColors
        offset={
          position === "top-right"
            ? { top: topOffset, right: BESIDE_ASSISTANT }
            : position === "top-left"
              ? { top: topOffset, left: left + 16 }
              : position === "bottom-left"
                ? { bottom, left: left + 16 }
                : { bottom, right: BESIDE_ASSISTANT }
        }
        mobileOffset={
          position === "top-right" || position === "top-left"
            ? { top: topOffset }
            : { bottom: lift ?? ABOVE_MOBILE_TABS }
        }
        duration={TOAST_DURATION_MS}
        visibleToasts={inView}
        expand={inView > 1}
        closeButton
        icons={ICONS}
        toastOptions={{
          classNames: {
            content: "min-w-0 flex-1",
            title: "text-sm font-medium",
            description: "text-2xs",
          },
        }}
      />
      <AssertiveErrors />
    </div>
  );
}

function AssertiveErrors() {
  const { toasts } = useSonner();
  const latest = toasts.find((item) => item.type === "error");
  const title = latest && typeof latest.title === "string" ? latest.title : "";
  const description = latest && typeof latest.description === "string" ? latest.description : "";
  const text = [title, description].filter(Boolean).join(". ");
  return (
    <div aria-live="assertive" aria-atomic="true" className="sr-only">
      {text}
    </div>
  );
}

function stack(target: EventTarget | null): HTMLElement | null {
  return target instanceof HTMLElement
    ? target.closest<HTMLElement>("[data-sonner-toaster]")
    : null;
}

function holds(list: HTMLElement, place: EventTarget | null): boolean {
  return place instanceof Node && list.contains(place);
}

function keepFocus(event: MouseEvent): void {
  if (event.target instanceof Element && event.target.closest("button")) event.preventDefault();
}

function tendToasts(root: HTMLElement): () => void {
  let before: HTMLElement | null = null;
  const onFocusIn = (event: FocusEvent) => {
    const list = stack(event.target);
    if (list && !holds(list, event.relatedTarget)) {
      before = event.relatedTarget instanceof HTMLElement ? event.relatedTarget : null;
      Object.defineProperty(event, "relatedTarget", { value: null });
    }
    list?.dispatchEvent(new MouseEvent("mousemove", { bubbles: true }));
  };
  const onFocusOut = (event: FocusEvent) => {
    const list = stack(event.target);
    if (!list || holds(list, event.relatedTarget)) return;
    list.dispatchEvent(new MouseEvent("mouseout", { bubbles: true, relatedTarget: document.body }));
    if (!event.relatedTarget) before?.focus({ preventScroll: true });
    before = null;
  };
  root.addEventListener("mousedown", keepFocus);
  root.addEventListener("focusin", onFocusIn);
  root.addEventListener("focusout", onFocusOut);
  return () => {
    root.removeEventListener("mousedown", keepFocus);
    root.removeEventListener("focusin", onFocusIn);
    root.removeEventListener("focusout", onFocusOut);
  };
}

export function UndoLabel() {
  return (
    <span className="inline-flex items-center gap-1.5">
      Undo
      <kbd aria-hidden className="text-xs tabular-nums pointer-coarse:hidden">
        u
      </kbd>
    </span>
  );
}
