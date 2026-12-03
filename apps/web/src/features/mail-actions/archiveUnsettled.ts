import { plural } from "@/lib/format";
import type { ArchiveOperation } from "./archiveRecovery";

export class ArchiveUnsettledError extends Error {
  readonly operationId: string;
  readonly title: string;
  constructor(receipt: ArchiveOperation, reason: string) {
    const id = receipt.identity.operation_id;
    const confirmed = receipt.items.filter((item) => item.state === "completed").length;
    super(
      `mxr stopped waiting for Archive operation ${id} ${reason}. ${
        receipt.accepted
          ? `It may still be running. Confirmed archived so far: ${confirmed} of ${receipt.items.length}. Others may be archived too.`
          : "The daemon may have accepted it, so messages may be archived."
      } Open Archive recovery and choose Query outcome.`,
    );
    this.name = "ArchiveUnsettledError";
    this.operationId = id;
    this.title = `Archive not confirmed for ${plural(receipt.items.length, "message")}`;
  }
}
