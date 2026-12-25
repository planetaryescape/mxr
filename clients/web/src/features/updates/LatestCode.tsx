import { withKey } from "@/lib/actions/definition";
import { formatTime } from "@/lib/format";
import { Tip } from "@/components/Tip";

import type { OneTimeCode } from "./api";
import { copyCode } from "./copyCode";
import { useKeymapVersion } from "@/state/keymapStore";

export function codeSender(code: OneTimeCode): string {
  return code.sender_host && code.sender_host.toLowerCase() !== code.sender_name.toLowerCase()
    ? `${code.sender_name} (${code.sender_host})`
    : code.sender_name;
}

export function LatestCode({ code }: { code: OneTimeCode }) {
  useKeymapVersion();
  const from = codeSender(code);
  return (
    <div
      data-testid="updates-latest-code"
      className="mx-5 mt-3 flex flex-wrap items-baseline gap-x-3 gap-y-1 rounded-md border border-border px-3 py-2"
    >
      <span className="type-meta text-text-2">Latest code</span>
      <Tip label={withKey("Copy the code", "updates.copy-code")}>
        <button
          type="button"
          aria-label={`Copy code ${code.code} from ${from}`}
          className="rounded border border-border px-1.5 tabular-nums tracking-wider text-text-1 hover:bg-muted"
          onClick={() => copyCode(code.code, from)}
        >
          {code.code}
        </button>
      </Tip>
      <span className="type-meta text-text-3">
        from {from} · expires{" "}
        <time dateTime={code.expires_at}>{formatTime(new Date(code.expires_at))}</time>
      </span>
    </div>
  );
}
