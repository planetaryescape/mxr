import { createFileRoute } from "@tanstack/react-router";

import { redirectRenamed } from "@/lib/renamedPath";

export const Route = createFileRoute("/archive/$")({
  beforeLoad: redirectRenamed("/archive", "/records"),
});
