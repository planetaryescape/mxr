import {
  useMutation,
  useQuery,
  useQueryClient,
  type QueryClient,
  type QueryKey,
} from "@tanstack/react-query";
import { Ban, type LucideIcon, Shield } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { toast } from "sonner";

import {
  clearScreenerDecision,
  fetchScreenerDecisions,
  fetchScreenerQueue,
  setScreenerDecision,
  type ScreenerDisposition,
  type ScreenerEntry,
} from "./api";
import { Avatar } from "@/components/Avatar";
import { MODE_GLYPHS } from "@/components/ModeMark";
import { Page, PageTabs } from "@/components/Page";
import { PageEmpty, PageError, PageSkeleton, RuledList, RuledRow } from "@/components/PageParts";
import { Row, RowVerb, type LampVia } from "@/components/Row";
import { Button } from "@/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { fetchAccounts } from "@/features/accounts/api";
import { invalidateMailQueries } from "@/features/mail-actions/mailQueryInvalidation";
import { claimUndo, offerUndo } from "@/features/mail-actions/mailUndo";
import { refuseWhileDaemonDown } from "@/lib/daemonAvailability";
import { useUiPrefs } from "@/state/uiPrefsStore";
import { SINGLE_PANE_QUERY, useMediaQuery } from "@/hooks/useMediaQuery";
import { useShortcutScope } from "@/hooks/useShortcutScope";
import { formatWhen, formatRelative, plural } from "@/lib/format";
import { useScopeController } from "@/lib/keys/controllers";
import { stripKeys } from "@/lib/actions/definition";
import { usePageKeys } from "@/state/pageKeysStore";
import { useHeldPending } from "@/hooks/useDelayedPending";

type Tab = "queue" | "decisions";

interface Decision {
  entry: ScreenerEntry;
  disposition: ScreenerDisposition;
}

interface ScreenerQueuePage {
  entries: ScreenerEntry[];
}

function restoreEntry(
  qc: QueryClient,
  key: QueryKey,
  before: ScreenerQueuePage | undefined,
  entry: ScreenerEntry,
): void {
  const at = before?.entries.findIndex((e) => e.sender_email === entry.sender_email) ?? -1;
  if (at < 0) return;
  qc.setQueryData<ScreenerQueuePage>(key, (page) => {
    if (!page || page.entries.some((e) => e.sender_email === entry.sender_email)) return page;
    return { ...page, entries: page.entries.toSpliced(at, 0, entry) };
  });
}

const DECISIONS: {
  disposition: ScreenerDisposition;
  label: string;
  key: string;
  Icon: LucideIcon;
}[] = [
  { disposition: "allow", label: "Messages", key: "a", Icon: MODE_GLYPHS.messages },
  { disposition: "feed", label: "Newsletters", key: "f", Icon: MODE_GLYPHS.reading },
  { disposition: "paper_trail", label: "Notices", key: "p", Icon: MODE_GLYPHS.updates },
  { disposition: "deny", label: "Screen out", key: "d", Icon: Ban },
];

const DISPOSITION_LABELS: Record<ScreenerDisposition, string> = {
  allow: "Messages",
  deny: "Screened out",
  feed: "Newsletters",
  paper_trail: "Notices",
  unknown: "Not decided",
};

