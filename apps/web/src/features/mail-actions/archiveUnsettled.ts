import { plural } from "@/lib/format";
import type { ArchiveOperation } from "./archiveRecovery";

export class ArchiveUnsettledError extends Error {
  readonly title: string;
  constructor(receipt: ArchiveOperation, waited: string) {
    const id = receipt.identity.operation_id;
    const confirmed = receipt.items.filter((item) => item.state === "completed").length;
    super(
      `${
        receipt.accepted
          ? `mxr stopped waiting for Archive operation ${id} after ${waited}. It may still be running. Confirmed archived so far: ${confirmed} of ${receipt.items.length}. Others may be archived too.`
          : `mxr got no answer to Archive operation ${id} within ${waited}. The daemon may have accepted it, so messages may be archived.`
      } Open Archive recovery and choose Query outcome.`,
    );
    this.name = "ArchiveUnsettledError";
    this.title = `Archive not confirmed for ${plural(receipt.items.length, "message")}`;
  }
}
