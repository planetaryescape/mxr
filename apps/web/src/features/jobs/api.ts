import { mxr } from "@/api/client";
import type { components } from "@/api/generated";

export type JobData = components["schemas"]["JobData"];

export async function fetchJobs(): Promise<JobData[]> {
  return (await mxr().get("/api/v1/mail/jobs")).jobs;
}
