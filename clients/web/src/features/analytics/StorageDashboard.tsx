import { useQuery } from "@tanstack/react-query";
import { useState } from "react";

import {
  fetchLargestMessages,
  fetchStorageBreakdown,
  rangeDays,
  type AnalyticsRange,
  type StorageGroupBy,
} from "./api";
import { fileType } from "@/lib/fileType";
import { BarList, Segmented, searchValue, useDrillToSearch } from "./analyticsParts";
import { PageSection } from "@/components/Page";
import {
  PageEmpty,
  PageError,
  PageNote,
  PageSkeleton,
  RuledList,
  RuledRow,
} from "@/components/PageParts";
import { Input } from "@/components/ui/input";
import { formatWhen, plural } from "@/lib/format";
import { formatBytes } from "@/lib/utils";
import { useHeldPending } from "@/hooks/useDelayedPending";

const GROUPS: { id: StorageGroupBy; label: string }[] = [
  { id: "sender", label: "Sender" },
  { id: "mimetype", label: "File type" },
  { id: "label", label: "Label" },
];

export function StorageDashboard({ range }: { range: AnalyticsRange }) {
  const drill = useDrillToSearch();
  const [groupBy, setGroupBy] = useState<StorageGroupBy>("sender");
  const [keyword, setKeyword] = useState("");
  const breakdown = useQuery({
    queryKey: ["analytics", "storage", groupBy],
    queryFn: () => fetchStorageBreakdown(groupBy, 50),
  });
  const breakdownHeld = useHeldPending(breakdown.isPending);
  const largest = useQuery({
    queryKey: ["analytics", "largest", range],
    queryFn: () => fetchLargestMessages(25, rangeDays(range)),
  });
  const largestHeld = useHeldPending(largest.isPending);

  const searchField = { sender: "from", label: "label", mimetype: null }[groupBy];
  const needle = keyword.trim().toLowerCase();
  const rows = (breakdown.data?.rows ?? []).filter((row) =>
    `${row.key} ${groupBy === "mimetype" ? fileType(row.key) : ""}`.toLowerCase().includes(needle),
  );

  return (
    <div className="grid grid-cols-[minmax(0,1fr)] gap-x-10 xl:grid-cols-[minmax(0,1fr)_minmax(0,24rem)]">
      <PageSection
        title={`Storage by ${GROUPS.find((group) => group.id === groupBy)?.label.toLowerCase()}`}
        actions={
          <Segmented
            value={groupBy}
            options={GROUPS}
            onChange={setGroupBy}
            label="Group storage by"
          />
        }
      >
        <PageNote>
          The size of the mail mxr keeps on this computer, from any date.
          {groupBy !== "mimetype" ? " Choose a row to see its mail." : null}
        </PageNote>
        <Input
          type="search"
          name="storage-filter"
          aria-label="Find in this list"
          value={keyword}
          onChange={(event) => setKeyword(event.target.value)}
          placeholder="Find in this list"
          className="mb-3 h-8 max-w-xs text-sm"
        />
        {breakdown.isPending || breakdownHeld ? (
          <PageSkeleton label="Loading storage" />
        ) : breakdown.isError ? (
          <PageError
            title="Couldn't load your storage"
            error={breakdown.error}
            onRetry={() => void breakdown.refetch()}
          />
        ) : rows.length === 0 ? (
          <PageEmpty
            title={needle ? "Nothing matches" : "Nothing to show yet"}
            body={
              needle
                ? "Clear the search to see everything."
                : "What takes up space appears here after mxr has read your mail."
            }
          />
        ) : (
          <BarList
            label="Storage rows"
            rows={rows.map((row) => ({
              id: row.key,
              label: groupBy === "mimetype" ? fileType(row.key) : row.key,
              value: row.bytes,
              display: formatBytes(row.bytes),
              meta: plural(row.count, "email"),
              onSelect:
                searchField === null
                  ? undefined
                  : () => drill(`${searchField}:${searchValue(row.key)}`),
            }))}
          />
        )}
      </PageSection>
      <PageSection title="Largest emails" description="Choose one to see that sender's mail.">
        {largest.isPending || largestHeld ? (
          <PageSkeleton label="Loading the largest emails" />
        ) : largest.isError ? (
          <PageError
            title="Couldn't load the largest emails"
            error={largest.error}
            onRetry={() => void largest.refetch()}
          />
        ) : largest.data.rows.length === 0 ? (
          <PageEmpty
            title="Nothing in this period"
            body="Your largest emails appear here. Choose a longer period to see more."
          />
        ) : (
          <RuledList label="Largest emails">
            {largest.data.rows.map((row) => (
              <RuledRow
                key={row.message_id}
                title={row.subject.trim() || "(no subject)"}
                meta={`${row.from_email} · ${formatWhen(row.date)}`}
                aside={formatBytes(row.size_bytes)}
                onOpen={() => drill(`from:${row.from_email}`)}
                openLabel={`Search mail from ${row.from_email}`}
              />
            ))}
          </RuledList>
        )}
      </PageSection>
    </div>
  );
}
