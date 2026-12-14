import { createFileRoute } from "@tanstack/react-router";

import { ReadingReader } from "@/features/reading/ReadingReader";
import { optionalEnum } from "@/lib/searchParams";

export interface ReadingItemParams {
  as?: "issue" | "article";
  at?: "highlights";
}

export const Route = createFileRoute("/newsletters/item/$itemKey")({
  validateSearch: (search: Record<string, unknown>): ReadingItemParams => ({
    as: optionalEnum(search.as, ["issue", "article"] as const),
    at: optionalEnum(search.at, ["highlights"] as const),
  }),
  component: OpenItem,
});

function OpenItem() {
  const { itemKey } = Route.useParams();
  return <ReadingReader itemKey={itemKey} />;
}
