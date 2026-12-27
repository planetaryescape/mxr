import { useEffect, useState } from "react";

import { loader } from "@/lib/lazyNamed";

export const loadLinkFinder = loader(() => import("linkifyjs"));

type FindLinks = typeof import("linkifyjs").find;

export function useLinkFinder(): FindLinks | null {
  const [find, setFind] = useState<FindLinks | null>(() => loadLinkFinder.loaded?.find ?? null);
  useEffect(() => {
    if (find) return;
    let shown = true;
    loadLinkFinder().then(
      (links) => shown && setFind(() => links.find),
      () => undefined,
    );
    return () => {
      shown = false;
    };
  }, [find]);
  return find;
}
