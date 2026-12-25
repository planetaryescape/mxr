import { Button } from "@/components/ui/button";

import type { StartControl } from "./startMxr";

export function StartMxrButton({
  control,
  onStarted,
}: {
  control: StartControl;
  onStarted?: () => void;
}) {
  const label = control.problem?.action ?? "Start mxr";
  return (
    <Button
      variant="outline"
      size="sm"
      disabled={control.starting}
      onClick={() => control.start(onStarted)}
    >
      {control.starting ? "Starting mxr…" : label}
    </Button>
  );
}
