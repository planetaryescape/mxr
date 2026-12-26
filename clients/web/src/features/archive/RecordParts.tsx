import { shownShortcut, withKey } from "@/lib/actions/definition";
import { Copy, FileText, Mail, Shuffle, X } from "lucide-react";
import { memo, type ReactNode } from "react";

import { ModeMarks } from "@/components/ModeMark";
import { Received } from "@/components/When";
import { Row, RowVerb, type LampVia } from "@/components/Row";
import { Button } from "@/components/ui/button";
import { openMovePicker } from "@/features/arrivals/moves";
import { otherModes, type ThreadModes } from "@/features/modes/membership";
import { inReaderClock } from "@/lib/readerClock";

import type { RecordAnswer, RecordAnswerList, RecordData, RecordField } from "./api";
import { matchSpan, provenanceLine, recordTitle } from "./ledger";
import { formatDate, formatShortDate, plural } from "@/lib/format";
import { SectionHeading } from "@/components/SectionHeading";
import { StatusDot } from "@/components/StatusDot";
import { Tip } from "@/components/Tip";
import { useKeymapVersion } from "@/state/keymapStore";

const copyAction = (field: string) =>
  field === "amount" ? "archive.copy-amount" : "archive.copy-reference";

export function OpenDot({ label = "unchecked" }: { label?: string }) {
  return (
    <StatusDot
      role="img"
      aria-hidden={false}
      aria-label={label}
      title="Nobody has checked this yet"
      data-testid="unchecked-dot"
      className="size-2 border border-text-2"
    />
  );
}

export function Provenance({ field }: { field: RecordField }) {
  const evidence = field.evidence && field.evidence !== field.value ? field.evidence : null;
  return (
    <span
      data-testid="record-provenance"
      title={evidence ? `Read from: "${evidence}"` : undefined}
      className="inline-flex items-center gap-1.5 type-meta text-text-2"
    >
      {provenanceLine(field.source_label, field.checked)}
    </span>
  );
}

export const LedgerRow = memo(function LedgerRow({
  record,
  index,
  lit,
  via,
  best = false,
  verbs = true,
  modes,
  onSelect,
  onOpen,
  onDocument,
}: {
  record: RecordData;
  index: number;
  lit: boolean;
  via: LampVia;
  best?: boolean;
  verbs?: boolean;
  modes?: ThreadModes;
  onSelect: (record: RecordData) => void;
  onOpen: (record: RecordData) => void;
  onDocument: (record: RecordData) => void;
}) {
  useKeymapVersion();
  const what = recordTitle(record) ?? record.kind_label;
  const detail = record.detail_line && inReaderClock(record.detail_line, record.clock_times);
  const secondary = [what, record.stage_line, detail].filter(Boolean).join(" · ");
  return (
    <Row
      accountId={record.account_id}
      data-testid="record-row"
      data-index={index}
      data-id={record.id}
      data-best={best ? "true" : undefined}
      aria-current={lit ? "true" : undefined}
      lit={lit}
      via={via}
      wrap="phone"
      onClick={() => onSelect(record)}
      onDoubleClick={() => onOpen(record)}
      lead={
        <span
          data-testid="record-amount"
          className="type-meta w-18 shrink-0 text-right tabular-nums text-text-1 sm:w-28"
        >
          {record.amount?.display ?? ""}
        </span>
      }
      primary={
        <>
          {best ? <span className="sr-only">Best match: </span> : null}
          {record.issuer ?? record.kind_label}
        </>
      }
      secondary={secondary || undefined}
      trail={
        <span className="flex items-center gap-2.5 max-sm:hidden">
          <ModeMarks modes={otherModes(modes, "archive")} />
          {record.reference ? (
            <span className="hidden max-w-[10rem] truncate @2xl:inline">{record.reference}</span>
          ) : null}
          {record.pdf ? <span>PDF</span> : null}
        </span>
      }
      time={<span className="tabular-nums">{formatShortDate(record.date)}</span>}
      verbs={
        verbs ? (
          <>
            {record.thread_id ? (
              <RowVerb
                keys={shownShortcut("archive.open-email")}
                label="email"
                testId="record-open-email"
                onClick={() => onOpen(record)}
              />
            ) : null}
            {record.pdf ? (
              <RowVerb
                keys={shownShortcut("archive.open-document")}
                label="document"
                testId="record-open-document"
                onClick={() => onDocument(record)}
              />
            ) : null}
          </>
        ) : undefined
      }
    />
  );
});

