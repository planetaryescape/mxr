import { useMutation, useQueryClient } from "@tanstack/react-query";
import { toast } from "sonner";

import { resolveCommitment } from "@/features/mailbox/api";
import { showResolvedToast } from "@/features/promises/resolvedToast";
import { useModals } from "@/state/modalStore";

import { PromiseList } from "./PromiseList";
import { extractCommitments } from "./railPayloads";

export function CommitmentsPanel({ payload }: { payload: unknown }) {
  const promises = extractCommitments(payload);
  const queryClient = useQueryClient();
  const openRail = useModals((state) => state.openRightRail);
  const finish = useMutation({
    mutationFn: resolveCommitment,
    onSuccess: (_result, id) => {
      openRail("commitments", { commitments: promises.filter((item) => item.id !== id) });
      void queryClient.invalidateQueries({ queryKey: ["thread"] });
      showResolvedToast("Promise marked done", id, () => {
        openRail("commitments", { commitments: promises });
        return queryClient.invalidateQueries({ queryKey: ["thread"] });
      });
    },
    onError: (error) => toast.error("Couldn't mark it done", { description: error.message }),
  });

  if (promises.length === 0) return <p className="type-body text-text-2">No open promises.</p>;

  return (
    <PromiseList promises={promises} busy={finish.isPending} onDone={(id) => finish.mutate(id)} />
  );
}
