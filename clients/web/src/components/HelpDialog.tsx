import { Link } from "@tanstack/react-router";
import { useMemo, useRef, useState } from "react";
import { ExternalLink } from "lucide-react";

import { KeyChip } from "@/components/KeyChip";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { ModeHelp, modeOfScopes } from "@/features/modes/ModeHelp";
import {
  type ShortcutHint,
  useActionContext,
  useShortcutSections,
  withSecondKeys,
} from "@/lib/actions";
import { useKeymapStore } from "@/state/keymapStore";
import { cursorIsInText, returnToLetter } from "@/lib/keys/letterFocus";
import { pressedOverlayKey } from "@/lib/keys/overlayKeys";

interface HelpDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
}

export function HelpDialog({ open, onOpenChange }: HelpDialogProps) {
  const [query, setQuery] = useState("");
  const openerRef = useRef<HTMLElement | null>(null);
  const ctx = useActionContext();
  const sections = useShortcutSections(ctx);
  const mode = modeOfScopes(ctx.scopes);
  const singleKeys = useKeymapStore((state) => state.singleKeys);
  const normalized = query.trim().toLowerCase();
  const visible = useMemo(() => {
    if (!normalized) return sections;
    return sections
      .map((section) => ({
        ...section,
        hints: section.hints.filter((hint) =>
          `${section.title} ${hint.keys.join(" ")} ${hint.label}`
            .toLowerCase()
            .includes(normalized),
        ),
      }))
      .filter((section) => section.hints.length > 0);
  }, [normalized, sections]);

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!next) setQuery("");
        onOpenChange(next);
      }}
    >
      <DialogContent
        className="flex max-h-[85dvh] max-w-4xl flex-col gap-3"
        onOpenAutoFocus={() => {
          const activeElement = document.activeElement;
          openerRef.current =
            activeElement instanceof HTMLElement && activeElement !== document.body
              ? activeElement
              : null;
        }}
        onCloseAutoFocus={(event) => {
          const opener = openerRef.current;
          openerRef.current = null;
          if (cursorIsInText()) return;
          if (returnToLetter()) {
            event.preventDefault();
            return;
          }
          if (!opener?.isConnected || opener.matches(":disabled")) return;

          event.preventDefault();
          opener.focus({ preventScroll: true });
        }}
      >
        <DialogHeader>
          <DialogTitle>Help and keyboard shortcuts</DialogTitle>
          <DialogDescription>
            {singleKeys ? (
              "Type to filter; Esc or ? closes."
            ) : (
              <>
                Single-key shortcuts are off (
                <Link
                  to="/settings/$section"
                  params={{ section: "keybindings" }}
                  onClick={() => onOpenChange(false)}
                  className="underline underline-offset-2 hover:text-foreground"
                >
                  Settings → Keyboard
                </Link>
                ): keys with ⌘ or Ctrl still work, and the palette runs everything. Type to filter;
                Esc or ? closes.
              </>
            )}
          </DialogDescription>
        </DialogHeader>
        {mode ? <ModeHelp mode={mode} /> : null}
        <Input
          aria-label="Filter shortcuts"
          value={query}
          onChange={(event) => setQuery(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Escape" || !pressedOverlayKey(event, "help.close")) return;
            if (query !== "") return;
            event.preventDefault();
            onOpenChange(false);
          }}
          placeholder="archive, label, g i…"
          className="h-9"
        />
        <div
          className="min-h-0 flex-1 overflow-auto rounded-sm pr-1 focus-visible:outline-2 focus-visible:outline-ring"
          tabIndex={0}
          role="region"
          aria-label="Shortcuts"
        >
          {visible.length === 0 ? (
            <p className="py-8 text-center text-sm text-muted-foreground">No matching shortcuts.</p>
          ) : (
            <div className="columns-1 gap-8 md:columns-2">
              {visible.map((section) => (
                <section key={section.id} className="mb-5 break-inside-avoid">
                  <h2 className="mb-1.5 border-b border-border pb-1 text-xs font-semibold text-muted-foreground">
                    {section.title}
                  </h2>
                  <ul>
                    {withSecondKeys(section.hints).map((hint) => (
                      <HelpRow key={`${section.id}-${hint.id}`} hint={hint} />
                    ))}
                  </ul>
                </section>
              ))}
            </div>
          )}
        </div>
        <a
          href="https://mxr.sh/guides/accounts/"
          target="_blank"
          rel="noreferrer"
          className="inline-flex min-h-6 w-fit items-center gap-1 text-xs text-muted-foreground underline underline-offset-4 hover:text-foreground"
        >
          Account setup guide <ExternalLink className="size-3" />
        </a>
      </DialogContent>
    </Dialog>
  );
}

function HelpRow({ hint }: { hint: ShortcutHint }) {
  return (
    <li className="flex items-baseline gap-2 py-1">
      <span className="flex shrink-0 gap-1">
        {hint.keys.slice(0, 2).map((key) => (
          <KeyChip key={key}>{key}</KeyChip>
        ))}
      </span>
      <span className="min-w-0 text-sm leading-5">
        {/* Keys that don't apply here step back in colour, not opacity: a
            faded muted note would fall below 4.5:1. */}
        <span className={hint.live ? "text-foreground" : "text-muted-foreground"}>
          {hint.label}
        </span>
      </span>
    </li>
  );
}
