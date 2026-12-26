import { createContext, useContext } from "react";

import type { MailVerbHooks } from "@/features/mail-actions/mailVerbs";
import type { ExpectRemoval } from "@/hooks/useAdvanceOnRemoval";

export interface ReaderNav {
  threadIds: () => string[];
  open: (threadId: string, options?: { focusReader?: boolean; messageId?: string }) => void;
  close: () => void;
  expectRemoval?: ExpectRemoval;
  isListed?: (threadId: string) => boolean;
  isHeld?: (threadId: string) => boolean;
  hasMore?: boolean;
  loadingMore?: boolean;
  loadMore?: () => void;
  queueLabel?: string;
  intercept?: MailVerbHooks["intercept"];
}

export const ReaderNavContext = createContext<ReaderNav | null>(null);

export function useReaderNav(): ReaderNav | null {
  return useContext(ReaderNavContext);
}
