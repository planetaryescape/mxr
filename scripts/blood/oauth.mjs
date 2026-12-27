import { createServer } from "node:http";
import { once } from "node:events";
import { fixture } from "./daemon.mjs";

export function gmailAccount(key = "testgmail") {
  return { key, email: key + "@example.test", name: "Test mailbox", enabled: true,
    sync: { type: "gmail", client_id: "test-client", credential_source: "custom", client_secret: "local-client-secret", token_ref: "mxr/" + key },
    send: { type: "gmail" }, is_default: false };
}

export async function testProvider(t, handle) {
  const requests = [];
  const server = createServer(async (req, res) => {
    const chunks = [];
    for await (const b of req) chunks.push(b);
    const raw = Buffer.concat(chunks).toString();
    const item = { method: req.method, url: new URL(req.url, origin), headers: req.headers, raw, form: new URLSearchParams(raw) };
    requests.push(item);
    const [status, response] = await handle(item, requests) ?? [404, {}];
    res.writeHead(status, { "content-type": "application/json" });
    res.end(JSON.stringify(response));
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  t.after(() => server.close());
  const origin = "http://127.0.0.1:" + server.address().port;
  const previous = process.env.MXR_OAUTH_TEST_ORIGIN;
  process.env.MXR_OAUTH_TEST_ORIGIN = origin;
  try {
    const d = await fixture();
    t.after(d.stop);
    const start = async (account = gmailAccount(), fields = {}) => (await d.request("StartAuthSession", { flow: "installed", account, reauthorize: true, redirect_port: 53111, ...fields })).session;
    const finish = async (s, save_account = false, authorization) => (await d.request("CompleteAuthSession", {
      session_id: s.session_id, save_account, authorization: authorization ?? {
        code: "sample-code", state: new URL(s.auth_url).searchParams.get("state"),
      },
    })).session;
    return { ...d, requests, start, finish, origin };
  } finally {
    if (previous === undefined) delete process.env.MXR_OAUTH_TEST_ORIGIN;
    else process.env.MXR_OAUTH_TEST_ORIGIN = previous;
  }
}
