import { Suspense, type ComponentProps } from "react";

import { lazyNamed, loader } from "@/lib/lazyNamed";

export const loadMessageBody = loader(() => import("./MessageBody"));
const MessageBody = lazyNamed(loadMessageBody, "MessageBody");

export function HtmlMessage(props: ComponentProps<typeof MessageBody>) {
  return (
    <Suspense fallback={<div role="status" aria-label="Loading the message" className="h-30" />}>
      <MessageBody {...props} />
    </Suspense>
  );
}
