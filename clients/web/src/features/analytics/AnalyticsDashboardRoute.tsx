import { useMutation } from "@tanstack/react-query";
import { useNavigate, useParams } from "@tanstack/react-router";
import { RefreshCw } from "lucide-react";
import { useState } from "react";
import { toast } from "sonner";

import { rebuildAnalytics, type AnalyticsRange } from "./api";
import { CadenceDashboard } from "./CadenceDashboard";
import { ContactsDashboard } from "./ContactsDashboard";
import { ResponseTimeDashboard } from "./ResponseTimeDashboard";
import { SearchGroupsDashboard } from "./SearchGroupsDashboard";
import { StaleDashboard } from "./StaleDashboard";
import { StorageDashboard } from "./StorageDashboard";
import { SubscriptionsDashboard } from "./SubscriptionsDashboard";
import { WrappedDashboard } from "./WrappedDashboard";
import { Page, PageTabs } from "@/components/Page";
import { PageEmpty } from "@/components/PageParts";
import { Button } from "@/components/ui/button";
import { FilterSelect } from "@/components/FilterSelect";
import { SINGLE_PANE_QUERY, useMediaQuery } from "@/hooks/useMediaQuery";

type DashboardId =
  | "storage"
  | "stale"
  | "contacts"
  | "cadence"
  | "response-time"
  | "subscriptions"
  | "search-groups"
  | "wrapped";

const DASHBOARDS: { id: DashboardId; label: string; description: string; ranged: boolean }[] = [
  {
    id: "storage",
    label: "Storage",
    description: "What takes up space, and who sent it.",
    ranged: true,
  },
  {
    id: "stale",
    label: "Waiting",
    description: "Conversations that nobody has answered.",
    ranged: true,
  },
  {
    id: "contacts",
    label: "People",
    description: "Who you answer, and who has gone quiet.",
    ranged: false,
  },
  {
    id: "cadence",
    label: "Keep in touch",
    description: "People you want to hear from, and who is late.",
    ranged: false,
  },
  {
    id: "response-time",
    label: "Reply times",
    description: "How long you and other people take to answer.",
    ranged: true,
  },
  {
    id: "subscriptions",
    label: "Newsletters",
    description: "What you subscribe to, and how much of it you read.",
    ranged: false,
  },
  {
    id: "search-groups",
    label: "Group a search",
    description: "Search your mail and count the results.",
    ranged: false,
  },
  {
    id: "wrapped",
    label: "Review",
    description: "Your mail over a period, on one page.",
    ranged: true,
  },
];

const RANGES: readonly (readonly [AnalyticsRange, string])[] = [
  ["7d", "Last 7 days"],
  ["30d", "Last 30 days"],
  ["90d", "Last 90 days"],
  ["1y", "Last year"],
];

export function AnalyticsDashboardRoute() {
  const { dashboard } = useParams({ from: "/analytics/$dashboard" });
  const navigate = useNavigate();
  const [range, setRange] = useState<AnalyticsRange>("90d");
  const rebuild = useMutation({
    mutationFn: rebuildAnalytics,
    onSuccess: () => toast.success("Counting your mail again"),
    onError: (error) => toast.error("Couldn't count your mail", { description: error.message }),
  });
  const singlePane = useMediaQuery(SINGLE_PANE_QUERY);
  const open = (id: DashboardId) =>
    void navigate({ to: "/analytics/$dashboard", params: { dashboard: id } });
  const current = DASHBOARDS.find((item) => item.id === dashboard);

  return (
    <Page
      title="Analytics"
      description={current?.description}
      toolbar={
        singlePane || current?.ranged ? (
          <>
            {singlePane ? (
              <FilterSelect
                label="View"
                value={current?.id ?? "storage"}
                options={DASHBOARDS.map(({ id, label }) => [id, label] as const)}
                onChange={open}
              />
            ) : null}
            {current?.ranged ? (
              <FilterSelect label="Period" value={range} options={RANGES} onChange={setRange} />
            ) : null}
          </>
        ) : undefined
      }
      overflow={[
        {
          label: "Count my mail again",
          icon: RefreshCw,
          onSelect: () => rebuild.mutate(),
          disabled: rebuild.isPending,
        },
      ]}
      tabs={
        singlePane ? undefined : (
          <PageTabs
            label="Analytics views"
            value={(current?.id ?? "") as DashboardId}
            tabs={DASHBOARDS.map(({ id, label }) => ({ id, label }))}
            onChange={open}
          />
        )
      }
    >
      <Dashboard
        dashboard={current?.id}
        requested={dashboard}
        range={range}
        onOpenStorage={() => open("storage")}
      />
    </Page>
  );
}

function Dashboard({
  dashboard,
  requested,
  range,
  onOpenStorage,
}: {
  dashboard: DashboardId | undefined;
  requested: string;
  range: AnalyticsRange;
  onOpenStorage: () => void;
}) {
  switch (dashboard) {
    case "storage":
      return <StorageDashboard range={range} />;
    case "stale":
      return <StaleDashboard range={range} />;
    case "contacts":
      return <ContactsDashboard />;
    case "cadence":
      return <CadenceDashboard />;
    case "response-time":
      return <ResponseTimeDashboard range={range} />;
    case "subscriptions":
      return <SubscriptionsDashboard />;
    case "search-groups":
      return <SearchGroupsDashboard />;
    case "wrapped":
      return <WrappedDashboard range={range} />;
    case undefined:
      return (
        <PageEmpty
          title="No such view"
          body={`"${requested}" isn't one of the views here.`}
          action={
            <Button variant="outline" size="sm" onClick={onOpenStorage}>
              Open Storage
            </Button>
          }
        />
      );
  }
}
