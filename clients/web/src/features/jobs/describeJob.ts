const KINDS: Record<string, (emails: string) => string> = {
  "mutation.archive": (emails) => `Archive ${emails}`,
  "mutation.read_and_archive": (emails) => `Mark ${emails} read and archive`,
  "mutation.trash": (emails) => `Move ${emails} to Trash`,
  "mutation.spam": (emails) => `Mark ${emails} as spam`,
  "mutation.star": (emails) => `Change the star on ${emails}`,
  "mutation.mark_read": (emails) => `Mark ${emails} as read`,
  "mutation.mark_unread": (emails) => `Mark ${emails} as unread`,
  "mutation.set_read": (emails) => `Mark ${emails} read or unread`,
  "mutation.modify_labels": (emails) => `Change the labels on ${emails}`,
  "mutation.move": (emails) => `Move ${emails}`,
  "mutation.route": (emails) => `Sort ${emails}`,
};

export const JOB_STATUS: Record<string, string> = {
  queued: "Waiting",
  running: "Running",
  succeeded: "Done",
  failed: "Failed",
};

export function describeJob(kind: string, emails: string): string {
  return KINDS[kind]?.(emails) ?? `Change ${emails}`;
}
