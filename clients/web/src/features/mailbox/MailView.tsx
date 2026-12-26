import { Link, Navigate } from "@tanstack/react-router";
import {
  Archive,
  Bookmark,
  FolderOpen,
  type LucideIcon,
  Rows3,
  Send,
  ShieldAlert,
  SquareStack,
  Star,
  Trash2,
} from "lucide-react";
import { useMemo } from "react";

import { syncNow } from "./actions";
import { lensesFromShell, resolveLens, type LensRoute, type MailLens } from "./lenses";
import { ListWithReader } from "./ListWithReader";
import { useDelayedPending } from "@/hooks/useDelayedPending";
import { useMailboxQuery, useShellQuery } from "./useMailboxQuery";
import { DaemonUnavailableError } from "@/api/client";
import { PageFrame } from "@/components/PageFrame";
import { PageEmpty, PageError, PageSkeleton } from "@/components/PageParts";
import { Button } from "@/components/ui/button";
import { NextPlace } from "@/features/modes/NextPlace";
import { useProjectedGroups } from "@/features/mail-actions/pendingMailOps";
import { formatRelative, plural } from "@/lib/format";
import { useConnectionStore } from "@/state/connectionStore";
import { useUiPrefs } from "@/state/uiPrefsStore";

const EMPTY_ICONS: Record<string, LucideIcon> = {
  sent: Send,
  starred: Star,
  trash: Trash2,
  spam: ShieldAlert,
  archive: Archive,
};

const EMPTY_BODIES: Record<string, string> = {
  sent: "Emails you send show up here.",
  starred: "Star an email to keep it here.",
  trash: "Emails you delete show up here.",
  spam: "Nothing was marked as spam.",
};

const PAGE_MAILBOXES: Record<string, string> = {
  snoozed: "/snoozed",
  drafts: "/drafts",
  "reply-later": "/reply-queue",
  subscriptions: "/subscriptions",
};

export function MailView({ route }: { route: LensRoute }) {
  const shell = useShellQuery();
  const lenses = useMemo(() => lensesFromShell(shell.data), [shell.data]);
  const phase = useDelayedPending(shell.isLoading);

  if (route.kind === "system" && PAGE_MAILBOXES[route.mailbox]) {
    return <Navigate to={PAGE_MAILBOXES[route.mailbox]!} replace />;
  }
  const needsShell = route.kind !== "system" || route.mailbox !== "inbox";
  if (needsShell && !shell.data && (shell.fetchStatus === "paused" || shell.isError)) {
    return (
      <section className="flex min-h-0 flex-1 flex-col bg-background">
        <PageFrame title="Mail" />
        <PageError
          framed
          title="Couldn't load mail lists"
          error={shell.error ?? new DaemonUnavailableError()}
          onRetry={() => void shell.refetch()}
        />
      </section>
    );
  }
  const lens = resolveLens(route, lenses);
  if (!lens) {
    if (phase !== "ready") {
      return (
        <PageSkeleton framed lead="avatar" shown={phase === "skeleton"} label="Loading mail" />
      );
    }
    const missingTitle =
      route.kind === "label"
        ? "No label by that name"
        : route.kind === "category"
          ? "No category by that name"
          : route.kind === "saved"
            ? "No saved search by that name"
            : "No such mailbox";
    return (
      <section className="flex min-h-0 flex-1 flex-col bg-background">
        <PageFrame title={missingTitle} />
        <PageEmpty
          framed
          title="It may have been renamed or deleted."
          action={
            <Button asChild variant="outline" size="sm">
              <Link to="/m/$mailbox" params={{ mailbox: "inbox" }}>
                Go to Inbox
              </Link>
            </Button>
          }
        />
      </section>
    );
  }
  return <LensView lens={lens} />;
}

