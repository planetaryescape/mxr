import { useMutation, useQuery } from "@tanstack/react-query";
import { useNavigate, useSearch } from "@tanstack/react-router";
import { Bug } from "lucide-react";
import { toast } from "sonner";

import {
  backfillSemantic,
  fetchAdminStatus,
  fetchBugReport,
  fetchDiagnostics,
  fetchSemanticStatus,
  installSemanticProfile,
  reindexSemantic,
  semanticSnapshot,
  setSemanticEnabled,
  useSemanticProfile,
} from "./api";
import { EventsPanel } from "./EventsPanel";
import { describeHealth, type Health } from "./health";
import { LogsPanel } from "./LogsPanel";
import { OverviewPanel } from "./OverviewPanel";
import { SemanticDetails, SemanticPanel } from "./SemanticPanel";
import { Page, PageTabs } from "@/components/Page";
import { StatusDot } from "@/components/StatusDot";
import { cn } from "@/lib/utils";
import { ActivityBrowser } from "@/features/activity/ActivityRoute";

export { DiagnosticValue } from "./DiagnosticValue";

export type DiagnosticsPanel = "overview" | "logs" | "events" | "activity";

export function DiagnosticsRoute() {
  const search = useSearch({ from: "/diagnostics" });
  const navigate = useNavigate();
  const status = useQuery({
    queryKey: ["diagnostics", "status"],
    queryFn: fetchAdminStatus,
    refetchInterval: 10_000,
  });
  const doctor = useQuery({ queryKey: ["diagnostics", "doctor"], queryFn: fetchDiagnostics });
  const semantic = useQuery({
    queryKey: ["diagnostics", "semantic"],
    queryFn: fetchSemanticStatus,
    refetchInterval: 15_000,
  });
  const semanticStatus = semanticSnapshot(semantic.data);
  const bug = useMutation({
    mutationFn: async () => {
      const result = await fetchBugReport();
      await navigator.clipboard.writeText(result.content);
    },
    onSuccess: () => toast.success("Bug report copied", { description: "Paste it into an issue." }),
    onError: (error) => toast.error("Couldn't copy the bug report", { description: error.message }),
  });
  const semanticBackfill = useMutation({
    mutationFn: backfillSemantic,
    onSuccess: () => {
      toast.success("Preparing the missing emails");
      refreshSemanticHealth();
    },
    onError: (error) => toast.error("Couldn't prepare your emails", { description: error.message }),
  });
  const semanticEnable = useMutation({
    mutationFn: setSemanticEnabled,
    onSuccess: (_, enabled) => {
      toast.success(enabled ? "Search by meaning is on" : "Search by meaning is off");
      refreshSemanticHealth();
    },
    onError: (error) =>
      toast.error("Couldn't change search by meaning", { description: error.message }),
  });
  const semanticReindex = useMutation({
    mutationFn: reindexSemantic,
    onSuccess: () => {
      toast.success("Preparing all your emails again");
      refreshSemanticHealth();
    },
    onError: (error) => toast.error("Couldn't prepare your emails", { description: error.message }),
  });
  const semanticInstall = useMutation({
    mutationFn: installSemanticProfile,
    onSuccess: (_, profile) => {
      toast.success(`Installing ${profile}`);
      refreshSemanticHealth();
    },
    onError: (error, profile) =>
      toast.error(`Couldn't install ${profile}`, { description: error.message }),
  });
  const semanticUse = useMutation({
    mutationFn: useSemanticProfile,
    onSuccess: (_, profile) => {
      toast.success(`Using ${profile}`);
      refreshSemanticHealth();
    },
    onError: (error, profile) =>
      toast.error(`Couldn't switch to ${profile}`, { description: error.message }),
  });

  function refreshSemanticHealth() {
    void semantic.refetch();
    void doctor.refetch();
    void status.refetch();
  }

  const panel = search.panel ?? "overview";
  const health = describeHealth(status.data, status.isError);
  const semanticBusy = [
    semanticEnable,
    semanticBackfill,
    semanticReindex,
    semanticInstall,
    semanticUse,
  ].some((change) => change.isPending);
  return (
    <Page
      title="Diagnostics"
      description={<HealthLine health={health} />}
      overflow={[
        {
          label: "Copy bug report",
          icon: Bug,
          onSelect: () => bug.mutate(),
          disabled: bug.isPending,
        },
      ]}
      tabs={
        <PageTabs
          label="Diagnostics panels"
          value={panel}
          onChange={(next) =>
            void navigate({
              to: "/diagnostics",
              search: next === "overview" ? {} : { panel: next },
              replace: true,
            })
          }
          tabs={PANELS}
        />
      }
    >
      {panel === "overview" ? (
        <OverviewPanel
          status={status}
          doctor={doctor}
          meaning={
            <SemanticPanel
              status={semanticStatus}
              loading={semantic.isLoading}
              pending={semanticEnable.isPending}
              onSetEnabled={(enabled) => semanticEnable.mutate(enabled)}
            />
          }
          meaningDetails={
            <SemanticDetails
              status={semanticStatus}
              busy={semanticBusy}
              onBackfill={() => semanticBackfill.mutate()}
              onReindex={() => semanticReindex.mutate()}
              onInstall={(profile) => semanticInstall.mutate(profile)}
              onUse={(profile) => semanticUse.mutate(profile)}
            />
          }
        />
      ) : panel === "logs" ? (
        <LogsPanel />
      ) : panel === "events" ? (
        <EventsPanel />
      ) : (
        <ActivityBrowser embedded />
      )}
    </Page>
  );
}

const PANELS: { id: DiagnosticsPanel; label: string }[] = [
  { id: "overview", label: "Overview" },
  { id: "logs", label: "Logs" },
  { id: "events", label: "Events" },
  { id: "activity", label: "Activity" },
];

function HealthLine({ health }: { health: Health }) {
  return (
    <span role="status" className="inline-flex items-center gap-2">
      <StatusDot
        className={cn(
          "size-2",
          health.tone === "ok" ? "bg-ok" : health.tone === "warn" ? "bg-cue" : "bg-text-3",
        )}
      />
      {health.sentence}
    </span>
  );
}
