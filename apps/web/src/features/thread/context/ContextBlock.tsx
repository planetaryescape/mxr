import { Check, RefreshCw } from "lucide-react";
import { useLayoutEffect, useRef, useState } from "react";

import { Chip } from "@/components/Chip";
import { ModelMark } from "@/components/ModelMark";
import { Tip } from "@/components/Tip";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { plural } from "@/lib/format";
import { cn } from "@/lib/utils";

import type { ThreadContext, ThreadGist } from "./api";
import { contextFacts, firstName, promiseViews, provenanceScope } from "./contextFormat";

export interface GistState {
  reserved: boolean;
  data?: ThreadGist;
  loading: boolean;
  error?: string | null;
  retry: () => void;
}

interface ContextBlockProps {
  context?: ThreadContext;
  gist: GistState;
  onRevealAsk: () => void;
  onResolvePromise: (commitmentId: string) => void;
  resolving: boolean;
}

export function hasContextDetails(context?: ThreadContext): boolean {
  if (!context) return false;
  return contextFacts(context).length > 0 || promiseViews(context).length > 0;
}

export function ContextBlock({
  context,
  gist,
  onRevealAsk,
  onResolvePromise,
  resolving,
}: ContextBlockProps) {
  const person = context?.counterparty ?? null;
  const facts = context ? contextFacts(context) : [];
  const promises = context ? promiseViews(context) : [];
  if (!gist.reserved && facts.length === 0 && promises.length === 0) return null;

  return (
    <section
      aria-label="Context"
      data-testid="thread-context"
      className="mx-5 mb-2 mt-4 max-w-[var(--reading-measure)] border-l border-signal/50 pl-4"
    >
      {gist.reserved ? (
        <GistSlot
          gist={gist}
          personName={person ? firstName(person) : null}
          onRevealAsk={onRevealAsk}
        />
      ) : null}
      <ContextDetails
        facts={facts}
        promises={promises}
        onResolvePromise={onResolvePromise}
        resolving={resolving}
      />
    </section>
  );
}

export function ContextChip({
  context,
  onResolvePromise,
  resolving,
}: {
  context: ThreadContext;
  onResolvePromise: (commitmentId: string) => void;
  resolving: boolean;
}) {
  const facts = contextFacts(context);
  const promises = promiseViews(context);
  if (facts.length === 0 && promises.length === 0) return null;

  const label = context.owed_reply
    ? "Reply owed"
    : promises.length > 0
      ? plural(promises.length, "promise")
      : "Context";

  return (
    <Popover>
      <PopoverTrigger asChild>
        <Chip
          asChild
          tone={context.owed_reply ? "attention" : "neutral"}
          className="min-w-0 max-w-28 shrink overflow-hidden @md:max-w-none"
        >
          <button
            type="button"
            data-testid="thread-context-chip"
            className="hover:text-foreground focus-visible:outline-2 focus-visible:outline-ring"
          >
            <span className="truncate">{label}</span>
          </button>
        </Chip>
      </PopoverTrigger>
      <PopoverContent align="end" className="w-96 max-w-[calc(100vw-2rem)] p-3">
        <section
          aria-label="Context details"
          data-testid="thread-context-popover"
          className="border-l border-signal/50 pl-3"
        >
          <ContextDetails
            facts={facts}
            promises={promises}
            onResolvePromise={onResolvePromise}
            resolving={resolving}
          />
        </section>
      </PopoverContent>
    </Popover>
  );
}

function ContextDetails({
  facts,
  promises,
  onResolvePromise,
  resolving,
}: {
  facts: string[];
  promises: { id: string; text: string }[];
  onResolvePromise: (commitmentId: string) => void;
  resolving: boolean;
}) {
  return (
    <>
      {facts.length > 0 ? (
        <p data-testid="thread-context-facts" className="type-body text-pretty text-text-2">
          {facts.map((part, index) => (
            <span key={part}>
              {index > 0 ? <span aria-hidden> · </span> : null}
              {part}
            </span>
          ))}
        </p>
      ) : null}
      {promises.length > 0 ? (
        <ul aria-label="Open promises" className="mt-1 space-y-0.5">
          {promises.map((promise) => (
            <li key={promise.id} className="type-body group flex items-start gap-1.5 text-text-1">
              <span className="min-w-0 text-pretty">{promise.text}</span>
              <Tip label="Mark done">
                <button
                  type="button"
                  disabled={resolving}
                  onClick={() => onResolvePromise(promise.id)}
                  aria-label={`Mark done: ${promise.text}`}
                  className="mt-0.5 shrink-0 rounded-sm text-text-3 opacity-60 hover:text-text-1 hover:opacity-100 focus-visible:opacity-100 disabled:opacity-30"
                >
                  <Check className="size-3.5" />
                </button>
              </Tip>
            </li>
          ))}
        </ul>
      ) : null}
    </>
  );
}

