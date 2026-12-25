import { useQuery } from "@tanstack/react-query";

import { fetchAdminStatus } from "@/features/diagnostics/api";

export function DemoMark() {
  const { data: status } = useQuery({
    queryKey: ["admin-status-is-demo"],
    queryFn: fetchAdminStatus,
    staleTime: 60_000,
    refetchOnWindowFocus: false,
  });
  if (!(status as { is_demo?: boolean } | undefined)?.is_demo) return null;
  return (
    <span
      className="type-meta shrink-0 rounded-sm bg-subtle px-1.5 py-0.5 text-warning"
      title="Sample mail: nothing here touches a real account"
    >
      Sample mail
    </span>
  );
}
