import { useQuery } from "@tanstack/react-query";
import { ChevronLeft, ChevronRight, Clipboard } from "lucide-react";
import { useState, type ReactNode } from "react";
import { toast } from "sonner";

import { fetchWrapped, type AnalyticsRange, type WrappedSummary } from "./api";
import { fileType } from "@/lib/fileType";
import {
  BarList,
  Figure,
  formatDuration,
  NO_FIGURE,
  useDrillToSearch,
  useOpenThread,
} from "./analyticsParts";
import { PageSection } from "@/components/Page";
import {
  FactList,
  PageEmpty,
  PageError,
  PageSkeleton,
  RuledList,
  RuledRow,
} from "@/components/PageParts";
import { Button } from "@/components/ui/button";
import { formatDate, formatTime, plural } from "@/lib/format";
import { formatBytes } from "@/lib/utils";
import { SectionHeading } from "@/components/SectionHeading";
import { useHeldPending } from "@/hooks/useDelayedPending";

const DAYS = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

export function WrappedDashboard({ range }: { range: AnalyticsRange }) {
  const wrapped = useQuery({
    queryKey: ["analytics", "wrapped", range],
    queryFn: () => fetchWrapped(range),
  });
  const wrappedHeld = useHeldPending(wrapped.isPending);
  const [story, setStory] = useState(false);

  if (wrapped.isPending || wrappedHeld)
    return <PageSkeleton rows={8} label="Loading your review" />;
  if (wrapped.isError)
    return (
      <PageError
        title="Couldn't load your review"
        error={wrapped.error}
        onRetry={() => void wrapped.refetch()}
      />
    );
  const summary = wrapped.data.summary;
  const total = summary.volume.inbound_count + summary.volume.outbound_count;
  if (total === 0)
    return (
      <PageEmpty
        title="No mail in this period"
        body="Your review appears here. Choose a longer period to see one."
      />
    );

  return (
    <div>
      <div className="mb-5 flex flex-wrap items-center justify-end gap-2">
        <Button size="sm" variant="outline" onClick={() => void copySummary(summary)}>
          <Clipboard className="size-3" />
          Copy summary
        </Button>
        <Button
          size="sm"
          variant={story ? "secondary" : "outline"}
          aria-pressed={story}
          onClick={() => setStory((value) => !value)}
        >
          {story ? "Show everything" : "One at a time"}
        </Button>
      </div>
      {story ? <WrappedStory summary={summary} /> : <WrappedSections summary={summary} />}
    </div>
  );
}

