import { useLeavingAs } from "@/state/waitingSendsStore";

const WORDS = { sending: "Sending:", handed: "Sending:", sent: "Sent:" } as const;

export function DraftWord({ draftId }: { draftId: string }) {
  const leaving = useLeavingAs(draftId);
  return <span className="font-medium text-signal">{leaving ? WORDS[leaving] : "Draft:"}</span>;
}
