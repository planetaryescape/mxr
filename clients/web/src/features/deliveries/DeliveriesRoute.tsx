import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { Package, ScanSearch } from "lucide-react";
import { useState } from "react";
import { toast } from "sonner";

import { fetchDeliveries, scanDeliveries, type DeliveryFilter } from "./api";
import { carrierName, deliveryDay, deliveryTitle, statusLabel, statusTone } from "./describe";
import { useCloseDelivery } from "./useCloseDelivery";
import { Page, PageTabs } from "@/components/Page";
import { PageEmpty, PageError, PageSkeleton } from "@/components/PageParts";
import { Row, RowVerb } from "@/components/Row";
import { useLitRow } from "@/components/useLitRow";
import { Button } from "@/components/ui/button";
import { plural } from "@/lib/format";
import { useUiPrefs } from "@/state/uiPrefsStore";
import { useHeldPending } from "@/hooks/useDelayedPending";
import { SINGLE_PANE_QUERY, useMediaQuery } from "@/hooks/useMediaQuery";

const TOUCH = "pointer-coarse:h-11 pointer-coarse:min-w-11";

const FILTERS: { id: DeliveryFilter; label: string }[] = [
  { id: "active", label: "On the way" },
  { id: "delivered", label: "Delivered" },
  { id: "all", label: "All" },
];

export function DeliveriesRoute() {
  const account = useUiPrefs((s) => s.accountScope) ?? undefined;
  const qc = useQueryClient();
  const navigate = useNavigate();
  const [filter, setFilter] = useState<DeliveryFilter>("active");
  const deliveries = useQuery({
    queryKey: ["deliveries", filter, account ?? "all"],
    queryFn: () => fetchDeliveries(filter, account),
  });
  const singlePane = useMediaQuery(SINGLE_PANE_QUERY);
  const deliveriesHeld = useHeldPending(deliveries.isPending);
  const invalidate = () => qc.invalidateQueries({ queryKey: ["deliveries"] });

  const close = useCloseDelivery();
  const scan = useMutation({
    mutationFn: () => scanDeliveries(),
    onSuccess: ({ summary }) => {
      const headline =
        summary.created > 0
          ? `Found ${plural(summary.created, "new delivery", "new deliveries")}`
          : summary.updated > 0
            ? `Updated ${plural(summary.updated, "delivery", "deliveries")}`
            : "No new deliveries";
      toast.success(headline);
      void invalidate();
    },
    onError: (e) => toast.error("Couldn't look for deliveries", { description: e.message }),
  });

  const rows = deliveries.data?.deliveries ?? [];
  const openEmail = (threadId: string) =>
    void navigate({ to: "/m/$mailbox/$threadId", params: { mailbox: "archive", threadId } });
  const { rowProps } = useLitRow(
    rows.map((delivery) => delivery.id),
    (id) => {
      const threadId = rows.find((delivery) => delivery.id === id)?.thread_id;
      if (threadId) openEmail(threadId);
    },
  );

  return (
    <Page
      title="Deliveries"
      description="Parcels mxr found in your mail."
      overflow={[
        {
          label: scan.isPending ? "Looking…" : "Look through recent mail again",
          icon: ScanSearch,
          onSelect: () => scan.mutate(),
          disabled: scan.isPending,
        },
      ]}
      tabs={<PageTabs label="Delivery filter" value={filter} onChange={setFilter} tabs={FILTERS} />}
    >
      {deliveries.isPending || deliveriesHeld ? (
        <PageSkeleton rows={4} label="Loading deliveries" />
      ) : deliveries.isError ? (
        <PageError
          title="Couldn't load your deliveries"
          error={deliveries.error}
          onRetry={() => void deliveries.refetch()}
        />
      ) : rows.length === 0 ? (
        <PageEmpty
          icon={Package}
          title={filter === "active" ? "Nothing on the way" : "No deliveries yet"}
          body="When a shop emails you about a parcel, it appears here with its latest status."
          action={
            <Button
              size="sm"
              variant="outline"
              onClick={() => scan.mutate()}
              disabled={scan.isPending}
            >
              Look through recent mail
            </Button>
          }
        />
      ) : (
        <ul aria-label="Deliveries">
          {rows.map((delivery) => {
            const title = deliveryTitle(delivery);
            const carrier = delivery.carrier ? carrierName(delivery.carrier) : null;
            const items = (delivery.items ?? []).map((item) => item.name).join(", ");
            const eta = deliveryDay(delivery);
            const detail = [
              items,
              carrier === title ? null : carrier,
              delivery.order_number ? `order ${delivery.order_number}` : null,
              delivery.tracking_number,
            ]
              .filter(Boolean)
              .join(" · ");
            const threadId = delivery.thread_id;
            const row = rowProps(delivery.id);
            const status = (
              <span className={statusTone(delivery.status)}>{statusLabel(delivery.status)}</span>
            );
            const actions = (
              <>
                {delivery.tracking_url ? (
                  <RowVerb label="Track" href={delivery.tracking_url} className={TOUCH} />
                ) : null}
                {threadId ? (
                  <RowVerb
                    label="Open email"
                    short="Email"
                    className={TOUCH}
                    onClick={() => openEmail(threadId)}
                  />
                ) : null}
                {!delivery.delivered_at ? (
                  <RowVerb
                    label="Delivered"
                    className={TOUCH}
                    ariaLabel={`Mark ${title} delivered`}
                    onClick={() => close.mutate({ delivery, title, as: "delivered" })}
                  />
                ) : null}
                <RowVerb
                  label="Dismiss"
                  className={TOUCH}
                  ariaLabel={`Dismiss ${title}`}
                  onClick={() => close.mutate({ delivery, title, as: "dismissed" })}
                />
              </>
            );
            return (
              <Row
                accountId={delivery.account_id}
                key={delivery.id}
                {...row}
                lead={<Package aria-hidden className="size-4 text-text-3" />}
                primary={title}
                secondary={
                  singlePane ? (
                    <>
                      {status}
                      {eta ? ` · ${eta}` : ""}
                    </>
                  ) : (
                    detail || undefined
                  )
                }
                trail={singlePane ? undefined : status}
                time={eta && !singlePane ? <span>{eta}</span> : undefined}
                verbs={singlePane ? undefined : actions}
                hint={
                  singlePane && row.lit ? (
                    <div className="flex flex-wrap items-center gap-x-2 px-3 text-text-2">
                      {actions}
                    </div>
                  ) : undefined
                }
              />
            );
          })}
        </ul>
      )}
    </Page>
  );
}
