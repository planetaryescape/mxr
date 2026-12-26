import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Check, ExternalLink } from "lucide-react";
import type { ReactNode } from "react";

import { Button } from "@/components/ui/button";
import { SettingGroup } from "@/features/settings/settingsParts";

import { fetchCompanionApps, installCompanionApp, type CompanionApp } from "./api";

const APPS_KEY = ["companion-apps"] as const;

function useCompanionApps() {
  return useQuery({
    queryKey: APPS_KEY,
    queryFn: fetchCompanionApps,
    refetchOnWindowFocus: "always",
    refetchInterval: ({ state }) =>
      state.data?.apps.some((app) => app.state === "installing") ? 1000 : false,
  });
}

export function SetupApps() {
  const { data } = useCompanionApps();
  if (!data?.apps.length) return null;
  return (
    <section aria-labelledby="setup-apps" className="mt-8 max-w-2xl">
      <h2 id="setup-apps" className="type-heading">
        Add more mxr apps
      </h2>
      <p className="type-meta mt-1 text-text-2">
        You do not need these. You can add them later in Settings, under Apps.{" "}
        <InstallsOn computer={data.computer} />
      </p>
      <div className="mt-3">
        <Apps apps={data.apps} />
      </div>
    </section>
  );
}

export function SettingsApps() {
  const { data, isPending, refetch } = useCompanionApps();
  if (isPending) return <Note>Looking for apps…</Note>;
  if (!data) {
    return (
      <div role="alert" className="space-y-3">
        <Note>
          mxr could not check which apps you have. If you use mxr from another device, open Settings
          on the computer that runs mxr.
        </Note>
        <Button size="sm" variant="outline" onClick={() => void refetch()}>
          Try again
        </Button>
      </div>
    );
  }
  if (!data.apps.length) {
    return (
      <Note>No other mxr app has a version for {data.computer}, the computer that runs mxr.</Note>
    );
  }
  return (
    <SettingGroup
      label="More mxr apps"
      description={<InstallsOn computer={data.computer} />}
    >
      <Apps apps={data.apps} />
    </SettingGroup>
  );
}

function InstallsOn({ computer }: { computer: string }) {
  return (
    <>
      Install puts the app on <strong className="font-medium text-text-1">{computer}</strong>,
      the computer that runs mxr.
    </>
  );
}

function Note({ children }: { children: ReactNode }) {
  return <p className="type-body max-w-[60ch] text-text-2">{children}</p>;
}

function Apps({ apps }: { apps: CompanionApp[] }) {
  return (
    <ul>
      {apps.map((app) => (
        <AppRow key={app.id} app={app} />
      ))}
    </ul>
  );
}

function AppRow({ app }: { app: CompanionApp }) {
  const qc = useQueryClient();
  const install = useMutation({
    mutationFn: () => installCompanionApp(app.id),
    onSuccess: async (data) => {
      await qc.cancelQueries({ queryKey: APPS_KEY });
      qc.setQueryData(APPS_KEY, data);
    },
  });
  const installing = app.state === "installing" || install.isPending;
  const problem =
    installing || app.state === "installed"
      ? null
      : (app.problem ?? (install.isError ? "The install did not start. Try again." : null));

  return (
    <li className="flex flex-wrap items-center justify-between gap-x-6 gap-y-2 border-b border-rule-soft py-3">
      <div className="min-w-0 flex-1 basis-64">
        <div className="type-body font-medium text-text-1">{app.name}</div>
        <p className="type-meta mt-0.5 max-w-[60ch] text-text-2">{app.description}</p>
        <div role="status">
          {problem ? (
            <p className="type-meta mt-1 text-danger">
              {problem}{" "}
              <a
                href={app.guide_url}
                target="_blank"
                rel="noopener noreferrer"
                className="underline"
              >
                Open the {app.name} guide
              </a>
            </p>
          ) : null}
          {installing ? <p className="type-meta mt-1">Installing…</p> : null}
          {app.state === "installed" ? (
            <p className="type-meta mt-1 flex items-center gap-1">
              <Check aria-hidden className="size-3 text-success" />
              Installed
            </p>
          ) : null}
        </div>
      </div>
      {app.state === "installed" ? null : (
        <AppAction
          app={app}
          installing={installing}
          failed={problem !== null}
          onInstall={() => install.mutate()}
        />
      )}
    </li>
  );
}

function AppAction({
  app,
  installing,
  failed,
  onInstall,
}: {
  app: CompanionApp;
  installing: boolean;
  failed: boolean;
  onInstall: () => void;
}) {
  if (app.store_url) {
    return (
      <Button asChild size="sm" variant="outline">
        <a href={app.store_url} target="_blank" rel="noopener noreferrer">
          Open Raycast Store
          <ExternalLink aria-hidden />
        </a>
      </Button>
    );
  }
  const verb = failed ? "Try again" : "Install";
  return (
    <Button
      size="sm"
      variant="outline"
      disabled={installing}
      aria-label={`${verb}: ${app.name}`}
      onClick={onInstall}
    >
      {verb}
    </Button>
  );
}
