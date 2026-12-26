import { ActionKey } from "@/components/ActionKey";
import { Link, useParams, useSearch } from "@tanstack/react-router";
import { SlidersHorizontal, X } from "lucide-react";
import { toast } from "sonner";
import { Fragment, useCallback, useEffect, useId, useMemo, useRef, useState } from "react";

import { KeyChip } from "@/components/KeyChip";
import { Segmented } from "@/components/Segmented";
import type { LampVia } from "@/components/Row";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { ResizableHandle, ResizablePanel, ResizablePanelGroup } from "@/components/ui/resizable";
import { openMailDialog } from "@/features/mail-actions/mailDialogStore";
import { PageEmpty, PageError } from "@/components/PageParts";
import { useReaderNav } from "@/features/mailbox/readerNav";
import { PageHint } from "@/features/hints/PageHint";
import { useActiveHintDismiss, useHint } from "@/features/hints/useHint";
import { useModeGuide, type ModeGuide } from "@/features/modes/api";
import { useThreadModesMap } from "@/features/modes/membership";
import { litRow } from "@/lib/listAdvance";
import { isComposingKey } from "@/lib/keys/overlayKeys";
import { ModeFrame } from "@/components/ModeFrame";
import { PageFrame } from "@/components/PageFrame";
import { ParentButton } from "@/components/ParentLink";
import { PlaceLayout } from "@/features/places/PlaceLayout";
import { useDelayedPending } from "@/hooks/useDelayedPending";
import { useReplaceSearch, useSearchParam } from "@/hooks/useSearchParam";
import { SINGLE_PANE_QUERY, useMediaQuery } from "@/hooks/useMediaQuery";
import { useSplitPane } from "@/hooks/useSplitPane";
import { useShortcutScope } from "@/hooks/useShortcutScope";
import { plural } from "@/lib/format";
import { useScopeController } from "@/lib/keys/controllers";
import { useMailboxPane } from "@/state/mailboxPaneStore";
import { useUiPrefs } from "@/state/uiPrefsStore";

import {
  useAnswer,
  useLedger,
  useRecord,
  useSubscriptions,
  type RecordData,
  type RecordAnswer,
  type RecordFilter,
  type RecordLedger,
  type RecordMoment,
  type RecordSubscription,
} from "./api";
import {
  copyAmount,
  copyReference,
  copyText,
  markChecked,
  markNotRecord,
  openDocument,
} from "./archiveVerbs";
import { filterFromSearch, searchFromFilter, type ArchiveSearch } from "./archiveSearch";
import { FacetsPanel } from "./FacetsPanel";
import {
  activeChip,
  answerList,
  groupByMonth,
  isWholeLedger,
  KIND_CHIPS,
  stepYear,
} from "./ledger";
import { AnswerCard, LedgerRow, MatchesHeader, RecordCard } from "./RecordParts";
import { SubscriptionCard, SubscriptionsList } from "./Subscriptions";
import { subscriptionAmountCopy } from "./subscriptionRows";
import { useLitReason } from "@/state/litReasonStore";
import { shownShortcut, stripKeys } from "@/lib/actions/definition";
import { usePageKeys } from "@/state/pageKeysStore";
import { SectionHeading } from "@/components/SectionHeading";
import { listMotions } from "@/features/modes/listMotions";
import { ArchiveSkeleton } from "./ArchiveSkeleton";
import { CARD_PANE_SIZE } from "./archiveLayout";
import { useKeymapVersion } from "@/state/keymapStore";

const PAGE = 200;
const SUBSCRIPTIONS_SEGMENT = "subscriptions";
const KIND_SEGMENTS: [string, string][] = [
  ...KIND_CHIPS.map((chip): [string, string] => [chip.id, chip.label]),
  [SUBSCRIPTIONS_SEGMENT, "Subscriptions"],
];
const openDocumentFor = (record: RecordData) => void openDocument(record);
type ArchiveSection = "ledger" | "subscriptions";

const SUBSCRIPTION_SIGNALS = new Set(["price_change", "missed_charge", "renewal_approaching"]);

const ARCHIVE_LIST_SEARCH: readonly (keyof ArchiveSearch)[] = [
  "record",
  "section",
  "sub",
  "q",
  "year",
  "issuer",
  "kinds",
  "checked",
  "pdf",
  "group",
  "min",
  "max",
];

