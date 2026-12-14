import { useQuery } from "@tanstack/react-query";
import { Copy, ExternalLink } from "lucide-react";
import { toast } from "sonner";

import { Button } from "@/components/ui/button";
import { fetchDeliveries, type Delivery } from "@/features/deliveries/api";
import { carrierName, deliveryDay, statusLabel, statusTone } from "@/features/deliveries/describe";
import { cn } from "@/lib/utils";

function useMessageParcel(messageId: string): Delivery | undefined {
  const deliveries = useQuery({
    queryKey: ["deliveries", "all", "all"],
    queryFn: () => fetchDeliveries("all"),
    staleTime: 30_000,
  });
  return deliveries.data?.deliveries.find((delivery) => delivery.message_ids.includes(messageId));
}

function copyNumber(number: string): void {
  void navigator.clipboard
    .writeText(number)
    .then(() => toast.success("Tracking number copied", { description: number }))
    .catch(() => toast.error("Couldn't copy to the clipboard"));
}

export function ParcelCard({ messageId }: { messageId: string }) {
  const parcel = useMessageParcel(messageId);
  if (!parcel) return null;
  const { tracking_number: tracking, tracking_url: link, order_number: order } = parcel;
  const day = deliveryDay(parcel);
  const carrier = parcel.carrier ? carrierName(parcel.carrier) : null;
  const from = [...new Set([parcel.merchant, carrier].filter(Boolean))];
  return (
    <section
      aria-label="Parcel in this email"
      data-testid="message-parcel"
      className="mb-4 flex flex-wrap items-center justify-between gap-x-6 gap-y-3 rounded-md border border-border bg-card px-4 py-3"
    >
      <div className="min-w-0">
        <p className="type-meta mb-1 text-text-2">{["Your parcel", ...from].join(" · ")}</p>
        <p className="text-sm text-text-1">
          <span className={cn("font-semibold", statusTone(parcel.status))}>
            {statusLabel(parcel.status)}
          </span>
          {day && parcel.status !== "cancelled" ? <span> · {day}</span> : null}
        </p>
        {tracking || order ? (
          <p className="type-meta mt-1 flex flex-wrap gap-x-4 text-text-2">
            {tracking ? (
              <span>
                Tracking <span className="select-all break-all font-mono">{tracking}</span>
              </span>
            ) : null}
            {order ? (
              <span>
                Order <span className="select-all break-all font-mono">{order}</span>
              </span>
            ) : null}
          </p>
        ) : null}
      </div>
      {tracking ? (
        <div className="flex flex-wrap gap-2">
          <Button size="sm" variant="outline" onClick={() => copyNumber(tracking)}>
            <Copy className="mr-1.5 size-3.5" aria-hidden />
            Copy tracking number
          </Button>
          {link ? (
            <Button size="sm" asChild>
              <a href={link} target="_blank" rel="noreferrer">
                <ExternalLink className="mr-1.5 size-3.5" aria-hidden />
                Track
              </a>
            </Button>
          ) : null}
        </div>
      ) : null}
    </section>
  );
}
