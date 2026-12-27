import { MessageCircleQuestion } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { useAssistantUi } from "@/features/assistant/assistantStore";
import { withKey } from "@/lib/actions/definition";
import { cn } from "@/lib/utils";
import { useKeymapVersion } from "@/state/keymapStore";

export function AssistantToggle({ className }: { className?: string }) {
  useKeymapVersion();
  const open = useAssistantUi((s) => s.open);
  const toggle = useAssistantUi((s) => s.toggle);
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <Button
          type="button"
          size="icon-sm"
          variant="ghost"
          className={cn("shrink-0 text-text-2", open && "bg-subtle text-text-1", className)}
          onClick={() => toggle("pointer")}
          aria-pressed={open}
          aria-label="Assistant"
        >
          <MessageCircleQuestion className="size-4" />
        </Button>
      </TooltipTrigger>
      <TooltipContent>{withKey("Ask about your mail", "assistant.toggle")}</TooltipContent>
    </Tooltip>
  );
}
