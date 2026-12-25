import { useQuery } from "@tanstack/react-query";
import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
  type ReactNode,
} from "react";

import { fetchDeliveries, type Delivery } from "./api";

type ParcelsByMessage = ReadonlyMap<string, Delivery>;

interface Parcels {
  byMessage: ParcelsByMessage;
  watch: () => () => void;
}

const PARCELS_STALE_MS = 5 * 60_000;

const ParcelsContext = createContext<Parcels>({ byMessage: new Map(), watch: () => () => {} });

export function ParcelsProvider({ children }: { children: ReactNode }) {
  const [openEmails, setOpenEmails] = useState(0);
  const watch = useCallback(() => {
    setOpenEmails((count) => count + 1);
    return () => setOpenEmails((count) => count - 1);
  }, []);
  const deliveries = useQuery({
    queryKey: ["deliveries", "all", "all"],
    queryFn: () => fetchDeliveries("all"),
    enabled: openEmails > 0,
    staleTime: PARCELS_STALE_MS,
  });
  const list = deliveries.data?.deliveries;
  const value = useMemo(() => ({ byMessage: parcelsByMessage(list ?? []), watch }), [list, watch]);
  return <ParcelsContext.Provider value={value}>{children}</ParcelsContext.Provider>;
}

export function useMessageParcel(messageId: string): Delivery | undefined {
  const { byMessage, watch } = useContext(ParcelsContext);
  useEffect(() => watch(), [watch]);
  return byMessage.get(messageId);
}

function parcelsByMessage(deliveries: readonly Delivery[]): ParcelsByMessage {
  const parcels = new Map<string, Delivery>();
  for (const delivery of deliveries) {
    for (const id of delivery.message_ids ?? []) {
      if (!parcels.has(id)) parcels.set(id, delivery);
    }
  }
  return parcels;
}
