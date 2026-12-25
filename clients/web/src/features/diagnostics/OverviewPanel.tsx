import type { UseQueryResult } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import type { ReactNode } from "react";

import { DiagnosticValue } from "./DiagnosticValue";
import {
  featureName,
  FEATURES,
  featureState,
  syncRows,
  type FeatureHealth,
  type SyncStatusRow,
} from "./health";
import { Details } from "@/components/Details";
import { PageSection } from "@/components/Page";
import { FactList, PageError, RuledList, RuledRow } from "@/components/PageParts";
import { useAccountIdentities } from "@/features/accounts/useAccountIdentities";
import { useHeldPending } from "@/hooks/useDelayedPending";
import { formatRelative, plural } from "@/lib/format";
import { cn, formatBytes } from "@/lib/utils";

type Record_ = Record<string, unknown>;

const BLANK = "\u00a0";

function str(value: unknown): string | undefined {
  return typeof value === "string" ? value : undefined;
}

function num(value: unknown): number | undefined {
  return typeof value === "number" ? value : undefined;
}

function formatUptime(seconds: number | undefined): string {
  if (seconds === undefined) return "Unknown";
  const hours = Math.floor(seconds / 3600);
  const minutes = Math.floor((seconds % 3600) / 60);
  return hours > 0 ? `${hours} h ${minutes} min` : `${minutes} min`;
}

function syncLine(row: SyncStatusRow): string {
  if (row.sync_in_progress) return "Checking for mail now";
  const last = row.last_success_at
    ? `Last checked ${formatRelative(row.last_success_at)}`
    : "Not checked yet";
  const failures = row.consecutive_failures ?? 0;
  return failures > 0 ? `${last} · failed ${plural(failures, "time")} since` : last;
}

function PendingRows({ label, names }: { label: string; names: readonly string[] }) {
  return (
    <div role="status" aria-busy="true" aria-label={label}>
      <FactList columns={1} facts={names.map((name) => [name, BLANK])} />
    </div>
  );
}

export function OverviewPanel({
  status,
  doctor,
  meaning,
  meaningDetails,
}: {
  status: UseQueryResult<Record_>;
  doctor: UseQueryResult<{ report: Record_ }>;
  meaning: ReactNode;
  meaningDetails: ReactNode;
}) {
  const accounts = useAccountIdentities();
  const known = [...accounts.accountsById.values()].map((account) => account.name);
  const data = status.data;
  const rows = syncRows(data);
  const report = doctor.data?.report;
  const features = (data?.feature_health ?? report?.feature_health) as
    | Record<string, FeatureHealth>
    | undefined;
  const statusHeld = useHeldPending(status.isPending);
  const doctorHeld = useHeldPending(doctor.isPending);
  const findings = Array.isArray(report?.findings) ? (report.findings as unknown[]) : [];
  const needsModel = Object.values(features ?? {}).some((health) =>
    health.reason?.startsWith("LLM disabled"),
  );

  return (
    <div className="max-w-[44rem]">
      {status.isError ? (
        <div className="mb-8">
          <PageError
            title="Couldn't check mxr"
            error={status.error}
            onRetry={() => void status.refetch()}
          />
        </div>
      ) : null}
      {findings.length > 0 ? (
        <PageSection title="Problems found">
          <DiagnosticValue value={findings} />
        </PageSection>
      ) : null}

      <PageSection title="Accounts">
        {statusHeld ? (
          <PendingRows label="Loading accounts" names={known.length > 0 ? known : [BLANK]} />
        ) : rows.length === 0 ? (
          <p className="type-body text-text-2">No account is connected.</p>
        ) : (
          <RuledList label="Mail by account" className="divide-y divide-rule-soft">
            {rows.map((row) => (
              <li
                key={row.account_id}
                className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-0.5 py-2"
              >
                <span className="type-body text-text-1">{row.account_name ?? row.account_id}</span>
                <span
                  className={cn(
                    "type-meta",
                    row.healthy === false ? "text-destructive" : "text-text-2",
                  )}
                >
                  {syncLine(row)}
                </span>
                {row.last_error ? (
                  <span className="type-meta w-full break-words text-text-2">{row.last_error}</span>
                ) : null}
              </li>
            ))}
          </RuledList>
        )}
      </PageSection>

      <PageSection
        title="Features"
        description={
          needsModel ? (
            <>
              Some of these need a model to do everything.{" "}
              <Link
                to="/settings/$section"
                params={{ section: "llm" }}
                className="text-text-1 underline underline-offset-4"
              >
                Choose a model
              </Link>
            </>
          ) : undefined
        }
      >
        {features ? (
          <FactList
            columns={1}
            facts={Object.entries(features).map(([id, health]) => [
              featureName(id),
              <span
                key={id}
                className={
                  health.status === "failed" || health.status === "unhealthy"
                    ? "text-destructive"
                    : undefined
                }
              >
                {featureState(health.status)}
              </span>,
            ])}
          />
        ) : statusHeld || doctorHeld ? (
          <PendingRows label="Loading features" names={FEATURES} />
        ) : (
          <p className="type-body text-text-2">mxr didn't report on its features.</p>
        )}
      </PageSection>

      {meaning}

      <Details className="mt-2">
        <div className="space-y-8">
          <FactList
            columns={1}
            facts={[
              ["Version", str(data?.daemon_version) ?? "Unknown"],
              ["Running for", formatUptime(num(data?.uptime_secs))],
              ["Emails", (num(data?.total_messages) ?? 0).toLocaleString()],
              ["Protocol", String(num(data?.protocol_version) ?? "Unknown")],
              ["Process", String(num(data?.daemon_pid) ?? "Unknown")],
              ["Self-check", str(report?.health_class) ?? "Unknown"],
              ["Database", formatBytes(num(report?.database_size_bytes) ?? 0)],
              ["Search index", report?.index_exists ? "Present" : "Missing"],
            ]}
          />
          {features ? (
            <RuledList label="What each feature reports">
              {Object.entries(features)
                .filter(([, health]) => health.reason)
                .map(([id, health]) => (
                  <RuledRow
                    key={id}
                    className="px-0"
                    title={featureName(id)}
                    meta={<span className="whitespace-normal">{health.reason}</span>}
                  />
                ))}
            </RuledList>
          ) : null}
          {meaningDetails}
          {doctor.isError ? (
            <PageError
              title="Couldn't load the self-check"
              error={doctor.error}
              onRetry={() => void doctor.refetch()}
            />
          ) : report ? (
            <section>
              <h3 className="type-body mb-2 font-medium text-text-1">Full self-check</h3>
              <DiagnosticValue value={report} />
            </section>
          ) : null}
        </div>
      </Details>
    </div>
  );
}
