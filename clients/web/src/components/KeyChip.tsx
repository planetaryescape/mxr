import { cn } from "@/lib/utils";

export function KeyChip({
  children,
  className,
  decorative = false,
}: {
  children: React.ReactNode;
  className?: string;
  decorative?: boolean;
}) {
  return (
    <kbd
      aria-hidden={decorative ? "true" : undefined}
      className={cn(
        "inline-flex pointer-coarse:hidden h-[18px] min-w-[18px] items-center justify-center rounded-sm bg-subtle px-1 text-2xs font-medium text-text-2",
        className,
      )}
    >
      {children}
    </kbd>
  );
}
