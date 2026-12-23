import { createServer } from "node:http";

export async function startHttpFaultProxy(upstreamUrl, upstreamToken, options = {}) {
  const state = {
    protocolOverride: options.protocolOverride ?? null,
    workspaceOverride: options.workspaceOverride ?? null,
    forceWorkspaceConflict: options.forceWorkspaceConflict ?? false,
    failNextSafeReads: options.failNextSafeReads ?? 0,
    failMutations: options.failMutations ?? false,
    stallPaths: new Set(options.stallPaths ?? []),
    activeToken: options.initialToken ?? upstreamToken,
    tokenEndpointDelayMs: options.tokenEndpointDelayMs ?? 0,
    sseScript: options.sseScript ?? null,
    counts: {
      total: 0,
      safeReads: 0,
      mutations: 0,
      tokenRefreshes: 0,
      sseConnections: 0,
    },
    seenLastEventIds: [],
  };

  const server = createServer(async (req, res) => {
    const url = new URL(req.url ?? "/", "http://127.0.0.1");
    const method = (req.method ?? "GET").toUpperCase();
    state.counts.total += 1;

    const chunks = [];
    for await (const chunk of req) chunks.push(chunk);
    const rawBody = chunks.length > 0 ? Buffer.concat(chunks) : undefined;

    if (state.stallPaths.has(url.pathname)) {
      return;
    }

    if (method === "GET" && url.pathname === "/api/v1/health" && state.protocolOverride) {
      res.writeHead(200, { "content-type": "application/json" });
      res.end(
        JSON.stringify({
          status: "ok",
          service: "mxr-bridge",
          protocol_version: state.protocolOverride.protocol_version,
          min_protocol_version: state.protocolOverride.min_protocol_version,
          build_id: "proxy-fault",
        }),
      );
      return;
    }

    if (method === "GET" && url.pathname === "/api/v1/auth/local-token") {
      state.counts.tokenRefreshes += 1;
      if (state.tokenEndpointDelayMs > 0) {
        await new Promise((r) => setTimeout(r, state.tokenEndpointDelayMs));
      }
      res.writeHead(200, { "content-type": "application/json" });
      res.end(JSON.stringify({ token: state.activeToken }));
      return;
    }

    if (url.pathname !== "/api/v1/health" && state.activeToken) {
      if (req.headers.authorization !== `Bearer ${state.activeToken}`) {
        res.writeHead(401, { "content-type": "application/json" });
        res.end(JSON.stringify({ error: "token expired", code: "unauthorized" }));
        return;
      }
    }

    if (state.forceWorkspaceConflict && url.pathname !== "/api/v1/health") {
      res.writeHead(409, { "content-type": "application/json" });
      res.end(JSON.stringify({ error: "Selected workspace changed.", code: "workspace_conflict" }));
      return;
    }

    if (method === "GET" && url.pathname === "/api/v1/events/stream" && state.sseScript) {
      state.counts.sseConnections += 1;
      state.seenLastEventIds.push(req.headers["last-event-id"] ?? null);
      res.writeHead(200, {
        "content-type": "text/event-stream",
        "cache-control": "no-cache",
      });
      res.flushHeaders();
      state.sseScript(state.counts.sseConnections, res, req);
      return;
    }

    const isSafeRead =
      method === "GET" &&
      (url.pathname === "/api/v1/mail/count" ||
        url.pathname === "/api/v1/admin/status" ||
        url.pathname === "/api/v1/platform/accounts");
    if (isSafeRead) {
      state.counts.safeReads += 1;
      if (state.failNextSafeReads > 0) {
        state.failNextSafeReads -= 1;
        res.writeHead(503, { "content-type": "application/json" });
        res.end(JSON.stringify({ error: "transient unavailable", code: "transient" }));
        return;
      }
    }

    const isMutation = method === "POST" && url.pathname === "/api/v1/mail/labels/create";
    if (isMutation) {
      state.counts.mutations += 1;
      if (state.failMutations) {
        res.writeHead(503, { "content-type": "application/json" });
        res.end(JSON.stringify({ error: "transient mutation error", code: "transient" }));
        return;
      }
    }

    if (state.workspaceOverride && url.pathname === "/api/v1/mail/archive-operations/workspace") {
      res.writeHead(200, {
        "content-type": "application/json",
        "x-mxr-workspace": JSON.stringify(state.workspaceOverride),
      });
      res.end(JSON.stringify({ kind: "ArchiveWorkspace", workspace: state.workspaceOverride }));
      return;
    }

    const forwardHeaders = new Headers();
    for (const [k, v] of Object.entries(req.headers)) {
      if (!v || k === "host" || k === "content-length" || k === "connection") continue;
      if (Array.isArray(v)) forwardHeaders.set(k, v.join(", "));
      else forwardHeaders.set(k, v);
    }
    if (upstreamToken) {
      forwardHeaders.set("authorization", `Bearer ${upstreamToken}`);
    }

    try {
      const upstreamRes = await fetch(`${upstreamUrl}${url.pathname}${url.search}`, {
        method,
        headers: forwardHeaders,
        body: method === "GET" || method === "HEAD" ? undefined : rawBody,
      });
      const respHeaders = {};
      upstreamRes.headers.forEach((value, key) => {
        if (key === "transfer-encoding" || key === "content-encoding") return;
        respHeaders[key] = value;
      });
      if (state.workspaceOverride) {
        respHeaders["x-mxr-workspace"] = JSON.stringify(state.workspaceOverride);
      }
      const buf = Buffer.from(await upstreamRes.arrayBuffer());
      res.writeHead(upstreamRes.status, respHeaders);
      res.end(buf);
    } catch (error) {
      res.writeHead(502, { "content-type": "application/json" });
      res.end(JSON.stringify({ error: String(error), code: "proxy_error" }));
    }
  });

  await new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(0, "127.0.0.1", resolve);
  });
  const addr = server.address();
  const baseUrl = `http://127.0.0.1:${addr.port}`;

  return {
    baseUrl,
    port: addr.port,
    state,
    close: () =>
      new Promise((resolve) => {
        server.closeAllConnections?.();
        server.close(() => resolve());
      }),
  };
}