function WrappedSections({ summary }: { summary: WrappedSummary }) {
  const drill = useDrillToSearch();
  const openThread = useOpenThread();
  const {
    volume,
    time_patterns: when,
    top_contacts: contacts,
    storage,
    newsletters,
    superlatives,
  } = summary;
  const reply = summary.reply_discipline;
  return (
    <div className="gap-x-10 lg:columns-2 [&>section]:break-inside-avoid">
      <PageSection title="Mail" description={windowLabel(summary)}>
        <Figure
          label="Emails"
          value={(volume.inbound_count + volume.outbound_count).toLocaleString()}
          caption={`${volume.inbound_count.toLocaleString()} received, ${volume.outbound_count.toLocaleString()} sent, across ${plural(volume.thread_count, "conversation")}`}
        />
      </PageSection>
      <PageSection title="When">
        <FactList
          columns={1}
          facts={[
            ["Busiest day", when.busiest_day_of_week ?? NO_FIGURE],
            [
              "Busiest hour",
              when.busiest_hour_utc == null ? NO_FIGURE : localHour(when.busiest_hour_utc),
            ],
            [
              "Busiest date",
              when.busiest_date
                ? `${formatDate(when.busiest_date)} (${plural(when.busiest_date_count, "email")})`
                : NO_FIGURE,
            ],
          ]}
        />
        <BarList
          className="mt-4"
          label="Emails by day of the week"
          rows={(when.day_of_week_distribution ?? []).map((count, index) => ({
            id: DAYS[index] ?? String(index),
            label: DAYS[index] ?? String(index),
            value: count,
            display: count.toLocaleString(),
          }))}
        />
      </PageSection>
      <PageSection title="People who wrote most">
        {contacts.most_emailed_to_me.length === 0 ? (
          <p className="type-body text-text-2">Nobody yet.</p>
        ) : (
          <RuledList label="Top senders">
            {contacts.most_emailed_to_me.map((contact) => (
              <RuledRow
                key={contact.email}
                title={contact.display_name || contact.email}
                meta={contact.email}
                aside={plural(contact.count, "email")}
                onOpen={() => drill(`from:${contact.email}`)}
                openLabel={`Search mail from ${contact.email}`}
              />
            ))}
          </RuledList>
        )}
      </PageSection>
      <PageSection title="Replies">
        {reply ? (
          <FactList
            columns={1}
            facts={[
              ["Half of your replies within", formatDuration(reply.clock_p50_seconds)],
              ["Nine in ten within", formatDuration(reply.clock_p90_seconds)],
              [
                "Fastest",
                reply.fastest
                  ? `${formatDuration(reply.fastest.latency_seconds)} to ${reply.fastest.counterparty_email}`
                  : NO_FIGURE,
              ],
              [
                "Slowest",
                reply.slowest
                  ? `${formatDuration(reply.slowest.latency_seconds)} to ${reply.slowest.counterparty_email}`
                  : NO_FIGURE,
              ],
            ]}
          />
        ) : (
          <p className="type-body text-text-2">You sent no replies in this period.</p>
        )}
      </PageSection>
      <PageSection title="Storage and newsletters">
        <FactList
          columns={1}
          facts={[
            ["Stored", formatBytes(storage.total_bytes)],
            [
              "Largest kind of file",
              storage.top_mimetype
                ? `${fileType(storage.top_mimetype.key)} (${formatBytes(storage.top_mimetype.bytes)})`
                : NO_FIGURE,
            ],
            ["Newsletters", newsletters.unique_lists.toLocaleString()],
            ["Share of the mail you get", `${Math.round(newsletters.list_share_of_inbound_pct)}%`],
          ]}
        />
        {storage.heaviest_message ? (
          <RuledList label="Largest email" className="mt-4">
            <RuledRow
              title={storage.heaviest_message.subject || "(no subject)"}
              meta={`Largest email · ${storage.heaviest_message.from_email}`}
              aside={formatBytes(storage.heaviest_message.size_bytes)}
              onOpen={() => drill(`from:${storage.heaviest_message?.from_email ?? ""}`)}
            />
          </RuledList>
        ) : null}
      </PageSection>
      <PageSection title="Extremes">
        <RuledList label="Extremes">
          {superlatives.longest_thread ? (
            <RuledRow
              title={superlatives.longest_thread.subject || "(no subject)"}
              meta={`Longest conversation · ${plural(superlatives.longest_thread.message_count, "email")}`}
              onOpen={() => openThread(superlatives.longest_thread?.thread_id ?? "")}
            />
          ) : null}
          {superlatives.most_ghosted ? (
            <RuledRow
              title={superlatives.most_ghosted.email}
              meta={`Least answered · ${superlatives.most_ghosted.inbound_count} from them, ${superlatives.most_ghosted.outbound_count} from you`}
              onOpen={() => drill(`from:${superlatives.most_ghosted?.email ?? ""}`)}
            />
          ) : null}
        </RuledList>
      </PageSection>
    </div>
  );
}

