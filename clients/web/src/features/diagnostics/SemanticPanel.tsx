import { Button } from "@/components/ui/button";
import { PageSection } from "@/components/Page";
import { FactList, PageSkeleton } from "@/components/PageParts";

import { semanticProfiles, type SemanticProfile, type SemanticStatusSnapshot } from "./api";
import { useHeldPending } from "@/hooks/useDelayedPending";
import { plural } from "@/lib/format";

const INDEXING_SPEED = {
  slower: " Slower while the computer runs on its battery.",
  paused: " Paused until the computer is plugged in, because its battery is low.",
};

export function SemanticPanel({
  status,
  loading,
  pending,
  onSetEnabled,
}: {
  status: SemanticStatusSnapshot | null;
  loading: boolean;
  pending: boolean;
  onSetEnabled: (enabled: boolean) => void;
}) {
  const loadingHeld = useHeldPending(loading);
  const waiting = (status?.runtime?.queue_depth ?? 0) + (status?.runtime?.in_flight ?? 0);
  const saving = status?.runtime?.power_saving;
  return (
    <PageSection
      title="Search by meaning"
      description="Finds mail about a subject even when the words differ. It runs on this computer."
      actions={
        <Button
          variant="outline"
          size="sm"
          onClick={() => onSetEnabled(!(status?.enabled ?? false))}
          disabled={!status || pending}
        >
          {status?.enabled ? "Turn off" : "Turn on"}
        </Button>
      }
    >
      {loadingHeld ? (
        <PageSkeleton rows={1} label="Loading search by meaning" />
      ) : (
        <p className="type-body text-text-2">
          {!status
            ? "mxr didn't say if this is on."
            : !status.enabled
              ? "Off. Search looks for the exact words."
              : waiting > 0
                ? `On. ${plural(waiting, "email")} still to prepare.${saving ? INDEXING_SPEED[saving] : ""}`
                : "On. Your mail is ready."}
        </p>
      )}
    </PageSection>
  );
}

export function SemanticDetails({
  status,
  busy,
  onBackfill,
  onReindex,
  onInstall,
  onUse,
}: {
  status: SemanticStatusSnapshot | null;
  busy: boolean;
  onBackfill: () => void;
  onReindex: () => void;
  onInstall: (profile: SemanticProfile) => void;
  onUse: (profile: SemanticProfile) => void;
}) {
  if (!status) return null;
  const profiles = new Map(status.profiles.map((record) => [record.profile, record]));
  return (
    <section>
      <div className="mb-2 flex flex-wrap items-center justify-between gap-2">
        <h3 className="type-body font-medium text-text-1">Search by meaning</h3>
        <div className="flex flex-wrap gap-2">
          <Button variant="outline" size="sm" onClick={onBackfill} disabled={busy}>
            Prepare missing emails
          </Button>
          <Button variant="outline" size="sm" onClick={onReindex} disabled={busy}>
            Prepare all again
          </Button>
        </div>
      </div>
      <FactList
        columns={1}
        facts={[
          ["Waiting", String(status.runtime?.queue_depth ?? 0)],
          ["In progress", String(status.runtime?.in_flight ?? 0)],
        ]}
      />
      {semanticProfiles.map((profile) => {
        const record = profiles.get(profile);
        const active = status.active_profile === profile;
        return (
          <div
            key={profile}
            className="flex flex-wrap items-center justify-between gap-x-4 gap-y-2 border-b border-rule-soft py-2"
          >
            <div className="min-w-0">
              <p className="type-meta text-text-1">{profile}</p>
              <p className="type-meta text-text-2">
                {record
                  ? `${record.status} · ${record.backend} · ${record.dimensions} dimensions · ${record.progress_completed.toLocaleString()} of ${record.progress_total.toLocaleString()} done`
                  : "Not installed"}
              </p>
              {record?.last_error ? (
                <p className="type-meta break-words text-destructive">{record.last_error}</p>
              ) : null}
            </div>
            <div className="flex flex-wrap gap-2">
              <Button
                variant="outline"
                size="sm"
                aria-label={`Install ${profile}`}
                onClick={() => onInstall(profile)}
                disabled={busy}
              >
                Install
              </Button>
              <Button
                variant="outline"
                size="sm"
                aria-label={active ? `${profile} is in use` : `Use ${profile}`}
                onClick={() => onUse(profile)}
                disabled={busy || active || !record}
              >
                {active ? "In use" : "Use"}
              </Button>
            </div>
          </div>
        );
      })}
    </section>
  );
}
