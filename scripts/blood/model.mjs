import { randomUUID } from "node:crypto";
import { once } from "node:events";
import { createServer } from "node:http";
import { fixture } from "./daemon.mjs";

export const draftText = "Great question! We delve into a vibrant tapestry, highlighting crucial steps. Hope this helps.";

export async function modelFixture(t, { size = 12, env = {}, respond } = {}) {
  const calls = [];
  const server = createServer(async (req, res) => {
    try {
      let raw = "";
      for await (const chunk of req) raw += chunk;
      const { url, headers } = req;
      const body = raw ? JSON.parse(raw) : null;
      const call = { url, headers, body };
      calls.push(call);
      const result = await respond?.(call, calls.length) ?? "Done.";
      if (result.status) {
        res.writeHead(result.status, result.headers ?? {});
        res.end(result.content);
        return;
      }
      const message = typeof result === "string" ? { role: "assistant", content: result } : result;
      res.writeHead(200, { "Content-Type": "application/json" });
      res.end(JSON.stringify({
        id: "chatcmpl-synthetic", object: "chat.completion", created: 1789900091,
        model: body.model,
        choices: [{ index: 0, message, finish_reason: message.tool_calls ? "tool_calls" : "stop" }],
        usage: { prompt_tokens: 112, completion_tokens: 29, total_tokens: 141 },
      }));
    } catch (error) {
      res.destroy(error);
    }
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  t.after(() => {
    server.closeAllConnections();
    server.close();
  });
  const original = process.env;
  process.env = { ...original };
  for (const name of ["OPENAI_API_KEY", "OPENROUTER_API_KEY", "ANTHROPIC_API_KEY"]) delete process.env[name];
  Object.assign(process.env, env);
  const daemon = await fixture(size).finally(() => { process.env = original; });
  t.after(daemon.stop);
  const base_url = "http://127.0.0.1:" + server.address().port + "/v1";
  const config = {
    base_url, enabled: true, model: "local:mail", api_key_env: "", models: ["local:mail", "second:local", "gpt-6-luna"],
    context_window: 8192, request_timeout_secs: 3, allow_cloud_relationship_data: false,
    overrides: { asks: { enabled: false }, relationship_summary: { enabled: false }, delivery_extraction: { enabled: false } },
  };
  const configure = overrides => daemon.request("UpdateLlmConfig", { config: { ...config, ...overrides } });
  const snapshot = async () => (await daemon.request("GetLlmStatus")).snapshot;
  return { ...daemon, calls, configure, snapshot, config };
}

export async function letter(d, body_markdown) {
  const { account_id } = (await d.request("ListEnvelopes", { limit: 1, offset: 0 })).envelopes[0];
  const now = new Date().toISOString();
  return {
    id: randomUUID(), account_id, to: [{ email: "recipient@example.test" }], cc: [], bcc: [],
    subject: "Proposal", body_markdown, attachments: [], managed_attachments: [],
    created_at: now, updated_at: now, reply_headers: null, intent: "new",
  };
}