export function ScreenerRoute({ account: linked }: { account?: string } = {}) {
  const [tab, setTab] = useState<Tab>("queue");
  const [accountId, setAccountId] = useState<string | null>(null);
  const scope = useUiPrefs((s) => s.accountScope);
  const accounts = useQuery({ queryKey: ["accounts"], queryFn: fetchAccounts });
  const accountsHeld = useHeldPending(accounts.isPending);
  const accountList = accounts.data?.accounts ?? [];
  const activeAccountId = accountId ?? linked ?? scope ?? accountList[0]?.account_id ?? null;
  const account = accountList.find((item) => item.account_id === activeAccountId);

  const accountPicker =
    accountList.length > 1 ? (
      <Select value={activeAccountId ?? undefined} onValueChange={setAccountId}>
        <SelectTrigger
          className="h-8 w-auto max-w-full gap-2 text-sm"
          aria-label="Screener account"
        >
          <SelectValue placeholder="Choose an account" />
        </SelectTrigger>
        <SelectContent>
          {accountList.map((item) => (
            <SelectItem key={item.account_id} value={item.account_id} className="text-sm">
              {item.email}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
    ) : null;

  return (
    <Page
      title="Screener"
      description={
        accountList.length > 1
          ? "People who write to you for the first time wait here until you decide. Each account has its own list."
          : "People who write to you for the first time wait here until you decide."
      }
      toolbar={accountPicker}
      tabs={
        <PageTabs
          label="Screener views"
          value={tab}
          onChange={setTab}
          tabs={[
            { id: "queue", label: "Waiting" },
            { id: "decisions", label: "Decided" },
          ]}
        />
      }
    >
      {accounts.isPending || accountsHeld ? (
        <PageSkeleton label="Loading accounts" />
      ) : accounts.isError ? (
        <PageError
          title="Couldn't load your accounts"
          error={accounts.error}
          onRetry={() => void accounts.refetch()}
        />
      ) : !account ? (
        <PageEmpty
          title="No account yet"
          body="Add a mail account, and new senders wait here for your decision."
        />
      ) : tab === "queue" ? (
        <ScreenerQueue key={account.account_id} accountId={account.account_id} />
      ) : (
        <ScreenerDecisions accountId={account.account_id} />
      )}
    </Page>
  );
}

function ScreenerQueue({ accountId }: { accountId: string }) {
  const qc = useQueryClient();
  const [focused, setFocused] = useState(0);
  const via = useRef<LampVia>("key");
  const deciding = useRef(new Set<string>());
  const [allSenders, setAllSenders] = useState(false);
  const queue = useQuery({
    queryKey: ["screener", accountId, allSenders],
    queryFn: () =>
      allSenders ? fetchScreenerQueue(accountId, true) : fetchScreenerQueue(accountId),
  });
  const singlePane = useMediaQuery(SINGLE_PANE_QUERY);
  const queueHeld = useHeldPending(queue.isPending);
  const queueKey = ["screener", accountId];
  const decide = useMutation({
    mutationKey: ["screener-decide", accountId],
    mutationFn: ({ entry, disposition }: Decision) =>
      setScreenerDecision({ accountId, senderEmail: entry.sender_email, disposition }),
    onMutate: async ({ entry }) => {
      const claim = claimUndo({ touchesMail: false });
      await qc.cancelQueries({ queryKey: queueKey });
      const before = qc.getQueriesData<ScreenerQueuePage>({ queryKey: queueKey });
      qc.setQueriesData<ScreenerQueuePage>({ queryKey: queueKey }, (page) =>
        page
          ? { ...page, entries: page.entries.filter((e) => e.sender_email !== entry.sender_email) }
          : page,
      );
      const putBack = async (expiresAt?: number) => {
        await qc.cancelQueries({ queryKey: queueKey });
        if (expiresAt !== undefined && Date.now() >= expiresAt) return;
        for (const [key, page] of before) restoreEntry(qc, key, page, entry);
        const restored = qc.getQueryData<ScreenerQueuePage>(["screener", accountId, allSenders]);
        const at =
          restored?.entries.findIndex((row) => row.sender_email === entry.sender_email) ?? -1;
        if (at >= 0) setFocused(at);
      };
      return { claim, putBack };
    },
    onSuccess: (_result, { entry, disposition }, { claim, putBack }) => {
      const name = entry.display_name || entry.sender_email;
      claim.settle(
        offerUndo(
          "screen-sender",
          `${DISPOSITION_LABELS[disposition]}: ${name}`,
          `screen-${accountId}-${entry.sender_email}`,
          async (expiresAt) => {
            try {
              await putBack(expiresAt);
              if (Date.now() >= expiresAt) return false;
              await clearScreenerDecision({
                accountId,
                senderEmail: entry.sender_email,
                expiresAt,
              });
              toast.success(`${name} waits in the Screener again`);
              return true;
            } catch (error) {
              toast.error(`Could not undo the decision on ${name}`, {
                description: error instanceof Error ? error.message : String(error),
              });
              return false;
            } finally {
              refresh();
            }
          },
          claim.run,
        ),
      );
    },
    onError: (error, { entry }, context) => {
      context?.claim.settle(null);
      void context?.putBack();
      toast.error(`Could not screen ${entry.sender_email}`, { description: error.message });
    },
    onSettled: (_result, _error, { entry }) => {
      deciding.current.delete(entry.sender_email);
      if (qc.isMutating({ mutationKey: ["screener-decide", accountId] }) === 1) refresh();
    },
  });
  const refresh = () => {
    void qc.invalidateQueries({ queryKey: queueKey });
    void qc.invalidateQueries({ queryKey: ["screener-decisions", accountId] });
    void invalidateMailQueries(qc);
  };
  const rows = queue.data?.entries ?? [];

  useEffect(() => {
    if (focused >= rows.length) setFocused(Math.max(0, rows.length - 1));
  }, [focused, rows.length]);

  const decideOn = (entry: Decision["entry"], disposition: ScreenerDisposition) => {
    if (refuseWhileDaemonDown("screen this sender")) return;
    if (deciding.current.has(entry.sender_email)) return;
    deciding.current.add(entry.sender_email);
    decide.mutate({ entry, disposition });
  };
  const decideFocused = (disposition: ScreenerDisposition) => {
    const entry = rows[focused];
    if (!entry) return;
    decideOn(entry, disposition);
  };

  useShortcutScope("screener", rows.length > 0);
  useScopeController("screener", {
    allow: () => decideFocused("allow"),
    deny: () => decideFocused("deny"),
    feed: () => decideFocused("feed"),
    paperTrail: () => decideFocused("paper_trail"),
    down: () => {
      via.current = "key";
      setFocused((current) => Math.min(rows.length - 1, current + 1));
    },
    up: () => {
      via.current = "key";
      setFocused((current) => Math.max(0, current - 1));
    },
  });
  usePageKeys(rows.length > 0 ? stripKeys("screener") : []);

  if (queue.isPending || queueHeld) return <PageSkeleton label="Loading senders" />;
  if (queue.isError)
    return (
      <PageError
        title="Couldn't load the senders"
        error={queue.error}
        onRetry={() => void queue.refetch()}
      />
    );
  const scope = (
    <Button
      variant="link"
      size="sm"
      className="px-0"
      onClick={() => setAllSenders((current) => !current)}
    >
      {allSenders ? "Only new senders" : "Show all senders"}
    </Button>
  );
  if (rows.length === 0)
    return (
      <>
        <PageEmpty
          icon={Shield}
          title="Nobody is waiting"
          body={
            allSenders
              ? "You have decided about every sender."
              : "When somebody writes to you for the first time, they appear here before they reach your inbox."
          }
        />
        <div className="mt-2">{scope}</div>
      </>
    );

  return (
    <>
      <p className="type-meta mb-3 flex flex-wrap items-center gap-x-3 px-2 text-text-2">
        <span>
          {plural(rows.length, "sender")} {allSenders ? "without a decision." : "waiting."}
        </span>
        {scope}
      </p>
      <ul aria-label="Senders waiting" data-mode-pane="" tabIndex={-1} className="outline-none">
        {rows.map((entry, index) => {
          const name = entry.display_name || entry.sender_email;
          const lit = index === focused;
          const choices = DECISIONS.map(({ disposition, label, key, Icon }) => (
            <RowVerb
              key={disposition}
              keys={key}
              label={label}
              short={label}
              Icon={singlePane ? undefined : Icon}
              ariaLabel={`${label} ${entry.sender_email}`}
              onClick={() => decideOn(entry, disposition)}
            />
          ));
          return (
            <Row
              key={entry.sender_email}
              accountId={accountId}
              data-testid="screener-row"
              lit={lit}
              via={via.current}
              lead={<Avatar name={name} />}
              primary={name}
              secondary={
                singlePane
                  ? entry.latest_subject
                  : `${entry.sender_email} · ${plural(entry.message_count, "message")} · ${entry.latest_subject}`
              }
              time={<span>{formatWhen(entry.latest_at)}</span>}
              verbs={singlePane ? undefined : choices}
              hint={
                singlePane && lit ? (
                  <div className="type-meta flex flex-wrap items-center gap-x-1 px-2 text-text-2">
                    {choices}
                  </div>
                ) : undefined
              }
              renderMain={(content, className) => (
                <button
                  type="button"
                  className={className}
                  aria-label={`${name} (${entry.sender_email})`}
                  onClick={() => {
                    via.current = "pointer";
                    setFocused(index);
                  }}
                >
                  {content}
                </button>
              )}
            />
          );
        })}
      </ul>
    </>
  );
}

function ScreenerDecisions({ accountId }: { accountId: string }) {
  const qc = useQueryClient();
  const decisions = useQuery({
    queryKey: ["screener-decisions", accountId],
    queryFn: () => fetchScreenerDecisions(accountId),
  });
  const decisionsHeld = useHeldPending(decisions.isPending);
  const clear = useMutation({
    mutationFn: (senderEmail: string) => clearScreenerDecision({ accountId, senderEmail }),
    onSuccess: (_result, senderEmail) => {
      toast.success(`${senderEmail} waits in the Screener again`);
      void qc.invalidateQueries({ queryKey: ["screener-decisions", accountId] });
      void qc.invalidateQueries({ queryKey: ["screener", accountId] });
      void invalidateMailQueries(qc);
    },
    onError: (error) => toast.error("Couldn't undo the decision", { description: error.message }),
  });
  const rows = decisions.data?.decisions ?? [];

  if (decisions.isPending || decisionsHeld) return <PageSkeleton label="Loading decisions" />;
  if (decisions.isError)
    return (
      <PageError
        title="Couldn't load your decisions"
        error={decisions.error}
        onRetry={() => void decisions.refetch()}
      />
    );
  if (rows.length === 0)
    return (
      <PageEmpty
        title="No decisions yet"
        body="Every sender you decide about is listed here, so you can change your mind."
      />
    );

  return (
    <RuledList label="Senders you decided about">
      {rows.map((decision) => (
        <RuledRow
          key={decision.sender_email}
          title={decision.sender_email}
          meta={`${DISPOSITION_LABELS[decision.disposition] ?? decision.disposition}${decision.route_label ? ` to ${decision.route_label}` : ""} · ${formatRelative(decision.decided_at)}`}
          actions={
            <Button
              variant="ghost"
              size="sm"
              disabled={clear.isPending}
              aria-label={`Decide again about ${decision.sender_email}`}
              onClick={() => clear.mutate(decision.sender_email)}
            >
              Decide again
            </Button>
          }
        />
      ))}
    </RuledList>
  );
}