const CARD_ORDER = [
  "reference",
  "amount",
  "issued_at",
  "span_start",
  "span_end",
  "place",
  "delivered_at",
  "return_by",
  "warranty_until",
  "valid_until",
  "kind",
];

export function cardFields(record: RecordData): RecordField[] {
  const rank = (field: RecordField) => {
    const at = CARD_ORDER.indexOf(field.field);
    return at === -1 ? CARD_ORDER.length : at;
  };
  return (record.fields ?? [])
    .filter((field) => field.field !== "issuer" && field.field !== "title")
    .toSorted((a, b) => rank(a) - rank(b));
}

function CardLine({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="grid grid-cols-[7rem_minmax(0,1fr)] items-baseline gap-x-3 py-1">
      <dt className="type-meta text-text-2">{label}</dt>
      <dd className="min-w-0">{children}</dd>
    </div>
  );
}

export function RecordCard({
  record,
  onCopy,
  onOpenDocument,
  onOpenEmail,
  onIssuer,
  emailButton = false,
}: {
  record: RecordData;
  onCopy: (field: RecordField) => void;
  onOpenDocument: () => void;
  onOpenEmail: () => void;
  onIssuer: () => void;
  emailButton?: boolean;
}) {
  useKeymapVersion();
  const fields = cardFields(record);
  return (
    <article aria-label="Record" data-testid="record-card" className="grid gap-3 px-5 py-4">
      <header>
        <p className="type-meta font-semibold text-text-2">
          {record.kind_label}
          {record.source_count > 1 ? ` · ${record.source_count} emails` : ""}
        </p>
        <h2 className="mt-1 type-heading text-text-1">{record.issuer ?? record.kind_label}</h2>
        {recordTitle(record) ? (
          <p className="type-body text-text-1">{recordTitle(record)}</p>
        ) : null}
      </header>
      <dl className="type-body">
        {fields.map((field) => (
          <CardLine key={field.field} label={field.label}>
            <span className="inline-flex flex-wrap items-center gap-x-3 gap-y-0.5">
              <span className="tabular-nums text-text-1">
                {inReaderClock(field.value, record.clock_times)}
              </span>
              {field.field === "reference" || field.field === "amount" ? (
                <Tip label={withKey("Copy", copyAction(field.field))}>
                  <button
                    type="button"
                    onClick={() => onCopy(field)}
                    aria-label={withKey(
                      `Copy ${field.label.toLowerCase()}`,
                      copyAction(field.field),
                    )}
                    className="inline-flex h-6 min-w-6 items-center justify-center rounded-sm px-1 text-text-2 hover:bg-ink-lamp hover:text-text-1"
                  >
                    <Copy aria-hidden className="size-3.5" />
                  </button>
                </Tip>
              ) : null}
              <Provenance field={field} />
            </span>
          </CardLine>
        ))}
      </dl>
      {record.stage_line ? <p className="type-meta text-text-2">{record.stage_line}</p> : null}
      {record.group ? (
        <p data-testid="record-group" className="type-meta text-text-1">
          Part of {record.group.title}: {plural(record.group.count, "record")}
        </p>
      ) : null}
      <div className="flex flex-wrap gap-2">
        {record.pdf ? (
          <button
            type="button"
            onClick={onOpenDocument}
            data-testid="record-pdf"
            className="type-body inline-flex min-h-8 items-center gap-2 border border-rule px-3 text-text-1 hover:bg-ink-lamp"
          >
            <FileText aria-hidden className="size-4" />
            {record.pdf.filename}
          </button>
        ) : null}
        {emailButton ? (
          <button
            type="button"
            onClick={onOpenEmail}
            className="type-body inline-flex min-h-8 items-center gap-2 px-2 text-text-2 hover:bg-ink-lamp hover:text-text-1"
          >
            <Mail aria-hidden className="size-4" />
            Open email
          </button>
        ) : null}
        {record.message_id ? (
          <button
            type="button"
            onClick={() =>
              openMovePicker({
                messageId: record.message_id!,
                label: recordTitle(record) ?? record.issuer ?? record.kind_label,
                senderLabel: record.issuer ?? undefined,
                here: "archive",
              })
            }
            className="type-body inline-flex min-h-8 items-center gap-2 px-2 text-text-2 hover:bg-ink-lamp hover:text-text-1"
          >
            <Shuffle aria-hidden className="size-4" />
            Move email…
          </button>
        ) : null}
      </div>
      {record.documents && record.documents.length > 1 ? (
        <ul aria-label="Documents" className="grid gap-0.5 type-meta text-text-2">
          {record.documents.map((document) => (
            <li key={document.attachment_id} className="truncate">
              {document.filename} · {Math.max(1, Math.round(document.size_bytes / 1024))} KB
              {document.on_disk ? "" : " · downloads when opened"}
            </li>
          ))}
        </ul>
      ) : null}
      {record.sources && record.sources.length > 0 ? (
        <section aria-label="From these emails">
          <SectionHeading as="h3">
            From {record.sources.length === 1 ? "1 email" : `${record.sources.length} emails`}
          </SectionHeading>
          <ul className="type-meta mt-1 grid gap-0.5">
            {record.sources.map((source) => (
              <li key={source.message_id} className="flex min-w-0 gap-2">
                <span className="shrink-0 tabular-nums text-text-2">
                  <Received value={source.date} />
                </span>
                <span className="shrink-0 text-text-2">{source.stage}</span>
                <span className="min-w-0 truncate">{source.subject}</span>
              </li>
            ))}
          </ul>
        </section>
      ) : null}
      {record.issuer && record.issuer_records ? (
        <button
          type="button"
          onClick={onIssuer}
          className="type-meta min-h-6 w-fit text-left text-text-1 underline decoration-rule underline-offset-4 hover:decoration-text-1"
        >
          Also from {record.issuer}: {record.issuer_records} more
        </button>
      ) : null}
      <p data-testid="record-why" className="type-meta text-text-2">
        {record.why}
      </p>
    </article>
  );
}

