import { Copy, Mail } from "lucide-react";
import { memo } from "react";

import { ActionKey } from "@/components/ActionKey";
import { withKey } from "@/lib/actions/definition";
import { plural } from "@/lib/format";
import { cn } from "@/lib/utils";

import type { RecordSubscription, RecordSubscriptions } from "./api";
import { formatDate } from "@/lib/format";
import { OpenDot, Provenance } from "./RecordParts";
import { splitLive, subscriptionAmountUnchecked, whenLabel } from "./subscriptionRows";
import { SectionHeading } from "@/components/SectionHeading";
import { useKeymapVersion } from "@/state/keymapStore";

const SubscriptionRow = memo(function SubscriptionRow({
  subscription,
  index,
  focused,
  onSelect,
}: {
  subscription: RecordSubscription;
  index: number;
  focused: boolean;
  onSelect: (subscription: RecordSubscription) => void;
}) {
  const ended = subscription.status === "ended";
  return (
    <li
      data-index={index}
      data-testid="subscription-row"
      data-id={subscription.id}
      data-status={subscription.status}
      aria-current={focused ? "true" : undefined}
      className={cn("type-body mx-2 rounded-lg", focused ? "bg-selection" : "hover:bg-ink-lamp")}
    >
      <button
        type="button"
        onClick={() => onSelect(subscription)}
        className="block w-full rounded-lg px-3 py-2 text-left outline-none focus-visible:ring-2 focus-visible:ring-signal"
      >
        <div className="grid grid-cols-[minmax(0,1fr)_auto] items-baseline gap-x-3 @2xl:grid-cols-[minmax(0,1fr)_7.5rem_6rem_12rem]">
          <span
            className={cn("min-w-0 truncate font-medium", ended ? "text-text-2" : "text-text-1")}
          >
            {subscription.title}
            {subscription.confirmed ? null : (
              <span className="font-normal text-text-2"> · seen twice</span>
            )}
          </span>
          <span
            data-testid="subscription-amount"
            className="inline-flex items-center justify-end gap-1.5 tabular-nums text-text-1"
          >
            {subscription.amount && subscriptionAmountUnchecked(subscription) ? (
              <OpenDot label="amount unchecked" />
            ) : null}
            {subscription.amount?.display ?? ""}
          </span>
          <span className="hidden text-text-2 @2xl:block">{subscription.cadence_label}</span>
          <span
            data-testid="subscription-when"
            className={cn(
              "type-meta col-span-2 @2xl:col-span-1 @2xl:text-right",
              subscription.status === "overdue" ? "text-text-1" : "text-text-2",
            )}
          >
            <span className="@2xl:hidden">{subscription.cadence_label} · </span>
            {whenLabel(subscription)}
          </span>
        </div>
      </button>
    </li>
  );
});

export function SubscriptionsList({
  data,
  cursorId,
  onSelect,
}: {
  data: RecordSubscriptions;
  cursorId: string | null;
  onSelect: (subscription: RecordSubscription) => void;
}) {
  const { live, ended } = splitLive(data.subscriptions);
  const rows = (list: RecordSubscription[], offset: number) => (
    <ul className="grid grid-cols-[minmax(0,1fr)] gap-0.5">
      {list.map((subscription, at) => (
        <SubscriptionRow
          key={subscription.id}
          subscription={subscription}
          index={offset + at}
          focused={subscription.id === cursorId}
          onSelect={onSelect}
        />
      ))}
    </ul>
  );
  return (
    <section aria-label="Subscriptions" data-testid="subscriptions" className="mt-3">
      <p className="mx-5 type-meta text-text-2">{data.header}</p>
      {data.totals.length > 0 ? (
        <p data-testid="subscription-totals" className="mx-5 mt-2 type-body text-text-1">
          <span className="font-medium">{plural(data.live, "active subscription")}</span>
          {data.totals.map((total) => (
            <span key={total.currency} className="ml-3 tabular-nums">
              {total.per_month.display} a month · {total.per_year.display} a year
            </span>
          ))}
        </p>
      ) : null}
      {data.signals && data.signals.length > 0 ? (
        <ul
          aria-label="Worth a look"
          data-testid="subscription-signals"
          className="type-body mx-5 mt-2 grid gap-0.5 text-text-1"
        >
          {data.signals.map((signal) => (
            <li key={`${signal.kind}-${signal.subscription_id}`} className="text-text-1">
              {signal.label}
            </li>
          ))}
        </ul>
      ) : null}
      {data.empty_state ? (
        <p data-testid="subscriptions-empty" className="mx-5 mt-4 type-body text-text-2">
          {data.empty_state}
        </p>
      ) : null}
      {live.length > 0 ? <div className="mt-3">{rows(live, 0)}</div> : null}
      {ended.length > 0 ? (
        <section aria-label="Ended" className="mt-4">
          <SectionHeading className="mx-5 mb-1">Ended</SectionHeading>
          {rows(ended, live.length)}
        </section>
      ) : null}
    </section>
  );
}

