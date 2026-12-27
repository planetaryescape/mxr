import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderHook, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { expect, it, vi } from "vitest";

const post = vi.hoisted(() => vi.fn<(path: string) => Promise<{ items: unknown[] }>>());
vi.mock("@/api/client", () => ({ mxr: () => ({ post }) }));

import { useArrivalModes } from "./api";

it("keeps the known modes when mxr stops and the list then changes", async () => {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const wrapper = ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={client}>{children}</QueryClientProvider>
  );
  post.mockResolvedValueOnce({ items: [{ message_id: "a", bucket: "messages" }] });
  const { result, rerender } = renderHook(({ ids }) => useArrivalModes(ids), {
    wrapper,
    initialProps: { ids: ["a"] },
  });
  await waitFor(() => expect(result.current?.has("a")).toBe(true));

  post.mockRejectedValueOnce(new Error("mxr isn't running"));
  rerender({ ids: ["a", "b"] });
  await waitFor(() => expect(client.isFetching()).toBe(0));

  const states = client
    .getQueryCache()
    .getAll()
    .map((query) => query.state.status);
  expect(states).toContain("error");
  expect(result.current?.has("a")).toBe(true);
});
