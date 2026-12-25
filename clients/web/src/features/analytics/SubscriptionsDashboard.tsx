import { useMutation, useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { toast } from "sonner";

import { fetchSubscriptions, type SubscriptionSummary } from "./api";
import { Segmented, useDrillToSearch } from "./analyticsParts";
import { PageSection } from "@/components/Page";
import { PageEmpty, PageError, PageNote, PageSkeleton } from "@/components/PageParts";
import { Row, RowVerb } from "@/components/Row";
import { useLitRow } from "@/components/useLitRow";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { announceUnsubscribed } from "@/features/mail-actions/unsubscribePage";
import { unsubscribeFromSender } from "@/features/mailbox/api";
import { formatWhen, plural } from "@/lib/format";
import { useUiPrefs } from "@/state/uiPrefsStore";
import { useHeldPending } from "@/hooks/useDelayedPending";

type Sort = "low-open" | "volume" | "recent";

const SORTS: { id: Sort; label: string }[] = [
  { id: "low-open", label: "Least opened" },
  { id: "volume", label: "Most mail" },
  { id: "recent", label: "Newest" },
];

export function SubscriptionsDashboard() {
  const account = useUiPrefs((s) => s.accountScope) ?? undefined;
  const drill = useDrillToSearch();
  const [sort, setSort] = useState<Sort>("low-open");
  const [confirm, setConfirm] = useState<SubscriptionSummary | null>(null);
  const subscriptions = useQuery({
    queryKey: ["subscriptions", account ?? "all"],
    queryFn: () => fetchSubscriptions(account),
  });
  const subscriptionsHeld = useHeldPending(subscriptions.isPending);
  const unsubscribe = useMutation({
    mutationFn: ({ messageId }: { messageId: string; name: string }) =>
      unsubscribeFromSender({ messageId }),
    onSuccess: (response, { name }) => {
      announceUnsubscribed(name, response.open_url);
      setConfirm(null);
    },
    onError: (error) => toast.error("Couldn't unsubscribe", { description: error.message }),
  });
  const rows = sortSubscriptions(subscriptions.data?.subscriptions ?? [], sort);
  const { rowProps } = useLitRow(rows.map(rowId), (id) => {
    const row = rows.find((candidate) => rowId(candidate) === id);
    if (row) drill(`from:${row.sender_email}`);
  });

  return (
    <>
      <PageSection
        title="Newsletters"
        description={subscriptions.data ? sendersLine(rows) : undefined}
        actions={<Segmented value={sort} options={SORTS} onChange={setSort} label="Sort senders" />}
      >
        <PageNote>Choose a sender to see its mail.</PageNote>
        {subscriptions.isPending || subscriptionsHeld ? (
          <PageSkeleton label="Loading newsletters" />
        ) : subscriptions.isError ? (
          <PageError
            title="Couldn't load your newsletters"
            error={subscriptions.error}
            onRetry={() => void subscriptions.refetch()}
          />
        ) : rows.length === 0 ? (
          <PageEmpty
            title="No newsletters yet"
            body="Senders you subscribe to appear here, with how much of their mail you open."
          />
        ) : (
          <ul aria-label="Subscriptions">
            {rows.map((row) => {
              const id = rowId(row);
              return (
                <Row
                  accountId={row.account_id}
                  key={id}
                  {...rowProps(id)}
                  primary={row.sender_name || row.sender_email}
                  secondary={[mailLine(row), row.latest_subject].filter(Boolean).join(" · ")}
                  time={<span>{formatWhen(row.latest_date)}</span>}
                  verbs={
                    row.latest_message_id ? (
                      <RowVerb
                        label="Unsubscribe"
                        ariaLabel={`Unsubscribe from ${row.sender_name || row.sender_email}`}
                        onClick={() => setConfirm(row)}
                      />
                    ) : undefined
                  }
                  renderMain={(content, className) => (
                    <button
                      type="button"
                      className={className}
                      aria-label={`${row.sender_name || row.sender_email}, see mail`}
                      onClick={() => drill(`from:${row.sender_email}`)}
                    >
                      {content}
                    </button>
                  )}
                />
              );
            })}
          </ul>
        )}
      </PageSection>
      <AlertDialog open={Boolean(confirm)} onOpenChange={(open) => !open && setConfirm(null)}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>
              Unsubscribe from {confirm?.sender_name || confirm?.sender_email}?
            </AlertDialogTitle>
            <AlertDialogDescription>
              mxr asks the sender to stop. If the sender wants you to do it on their page, mxr gives
              you a link to that page.
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel disabled={unsubscribe.isPending}>Cancel</AlertDialogCancel>
            <AlertDialogAction
              variant="destructive"
              disabled={!confirm?.latest_message_id || unsubscribe.isPending}
              onClick={(event) => {
                event.preventDefault();
                if (!confirm?.latest_message_id) return;
                unsubscribe.mutate({
                  messageId: confirm.latest_message_id,
                  name: confirm.sender_name || confirm.sender_email,
                });
              }}
            >
              Unsubscribe
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </>
  );
}

const rowId = (row: SubscriptionSummary) => `${row.account_id ?? ""}:${row.sender_email}`;

function openRate(row: SubscriptionSummary): number {
  if (!row.message_count) return 0;
  return row.opened_count / row.message_count;
}

function mailLine(row: SubscriptionSummary): string {
  const mail = plural(row.message_count, "email");
  return row.opened_count > 0 ? `${mail}, ${row.opened_count.toLocaleString()} opened` : mail;
}

function sendersLine(rows: SubscriptionSummary[]): string {
  const senders = plural(rows.length, "sender");
  const unopened = rows.filter((row) => row.opened_count === 0).length;
  if (unopened === 0) return senders;
  if (rows.length === 1) return `${senders}. You have not opened its mail.`;
  if (unopened === rows.length) return `${senders}. You have not opened mail from any of them.`;
  return `${senders}. You have not opened mail from ${unopened.toLocaleString()} of them.`;
}

function sortSubscriptions(rows: SubscriptionSummary[], sort: Sort) {
  return rows.toSorted((a, b) => {
    if (sort === "volume") return b.message_count - a.message_count;
    if (sort === "recent")
      return String(b.latest_date ?? "").localeCompare(String(a.latest_date ?? ""));
    return openRate(a) - openRate(b) || b.message_count - a.message_count;
  });
}
