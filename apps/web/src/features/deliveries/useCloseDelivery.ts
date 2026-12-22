import { useMutation, useQueryClient } from "@tanstack/react-query";
import { toast } from "sonner";

import { claimUndo, offerUndo } from "@/features/mail-actions/mailUndo";

import { dismissDelivery, reopenDelivery, resolveDelivery, type Delivery } from "./api";

export type CloseAs = "delivered" | "dismissed";

interface Close {
  delivery: Delivery;
  title: string;
  as: CloseAs;
}

interface DeliveriesPage {
  deliveries: Delivery[];
}

const KEY = ["deliveries"];
const CLOSE_KEY = ["close-delivery"];

function closed(page: DeliveriesPage, { delivery, as }: Close, filter: unknown): DeliveriesPage {
  if (as === "delivered" && filter === "all") {
    return {
      deliveries: page.deliveries.map((item) =>
        item.id === delivery.id
          ? { ...item, status: "delivered", delivered_at: new Date().toISOString() }
          : item,
      ),
    };
  }
  return { deliveries: page.deliveries.filter((item) => item.id !== delivery.id) };
}

export function useCloseDelivery() {
  const qc = useQueryClient();
  const refresh = () => void qc.invalidateQueries({ queryKey: KEY });
  return useMutation({
    mutationKey: CLOSE_KEY,
    mutationFn: ({ delivery, as }: Close): Promise<unknown> =>
      as === "delivered" ? resolveDelivery(delivery.id) : dismissDelivery(delivery.id),
    onMutate: async (close) => {
      const claim = claimUndo({ touchesMail: false });
      await qc.cancelQueries({ queryKey: KEY });
      const before = qc.getQueriesData<DeliveriesPage>({ queryKey: KEY });
      for (const [key, page] of before) {
        if (page) qc.setQueryData<DeliveriesPage>(key, closed(page, close, key[1]));
      }
      const putBack = async (expiresAt?: number) => {
        await qc.cancelQueries({ queryKey: KEY });
        if (expiresAt !== undefined && Date.now() >= expiresAt) return;
        for (const [key, page] of before) {
          const at = page?.deliveries.findIndex((item) => item.id === close.delivery.id) ?? -1;
          if (at < 0) continue;
          qc.setQueryData<DeliveriesPage>(key, (now) =>
            now
              ? {
                  deliveries: now.deliveries
                    .filter((item) => item.id !== close.delivery.id)
                    .toSpliced(at, 0, close.delivery),
                }
              : now,
          );
        }
      };
      return { claim, putBack };
    },
    onSuccess: (_result, { delivery, title, as }, { claim, putBack }) => {
      claim.settle(
        offerUndo(
          "close-delivery",
          as === "delivered" ? `Marked delivered: ${title}` : `Dismissed: ${title}`,
          `delivery-${delivery.id}`,
          async (expiresAt) => {
            try {
              await putBack(expiresAt);
              if (Date.now() >= expiresAt) return false;
              await reopenDelivery(delivery.id, expiresAt);
              toast.success(`${title} is back`);
              return true;
            } catch (error) {
              toast.error(`Could not bring ${title} back`, {
                description: error instanceof Error ? error.message : String(error),
              });
              return false;
            } finally {
              refresh();
            }
          },
          claim.run,
        ),
      );
    },
    onError: (error, { title, as }, context) => {
      context?.claim.settle(null);
      void context?.putBack();
      toast.error(
        as === "delivered" ? `Could not mark ${title} delivered` : `Could not dismiss ${title}`,
        { description: error.message },
      );
    },
    onSettled: () => {
      if (qc.isMutating({ mutationKey: CLOSE_KEY }) === 1) refresh();
    },
  });
}
