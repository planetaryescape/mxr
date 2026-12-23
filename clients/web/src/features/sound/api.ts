import { mxr } from "@/api/client";
import type { components } from "@/api/generated";

export type ChimeSettings = components["schemas"]["NotificationChimesData"];
export type ChimeSoundName = components["schemas"]["NotificationChimeSoundData"];
export type ChimesPatch = components["schemas"]["NotificationChimesPatchData"];

export async function fetchChimeSettings(): Promise<ChimeSettings> {
  return (await mxr().get("/api/v1/platform/notifications/chimes")).config;
}

export async function saveChimeSettings(patch: ChimesPatch): Promise<ChimeSettings> {
  return (await mxr().post("/api/v1/platform/notifications/chimes", { body: patch })).config;
}

export const chimeSettingsQuery = {
  queryKey: ["notification-chimes"] as const,
  queryFn: fetchChimeSettings,
  staleTime: 5 * 60_000,
  retry: false,
};
