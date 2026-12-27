import { createMxrClient, type MxrClient } from "mxr-sdk";

import { assertWorkspaceBinding, type WorkspaceBinding } from "@/lib/workspaceOwner";

const ORIGIN = "http://mxr.test";

type BridgeHandler = (
  path: string,
  options?: { method: string; body?: unknown },
) => Promise<unknown>;

export function mockBridge(handler: unknown): {
  mxr: () => MxrClient<true>;
  readDaemonStatus: () => Promise<unknown>;
  ownerOf: (binding: WorkspaceBinding) => WorkspaceBinding["workspace"];
} {
  const answer = handler as BridgeHandler;
  const client = createMxrClient({
    baseUrl: ORIGIN,
    autoLocalToken: false,
    timeoutMs: 0,
    retry: { maxRetries: 0 },
    workspace: { workspace_id: "workspace", recovery_generation: "generation" },
    mapError: (error) => (error.cause instanceof Error ? error.cause : error),
    fetch: async (input, init) => {
      const path = String(input).slice(ORIGIN.length);
      const method = init?.method ?? "GET";
      const reply = await (method === "GET"
        ? answer(path)
        : answer(path, {
            method,
            ...(typeof init?.body === "string" ? { body: JSON.parse(init.body) as unknown } : {}),
          }));
      return reply instanceof Blob ? new Response(reply) : Response.json(reply ?? null);
    },
  });
  return {
    mxr: () => client,
    readDaemonStatus: () => client.get("/api/v1/admin/status"),
    ownerOf: (binding) => {
      assertWorkspaceBinding(binding);
      return binding.workspace;
    },
  };
}
