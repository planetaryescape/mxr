import { ActionKey } from "@/components/ActionKey";
import { RefreshCw } from "lucide-react";
import { useLayoutEffect, useRef, useState } from "react";

import { ConnectionNotice } from "@/components/ConnectionNotice";
import { AccountMark } from "@/components/AccountMark";
import { KeyChip } from "@/components/KeyChip";
import { useLetterWayOut } from "@/features/compose/useLetterWayOut";
import { InstallOffer } from "@/features/install/InstallOffer";
import { useSyncHealthToasts } from "@/features/freshness/AccountSyncHealth";
import { useAccountIdentities } from "@/features/accounts/useAccountIdentities";
import { useFreshnessLive } from "@/features/freshness/api";
import { FreshnessIndicator } from "@/features/freshness/FreshnessIndicator";
import {
  pageKeyHints,
  useActionContext,
  useActionPrimaryHints,
  type ShortcutHint,
} from "@/lib/actions";
import { useDaemonDown } from "@/lib/daemonAvailability";
import { plural } from "@/lib/format";
import { formatChord } from "@/lib/keys/chord";
import { cn } from "@/lib/utils";
import { useConnectionStore } from "@/state/connectionStore";
import { useKeyScope } from "@/state/keyScopeStore";
import { useLitReasonStore } from "@/state/litReasonStore";
import { useModals } from "@/state/modalStore";
import { usePageKeysStore, type OtherKey } from "@/state/pageKeysStore";

const WHILE_WRITING = ["compose.send"];

export function StatusBar() {
  const sync = useConnectionStore((s) => s.syncProgress);
  const reindex = useConnectionStore((s) => s.semanticReindexProgress);
  const pendingPrefix = useKeyScope((s) => s.pendingPrefix);
  const deadEnd = useKeyScope((s) => s.deadEnd);
  const moved = useKeyScope((s) => s.moved);
  const daemonDown = useDaemonDown();
  const setHelpOpen = useModals((s) => s.setHelpOpen);
  const ctx = useActionContext();
  const pageKeys = usePageKeysStore((s) => s.ids);
  const otherKey = usePageKeysStore((s) => s.other);
  const fallback = useActionPrimaryHints(ctx, 5);
  const letterWayOut = useLetterWayOut();
  const writing = letterWayOut !== null && otherKey === null;
  const hints = writing
    ? pageKeyHints(WHILE_WRITING, ctx)
    : pageKeys.length > 0
      ? pageKeyHints(pageKeys, ctx)
      : fallback;
  const reason = useLitReasonStore((s) => s.reason);
  const note = useLitReasonStore((s) => s.note);
  const litAccountId = useLitReasonStore((s) => s.accountId);
  const accounts = useAccountIdentities();
  const litIdentity =
    reason && litAccountId && accounts.marksShown ? accounts.byId.get(litAccountId) : undefined;
  useFreshnessLive();
  useSyncHealthToasts();

  return (
    <>
      <ConnectionNotice />
      {sync ? (
        <span className="inline-flex shrink-0 items-center gap-1.5" role="status">
          <RefreshCw className="size-3 animate-spin text-text-2" />
          <span>
            {sync.total > 0
              ? `Checking mail: ${sync.current} of ${plural(sync.total, "message")}`
              : "Checking mail"}
          </span>
        </span>
      ) : null}
      {reindex ? (
        <span className="shrink-0">
          Preparing search: {Math.round((reindex.current / Math.max(1, reindex.total)) * 100)}%
        </span>
      ) : null}
      {daemonDown ? null : (
        <FreshnessIndicator
          reason={reason}
          note={note}
          leading={
            litIdentity ? (
              <>
                <AccountMark identity={litIdentity} />
                <span className="mx-1">{litIdentity.name}</span>
              </>
            ) : null
          }
        />
      )}
      <span className="ml-auto flex min-w-0 shrink items-center gap-3">
        {pendingPrefix ? (
          <span aria-live="polite" className="inline-flex items-center gap-1 text-foreground">
            <KeyChip>{pendingPrefix}</KeyChip>…
          </span>
        ) : moved ? (
          <span aria-live="polite" className="inline-flex items-center gap-1 text-foreground">
            {moved.key ? (
              <>
                {moved.label} is now <KeyChip>{moved.key}</KeyChip>
              </>
            ) : (
              <>{moved.label} has no key now; find it in the palette</>
            )}
          </span>
        ) : deadEnd ? (
          <span aria-live="polite" className="inline-flex items-center gap-1 text-foreground">
            <KeyChip>{deadEnd}</KeyChip> is not a shortcut
          </span>
        ) : null}
        <KeyStrip
          hints={hints}
          other={writing ? letterWayOut : pageKeys.length > 0 ? otherKey : null}
        />
        <InstallOffer />
        <button
          type="button"
          onClick={() => setHelpOpen(true)}
          className="inline-flex shrink-0 items-center gap-1 rounded-sm px-1 hover:bg-muted hover:text-foreground"
        >
          <ActionKey id="shell.help" decorative />
          <span>All keys</span>
        </button>
      </span>
    </>
  );
}

function KeyStrip({ hints, other }: { hints: readonly ShortcutHint[]; other: OtherKey | null }) {
  const box = useRef<HTMLUListElement>(null);
  const [fits, setFits] = useState(true);
  const signature = [...hints.map((hint) => hint.id), other?.key].join("\u0000");
  useLayoutEffect(() => {
    const node = box.current;
    if (!node) return;
    const measure = () => {
      const first = node.firstElementChild;
      setFits(!first || node.clientWidth >= first.getBoundingClientRect().width - 0.5);
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(node);
    return () => observer.disconnect();
  }, [signature]);
  return (
    <ul
      ref={box}
      aria-label="Keys on this page"
      data-testid="status-keys"
      className={cn(
        "hidden h-5 min-w-0 flex-wrap justify-end gap-x-3 overflow-hidden lg:flex",
        !fits && "invisible",
      )}
    >
      {hints.map((hint) => (
        <li key={hint.id} className="inline-flex h-5 shrink-0 items-center gap-1 whitespace-nowrap">
          <KeyChip>{hint.keys[0]}</KeyChip>
          <span>{hint.shortLabel.toLowerCase()}</span>
        </li>
      ))}
      {other ? (
        <li className="inline-flex h-5 shrink-0 items-center gap-1 whitespace-nowrap">
          <KeyChip>{formatChord(other.key)}</KeyChip>
          <span>{other.label}</span>
        </li>
      ) : null}
    </ul>
  );
}
