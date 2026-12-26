import { SectionHeading } from "@/components/SectionHeading";
import { MarkdownView } from "@/features/assistant/MarkdownView";
import { formatDayTime } from "@/lib/format";

import { extractBriefing } from "./railPayloads";

export function BriefingPanel({ payload }: { payload: unknown }) {
  const briefing = extractBriefing(payload);
  const body = briefing?.body_markdown.trim();
  if (!briefing || !body) return <p className="type-body text-text-2">There is no summary yet.</p>;
  const quotes = (briefing.citations ?? []).filter((citation) => citation.quote.trim());
  return (
    <div className="space-y-6 text-text-1">
      <div>
        <MarkdownView text={body} className="type-body max-w-[65ch] break-words" />
        <p className="type-meta mt-3 text-text-3">Written {formatDayTime(briefing.generated_at)}</p>
      </div>
      {quotes.length > 0 ? (
        <section>
          <SectionHeading as="h3" className="mb-1.5">
            From these emails
          </SectionHeading>
          <ul className="space-y-2">
            {quotes.slice(0, 12).map((citation) => (
              <li
                key={`${citation.message_id}:${citation.quote}`}
                className="type-meta line-clamp-3 text-text-2"
              >
                {citation.quote.trim()}
              </li>
            ))}
          </ul>
        </section>
      ) : null}
    </div>
  );
}
