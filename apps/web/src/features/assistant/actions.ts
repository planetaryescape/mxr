import { CircleDot, SquarePen } from "lucide-react";

import { useAssistantUi } from "./assistantStore";
import { definedKeys, definedShortcut } from "@/lib/actions/definition";
import { dropTypeAhead, holdTypeAhead } from "@/lib/keys/typeAhead";
import type { ActionBehavior } from "@/lib/actions/types";
import { useModals } from "@/state/modalStore";

const COMPOSER_WAIT_MS = 10_000;

export const assistantShortcut = (): string =>
  definedKeys("assistant.toggle").find((key) => key.startsWith("Mod+")) ??
  definedShortcut("assistant.toggle");

export const assistantActions: ActionBehavior[] = [
  {
    id: "assistant.toggle",
    icon: CircleDot,
    run: () => {
      useModals.getState().setCommandPaletteOpen(false);
      if (useAssistantUi.getState().open) dropTypeAhead();
      else holdTypeAhead(COMPOSER_WAIT_MS);
      useAssistantUi.getState().toggle("key");
    },
  },
  {
    id: "assistant.new",
    icon: SquarePen,
    run: () => {
      useModals.getState().setCommandPaletteOpen(false);
      const ui = useAssistantUi.getState();
      holdTypeAhead(COMPOSER_WAIT_MS);
      ui.newConversation();
      ui.setOpen(true, "key");
    },
  },
];
