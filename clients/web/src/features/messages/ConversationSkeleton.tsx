import { ArrowLeft } from "lucide-react";

import { ModeFrame } from "@/components/ModeFrame";
import { PageFrame } from "@/components/PageFrame";
import { Skeleton, SkeletonBar } from "@/components/Skeleton";
import { useDelayedPending } from "@/hooks/useDelayedPending";

export function BackToMessages({ onBack }: { onBack: () => void }) {
  return (
    <button
      type="button"
      onClick={onBack}
      aria-label="Back to Messages"
      className="inline-flex min-h-6 items-center gap-1 py-0.5 hover:text-text-1 md:hidden"
    >
      <ArrowLeft className="size-3" /> Messages
    </button>
  );
}

const MESSAGES = ["w-3/5", "w-4/5", "w-2/5"];

export function ConversationSkeleton({
  name,
  onBack,
}: {
  name: string | undefined;
  onBack: () => void;
}) {
  const shown = useDelayedPending(true) === "skeleton";
  return (
    <section
      aria-label={name ?? "Conversation"}
      data-testid="conversation-loading"
      className="flex min-h-0 min-w-0 flex-1 flex-col bg-background"
    >
      <PageFrame
        width="reader"
        detail
        publishTitle={false}
        eyebrow={<BackToMessages onBack={onBack} />}
        title={name ?? "Conversation"}
      />
      <Skeleton shown={shown} label={name ? `Loading ${name}` : "Loading the conversation"}>
        <ModeFrame width="reader" className="px-5 pt-5">
          {MESSAGES.map((width) => (
            <div key={width} className="mb-6 space-y-2.5">
              <SkeletonBar className="w-24" />
              <SkeletonBar className={width} />
              <SkeletonBar className="w-1/2 opacity-70" />
            </div>
          ))}
        </ModeFrame>
      </Skeleton>
    </section>
  );
}