export function AnswerCard({
  answer,
  onCopy,
  onOpenDocument,
  onOpenEmail,
  onShowAll,
}: {
  answer: RecordAnswer;
  onCopy: (text: string) => void;
  onOpenDocument: (record: RecordData) => void;
  onOpenEmail: (record: RecordData) => void;
  onShowAll: () => void;
}) {
  const card = answer.answer;
  if (!card) {
    const fallback = answer.fallback;
    if (!fallback) return null;
    return (
      <section aria-label="Answer" data-testid="answer-fallback" className="mx-5 mt-3 grid gap-2">
        <p className="type-body text-text-1">{fallback.note}</p>
        {!fallback.answer && !fallback.error ? (
          <p className="type-meta text-text-2">Press Enter to search all mail.</p>
        ) : null}
        {fallback.answer ? (
          <div className="border-l-2 border-rule pl-3">
            <p className="type-body text-pretty italic text-text-1">{fallback.answer.text}</p>
            <ul className="mt-1 grid gap-0.5 type-meta text-text-2">
              {fallback.answer.citations.map((citation) => (
                <li key={citation.message_id} className="truncate">
                  {formatShortDate(citation.date)} · {citation.subject}
                </li>
              ))}
            </ul>
          </div>
        ) : null}
        {fallback.error ? (
          <p className="type-meta text-text-2">
            mxr couldn't search all your mail. {fallback.error}
          </p>
        ) : null}
      </section>
    );
  }
  const record = card.record;
  return (
    <section
      aria-label="Answer"
      data-testid="answer-card"
      className="mx-5 mt-3 border-l-2 border-signal bg-ink-room px-4 py-3"
    >
      <p className="type-meta font-semibold text-text-2">Answer</p>
      <div className="mt-1 flex flex-wrap items-baseline gap-x-3 gap-y-1">
        <span className="type-body text-text-2">{card.label}</span>
        <span data-testid="answer-value" className="type-title tabular-nums text-text-1">
          {card.value}
        </span>
        {card.copy ? (
          <button
            type="button"
            onClick={() => onCopy(card.copy)}
            className="inline-flex h-6 items-center gap-1 type-meta px-1.5 text-text-2 hover:bg-ink-lamp hover:text-text-1"
          >
            <Copy aria-hidden className="size-3.5" /> Copy
          </button>
        ) : null}
      </div>
      <p className="mt-1 type-body text-text-1">
        {[record.issuer, recordTitle(record), formatDate(record.span_start ?? record.date)]
          .filter(Boolean)
          .join(" · ")}
      </p>
      {record.group ? (
        <p className="type-meta text-text-2">
          Part of {record.group.title}: {plural(record.group.count, "record")}
        </p>
      ) : null}
      <div className="mt-2 flex flex-wrap items-center gap-x-4 gap-y-1">
        {card.provenance ? <Provenance field={card.provenance} /> : null}
        {record.pdf ? (
          <button
            type="button"
            onClick={() => onOpenDocument(record)}
            className="type-meta inline-flex min-h-6 items-center gap-1 text-text-1 underline decoration-rule underline-offset-4 hover:decoration-text-1"
          >
            <FileText aria-hidden className="size-3.5" /> {record.pdf.filename}
          </button>
        ) : null}
        <button
          type="button"
          onClick={() => onOpenEmail(record)}
          className="type-meta inline-flex min-h-6 items-center gap-1 text-text-1 underline decoration-rule underline-offset-4 hover:decoration-text-1"
        >
          <Mail aria-hidden className="size-3.5" /> Open email
        </button>
      </div>
      {(answer.matching ?? 0) > 1 ? (
        <button
          type="button"
          data-testid="answer-show-all"
          onClick={onShowAll}
          className="mt-2 min-h-8 type-meta text-text-1 underline decoration-rule underline-offset-4 hover:decoration-text-1"
        >
          Show all {answer.matching} matches
        </button>
      ) : null}
    </section>
  );
}

export function MatchesHeader({
  list,
  onClear,
  onIssuer,
}: {
  list: RecordAnswerList;
  onClear: () => void;
  onIssuer: (issuer: string) => void;
}) {
  const span = matchSpan(list);
  const issuer = list.issuer;
  return (
    <section aria-label="Matches" data-testid="answer-list" className="mx-5 mt-3">
      <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1">
        <h2 data-testid="answer-list-header" className="type-heading text-text-1">
          {list.header}
        </h2>
        <Button variant="ghost" size="sm" className="ml-auto text-text-2" onClick={onClear}>
          <X aria-hidden className="size-3.5" /> Clear search
        </Button>
      </div>
      <p className="mt-0.5 flex flex-wrap items-center gap-x-3 type-meta text-text-2">
        {span ? <span data-testid="answer-list-span">{span}</span> : null}
        {issuer ? (
          <button
            type="button"
            onClick={() => onIssuer(issuer)}
            className="min-h-8 text-text-1 underline decoration-rule underline-offset-4 hover:decoration-text-1"
          >
            Everything from {issuer}
          </button>
        ) : null}
      </p>
    </section>
  );
}
