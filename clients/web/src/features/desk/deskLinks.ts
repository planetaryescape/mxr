import type { DeskElsewhere } from "./api";

type ElsewhereCount = Exclude<keyof DeskElsewhere, "screener_account">;

interface LinkBase {
  key: ElsewhereCount;
  label: string;
  count: number;
  suffix?: string;
}

export type ElsewhereLink = LinkBase &
  (
    | { to: "/newsletters" | "/deliveries" | "/invites" }
    | { to: "/screener"; search: { account?: string } }
  );

export function elsewhereLinks(counts: DeskElsewhere): ElsewhereLink[] {
  const links: ElsewhereLink[] = [
    {
      key: "reading",
      label: "Newsletters",
      count: counts.reading,
      suffix: "this week",
      to: "/newsletters",
    },
    { key: "deliveries", label: "Deliveries", count: counts.deliveries, to: "/deliveries" },
    { key: "invites", label: "Invites", count: counts.invites, to: "/invites" },
    {
      key: "screener",
      label: "Screener",
      count: counts.screener,
      to: "/screener",
      search: { account: counts.screener_account ?? undefined },
    },
  ];
  return links.filter((link) => link.count > 0);
}
