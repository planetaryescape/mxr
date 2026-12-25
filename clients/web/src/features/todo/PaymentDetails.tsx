import { useQuery } from "@tanstack/react-query";
import { Check, Copy, TriangleAlert } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { toast } from "sonner";

import { Button } from "@/components/ui/button";

import { fetchPaymentDetails, TODO_KEY, type Todo, type TodoPaymentField } from "./api";

const COPIED_MS = 1_600;

export function usePaymentDetails(todo: Todo, enabled: boolean) {
  return useQuery({
    queryKey: [...TODO_KEY, "payment", todo.id, todo.updated_at],
    queryFn: () => fetchPaymentDetails(todo.id),
    enabled,
    staleTime: 5 * 60_000,
  });
}

function sourceOf(field: TodoPaymentField): string {
  const label = field.source_kind === "email_body" ? "the email" : field.source_label;
  return typeof field.page === "number" ? `${label}, page ${field.page}` : label;
}

function CopyButton({ value, label }: { value: string; label: string }) {
  const [copied, setCopied] = useState(false);
  const timer = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  return (
    <Button
      type="button"
      variant="ghost"
      size="icon-sm"
      aria-label={copied ? `Copied ${label}` : `Copy ${label}`}
      className="text-text-2"
      onClick={() => {
        void navigator.clipboard.writeText(value).then(
          () => {
            setCopied(true);
            window.clearTimeout(timer.current);
            timer.current = window.setTimeout(() => setCopied(false), COPIED_MS);
          },
          () => toast.error("Couldn't copy. Select the text and copy it instead."),
        );
      }}
    >
      {copied ? <Check className="size-4 text-ok" /> : <Copy className="size-4" />}
    </Button>
  );
}

export function PaymentDetails({ todo }: { todo: Todo }) {
  const payment = usePaymentDetails(todo, true);
  if (payment.isLoading) {
    return (
      <section aria-label="Payment details" aria-busy="true" className="grid gap-2">
        <h3 className="type-heading text-text-1">Payment details</h3>
        <p className="type-body text-text-2">Reading the email and its attachments…</p>
      </section>
    );
  }
  if (payment.isError) {
    return (
      <section aria-label="Payment details" className="grid justify-items-start gap-2">
        <h3 className="type-heading text-text-1">Payment details</h3>
        <p className="type-body text-text-2">
          Couldn't read them. Open the email to see how to pay.
        </p>
        <Button size="sm" variant="secondary" onClick={() => void payment.refetch()}>
          Try again
        </Button>
      </section>
    );
  }
  const details = payment.data;
  if (!details) return null;
  const { fields } = details;
  if (fields.length === 0 && !details.auto_collected_notice) {
    return (
      <section aria-label="Payment details" className="grid gap-1">
        <h3 className="type-heading text-text-1">Payment details</h3>
        <p className="type-body text-text-2">
          No bank details, reference or payment link in the email or its attachments.
        </p>
      </section>
    );
  }
  return (
    <section aria-label="Payment details" data-testid="todo-payment" className="grid gap-3">
      <div className="flex items-center justify-between gap-3">
        <h3 className="type-heading text-text-1">Payment details</h3>
        {fields.length > 1 ? (
          <CopyAll text={fields.map((field) => `${field.label}: ${field.value}`).join("\n")} />
        ) : null}
      </div>
      {details.auto_collected_notice ? (
        <p className="type-body text-text-1">
          The email says this payment is collected automatically. You may not need to pay it
          yourself.
        </p>
      ) : null}
      {details.has_conflicts ? (
        <p className="type-body flex gap-2 text-danger">
          <TriangleAlert aria-hidden className="mt-0.5 size-4 shrink-0" />
          The email and its attachments do not agree. Check with the sender before you pay.
        </p>
      ) : null}
      <ul className="grid gap-px overflow-hidden rounded-lg bg-rule-soft">
        {fields.map((field) => (
          <li
            key={`${field.kind}-${field.value}`}
            data-testid="todo-payment-field"
            className="flex items-center gap-3 bg-card py-2 pl-3.5 pr-2"
          >
            <div className="min-w-0 flex-1">
              <p className="type-meta text-text-2">
                {field.label}, from {sourceOf(field)}
                {field.verified ? null : (
                  <span className="text-cue"> · not certain, check this one</span>
                )}
              </p>
              <p className="type-body select-text break-words font-semibold tabular-nums text-text-1">
                {field.value}
              </p>
            </div>
            <CopyButton value={field.value} label={field.label.toLowerCase()} />
          </li>
        ))}
      </ul>
      <p className="type-meta flex gap-2 text-text-2">
        <TriangleAlert aria-hidden className="mt-px size-3.5 shrink-0 text-cue" />
        {details.confirmation_notice}
      </p>
    </section>
  );
}

function CopyAll({ text }: { text: string }) {
  return (
    <Button
      type="button"
      size="sm"
      variant="ghost"
      className="-mr-2 text-text-2"
      onClick={() => {
        void navigator.clipboard.writeText(text).then(
          () => toast.success("Payment details copied"),
          () => toast.error("Couldn't copy. Select the text and copy it instead."),
        );
      }}
    >
      <Copy className="size-3.5" />
      Copy all
    </Button>
  );
}
