import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { plural } from "@/lib/format";

import type { MailAction } from "../pendingMailOps";
import type { MailTarget } from "../target";

const VERB: Partial<Record<MailAction, string>> = {
  archive: "Archive",
  "read-and-archive": "Read and archive",
  trash: "Move to Trash",
  spam: "Mark as spam",
  move: "Move",
  snooze: "Snooze",
  read: "Mark as read",
  unread: "Mark as unread",
  star: "Star",
  unstar: "Remove star",
};

export function ConfirmDialog({
  target,
  action,
  onConfirm,
  onClose,
}: {
  target: MailTarget;
  action: MailAction;
  onConfirm: () => void;
  onClose: () => void;
}) {
  const verb = VERB[action] ?? "Apply to";
  const destructive = action === "trash" || action === "spam";
  const preview = target.rows.slice(0, 6);
  return (
    <AlertDialog open onOpenChange={(open) => !open && onClose()}>
      <AlertDialogContent yesNo>
        <AlertDialogHeader>
          <AlertDialogTitle>
            {confirmTitle(action, verb, plural(target.conversations, "conversation"))}
          </AlertDialogTitle>
          <AlertDialogDescription>
            {target.conversations === 1 ? "It has" : "They have"}{" "}
            {plural(target.messageIds.length, "message")}. You can undo for about a minute
            afterwards.
          </AlertDialogDescription>
        </AlertDialogHeader>
        <ul className="max-h-48 overflow-auto rounded-md border border-border text-sm">
          {preview.map((row) => (
            <li
              key={row.id}
              className="flex gap-2 border-b border-border/60 px-3 py-1.5 last:border-0"
            >
              <span className="w-32 shrink-0 truncate text-muted-foreground">{row.sender}</span>
              <span className="min-w-0 truncate">{row.subject || "(no subject)"}</span>
            </li>
          ))}
          {target.rows.length > preview.length ? (
            <li className="px-3 py-1.5 text-muted-foreground">
              and {plural(target.rows.length - preview.length, "more conversation")}
            </li>
          ) : null}
        </ul>
        <AlertDialogFooter>
          <AlertDialogCancel autoFocus={destructive}>Cancel</AlertDialogCancel>
          <AlertDialogAction
            autoFocus={!destructive}
            variant={destructive ? "destructive" : "default"}
            onClick={() => {
              onClose();
              onConfirm();
            }}
          >
            {verb}
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}

function confirmTitle(action: MailAction, verb: string, mail: string): string {
  if (action === "read") return `Mark ${mail} as read?`;
  if (action === "unread") return `Mark ${mail} as unread?`;
  if (action === "spam") return `Mark ${mail} as spam?`;
  if (action === "trash") return `Move ${mail} to Trash?`;
  if (action === "unstar") return `Remove the star from ${mail}?`;
  return `${verb} ${mail}?`;
}
