import { Link } from "@tanstack/react-router";
import { ChevronLeft } from "lucide-react";

export interface ParentPage {
  to: string;
  label: string;
}

export function ParentLink({ to, label }: ParentPage) {
  return (
    <Link
      to={to}
      className="type-meta -ml-1 mb-1 inline-flex min-h-6 items-center gap-0.5 rounded-sm pr-1.5 text-text-2 hover:text-text-1"
    >
      <ChevronLeft aria-hidden className="size-3.5" />
      {label}
    </Link>
  );
}
