import { Link } from "@tanstack/react-router";
import { ChevronLeft } from "lucide-react";

export interface ParentPage {
  to: string;
  label: string;
}

const PARENT =
  "type-meta -ml-1 mb-1 inline-flex min-h-6 items-center gap-0.5 rounded-sm pr-1.5 text-text-2 hover:text-text-1 pointer-coarse:min-h-11";

export function ParentLink({ to, label }: ParentPage) {
  return (
    <Link to={to} className={PARENT}>
      <ChevronLeft aria-hidden className="size-3.5" />
      {label}
    </Link>
  );
}

export function ParentButton({ label, onClick }: { label: string; onClick: () => void }) {
  return (
    <button type="button" onClick={onClick} className={PARENT}>
      <ChevronLeft aria-hidden className="size-3.5" />
      {label}
    </button>
  );
}
