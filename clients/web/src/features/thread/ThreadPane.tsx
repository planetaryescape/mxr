import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useState } from "react";

import { llmPolicyKey, useLlmStatus } from "@/features/llm/useLlmStatus";
import { useThreadModes } from "@/features/modes/membership";
import { threadPageQuery } from "@/features/mailbox/api";
import { useReaderNav } from "@/features/mailbox/readerNav";
import { PageError } from "@/components/PageParts";
import { SINGLE_PANE_QUERY, useMediaQuery } from "@/hooks/useMediaQuery";
import { useOpenThread } from "@/state/openThreadStore";

import { threadContextQuery, threadGistQuery } from "./context/api";
import { useDelayedPending } from "@/hooks/useDelayedPending";

import { ReaderSkeleton } from "./ReaderSkeleton";
import type { LinkHighlight } from "./linkHighlight";
import { ThreadReader } from "./ThreadReader";

export const CONTEXT_GRACE_MS = 60;

interface ThreadPaneProps {
  threadId: string;
  focusMessageId?: string;
  linkHighlight?: LinkHighlight;
}

export function ThreadPane(props: ThreadPaneProps) {
  return <ThreadPaneContent key={`${props.threadId}:${props.focusMessageId ?? ""}`} {...props} />;
}

function ThreadPaneContent({ threadId, focusMessageId, linkHighlight }: ThreadPaneProps) {
  const nav = useReaderNav();
  const query = useQuery(threadPageQuery(threadId, focusMessageId));
  const context = useQuery(threadContextQuery(threadId));
  useThreadModes(threadId);
  const llm = useLlmStatus();
  const policy = llmPolicyKey(llm.data?.status);
  const queryClient = useQueryClient();
  useEffect(() => {
    if (llm.enabled) void queryClient.prefetchQuery(threadGistQuery(threadId, policy));
  }, [llm.enabled, policy, queryClient, threadId]);
  const phase = useDelayedPending(!query.isError && query.isLoading);
  const [startedWithBody] = useState(() => Boolean(query.data));
  const [graceExpired, setGraceExpired] = useState(false);
  const waitingForContext =
    !startedWithBody && !query.isError && Boolean(query.data) && context.isLoading && !graceExpired;
  useEffect(() => {
    if (!waitingForContext) return undefined;
    const timer = setTimeout(() => setGraceExpired(true), CONTEXT_GRACE_MS);
    return () => clearTimeout(timer);
  }, [waitingForContext]);
  const singlePane = useMediaQuery(SINGLE_PANE_QUERY);
  const setOpenThread = useOpenThread((s) => s.setThreadId);
  useEffect(() => {
    setOpenThread(threadId);
    return () => setOpenThread(null);
  }, [setOpenThread, threadId]);

  if (query.isError) {
    return (
      <div className="flex min-w-0 flex-1 flex-col">
        <PageError
          framed
          as={singlePane ? "h1" : "h2"}
          title="Couldn't open this conversation"
          subject="this conversation"
          error={query.error}
          onRetry={() => void query.refetch()}
          onBack={nav ? () => nav.close() : undefined}
          backLabel="Close"
        />
      </div>
    );
  }
  if (phase !== "ready") return <ReaderSkeleton quiet={phase === "quiet"} />;
  if (waitingForContext) return <ReaderSkeleton quiet />;
  if (!query.data) return null;
  return (
    <ThreadReader
      key={`${query.data.thread.id}:${focusMessageId ?? ""}`}
      data={query.data}
      focusMessageId={focusMessageId}
      linkHighlight={linkHighlight}
    />
  );
}
