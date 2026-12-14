import { Copy } from "lucide-react";

import { Button } from "@/components/ui/button";
import { formatTime } from "@/lib/format";
import { useClockLabel } from "@/lib/minuteClock";
import { codeSender } from "@/features/updates/LatestCode";
import { copyCode } from "@/features/updates/copyCode";
import { useMessageCode } from "@/features/updates/api";
import { cn } from "@/lib/utils";

const MOST_BOXES = 10;

export function CodeCard({ messageId, date }: { messageId: string; date: string }) {
  const code = useMessageCode(messageId, date);
  const state = useClockLabel((now) =>
    code && Date.parse(code.expires_at) <= now.getTime() ? "expired" : "valid",
  );
  if (!code) return null;
  const expires = new Date(code.expires_at);
  const expired = state === "expired";
  return (
    <section
      aria-label="Code from this email"
      data-testid="message-code"
      className="mb-4 flex flex-wrap items-center justify-between gap-x-6 gap-y-3 rounded-md border border-border bg-card px-4 py-3"
    >
      <div className="min-w-0">
        <p className="type-meta mb-2 text-text-2">
          Your code ·{" "}
          {expired ? (
            <span>expired at {formatTime(expires)}</span>
          ) : (
            <span>
              expires at <time dateTime={code.expires_at}>{formatTime(expires)}</time>
            </span>
          )}
        </p>
        <CodeCharacters code={code.code} faded={expired} />
      </div>
      <Button size="sm" onClick={() => copyCode(code.code, codeSender(code))}>
        <Copy className="mr-1.5 size-3.5" aria-hidden />
        Copy code
      </Button>
    </section>
  );
}

function CodeCharacters({ code, faded }: { code: string; faded: boolean }) {
  const tone = cn("font-mono text-xl font-semibold", faded ? "text-text-3" : "text-text-1");
  if (code.length > MOST_BOXES) {
    return <p className={cn(tone, "select-all break-all")}>{code}</p>;
  }
  return (
    <p className={cn(tone, "flex flex-wrap items-center gap-1.5")}>
      <span className="sr-only">{code}</span>
      {Array.from(code, (character, index) =>
        character === "-" ? (
          <span key={index} aria-hidden>
            -
          </span>
        ) : (
          <span
            key={index}
            aria-hidden
            className="grid h-10 w-8 place-items-center rounded border border-border tabular-nums"
          >
            {character}
          </span>
        ),
      )}
    </p>
  );
}
