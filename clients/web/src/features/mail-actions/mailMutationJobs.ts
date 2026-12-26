import { mxr } from "@/api/client";
import type { components } from "@/api/generated";
import type { MutationResponse } from "@/features/mailbox/types";
import type { ReportProgress } from "./bulkProgress";
import type { MailAction, MailActionPayload } from "./pendingMailOps";

export const JOB_THRESHOLD = 50;

type JobMutationCommand = components["schemas"]["MutationCommand"];
type Job = components["schemas"]["JobData"];

export function jobCommand(
  action: MailAction,
  ids: string[],
  payload?: MailActionPayload,
): JobMutationCommand | null {
  const base = { message_ids: ids };
  switch (action) {
    case "archive":
      return { mutation: "Archive", ...base };
    case "read-and-archive":
      return { mutation: "ReadAndArchive", ...base };
    case "trash":
      return { mutation: "Trash", ...base };
    case "spam":
      return { mutation: "Spam", ...base };
    case "star":
    case "unstar":
      return { mutation: "Star", ...base, starred: action === "star" };
    case "read":
    case "unread":
      return { mutation: "SetRead", ...base, read: action === "read" };
    case "labels":
      return {
        mutation: "ModifyLabels",
        ...base,
        add: payload?.add ?? [],
        remove: payload?.remove ?? [],
      };
    case "label-add":
      return payload?.label
        ? { mutation: "ModifyLabels", ...base, add: [payload.label], remove: [] }
        : null;
    case "label-remove":
      return payload?.label
        ? { mutation: "ModifyLabels", ...base, add: [], remove: [payload.label] }
        : null;
    case "move":
      return payload?.label ? { mutation: "Move", ...base, target_label: payload.label } : null;
    default:
      return null;
  }
}

export async function runAsJob(
  command: JobMutationCommand,
  report?: ReportProgress,
  onStarted?: (jobId: string) => void,
): Promise<MutationResponse> {
  const started = await mxr().post("/api/v1/mail/mutation-jobs", {
    body: command,
  });
  onStarted?.(started.job_id);
  return awaitJob(started.job_id, report);
}

const JOB_READS = 10;
const JOB_READ_PAUSE_MS = 1_500;

async function fetchJob(jobId: string, reads = JOB_READS): Promise<Job> {
  try {
    const { job } = await mxr().get("/api/v1/mail/jobs/{job_id}", {
      params: { path: { job_id: jobId } },
    });
    return job;
  } catch (error) {
    if (reads <= 1) throw error;
    await new Promise((resolve) => setTimeout(resolve, JOB_READ_PAUSE_MS));
    return fetchJob(jobId, reads - 1);
  }
}

export async function awaitJob(jobId: string, report?: ReportProgress): Promise<MutationResponse> {
  for (;;) {
    // oxlint-disable-next-line no-await-in-loop
    await new Promise((resolve) => setTimeout(resolve, 600));
    // oxlint-disable-next-line no-await-in-loop
    const job = await fetchJob(jobId);
    const { completed, total } = job.progress;
    if (job.status === "queued" || job.status === "running") {
      if (job.status === "running") report?.(completed, total);
      continue;
    }
    const result = {
      ...(job.result ?? {
        requested: total,
        succeeded: job.progress.succeeded,
        skipped: job.progress.skipped,
        failed: job.progress.failed,
      }),
      undo_ids: job.undo_ids ?? [],
    };
    if (job.status === "failed" && job.error) {
      return {
        ok: false,
        result: {
          ...result,
          accounts: [
            {
              account_id: "",
              account_name: "job",
              succeeded: result.succeeded,
              skipped: result.skipped,
              failed: result.failed,
              error: job.error,
            },
          ],
        },
      };
    }
    return { ok: job.status === "succeeded", result };
  }
}
