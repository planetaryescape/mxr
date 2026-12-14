import { createFileRoute } from "@tanstack/react-router";

import { redirectRenamed } from "@/lib/renamedPath";

export const Route = createFileRoute("/paper-trail/$")({
  beforeLoad: redirectRenamed("/paper-trail", "/notices"),
});
