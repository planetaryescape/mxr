import { Search } from "lucide-react";
import { useEffect, useState } from "react";
import { createPortal } from "react-dom";

import { ActionKey } from "@/components/ActionKey";
import { Button } from "@/components/ui/button";
import { KEEPS_FRAME_SELECTION } from "@/features/thread/messageFrameFocus";
import { useMediaQuery } from "@/hooks/useMediaQuery";
import { readSelectedText, searchForSelection, type SelectedText } from "@/lib/selectedText";
import { selectionAnchor } from "@/lib/selectionAnchor";
import { useModals } from "@/state/modalStore";

const SETTLE_MS = 180;
const FRAME_CHECK_MS = 200;
const FRAME_CHECKS_WITHOUT_TEXT = 50;

export function SelectionSearch() {
  const [selected, setSelected] = useState<SelectedText | null>(null);
  const busy = useModals((state) => state.searchPaletteOpen || state.commandPaletteOpen);
  const touch = useMediaQuery("(pointer: coarse)");
  useEffect(() => watchSelectedText(setSelected), []);

  if (!selected || busy || !onScreen(selected.rect)) return null;
  return createPortal(
    <div
      role="toolbar"
      aria-label="Selected text"
      data-testid="selection-search"
      {...{ [KEEPS_FRAME_SELECTION]: true }}
      style={selectionAnchor(selected.rect, 60, touch)}
      onMouseDown={(event) => event.preventDefault()}
      className="z-50 rounded-lg border border-border bg-popover p-1 text-popover-foreground shadow-md animate-in fade-in-0 duration-fast"
    >
      <Button
        size="sm"
        variant="ghost"
        onClick={() => useModals.getState().openSearchPalette(searchForSelection(selected.text))}
      >
        <Search className="size-3.5" aria-hidden />
        Search
        <ActionKey id="shell.search-palette" />
      </Button>
    </div>,
    document.body,
  );
}

export function watchSelectedText(notify: (selected: SelectedText | null) => void): () => void {
  let settle: number | undefined;
  let frameCheck: number | undefined;
  let checksWithoutText = 0;
  let shown = "";

  const show = () => {
    const selected = readSelectedText();
    const next = selected && !selected.hasOwnMenu ? selected : null;
    const key = next ? [next.text, ...edges(next.rect)].join(":") : "";
    if (key === shown) return;
    shown = key;
    notify(next);
  };
  const changed = () => {
    window.clearTimeout(settle);
    if (!readSelectedText()) show();
    else settle = window.setTimeout(show, SETTLE_MS);
  };
  const stopFrameCheck = () => {
    window.clearInterval(frameCheck);
    frameCheck = undefined;
  };
  let lastText = "";
  const checkFrame = () => {
    const text = readSelectedText()?.text ?? "";
    checksWithoutText = text ? 0 : checksWithoutText + 1;
    if (text === lastText) show();
    lastText = text;
    const inFrame = document.activeElement instanceof HTMLIFrameElement;
    if (checksWithoutText > FRAME_CHECKS_WITHOUT_TEXT && !inFrame) stopFrameCheck();
  };
  const enteredFrame = () => {
    checksWithoutText = 0;
    frameCheck ??= window.setInterval(checkFrame, FRAME_CHECK_MS);
  };

  document.addEventListener("selectionchange", changed);
  window.addEventListener("scroll", show, true);
  window.addEventListener("resize", show);
  window.addEventListener("blur", enteredFrame);
  return () => {
    window.clearTimeout(settle);
    stopFrameCheck();
    document.removeEventListener("selectionchange", changed);
    window.removeEventListener("scroll", show, true);
    window.removeEventListener("resize", show);
    window.removeEventListener("blur", enteredFrame);
  };
}

function edges(rect: DOMRect): number[] {
  return [rect.top, rect.left, rect.right, rect.bottom].map(Math.round);
}

function onScreen(rect: DOMRect): boolean {
  return rect.bottom > 0 && rect.top < window.innerHeight;
}