function GistSlot({
  gist,
  personName,
  onRevealAsk,
}: {
  gist: GistState;
  personName: string | null;
  onRevealAsk: () => void;
}) {
  const [expanded, setExpanded] = useState(false);
  const [clamped, setClamped] = useState(false);
  const bodyRef = useRef<HTMLDivElement>(null);
  const data = gist.data;
  const ready = data?.status === "ready" && Boolean(data.gist);

  useLayoutEffect(() => {
    const node = bodyRef.current;
    if (!node || expanded) return;
    setClamped(
      Array.from(node.querySelectorAll<HTMLElement>("[data-clamp]")).some(
        (line) => line.scrollHeight > line.clientHeight + 1,
      ),
    );
  }, [data, expanded]);

  return (
    <div
      data-testid="thread-gist"
      data-state={ready ? "ready" : gist.loading ? "loading" : "unavailable"}
      className={cn(
        "mb-2",
        expanded ? "min-h-[9rem] @xl:min-h-[7.5rem]" : "h-[9rem] overflow-hidden @xl:h-[7.5rem]",
      )}
    >
      <p className="type-meta flex h-4 items-center gap-3 text-text-3">
        {ready && data?.provenance ? (
          <span className="min-w-0 truncate" data-testid="thread-gist-source">
            <ModelMark
              model={data.provenance.model}
              leavesMachine={data.provenance.locality === "cloud"}
            />
            {" · "}
            {provenanceScope(data.provenance, personName)}
          </span>
        ) : (
          <span className="min-w-0 truncate" data-testid="thread-gist-source">
            {gist.loading ? "Reading this conversation…" : "No gist this time"}
          </span>
        )}
        {clamped || expanded ? (
          <button
            type="button"
            aria-expanded={expanded}
            onClick={() => setExpanded((value) => !value)}
            className="ml-auto shrink-0 text-signal hover:underline"
          >
            {expanded ? "Show less" : "Show all"}
          </button>
        ) : null}
      </p>
      <div
        ref={bodyRef}
        key={ready ? "ready" : "waiting"}
        className="mt-1 animate-in fade-in-0 duration-base ease-out"
      >
        {ready && data ? (
          <>
            <p
              data-clamp
              data-testid="thread-gist-text"
              className={cn(
                "type-reading text-pretty text-text-1",
                !expanded && "line-clamp-3 @xl:line-clamp-2",
              )}
            >
              {data.gist}
            </p>
            <p
              data-clamp
              data-testid="thread-ask"
              className={cn("type-body mt-1.5 text-pretty", !expanded && "line-clamp-2")}
            >
              {data.ask ? (
                <>
                  <span className="font-medium text-cue">Asks you to</span>{" "}
                  <span className="text-text-1">{data.ask.summary}</span>
                  {data.ask.quote ? (
                    <>
                      {" "}
                      <button
                        type="button"
                        onClick={onRevealAsk}
                        className="whitespace-nowrap text-signal underline decoration-signal/40 underline-offset-2 hover:decoration-signal"
                      >
                        Show in message
                      </button>
                    </>
                  ) : null}
                </>
              ) : (
                <span className="text-text-3">Nothing asked of you.</span>
              )}
            </p>
          </>
        ) : !gist.loading ? (
          <p className="type-body text-pretty text-text-3">
            {unavailableCopy(data, gist.error)}{" "}
            {data?.status !== "blocked" ? (
              <button
                type="button"
                onClick={gist.retry}
                className="inline-flex items-center gap-1 text-signal hover:underline"
              >
                <RefreshCw className="size-3" /> Try again
              </button>
            ) : null}
          </p>
        ) : null}
      </div>
    </div>
  );
}

function unavailableCopy(data: ThreadGist | undefined, error?: string | null): string {
  if (data?.status === "blocked") {
    return "Privacy settings keep this conversation from the configured model. The messages are all below.";
  }
  if (data?.status === "disabled")
    return "No language model is available right now. The messages are below.";
  if (error) return "mxr couldn't be reached for a gist. The messages are below.";
  return "The model didn't answer this time. The messages are below.";
}
