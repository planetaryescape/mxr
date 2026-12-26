import { Button } from "@/components/ui/button";
import { PageEmpty } from "@/components/PageParts";
import { useFreshnessQuery } from "@/features/freshness/api";
import { searchSyntaxRows } from "@/lib/searchSyntax";
import { useConnectionStore } from "@/state/connectionStore";
import type { SearchMode } from "./api";
import { SectionHeading } from "@/components/SectionHeading";

export function SearchStart({
  saved,
  onRun,
}: {
  saved: { id: string; name: string; query: string }[];
  onRun: (q: string) => void;
}) {
  return (
    <div data-touch-pane="" className="min-h-0 flex-1 overflow-auto">
      <PageEmpty
        framed
        title="Search all your mail"
        body="Type a word, a name or a subject. The messages that match appear here."
        action={<SearchHelp saved={saved} onRun={onRun} />}
      />
    </div>
  );
}

function SearchHelp({
  saved,
  onRun,
}: {
  saved: { id: string; name: string; query: string }[];
  onRun: (q: string) => void;
}) {
  return (
    <div className="max-w-xl">
      {saved.length > 0 ? (
        <>
          <SectionHeading as="h3" className="mb-1 mt-6">
            Your saved searches
          </SectionHeading>
          <ul className="divide-y divide-rule-soft border-y border-rule-soft">
            {saved.slice(0, 9).map((item) => (
              <li key={item.id}>
                <button
                  type="button"
                  onClick={() => onRun(item.query)}
                  className="flex w-full items-center gap-3 px-3 py-2 text-left hover:bg-ink-lamp/50"
                >
                  <span className="type-body flex-1 truncate text-text-1">{item.name}</span>
                  <span className="truncate type-meta text-text-2">{item.query}</span>
                </button>
              </li>
            ))}
          </ul>
        </>
      ) : null}
      <SectionHeading as="h3" className="mb-1 mt-6">
        Narrow a search
      </SectionHeading>
      <dl className="grid grid-cols-[minmax(0,auto)_1fr] gap-x-4 gap-y-1 type-body">
        {searchSyntaxRows.map(([operator, description]) => (
          <div key={operator} className="contents">
            <dt className="flex items-center">
              <button
                type="button"
                onClick={() => onRun(operator)}
                className="inline-flex min-h-[24px] items-center py-1 text-left text-signal underline-offset-4 hover:underline"
              >
                {operator}
              </button>
            </dt>
            <dd className="flex items-center text-text-2">{description}</dd>
          </div>
        ))}
      </dl>
    </div>
  );
}

export function NoResults({
  q,
  mode,
  onSearchByMeaning,
}: {
  q: string;
  mode: SearchMode;
  onSearchByMeaning: () => void;
}) {
  const progress = useConnectionStore((s) => s.syncProgress !== undefined);
  const accounts = useFreshnessQuery().data?.accounts;
  const syncing = progress || accounts?.some((account) => account.sync_in_progress);
  const hasOperators = /\w+:/.test(q);
  if (syncing)
    return (
      <PageEmpty
        framed
        title="No matches yet"
        body="mxr is still reading your mail. More can match when it finishes."
      />
    );
  return (
    <PageEmpty
      framed
      title="No matches"
      body={
        hasOperators
          ? "Check the words with a colon. from: and to: need a name or an address, for example from:ada."
          : mode === "lexical"
            ? "No message has these exact words. A search by meaning also finds messages that say it another way."
            : "Try fewer words, or different ones."
      }
      action={
        mode === "lexical" && !hasOperators ? (
          <Button
            variant="outline"
            size="sm"
            className="pointer-coarse:h-11"
            onClick={onSearchByMeaning}
          >
            Search by meaning too
          </Button>
        ) : undefined
      }
    />
  );
}

export function ResultsCleared() {
  return (
    <PageEmpty
      framed
      title="Nothing left in this search"
      body="The mail that matched has moved or changed, so it no longer matches."
    />
  );
}
