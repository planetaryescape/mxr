import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";

import { SettingRow } from "./settingsParts";
import { Button } from "@/components/ui/button";
import { fetchAdminStatus } from "@/features/diagnostics/api";

export function AboutSection() {
  const status = useQuery({
    queryKey: ["admin-status"],
    queryFn: fetchAdminStatus,
    staleTime: 60_000,
  });
  const version = status.isPending
    ? "Checking…"
    : typeof status.data?.daemon_version === "string" && status.data.daemon_version.trim()
      ? status.data.daemon_version
      : "Unavailable";
  return (
    <>
      <SettingRow label="Version">
        <span className="type-body tabular-nums text-text-2">{version}</span>
      </SettingRow>
      <SettingRow label="Your mail" description="Kept on the computer that runs mxr." />
      <SettingRow label="Something not working?" description="See if mxr is healthy.">
        <Button size="sm" variant="outline" asChild>
          <Link to="/diagnostics">Open Diagnostics</Link>
        </Button>
      </SettingRow>
    </>
  );
}