export function ArchiveRoute() {
  const ids = useRef<string[]>([]);
  const threadIds = useCallback(() => ids.current, []);
  return (
    <PlaceLayout
      basePath="/records"
      label="Records"
      threadIds={threadIds}
      keepSearch={ARCHIVE_LIST_SEARCH}
    >
      <ArchiveView onThreads={(next) => (ids.current = next)} />
    </PlaceLayout>
  );
}

function useDebounced(value: string, ms: number): string {
  const [debounced, setDebounced] = useState(value);
  useEffect(() => {
    const timer = window.setTimeout(() => setDebounced(value), ms);
    return () => window.clearTimeout(timer);
  }, [value, ms]);
  return debounced;
}

function ArchiveView({ onThreads }: { onThreads: (ids: string[]) => void }) {
  const account = useUiPrefs((s) => s.accountScope);
  const search = useSearch({ from: "/records" });
  const replaceSearch = useReplaceSearch();
  const filterKey = JSON.stringify(filterFromSearch(search));
  const filter = useMemo(() => JSON.parse(filterKey) as RecordFilter, [filterKey]);
  const section: ArchiveSection = search.section ?? "ledger";
  const setSection = useCallback(
    (next: ArchiveSection) =>
      replaceSearch({ section: next === "subscriptions" ? next : undefined }),
    [replaceSearch],
  );
  const [limit, setLimit] = useState(PAGE);
  const ledger = useLedger(filter, limit);
  const guide = useModeGuide("archive");
  const phase = useDelayedPending(ledger.isLoading);
  const [query, setQuery] = useState(search.q ?? "");
  const asked = useDebounced(query, 250);
  const askedText = asked.trim();
  useEffect(() => replaceSearch({ q: askedText || undefined }), [askedText, replaceSearch]);
  const [showAllFor, setShowAllFor] = useState<string | null>(null);
  const [listPage, setListPage] = useState({ query: "", limit: PAGE });
  const typed = useAnswer(asked, false, {
    list: showAllFor === askedText,
    limit: listPage.query === askedText ? listPage.limit : PAGE,
  });
  const [searched, setSearched] = useState("");
  const searchingAll = searched !== "" && searched === askedText && !typed.data?.answer;
  const all = useAnswer(searchingAll ? searched : "", true);
  const answer = searchingAll ? all : typed;
  const shownAnswer = query.trim() && askedText ? (answer.data ?? typed.data) : undefined;
  const list = answerList(shownAnswer);
  const records = useMemo(() => list?.records ?? ledger.data?.records ?? [], [list, ledger.data]);
  useEffect(() => {
    onThreads(records.map((record) => record.thread_id).filter((id): id is string => Boolean(id)));
  }, [onThreads, records]);

  return (
    <>
      <ArchiveHeader ledger={phase === "ready" ? ledger.data : undefined} guide={guide.data} />
      {phase !== "ready" ? (
        <ArchiveSkeleton shown={phase === "skeleton"} />
      ) : ledger.isError ? (
        <PageError
          framed
          title="Couldn't load Records"
          error={ledger.error}
          onRetry={() => void ledger.refetch()}
        />
      ) : ledger.data ? (
        <Ledger
          ledger={ledger.data}
          guide={guide.data}
          account={account}
          filter={filter}
          setFilter={(next) => {
            replaceSearch({ ...searchFromFilter(next), section: undefined });
            setLimit(PAGE);
          }}
          section={section}
          setSection={setSection}
          query={query}
          setQuery={(next) => {
            setQuery(next);
            if (next.trim() !== showAllFor) setShowAllFor(null);
          }}
          answer={shownAnswer}
          answerPending={answer.isFetching && Boolean(askedText)}
          onSearchAll={() => setSearched(query.trim())}
          onShowAll={() => setShowAllFor(askedText)}
          onMore={() => setLimit((current) => current + PAGE)}
          onMoreMatches={() =>
            setListPage((current) => ({
              query: askedText,
              limit: (current.query === askedText ? current.limit : PAGE) + PAGE,
            }))
          }
        />
      ) : null}
    </>
  );
}

function ArchiveHeader({ ledger, guide }: { ledger?: RecordLedger; guide?: ModeGuide }) {
  return (
    <>
      <PageFrame
        width="wide"
        title="Records"
        purpose={
          guide?.header ??
          ledger?.header ??
          "Receipts, orders, bookings and documents. Ask for what you need."
        }
        freshness={
          ledger && ledger.total > 0 ? (
            <span data-testid="records-total">{plural(ledger.total, "record")}</span>
          ) : null
        }
      />
      {ledger?.first_run ? (
        <ModeFrame width="wide" className="px-5 pt-2">
          <p data-testid="records-first-run" className="type-meta text-text-3">
            {ledger.first_run.line}
          </p>
        </ModeFrame>
      ) : null}
    </>
  );
}

