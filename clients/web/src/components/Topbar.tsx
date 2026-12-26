import { CircleHelp, PenSquare, Search } from "lucide-react";

import { AssistantToggle } from "@/components/AssistantToggle";
import { DemoMark } from "@/components/DemoMark";
import { Tip } from "@/components/Tip";
import { Button } from "@/components/ui/button";
import { newMessageIntent, useComposeUi } from "@/features/compose/composeUiStore";
import { FreshnessIndicator } from "@/features/freshness/FreshnessIndicator";
import { ArchiveRecoveryPanel } from "@/features/mail-actions/ArchiveRecoveryPanel";
import { useModals } from "@/state/modalStore";

export function Topbar() {
  const setSearchOpen = useModals((state) => state.setSearchPaletteOpen);
  const setHelpOpen = useModals((state) => state.setHelpOpen);
  const writing = useComposeUi((state) => state.intent !== null);

  return (
    <div className="flex w-full min-w-0 items-center gap-2">
      <Button
        type="button"
        variant="secondary"
        className="h-11 min-w-0 flex-1 justify-start gap-2 px-3 text-left font-normal text-text-2"
        onClick={() => setSearchOpen(true)}
        aria-label="Search mail"
      >
        <Search className="size-4" />
        <span className="min-w-0 flex-1 truncate">Search mail</span>
      </Button>
      <DemoMark />
      <FreshnessIndicator compact />
      <ArchiveRecoveryPanel />
      <Tip label="Help">
        <Button
          type="button"
          size="icon-lg"
          variant="ghost"
          className="size-11 pointer-coarse:hidden"
          onClick={() => setHelpOpen(true)}
          aria-label="Keyboard help"
        >
          <CircleHelp className="size-5" />
        </Button>
      </Tip>
      <AssistantToggle className="size-11 [&_svg]:size-5" />
      <Button
        size="icon-lg"
        variant={writing ? "secondary" : "default"}
        className="size-11 shrink-0"
        onClick={() => useComposeUi.getState().openCompose(newMessageIntent(), "overlay")}
        aria-label="Compose new email"
      >
        <PenSquare className="size-5" />
      </Button>
    </div>
  );
}