function LensView({ lens }: { lens: MailLens }) {
  const { query: mailbox, onViewChange, loadMore } = useMailboxQuery(lens);
  const groups = useProjectedGroups(mailbox.data?.mailbox.groups, lens.identity);
  const listMode = useUiPrefs((s) => s.listMode);
  const setListMode = useUiPrefs((s) => s.setListMode);
  const account = useUiPrefs((s) => s.accountScope);
  const counts = mailbox.data?.mailbox.counts;
  const degraded = mailbox.data?.mailbox.degraded;

  return (
    <ListWithReader
      basePath={lens.path}
      title={lens.label}
      keepOpened={lens.section === "saved"}
      meta={
        counts
          ? (kept) => countLine(groups, mailbox.hasNextPage, listMode, counts.total ?? 0, kept)
          : null
      }
      groups={groups}
      scopeKey={`${lens.key}|${account ?? "all"}|${listMode}`}
      status={mailbox}
      hasMore={mailbox.hasNextPage}
      loadingMore={mailbox.isFetchingNextPage}
      onLoadMore={loadMore}
      onViewChange={onViewChange}
      queueLabel={lens.section === "labels" ? lens.labelName : undefined}
      rowGists={lens.key === "inbox" || lens.section === "labels"}
      modeChips={lens.key === "inbox"}
      neverArchives={["archive", "drafts", "sent", "spam", "trash"].includes(lens.key)}
      inboxMark={!["inbox", "trash", "spam"].includes(lens.identity.kind)}
      empty={<EmptyLens lens={lens} />}
      purpose={lensPurpose(lens)}
      toolbar={
        degraded ? (
          <p role="status" className="type-meta text-text-2">
            {degraded.notice}
          </p>
        ) : undefined
      }
      overflow={[
        {
          label: listMode === "threads" ? "Show single messages" : "Group into conversations",
          icon: listMode === "threads" ? SquareStack : Rows3,
          onSelect: () => setListMode(listMode === "threads" ? "messages" : "threads"),
        },
      ]}
    />
  );
}

const SYSTEM_PURPOSE = new Map([
  ["inbox", "Everything that arrived. Each row shows the mode it went to."],
  ["starred", "Messages you starred."],
  ["sent", "Mail you sent."],
  ["drafts", "Messages you started and haven't sent."],
  ["archive", "Mail from every mailbox, archived or not."],
  ["spam", "Mail your mail service marked as spam."],
  ["trash", "Deleted mail, until your mail service empties it."],
]);

function lensPurpose(lens: MailLens): string {
  if (lens.section === "labels") return `Mail labelled ${lens.label}.`;
  if (lens.section === "categories") return `Mail sorted into ${lens.label}.`;
  if (lens.section === "saved") return "A saved search, run again each time you open it.";
  return SYSTEM_PURPOSE.get(lens.key) ?? "Mail in this place.";
}

function countLine(
  groups: readonly { rows: readonly unknown[] }[],
  hasMore: boolean,
  listMode: string,
  messageTotal: number,
  kept: number,
): string {
  if (listMode !== "threads")
    return messageTotal + kept === 0 ? "" : plural(messageTotal + kept, "message");
  const loaded = groups.reduce((sum, group) => sum + group.rows.length, kept);
  if (loaded === 0) return "";
  return hasMore ? `${loaded.toLocaleString()}+ conversations` : plural(loaded, "conversation");
}

function EmptyLens({ lens }: { lens: MailLens }) {
  const sync = useConnectionStore((s) => s.syncProgress);
  const lastEventAt = useConnectionStore((s) => s.lastEventAt);
  if (sync) {
    return (
      <PageEmpty
        framed
        title="Syncing your mail"
        body={
          sync.total > 0
            ? `${sync.current} of ${plural(sync.total, "message")} so far`
            : "Fetching the first messages"
        }
      />
    );
  }
  if (lens.key === "inbox") {
    return (
      <PageEmpty
        framed
        glyph="inbox"
        title="Inbox zero"
        body={
          <>
            {lastEventAt
              ? `Last update ${formatRelative(new Date(lastEventAt))}.`
              : "Nothing is waiting on you."}
            <NextPlace current="inbox" />
          </>
        }
        action={
          <Button variant="outline" size="sm" onClick={() => void syncNow()}>
            Check for mail
          </Button>
        }
      />
    );
  }
  return (
    <PageEmpty
      framed
      icon={lens.section === "saved" ? Bookmark : (EMPTY_ICONS[lens.key] ?? FolderOpen)}
      title={`Nothing in ${lens.label}`}
      body={
        lens.section === "saved"
          ? "No conversations match this saved search right now."
          : (EMPTY_BODIES[lens.key] ?? "No conversations here yet.")
      }
    />
  );
}