function WrappedStory({ summary }: { summary: WrappedSummary }) {
  const tiles = storyTiles(summary);
  const [index, setIndex] = useState(0);
  const tile = tiles[Math.min(index, tiles.length - 1)];
  const move = (delta: number) =>
    setIndex((current) => Math.max(0, Math.min(tiles.length - 1, current + delta)));
  if (!tile) return null;
  return (
    <section
      data-testid="wrapped-story"
      aria-roledescription="slide show"
      aria-label="Your review, one at a time"
      tabIndex={0}
      onKeyDown={(event) => {
        if (event.key === "ArrowRight" || event.key === "ArrowDown") {
          event.preventDefault();
          move(1);
        } else if (event.key === "ArrowLeft" || event.key === "ArrowUp") {
          event.preventDefault();
          move(-1);
        }
      }}
      className="border-y border-rule-soft px-6 py-16 text-center outline-none focus-visible:ring-2 focus-visible:ring-signal"
    >
      <div className="type-meta font-semibold text-text-2" aria-live="polite">
        {index + 1} of {tiles.length}
      </div>
      <SectionHeading as="h3" className="mt-8">
        {tile.title}
      </SectionHeading>
      <div className="type-display mt-2 break-words text-text-1">{tile.value}</div>
      <div className="mt-3 type-body text-text-2">{tile.meta}</div>
      <div className="mt-10 flex justify-center gap-2">
        <Button
          size="sm"
          variant="outline"
          disabled={index === 0}
          onClick={() => move(-1)}
          aria-label="Previous"
        >
          <ChevronLeft className="size-3.5" />
        </Button>
        <Button
          size="sm"
          variant="outline"
          disabled={index >= tiles.length - 1}
          onClick={() => move(1)}
          aria-label="Next"
        >
          <ChevronRight className="size-3.5" />
        </Button>
      </div>
    </section>
  );
}

interface StoryTile {
  title: string;
  value: ReactNode;
  meta: string;
}

function storyTiles(summary: WrappedSummary): StoryTile[] {
  const { volume, time_patterns: when, top_contacts: contacts, storage, superlatives } = summary;
  const tiles: StoryTile[] = [
    {
      title: "Emails",
      value: (volume.inbound_count + volume.outbound_count).toLocaleString(),
      meta: `${volume.inbound_count.toLocaleString()} received, ${volume.outbound_count.toLocaleString()} sent`,
    },
  ];
  if (when.busiest_day_of_week)
    tiles.push({
      title: "Busiest day",
      value: when.busiest_day_of_week,
      meta: plural(when.busiest_day_of_week_count, "email"),
    });
  const top = contacts.most_emailed_to_me[0];
  if (top)
    tiles.push({
      title: "Wrote to you most",
      value: top.display_name || top.email,
      meta: plural(top.count, "email"),
    });
  if (summary.reply_discipline)
    tiles.push({
      title: "Half of your replies within",
      value: formatDuration(summary.reply_discipline.clock_p50_seconds),
      meta: plural(summary.reply_discipline.sample_count, "reply", "replies"),
    });
  tiles.push({
    title: "Stored",
    value: formatBytes(storage.total_bytes),
    meta: storage.top_mimetype ? `mostly ${fileType(storage.top_mimetype.key)}` : "",
  });
  if (superlatives.longest_thread)
    tiles.push({
      title: "Longest conversation",
      value: plural(superlatives.longest_thread.message_count, "email"),
      meta: superlatives.longest_thread.subject,
    });
  return tiles;
}

function localHour(utcHour: number): string {
  const date = new Date();
  date.setUTCHours(utcHour, 0, 0, 0);
  return formatTime(date);
}

function windowLabel(summary: WrappedSummary): string {
  return `${formatDate(summary.window_start)} to ${formatDate(summary.window_end)}`;
}

export function wrappedSummaryText(summary: WrappedSummary): string {
  const lines = [`My mail: ${windowLabel(summary)}`];
  for (const tile of storyTiles(summary)) {
    lines.push(
      `${tile.title}: ${typeof tile.value === "string" ? tile.value : String(tile.value)}${tile.meta ? ` (${tile.meta})` : ""}`,
    );
  }
  return lines.join("\n");
}

async function copySummary(summary: WrappedSummary) {
  try {
    await navigator.clipboard.writeText(wrappedSummaryText(summary));
    toast.success("Review copied");
  } catch (error) {
    toast.error("Couldn't copy the review", {
      description: error instanceof Error ? error.message : String(error),
    });
  }
}
