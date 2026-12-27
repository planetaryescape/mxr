import { PENDING_CARD_ATTRIBUTE } from "./cardKeys";

const TEXT = 'textarea[aria-label="Message the assistant"]';

function isGone(control: Element): boolean {
  return !control.isConnected || control.matches(":disabled");
}

export function keepPanelCursor(panel: HTMLElement | null): (() => void) | undefined {
  if (!panel) return undefined;
  let held: HTMLElement | null = null;
  let owner: HTMLElement | null = null;

  const cursorIsNowhere = () => {
    const active = document.activeElement;
    if (!active || active === document.body || active === panel) return true;
    return active === held && isGone(active);
  };
  const giveBack = () => {
    if (!held || !isGone(held) || !cursorIsNowhere()) return;
    held = null;
    if (window.matchMedia("(pointer: coarse)").matches) return;
    const back = owner?.isConnected ? owner : panel.querySelector<HTMLElement>(TEXT);
    back?.focus({ preventScroll: true });
  };
  const onFocusIn = ({ target }: FocusEvent) => {
    if (!(target instanceof HTMLElement)) return;
    held = target;
    owner = target.closest<HTMLElement>("[data-keys-owner]");
  };
  const onFocusOut = ({ target }: FocusEvent) => {
    setTimeout(() => {
      if (held !== target || document.activeElement === held) return;
      if (isGone(held!)) giveBack();
      else held = null;
    });
  };
  const onClick = ({ target }: MouseEvent) => {
    if (!(target instanceof Element)) return;
    const button = target.closest<HTMLElement>("button, a");
    if (!button) {
      const card = target.closest(`[${PENDING_CARD_ATTRIBUTE}]`);
      const onWords = !target.closest("label, input");
      if (card && onWords && card === document.activeElement) panel.focus({ preventScroll: true });
      return;
    }
    setTimeout(() => {
      if (!cursorIsNowhere()) return;
      held = button;
      if (isGone(button)) giveBack();
      else button.focus({ preventScroll: true });
    });
  };

  const changes = new MutationObserver(giveBack);
  changes.observe(panel, { childList: true, subtree: true, attributeFilter: ["disabled"] });
  panel.addEventListener("focusin", onFocusIn);
  panel.addEventListener("focusout", onFocusOut);
  panel.addEventListener("click", onClick, true);
  return () => {
    changes.disconnect();
    panel.removeEventListener("focusin", onFocusIn);
    panel.removeEventListener("focusout", onFocusOut);
    panel.removeEventListener("click", onClick, true);
  };
}
