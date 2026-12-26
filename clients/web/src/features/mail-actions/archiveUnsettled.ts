import { plural } from "@/lib/format";
import type { ArchiveOperation } from "./archiveRecovery";

export class ArchiveUnsettledError extends Error {
  readonly operationId: string;
  readonly title: string;
  constructor(receipt: ArchiveOperation, reason: string) {
    const id = receipt.identity.operation_id;
    const confirmed = receipt.items.filter((item) => item.state === "completed").length;
    super(
      `mxr stopped waiting ${reason}. ${
        receipt.accepted
          ? `The archive may still be running: ${confirmed.toLocaleString()} of ${receipt.items.length.toLocaleString()} archived so far.`
          : `The ${receipt.items.length === 1 ? "message" : "messages"} may be archived already.`
      } Open Archive recovery to check it.`,
    );
    this.name = "ArchiveUnsettledError";
    this.operationId = id;
    this.title = `Archive not confirmed for ${plural(receipt.items.length, "message")}`;
  }
}
