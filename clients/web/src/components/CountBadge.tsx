import type { ReactNode } from "react";

import { cn } from "@/lib/utils";

export function CountBadge({ children, className }: { children: ReactNode; className?: string }) {
  return (
    <span
      className={cn(
        "rounded-full bg-unread-marker px-1 text-xs tabular-nums leading-4 text-unread-marker-foreground",
        className,
      )}
    >
      {children}
    </span>
  );
}