interface LedgerProps {
  ledger: RecordLedger;
  guide?: ModeGuide;
  account: string | null;
  filter: RecordFilter;
  setFilter: (filter: RecordFilter) => void;
  section: ArchiveSection;
  setSection: (section: ArchiveSection) => void;
  query: string;
  setQuery: (query: string) => void;
  answer?: RecordAnswer;
  answerPending: boolean;
  onSearchAll: () => void;
  onShowAll: () => void;
  onMore: () => void;
  onMoreMatches: () => void;
}

function Ledger({
  ledger,
  guide,
  account,
  filter,
  setFilter,
  section,
  setSection,
  query,
  setQuery,
  answer,
  answerPending,
  onSearchAll,
  onShowAll,
  onMore,
  onMoreMatches,
}: LedgerProps) {
  useKeymapVersion();
  const nav = useReaderNav();
  const params = useParams({ strict: false }) as { threadId?: string };
  const activePane = useMailboxPane((s) => s.activePane);
  const singlePane = useMediaQuery(SINGLE_PANE_QUERY);
  const inputRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const inputId = useId();
  const list = answerList(answer);
  const records = list?.records ?? ledger.records;
  const months = list?.months ?? ledger.months;
  const [cursorId, setCursorId] = useSearchParam("record");
  const via = useRef<LampVia>("key");
  const [onAnswer, setOnAnswer] = useState(false);
  const [cardOpen, setCardOpen] = useState(false);
  const [facetsOpen, setFacetsOpen] = useState(false);
  const index = litRow(
    records.findIndex((record) => record.id === cursorId),
    params.threadId
      ? records.findIndex((record) => record.thread_id === params.threadId)
      : undefined,
  );
  const rowRecord: RecordData | undefined = records[index];
  const answerRecord = list ? undefined : answer?.answer?.record;
  const current = onAnswer && answerRecord ? answerRecord : rowRecord;
  const showingSubscriptions = section === "subscriptions";
  const full = useRecord(
    showingSubscriptions || (singlePane && !cardOpen) ? null : (current?.id ?? null),
  );
  const cardRecord = full.data && full.data.id === current?.id ? full.data : current;
  const subscriptions = useSubscriptions(showingSubscriptions);
  const subscriptionRows = useMemo(
    () => subscriptions.data?.subscriptions ?? [],
    [subscriptions.data],
  );
  const [subscriptionId, setSubscriptionId] = useSearchParam("sub");
  const subscriptionIndex = Math.max(
    0,
    subscriptionRows.findIndex((row) => row.id === subscriptionId),
  );
  const subscription: RecordSubscription | undefined = subscriptionRows[subscriptionIndex];
  const showSideCard = !singlePane && !params.threadId && cardRecord;
  const showSideSubscription =
    !singlePane && !params.threadId && showingSubscriptions && Boolean(subscription);
  const pane = useSplitPane("archive-card", CARD_PANE_SIZE, {
    active: Boolean(showSideCard) || showSideSubscription,
  });

  const bestId = list?.top_record_id ?? null;
  const listQuery = list ? answer?.query : undefined;
  const linkedRecord = useRef({ id: cursorId, query: query.trim() });
  const listed = useRef(records);
  listed.current = records;
  useEffect(() => {
    if (!bestId) return;
    const linked = linkedRecord.current;
    if (
      linked.id &&
      linked.query === listQuery &&
      listed.current.some((record) => record.id === linked.id)
    )
      return;
    linkedRecord.current = { id: null, query: "" };
    setCursorId(bestId);
    setOnAnswer(false);
  }, [bestId, listQuery, setCursorId]);
  useEffect(() => {
    if (!bestId && answer?.answer) setOnAnswer(true);
  }, [answer, bestId]);
  useEffect(() => {
    listRef.current
      ?.querySelector(`[data-index="${showingSubscriptions ? subscriptionIndex : index}"]`)
      ?.scrollIntoView({ block: "nearest" });
  }, [index, subscriptionIndex, showingSubscriptions]);

  const answerHint = useHint("archive", "archive.answer", { ready: Boolean(answer?.answer) });
  const recordHint = useHint("archive", "archive.record", {
    ready: records.length > 0 && !answer?.answer,
    alone: records.length === 1,
  });
  const { dismiss: dismissRecordHint } = recordHint;
  const closeHint = useActiveHintDismiss();

  const select = useCallback(
    (record: RecordData) => {
      setCursorId(record.id);
      setOnAnswer(false);
    },
    [setCursorId],
  );
  const selectByPointer = useCallback(
    (record: RecordData) => {
      via.current = "pointer";
      select(record);
    },
    [select],
  );
  const openCard = useCallback(
    (record: RecordData) => {
      selectByPointer(record);
      setCardOpen(true);
    },
    [selectByPointer],
  );
  const openEmail = useCallback(
    (record?: RecordData) => {
      dismissRecordHint();
      if (record?.thread_id)
        nav?.open(record.thread_id, { messageId: record.message_id ?? undefined });
    },
    [dismissRecordHint, nav],
  );
  const selectSubscription = useCallback(
    (row: RecordSubscription) => {
      setSubscriptionId(row.id);
      if (singlePane) setCardOpen(true);
    },
    [setSubscriptionId, singlePane],
  );
  const openSubscriptionEmail = useCallback(
    (row?: RecordSubscription) => {
      if (row?.thread_id) nav?.open(row.thread_id);
    },
    [nav],
  );
  const subscriptionIssuer = (row?: RecordSubscription) => {
    if (row) setFilter({ issuer: row.issuer });
  };
  const copySubscriptionAmount = (row?: RecordSubscription) => {
    const text = row ? subscriptionAmountCopy(row) : null;
    if (text) void copyText(text, "amount");
  };
  const openMoment = (moment: RecordMoment) => {
    const { group_id: groupId } = moment;
    if (groupId && SUBSCRIPTION_SIGNALS.has(moment.kind)) {
      return () => {
        setSection("subscriptions");
        setSubscriptionId(groupId);
        if (singlePane) setCardOpen(true);
      };
    }
    const target = records.find((record) => record.id === moment.record_id);
    if (!target) return undefined;
    return () => {
      select(target);
      if (singlePane) setCardOpen(true);
    };
  };
  const move = (delta: number) => {
    if (showingSubscriptions) {
      const next =
        subscriptionRows[
          Math.min(subscriptionRows.length - 1, Math.max(0, subscriptionIndex + delta))
        ];
      if (next) setSubscriptionId(next.id);
      return;
    }
    const base = onAnswer ? -1 + (delta > 0 ? 1 : 0) : index + delta;
    const next = records[Math.min(records.length - 1, Math.max(0, base))];
    if (!next) return;
    via.current = "key";
    select(next);
  };
  const years = ledger.facets.years.map((year) => Number(year.value)).filter(Number.isFinite);
  const stepTo = (delta: -1 | 1) =>
    setFilter({ ...filter, year: stepYear(years, filter.year, delta) });
  const clearSearch = () => {
    setQuery("");
    inputRef.current?.focus();
  };
  const issuerPage = (record?: RecordData) => {
    if (record?.issuer) setFilter({ issuer: record.issuer });
  };
  const listIssuerPage = (issuer: string) => {
    setQuery("");
    setFilter({ issuer });
  };
  const copyRef = () => {
    answerHint.dismiss();
    if (onAnswer && answer?.answer) void copyText(answer.answer.copy, "answer");
    else if (current) void copyReference(current);
  };
  const recordOnlyAction = () => {
    if (!showingSubscriptions) return false;
    toast.info("That works on one record. Choose All to see your records.");
    return true;
  };

  useLitReason(
    showingSubscriptions ? subscription?.why : current?.why,
    null,
    showingSubscriptions ? subscription?.account_id : current?.account_id,
  );
  const emailOpen = Boolean(params.threadId) && activePane === "reader";
  usePageKeys(
    emailOpen || ledger.total === 0
      ? []
      : showingSubscriptions
        ? stripKeys("archive.subscriptions")
        : stripKeys("archive", current?.pdf ? [] : ["archive.open-document"]),
  );
  useShortcutScope("archive", !params.threadId || activePane !== "reader");
  useScopeController("archive", {
    down: () => move(1),
    up: () => move(-1),
    ...listMotions(move),
    ask: () => {
      inputRef.current?.focus();
      inputRef.current?.select();
    },
    copyReference: () => {
      if (!showingSubscriptions) copyRef();
    },
    copyAmount: () => {
      if (showingSubscriptions) copySubscriptionAmount(subscription);
      else if (current) void copyAmount(current);
    },
    openDocument: () => {
      if (showingSubscriptions) {
        setCardOpen(true);
        return;
      }
      if (onAnswer) answerHint.dismiss();
      if (current) void openDocument(current);
    },
    openEmail: () =>
      showingSubscriptions ? openSubscriptionEmail(subscription) : openEmail(current),
    issuer: () => (showingSubscriptions ? subscriptionIssuer(subscription) : issuerPage(current)),
    prevYear: () => (recordOnlyAction() ? undefined : stepTo(-1)),
    nextYear: () => (recordOnlyAction() ? undefined : stepTo(1)),
    edit: () => {
      if (recordOnlyAction()) return;
      if (cardRecord) openMailDialog({ kind: "record-edit", record: cardRecord });
    },
    check: () => {
      if (recordOnlyAction()) return;
      if (current) void markChecked(current);
    },
    dismiss: () => {
      if (recordOnlyAction()) return;
      if (current) void markNotRecord(current);
    },
    export: () => {
      if (recordOnlyAction()) return;
      openMailDialog({ kind: "record-export", account, filter });
    },
    makeTodo: () => {
      if (recordOnlyAction()) return;
      if (!current?.message_id) return;
      openMailDialog({
        kind: "todo-make",
        messageId: current.message_id,
        suggestion: current.warranty_until
          ? `Claim warranty for ${current.title ?? current.issuer ?? "it"}`
          : "",
        subject: current.title ?? undefined,
      });
    },
    filter: () => setFacetsOpen(true),
    close: () => {
      if (cardOpen) setCardOpen(false);
      else if (closeHint) closeHint();
      else if (list) setQuery("");
      else if (showingSubscriptions) setSection("ledger");
      else if (filter.issuer) setFilter({ ...filter, issuer: undefined });
    },
  });

  const groups = useMemo(() => groupByMonth(records, months), [records, months]);
  const position = useMemo(() => new Map(records.map((record, at) => [record.id, at])), [records]);
  const memberThreads = useMemo(
    () =>
      [...new Set(records.flatMap((record) => (record.thread_id ? [record.thread_id] : [])))].slice(
        0,
        100,
      ),
    [records],
  );
  const memberships = useThreadModesMap(memberThreads).data;
  const chip = activeChip(filter);
  const wholeLedger = !showingSubscriptions && isWholeLedger(filter);

  if (ledger.total === 0) {
    return (
      <PageEmpty
        framed
        glyph="archive"
        title="Nothing filed yet"
        body={
          [ledger.first_run?.line, ledger.empty_state ?? guide?.never_had_any]
            .filter(Boolean)
            .join(" ")
            .replaceAll("`", "") || "Records file here as mxr reads your mail."
        }
        action={
          <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
            <Button asChild variant="outline" size="sm">
              <Link to="/m/$mailbox" params={{ mailbox: "inbox" }}>
                Open Inbox
              </Link>
            </Button>
            <span className="type-meta text-text-3">
              To file one by hand, light an email and press <ActionKey id="modes.move" /> then{" "}
              <KeyChip>e</KeyChip>.
            </span>
          </div>
        }
      />
    );
  }

  if (singlePane && cardOpen && showingSubscriptions && subscription) {
    return (
      <div
        className="min-h-0 flex-1 overflow-y-auto pb-6"
        data-touch-pane=""
        data-testid="subscription-card-screen"
      >
        <div className="px-5 pt-3">
          <ParentButton label="Subscriptions" onClick={() => setCardOpen(false)} />
        </div>
        <SubscriptionCard
          subscription={subscription}
          onCopyAmount={() => copySubscriptionAmount(subscription)}
          onOpenEmail={() => openSubscriptionEmail(subscription)}
          onIssuer={() => {
            setCardOpen(false);
            subscriptionIssuer(subscription);
          }}
        />
      </div>
    );
  }

  if (singlePane && cardOpen && cardRecord && !showingSubscriptions) {
    return (
      <div
        className="min-h-0 flex-1 overflow-y-auto pb-6"
        data-touch-pane=""
        data-testid="record-card-screen"
      >
        <div className="px-5 pt-3">
          <ParentButton label="Records" onClick={() => setCardOpen(false)} />
        </div>
        <RecordCard
          emailButton
          record={cardRecord}
          onCopy={(field) => void copyText(field.copy, field.label.toLowerCase())}
          onOpenDocument={() => void openDocument(cardRecord)}
          onOpenEmail={() => openEmail(cardRecord)}
          onIssuer={() => {
            setCardOpen(false);
            issuerPage(cardRecord);
          }}
        />
      </div>
    );
  }

  const filters = (
    <Button
      type="button"
      variant="ghost"
      size="sm"
      aria-label="Filters"
      aria-keyshortcuts={shownShortcut("archive.filter")}
      onClick={() => setFacetsOpen(true)}
      className="type-body ml-auto h-7 shrink-0 gap-1.5 px-2 font-normal text-text-2 hover:bg-ink-lamp hover:text-text-1"
    >
      <SlidersHorizontal aria-hidden className="size-4" strokeWidth={1.75} /> Filters
      <ActionKey id="archive.filter" />
    </Button>
  );

  return (
    <ModeFrame width="wide" className="flex min-h-0 flex-1">
      <ResizablePanelGroup className="min-h-0 flex-1" {...pane.groupProps}>
        <ResizablePanel
          id="archive-ledger"
          {...pane.otherPanelProps}
          className="flex min-h-0 flex-col"
        >
          <div
            ref={listRef}
            data-touch-pane=""
            className="@container min-h-0 min-w-0 flex-1 overflow-y-auto pb-6"
          >
            <form
              role="search"
              className="mx-5 mt-3"
              onSubmit={(event) => {
                event.preventDefault();
                if (answer && !answer.answer && !answer.fallback?.answer) {
                  onSearchAll();
                  return;
                }
                inputRef.current?.blur();
                if (!list) setOnAnswer(true);
              }}
            >
              <label htmlFor={inputId} className="sr-only">
                Search your records
              </label>
              <div className="flex items-center gap-1">
                <div className="relative min-w-0 flex-1">
                  <span className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 type-meta text-text-2 pointer-coarse:hidden">
                    /
                  </span>
                  <Input
                    id={inputId}
                    ref={inputRef}
                    value={query}
                    data-testid="archive-ask"
                    onChange={(event) => setQuery(event.target.value)}
                    onKeyDown={(event) => {
                      if (isComposingKey(event)) return;
                      if (event.key === "Escape") {
                        if (query) setQuery("");
                        else event.currentTarget.blur();
                      }
                    }}
                    placeholder="What are you looking for?"
                    className="h-10 pl-7 text-base pointer-coarse:h-11 pointer-coarse:pl-3"
                    autoComplete="off"
                  />
                </div>
                {singlePane ? filters : null}
              </div>
            </form>
            {list ? (
              <MatchesHeader list={list} onClear={clearSearch} onIssuer={listIssuerPage} />
            ) : answer ? (
              <>
                <AnswerCard
                  answer={answer}
                  onCopy={(text) => void copyText(text, "answer")}
                  onOpenDocument={(record) => void openDocument(record)}
                  onOpenEmail={(record) => openEmail(record)}
                  onShowAll={onShowAll}
                />
                {answerHint.hint ? (
                  <div className="mx-5">
                    <PageHint hint={answerHint.hint} onDismiss={answerHint.dismiss} />
                  </div>
                ) : null}
              </>
            ) : answerPending ? (
              <p className="mx-5 mt-3 type-meta text-text-2">Looking…</p>
            ) : null}

            {answer && !answer.answer && !list ? (
              <h2 className="mx-5 mt-5 type-heading text-text-1">All records</h2>
            ) : null}

            {/* A listed query is not narrowed by the ledger's chips and filters. */}
            {list ? null : (
              <>
                <div className="mx-5 mt-2.5 flex flex-wrap items-center gap-x-3 gap-y-1">
                  <Segmented
                    label="Kind"
                    className="max-w-full flex-wrap"
                    value={showingSubscriptions ? SUBSCRIPTIONS_SEGMENT : (chip ?? "")}
                    options={KIND_SEGMENTS}
                    onChange={(id) => {
                      if (id === SUBSCRIPTIONS_SEGMENT) {
                        setSection("subscriptions");
                        setCardOpen(false);
                        return;
                      }
                      const kindChip = KIND_CHIPS.find((candidate) => candidate.id === id);
                      if (kindChip) setFilter({ ...filter, kinds: kindChip.kinds });
                    }}
                  />
                  {singlePane ? null : filters}
                </div>
                {wholeLedger ? (
                  <div className="@container mx-5">
                    <div className="grid gap-x-6 @lg:grid-cols-2 [&>:only-child]:col-span-full">
                      <Moments
                        title="Coming up"
                        testId="coming-up"
                        moments={ledger.coming_up}
                        opener={openMoment}
                      />
                      <Moments
                        title="Recent changes"
                        testId="recent-changes"
                        moments={ledger.recent ?? []}
                        opener={openMoment}
                      />
                    </div>
                  </div>
                ) : null}
                {showingSubscriptions ? (
                  subscriptions.data ? (
                    <SubscriptionsList
                      data={subscriptions.data}
                      cursorId={subscription?.id ?? null}
                      onSelect={selectSubscription}
                    />
                  ) : subscriptions.isError ? (
                    <p className="mx-5 mt-4 type-body text-text-2">
                      Your subscriptions didn't load. {subscriptions.error.message}
                    </p>
                  ) : (
                    <p className="mx-5 mt-4 type-body text-text-2">Loading your subscriptions…</p>
                  )
                ) : null}
                {showingSubscriptions ? null : (
                  <ActiveFilters filter={filter} setFilter={setFilter} ledger={ledger} />
                )}

                {!showingSubscriptions && ledger.issuer ? (
                  <section
                    aria-label={`${ledger.issuer.name}'s records`}
                    data-testid="issuer-page"
                    className="mx-5 mt-3"
                  >
                    <h2 className="type-heading text-text-1">{ledger.issuer.name}</h2>
                    <p className="type-meta text-text-2">
                      {plural(ledger.issuer.count, "record")}
                      {ledger.issuer.totals.length > 0
                        ? ` · ${ledger.issuer.totals.map((total) => total.display).join(" + ")}`
                        : ""}
                    </p>
                  </section>
                ) : null}

                {!showingSubscriptions && ledger.empty_state && ledger.matching === 0 ? (
                  <p data-testid="records-empty" className="mx-5 mt-4 type-body text-text-2">
                    {ledger.empty_state}
                  </p>
                ) : null}
              </>
            )}

            <div className="mt-2" hidden={showingSubscriptions}>
              {groups.map((group, at) => (
                <section
                  key={group.month?.month ?? `undated-${at}`}
                  aria-label={group.month?.label ?? "Undated"}
                  data-testid="record-month"
                >
                  <SectionHeading className="mx-5 mb-1 mt-4 flex items-baseline justify-between gap-3">
                    <span>{group.month?.label ?? "Undated"}</span>
                    {group.month ? (
                      <span
                        data-testid="month-totals"
                        className="tabular-nums normal-case tracking-normal"
                      >
                        {group.month.count} ·{" "}
                        {group.month.totals.length > 0
                          ? group.month.totals.map((total) => total.display).join(" + ")
                          : "no amounts"}
                      </span>
                    ) : null}
                  </SectionHeading>
                  <ul className="grid grid-cols-[minmax(0,1fr)] gap-0.5">
                    {group.records.map((record) => {
                      const rowIndex = position.get(record.id) ?? 0;
                      const row = (
                        <LedgerRow
                          key={record.id}
                          record={record}
                          verbs={!singlePane}
                          index={rowIndex}
                          lit={!onAnswer && rowIndex === index}
                          via={via.current}
                          best={record.id === bestId}
                          modes={record.thread_id ? memberships?.get(record.thread_id) : undefined}
                          onSelect={singlePane ? openCard : selectByPointer}
                          onOpen={openEmail}
                          onDocument={openDocumentFor}
                        />
                      );
                      if (rowIndex !== 0 || !recordHint.hint) return row;
                      return (
                        <Fragment key={record.id}>
                          {row}
                          <li className="mx-5">
                            <PageHint hint={recordHint.hint} onDismiss={recordHint.dismiss} />
                          </li>
                        </Fragment>
                      );
                    })}
                  </ul>
                </section>
              ))}
            </div>
            {!showingSubscriptions && list && list.count > list.offset + records.length ? (
              <div className="mx-5 mt-4">
                <Button variant="outline" size="sm" onClick={onMoreMatches}>
                  Show more ({records.length} of {list.count})
                </Button>
              </div>
            ) : null}
            {!showingSubscriptions && !list && ledger.matching > records.length ? (
              <div className="mx-5 mt-4">
                <Button variant="outline" size="sm" onClick={onMore}>
                  Show more ({records.length} of {ledger.matching})
                </Button>
              </div>
            ) : null}
          </div>
        </ResizablePanel>
        {(showSideCard && cardRecord) || showSideSubscription ? (
          <>
            <ResizableHandle aria-label="Resize record card" {...pane.handleProps} />
            <ResizablePanel
              id="archive-card"
              {...pane.sidePanelProps}
              className="flex min-h-0 flex-col"
            >
              {showingSubscriptions && subscription ? (
                <section aria-label="Subscription" className="min-h-0 flex-1 overflow-y-auto">
                  <SubscriptionCard
                    subscription={subscription}
                    onCopyAmount={() => copySubscriptionAmount(subscription)}
                    onOpenEmail={() => openSubscriptionEmail(subscription)}
                    onIssuer={() => subscriptionIssuer(subscription)}
                  />
                </section>
              ) : cardRecord ? (
                <section aria-label="Record" className="min-h-0 flex-1 overflow-y-auto">
                  <RecordCard
                    record={cardRecord}
                    onCopy={(field) => void copyText(field.copy, field.label.toLowerCase())}
                    onOpenDocument={() => void openDocument(cardRecord)}
                    onOpenEmail={() => openEmail(cardRecord)}
                    onIssuer={() => issuerPage(cardRecord)}
                  />
                </section>
              ) : null}
            </ResizablePanel>
          </>
        ) : null}
      </ResizablePanelGroup>
      {facetsOpen ? (
        <FacetsPanel
          ledger={ledger}
          filter={filter}
          tray={singlePane}
          onApply={(next) => {
            setFilter(next);
            setFacetsOpen(false);
          }}
          onClose={() => setFacetsOpen(false)}
        />
      ) : null}
    </ModeFrame>
  );
}

