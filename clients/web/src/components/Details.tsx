import type { ReactNode } from "react";

import { cn } from "@/lib/utils";

export function Details({
  children,
  className,
  onOpenChange,
}: {
  children: ReactNode;
  className?: string;
  onOpenChange?: (open: boolean) => void;
}) {
  return (
    <details
      className={cn("max-w-full", className)}
      onToggle={(event) => onOpenChange?.(event.currentTarget.open)}
    >
      <summary className="type-meta w-fit cursor-pointer text-text-2 underline underline-offset-4 hover:text-text-1">
        Details
      </summary>
      <div className="mt-3">{children}</div>
    </details>
  );
}
