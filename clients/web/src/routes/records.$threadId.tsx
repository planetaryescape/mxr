import { createFileRoute } from "@tanstack/react-router";

import { ThreadPane } from "@/features/thread/ThreadPane";
import { optionalString } from "@/lib/searchParams";

interface OpenRecordSearch {
  message?: string;
}

export const Route = createFileRoute("/records/$threadId")({
  validateSearch: (search: Record<string, unknown>): OpenRecordSearch => ({
    message: optionalString(search.message),
  }),
  component: OpenThread,
});

function OpenThread() {
  const { threadId } = Route.useParams();
  const { message } = Route.useSearch();
  return <ThreadPane threadId={threadId} focusMessageId={message} />;
}