export function SubscriptionCard({
  subscription,
  onCopyAmount,
  onOpenEmail,
  onIssuer,
}: {
  subscription: RecordSubscription;
  onCopyAmount: () => void;
  onOpenEmail: () => void;
  onIssuer: () => void;
}) {
  useKeymapVersion();
  return (
    <article
      aria-label="Subscription"
      data-testid="subscription-card"
      className="grid gap-3 px-5 py-4"
    >
      <header>
        <p className="type-meta font-semibold text-text-2">
          {subscription.cadence_label} · {subscription.status}
        </p>
        <h2 className="mt-1 type-heading text-text-1">{subscription.title}</h2>
        <p className="type-body text-text-1">{subscription.status_reason}</p>
      </header>
      <dl className="type-body">
        {subscription.fields
          .filter((field) => field.field !== "status")
          .map((field) => (
            <div
              key={field.field}
              className="grid grid-cols-[7rem_minmax(0,1fr)] items-baseline gap-x-3 py-1"
            >
              <dt className="type-meta text-text-2">{field.label}</dt>
              <dd className="min-w-0">
                <span className="inline-flex flex-wrap items-center gap-x-3 gap-y-0.5">
                  <span className="tabular-nums text-text-1">{field.value}</span>
                  {field.field === "amount" ? (
                    <button
                      type="button"
                      onClick={onCopyAmount}
                      aria-label={withKey("Copy amount", "archive.copy-amount")}
                      className="type-meta inline-flex min-h-6 items-center gap-1 rounded-sm px-1 text-text-2 hover:bg-ink-lamp hover:text-text-1"
                    >
                      <Copy aria-hidden className="size-3" />
                      <ActionKey id="archive.copy-amount" decorative className="h-4 px-1" />
                    </button>
                  ) : null}
                  <Provenance field={field} />
                </span>
              </dd>
            </div>
          ))}
      </dl>
      {subscription.price_changes && subscription.price_changes.length > 0 ? (
        <section aria-label="Price changes">
          <SectionHeading as="h3">Price changes</SectionHeading>
          <ul data-testid="price-changes" className="type-body mt-1 grid gap-0.5">
            {subscription.price_changes.map((change) => (
              <li key={change.record_id} className="tabular-nums">
                {change.label}
              </li>
            ))}
          </ul>
        </section>
      ) : null}
      <section aria-label="Charges">
        <SectionHeading as="h3">{plural(subscription.charge_count, "charge")}</SectionHeading>
        <ul data-testid="subscription-charges" className="type-meta mt-1 grid gap-0.5">
          {subscription.charges.toReversed().map((charge) => (
            <li key={charge.record_ids[0]} className="flex items-center gap-3">
              <span className="w-24 shrink-0 tabular-nums text-text-2">
                {formatDate(charge.date)}
              </span>
              <span className="inline-flex items-center gap-1.5 tabular-nums">
                {charge.checked ? null : <OpenDot />}
                {charge.amount?.display ?? "no amount"}
              </span>
            </li>
          ))}
        </ul>
      </section>
      <div className="flex flex-wrap gap-2">
        <button
          type="button"
          onClick={onOpenEmail}
          className="type-body inline-flex min-h-8 items-center gap-2 border border-rule px-3 text-text-1 hover:bg-ink-lamp"
        >
          <Mail aria-hidden className="size-4" />
          Open the latest email
          <ActionKey id="archive.open-email" className="h-4 px-1" />
        </button>
      </div>
      <button
        type="button"
        onClick={onIssuer}
        className="type-meta min-h-6 w-fit text-left text-text-1 underline decoration-rule underline-offset-4 hover:decoration-text-1"
      >
        Every record from {subscription.issuer}
        {subscription.one_offs > 0 ? ` (${subscription.one_offs} not part of this)` : ""}{" "}
        <ActionKey id="archive.issuer" className="h-4 px-1" />
      </button>
      <p data-testid="subscription-why" className="type-meta text-text-2">
        {subscription.why}
      </p>
    </article>
  );
}
