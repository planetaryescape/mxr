import { mxr } from "@/api/client";
import type { components } from "@/api/generated";

export type CompanionApp = components["schemas"]["CompanionAppData"];

export function fetchCompanionApps() {
  return mxr().get("/api/v1/platform/apps");
}

export function installCompanionApp(app: CompanionApp["id"]) {
  return mxr().post("/api/v1/platform/apps/install", { body: { app } });
}
