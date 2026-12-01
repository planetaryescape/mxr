import { ActionKey } from "@/components/ActionKey";
import { Tip } from "@/components/Tip";
import { PenLine } from "lucide-react";

import { useComposeUi } from "@/features/compose/composeUiStore";
import { runCommand } from "@/lib/keys/controllers";

const run = (command: string) => () => runCommand("reader", command);

export function ReplyField({
  name,
  canReplyAll,
  onDraftInVoice,
}: {
  name: string | null;
  canReplyAll: boolean;
  onDraftInVoice?: () => void;
}) {
  const composing = useComposeUi((s) => s.intent !== null && s.surface === "inline");
  if (composing) return null;
  return (
    <div className="px-5 pt-6" data-testid="reply-field">
      <div className="flex items-center gap-2 rounded-none border border-border bg-surface/60 pr-2 hover:border-border-strong focus-within:border-primary/60">
        <button
          type="button"
          onClick={run("reply")}
          onFocus={run("reply")}
          className="min-w-0 flex-1 truncate px-4 py-3 text-left text-sm text-muted-foreground outline-none"
        >
          {name ? `Reply to ${name}…` : "Reply…"}
        </button>
        {onDraftInVoice ? (
          <Tip label="Draft in your voice">
            <button
              type="button"
              onClick={onDraftInVoice}
              aria-label="Draft in your voice"
              className="inline-flex shrink-0 items-center gap-1.5 rounded-md px-2 py-1 text-xs text-muted-foreground hover:bg-accent hover:text-foreground"
            >
              <PenLine className="size-3.5" aria-hidden />
              {/* Icon only in a narrow reader, so the name of who you reply to fits. */}
              <span className="hidden @md:inline">Draft in your voice</span>
            </button>
          </Tip>
        ) : null}
        <ActionKey id="mail.reply" className="shrink-0" />
      </div>
      <p className="mt-2 flex gap-4 pl-1 text-xs text-muted-foreground">
        {canReplyAll ? (
          <button
            type="button"
            onClick={run("replyAll")}
            className="inline-flex items-center gap-1.5 hover:text-foreground"
          >
            Reply all <ActionKey id="mail.reply-all" className="h-4 px-1" />
          </button>
        ) : null}
        <button
          type="button"
          onClick={run("forward")}
          className="inline-flex items-center gap-1.5 hover:text-foreground"
        >
          Forward <ActionKey id="mail.forward" className="h-4 px-1" />
        </button>
      </p>
    </div>
  );
}