function Moments({
  title,
  testId,
  moments,
  opener,
}: {
  title: string;
  testId: string;
  moments: readonly RecordMoment[];
  opener: (moment: RecordMoment) => (() => void) | undefined;
}) {
  if (moments.length === 0) return null;
  return (
    <section aria-label={title} data-testid={testId} className="mt-3 min-w-0">
      <SectionHeading>{title}</SectionHeading>
      <ul className="type-body text-text-1">
        {moments.map((moment) => {
          const open = opener(moment);
          return (
            <li
              key={`${moment.kind}-${moment.group_id ?? ""}-${moment.record_id}`}
              className="flex min-h-8 items-center"
            >
              {open ? (
                <button
                  type="button"
                  className="min-h-8 text-left underline decoration-rule underline-offset-4 hover:decoration-text-1"
                  onClick={open}
                >
                  {moment.label}
                </button>
              ) : (
                moment.label
              )}
            </li>
          );
        })}
      </ul>
    </section>
  );
}

function ActiveFilters({
  filter,
  setFilter,
  ledger,
}: {
  filter: RecordFilter;
  setFilter: (filter: RecordFilter) => void;
  ledger: RecordLedger;
}) {
  const parts: { label: string; clear: RecordFilter }[] = [];
  if (filter.issuer) parts.push({ label: filter.issuer, clear: { ...filter, issuer: undefined } });
  if (filter.year != null)
    parts.push({ label: String(filter.year), clear: { ...filter, year: undefined } });
  if (filter.has_pdf != null)
    parts.push({
      label: filter.has_pdf ? "Has PDF" : "No PDF",
      clear: { ...filter, has_pdf: undefined },
    });
  if (filter.checked != null)
    parts.push({
      label: filter.checked ? "Checked" : "Unchecked",
      clear: { ...filter, checked: undefined },
    });
  if (filter.min_amount_minor != null || filter.max_amount_minor != null)
    parts.push({
      label: "Amount range",
      clear: { ...filter, min_amount_minor: undefined, max_amount_minor: undefined },
    });
  if (parts.length === 0) return null;
  return (
    <p className="mx-5 mt-2 flex flex-wrap items-center gap-1.5 type-meta text-text-2">
      <span>{plural(ledger.matching, "record")}:</span>
      {parts.map((part) => (
        <button
          key={part.label}
          type="button"
          onClick={() => setFilter(part.clear)}
          aria-label={`Clear ${part.label}`}
          className="inline-flex min-h-7 items-center gap-1 rounded-sm border border-rule px-2 text-text-1 hover:bg-ink-lamp"
        >
          {part.label} <X aria-hidden className="size-3" />
        </button>
      ))}
    </p>
  );
}
