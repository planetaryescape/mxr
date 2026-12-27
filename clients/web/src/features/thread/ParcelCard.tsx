import { Copy, ExternalLink } from "lucide-react";
import { toast } from "sonner";

import { Button } from "@/components/ui/button";
import { carrierName, deliveryDay, statusLabel, statusTone } from "@/features/deliveries/describe";
import { useMessageParcel } from "@/features/deliveries/useParcels";
import { safeWebUrl } from "@/lib/safeUrl";
import { cn } from "@/lib/utils";

function copyNumber(number: string): void {
  void navigator.clipboard
    .writeText(number)
    .then(() => toast.success("Tracking number copied", { description: number }))
    .catch(() => toast.error("Couldn't copy to the clipboard"));
}

export function ParcelCard({ messageId }: { messageId: string }) {
  const parcel = useMessageParcel(messageId);
  if (!parcel) return null;
  const { tracking_number: tracking, tracking_url: rawLink, order_number: order } = parcel;
  const link = safeWebUrl(rawLink);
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
                Tracking <span className="select-all break-all tabular-nums">{tracking}</span>
              </span>
            ) : null}
            {order ? (
              <span>
                Order <span className="select-all break-all tabular-nums">{order}</span>
              </span>
            ) : null}
          </p>
        ) : null}
      </div>
      {tracking || link ? (
        <div className="flex flex-wrap gap-2">
          {tracking ? (
            <Button size="sm" variant="outline" onClick={() => copyNumber(tracking)}>
              <Copy className="mr-1.5 size-3.5" aria-hidden />
              Copy tracking number
            </Button>
          ) : null}
          {link ? (
            <Button size="sm" variant="secondary" asChild>
              <a href={link} target="_blank" rel="noreferrer noopener">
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
