import { Suspense, type ComponentProps, type ReactNode } from "react";

import { ErrorBoundary } from "@/components/ErrorBoundary";
import { lazyNamed, loader } from "@/lib/lazyNamed";

export const loadMessageBody = loader(() => import("./MessageBody"));
const MessageBody = lazyNamed(loadMessageBody, "MessageBody");

export function HtmlMessage({
  textInstead,
  ...props
}: ComponentProps<typeof MessageBody> & { textInstead: ReactNode }) {
  return (
    <ErrorBoundary fallback={() => textInstead}>
      <Suspense fallback={<div role="status" aria-label="Loading the message" className="h-30" />}>
        <MessageBody {...props} />
      </Suspense>
    </ErrorBoundary>
  );
}
