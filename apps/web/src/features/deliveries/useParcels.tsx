import { useQuery } from "@tanstack/react-query";
import { createContext, useContext, useMemo, type ReactNode } from "react";

import { fetchDeliveries, type Delivery } from "./api";

type ParcelsByMessage = ReadonlyMap<string, Delivery>;

const ParcelsContext = createContext<ParcelsByMessage>(new Map());

export function ParcelsProvider({ children }: { children: ReactNode }) {
  const deliveries = useQuery({
    queryKey: ["deliveries", "all", "all"],
    queryFn: () => fetchDeliveries("all"),
  });
  const list = deliveries.data?.deliveries;
  const value = useMemo(() => byMessage(list ?? []), [list]);
  return <ParcelsContext.Provider value={value}>{children}</ParcelsContext.Provider>;
}

export function useMessageParcel(messageId: string): Delivery | undefined {
  return useContext(ParcelsContext).get(messageId);
}

function byMessage(deliveries: readonly Delivery[]): ParcelsByMessage {
  const parcels = new Map<string, Delivery>();
  for (const delivery of deliveries) {
    for (const id of delivery.message_ids ?? []) {
      if (!parcels.has(id)) parcels.set(id, delivery);
    }
  }
  return parcels;
}
