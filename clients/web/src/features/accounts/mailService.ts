import type { RuntimeAccount } from "@/features/compose/api";

type Service = Pick<RuntimeAccount, "provider_kind" | "sync_kind">;

export function mailService(account: Service): string {
  const kind = account.sync_kind ?? account.provider_kind;
  if (kind.includes("gmail")) return "Gmail";
  if (kind.includes("outlook")) return "Outlook";
  if (kind.includes("imap")) return "Another mail service";
  if (kind === "fake") return "Demo mailbox";
  return "Mailbox";
}
