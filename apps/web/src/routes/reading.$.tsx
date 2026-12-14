import { createFileRoute } from "@tanstack/react-router";

import { redirectRenamed } from "@/lib/renamedPath";

export const Route = createFileRoute("/reading/$")({
  beforeLoad: redirectRenamed("/reading", "/newsletters"),
});
