import { X } from "lucide-react";
import { useEffect, useRef, type KeyboardEvent as ReactKeyboardEvent } from "react";

import { Button } from "@/components/ui/button";
import { ScrollArea } from "@/components/ui/scroll-area";
import { AskArchivePanel } from "@/features/ask/AskArchivePanel";
import { WhoisPanel, isWhoisPayload } from "@/features/ask/WhoisPanel";
import { ExpertFinderPanel } from "@/features/mailbox/ExpertFinderPanel";
import { AttachmentActions } from "@/features/thread/AttachmentActions";
import { PANEL_OVER_QUERY, useMediaQuery } from "@/hooks/useMediaQuery";
import { focusActivePane } from "@/lib/keys/focusPane";
import { pressedOverlayKey } from "@/lib/keys/overlayKeys";
import { useModals } from "@/state/modalStore";
import { BriefingPanel } from "./right-rail/BriefingPanel";
import { CommitmentsPanel } from "./right-rail/CommitmentsPanel";
import { SenderProfilePanel } from "./right-rail/SenderProfilePanel";
import { isAttachmentView, isThreadContext } from "./right-rail/railPayloads";

const TAB_STOPS =
  'a[href], button:not(:disabled), input:not(:disabled), textarea:not(:disabled), select:not(:disabled), [tabindex="0"]';

function keepTabInside(event: ReactKeyboardEvent<HTMLElement>) {
  if (event.key !== "Tab" || event.defaultPrevented) return;
  const stops = [...event.currentTarget.querySelectorAll<HTMLElement>(TAB_STOPS)];
  const first = stops[0];
  const last = stops.at(-1);
  if (!first || !last) return;
  const active = document.activeElement;
  const leavesAtStart = event.shiftKey && (active === first || !stops.some((el) => el === active));
  if (!leavesAtStart && (event.shiftKey || active !== last)) return;
  event.preventDefault();
  (event.shiftKey ? last : first).focus();
}

export function RightRail() {
  const rail = useModals((s) => s.rightRail);
  const close = useModals((s) => s.closeRightRail);

  useEffect(() => {
    if (!rail) return;
    function onKeyDown(event: KeyboardEvent) {
      if (!pressedOverlayKey(event, "popover.close") || event.defaultPrevented) return;
      const target = event.target;
      if (target instanceof Element && target.closest('[role="dialog"], input, textarea')) return;
      event.preventDefault();
      close();
    }
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [rail, close]);

  const covers = useMediaQuery(PANEL_OVER_QUERY);
  const heading = useRef<HTMLHeadingElement>(null);
  const kind = rail?.kind;
  useEffect(() => {
    if (!covers || !kind) return;
    const title = heading.current;
    const panel = title?.closest("aside");
    const opener = document.activeElement;
    title?.focus({ preventScroll: true });
    return () => {
      const active = document.activeElement;
      if (active && active !== document.body && !panel?.contains(active)) return;
      if (opener instanceof HTMLElement && opener.isConnected && !panel?.contains(opener))
        opener.focus({ preventScroll: true });
      else focusActivePane();
    };
  }, [covers, kind]);

  if (!rail) return null;

  return (
    <div className="flex h-full flex-col" onKeyDown={covers ? keepTabInside : undefined}>
      <div className="flex h-11 shrink-0 items-center justify-between border-b border-border pl-4 pr-2">
        <h2 ref={heading} tabIndex={-1} className="text-sm font-semibold outline-none">
          {RAIL_TITLES[rail.kind] ?? rail.kind.replace(/-/g, " ")}
        </h2>
        <Button variant="ghost" size="icon-sm" onClick={close} aria-label="Close panel (Esc)">
          <X className="size-4" />
        </Button>
      </div>
      <ScrollArea className="flex-1">
        <div className="p-3 text-xs text-muted-foreground">
          <RailContent kind={rail.kind} payload={rail.payload} />
        </div>
      </ScrollArea>
    </div>
  );
}

function RailContent({ kind, payload }: { kind: string; payload: unknown }) {
  if (kind === "thread-context" && isThreadContext(payload)) {
    return (
      <div className="space-y-3">
        <h3 className="text-sm font-medium text-foreground">{payload.title ?? "Thread context"}</h3>
        <ul className="space-y-2">
          {(payload.items ?? []).map((item) => (
            <li key={item} className="rounded-md border border-border bg-muted/40 px-3 py-2">
              {item}
            </li>
          ))}
        </ul>
      </div>
    );
  }
  if (kind === "attachments" && Array.isArray(payload)) {
    const attachments = payload.filter(isAttachmentView);
    return (
      <div className="space-y-2">
        {attachments.map((attachment, index) => (
          <AttachmentActions key={attachment.id ?? index} attachment={attachment} />
        ))}
      </div>
    );
  }
  if (kind === "sender-profile") {
    return <SenderProfilePanel payload={payload} />;
  }
  if (kind === "commitments") {
    return <CommitmentsPanel payload={payload} />;
  }
  if (kind === "thread-briefing" || kind === "recipient-briefing") {
    return <BriefingPanel payload={payload} />;
  }
  if (kind === "expert-finder") {
    return <ExpertFinderPanel />;
  }
  if (kind === "whois" && isWhoisPayload(payload)) {
    return <WhoisPanel entity={payload.entity} accountId={payload.accountId} />;
  }
  if (kind === "ask-archive") {
    return <AskArchivePanel />;
  }
  return <p className="py-8 text-center text-sm text-muted-foreground">Nothing to show here.</p>;
}

const RAIL_TITLES: Record<string, string> = {
  "thread-context": "Context",
  attachments: "Attachments",
  "sender-profile": "Sender",
  commitments: "Promises",
  "thread-briefing": "Summary",
  "recipient-briefing": "Summary",
  "expert-finder": "Find an expert",
  whois: "Who is this?",
  "ask-archive": "Ask your archive",
};
