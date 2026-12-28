import {
  Activity,
  Archive,
  BarChart3,
  CalendarDays,
  Clock,
  FileText,
  Hourglass,
  Inbox,
  LampDesk,
  ListTodo,
  Mail,
  MailX,
  Package,
  Reply,
  Search,
  Send,
  Settings as SettingsIcon,
  Shield,
  ShieldAlert,
  Star,
  Stethoscope,
  Tag,
  Timer,
  Trash2,
  Undo2,
  Users,
  Workflow,
} from "lucide-react";
import { toast } from "sonner";

import { MODE_GLYPHS } from "@/components/ModeMark";
import { archiveResumeHref } from "@/features/archive/archiveNavigation";
import { newMessageIntent, useComposeUi } from "@/features/compose/composeUiStore";
import { activeUndoingToast, hasRunningUndo } from "@/features/mail-actions/undosRunning";
import { holdTypeAhead } from "@/lib/keys/typeAhead";
import { readSelectedText, searchForSelection } from "@/lib/selectedText";
import { useModals } from "@/state/modalStore";
import { runLatestUndo, useUndo } from "@/state/undoStore";

import { getRuntimeNavigate } from "./runtime";
import type { ActionBehavior } from "./types";

const PALETTE_WAIT_MS = 10_000;

function go(to: string): () => void {
  return () => getRuntimeNavigate().navigate(to);
}

function undoLast(): void {
  useModals.getState().setCommandPaletteOpen(false);
  const undone = runLatestUndo();
  if (undone === "sent") {
    toast.info("The last email is already sent", {
      description: useUndo.getState().lastUndo
        ? "Press u again to undo the change before it."
        : undefined,
    });
  } else if (!undone) {
    if (hasRunningUndo()) {
      toast.loading("Undoing…", { id: activeUndoingToast() });
      return;
    }
    toast.info("Nothing to undo", { description: "mxr can undo the changes of the last minute." });
  }
}

export const navigationActions: ActionBehavior[] = [
  {
    id: "shell.command-palette",
    run: () => {
      holdTypeAhead(PALETTE_WAIT_MS);
      useModals.getState().setCommandPaletteOpen(true);
    },
  },
  {
    id: "shell.search-palette",
    icon: Search,
    run: () => {
      holdTypeAhead(PALETTE_WAIT_MS);
      useModals.getState().openSearchPalette(searchForSelection(readSelectedText()?.text ?? ""));
    },
  },
  {
    id: "shell.help",
    run: () => {
      const modals = useModals.getState();
      modals.setHelpOpen(!modals.helpOpen);
    },
  },
  {
    id: "shell.compose",
    icon: Mail,
    run: () => useComposeUi.getState().openCompose(newMessageIntent(), "overlay"),
  },
  { id: "mail.undo", icon: Undo2, run: undoLast },
  { id: "mail.undo-chord", icon: Undo2, run: undoLast },
  { id: "nav.now", icon: MODE_GLYPHS.now, run: go("/now") },
  { id: "nav.messages", icon: MODE_GLYPHS.messages, run: go("/messages") },
  { id: "nav.updates", icon: MODE_GLYPHS.updates, run: go("/notices") },
  {
    id: "nav.archive-mode",
    icon: MODE_GLYPHS.archive,
    run: () => getRuntimeNavigate().navigate(archiveResumeHref()),
  },
  { id: "nav.desk", icon: LampDesk, run: go("/desk") },
  { id: "nav.waiting", icon: Timer, run: go("/messages?turn=theirs") },
  { id: "nav.inbox", icon: Inbox, run: go("/m/inbox") },
  { id: "nav.starred", icon: Star, run: go("/m/starred") },
  { id: "nav.sent", icon: Send, run: go("/m/sent") },
  { id: "nav.drafts", icon: FileText, run: go("/drafts") },
  { id: "nav.archive", icon: Archive, run: go("/m/archive") },
  {
    id: "nav.labels",
    icon: Tag,
    run: () => {
      holdTypeAhead(PALETTE_WAIT_MS);
      useModals.getState().openCommandPaletteAt("lens");
    },
  },
  { id: "nav.analytics", icon: BarChart3, run: go("/analytics") },
  { id: "nav.activity", icon: Activity, run: go("/activity") },
  { id: "nav.logs", icon: Stethoscope, run: go("/diagnostics?panel=logs") },
  { id: "nav.settings", icon: SettingsIcon, run: go("/settings/theme") },
  { id: "nav.snoozed", icon: Clock, run: go("/m/snoozed") },
  { id: "nav.trash", icon: Trash2, run: go("/m/trash") },
  { id: "nav.spam", icon: ShieldAlert, run: go("/m/spam") },
  { id: "nav.reply-queue", icon: Reply, run: go("/reply-queue") },
  { id: "nav.owed", icon: Hourglass, run: go("/owed") },
  { id: "nav.invites", icon: CalendarDays, run: go("/invites") },
  { id: "nav.reading", icon: MODE_GLYPHS.reading, run: go("/newsletters") },
  { id: "nav.subscriptions", icon: MailX, run: go("/subscriptions") },
  { id: "nav.screener", icon: Shield, run: go("/screener") },
  { id: "nav.jobs", icon: ListTodo, run: go("/jobs") },
  { id: "nav.search-page", icon: Search, run: go("/search") },
  { id: "nav.rules", icon: Workflow, run: go("/rules") },
  { id: "nav.accounts", icon: Users, run: go("/accounts") },
  { id: "nav.diagnostics", icon: Stethoscope, run: go("/diagnostics") },
  { id: "nav.deliveries", icon: Package, run: go("/deliveries") },
];
