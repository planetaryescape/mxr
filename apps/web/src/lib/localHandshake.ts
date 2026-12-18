import { fetchLocalToken } from "@planetaryescape/mxr-client";
import { getBridgeBaseUrl, setToken } from "@/lib/tokenStorage";

let inflight: Promise<string | undefined> | undefined;

export async function tryLocalHandshake(): Promise<string | undefined> {
  if (inflight) return inflight;
  inflight = (async () => {
    try {
      const token = await fetchLocalToken(getBridgeBaseUrl(), {
        credentials: "same-origin",
      });
      if (token) {
        setToken(token);
        return token;
      }
      return undefined;
    } finally {
      setTimeout(() => {
        inflight = undefined;
      }, 0);
    }
  })();
  return inflight;
}
