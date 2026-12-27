import assert from "node:assert/strict";
import { once } from "node:events";
import { readFile, stat } from "node:fs/promises";
import { createServer } from "node:http";
import { join } from "node:path";
import test from "node:test";
import { fixture } from "./daemon.mjs";

async function articles(t) {
  const d = await fixture(110);
  t.after(d.stop);
  const { edition } = await d.request("GetReadingEdition", { mark_visit: false });
  const items = edition.bands.flatMap(b => b.items);
  const { links } = items.find(i => i.shape === "digest" && i.links.length === 6);
  const { item_key: essay } = items.find(i => i.shape === "single");
  const { item_key: teaser } = items.find(i => i.shape === "teaser");
  const get = async item_key => (await d.request("GetReadingItem", { item_key })).item;
  return { d, essay, teaser, links, get };
}

test("offline articles retain their source, read time, paragraphs, and fetch status", async t => {
  const { d, essay, teaser, links, get } = await articles(t);
  const fetch = async (item_key, refresh = false) => (await d.request("FetchArticle", { item_key, refresh })).fetch;
  await assert.rejects(fetch(essay), /no linked article/);
  for (const [key, words] of [[teaser, 274], [links[0].item_key, 188], [links[1].item_key, 173]]) {
    const first = await fetch(key);
    assert.equal(first.cached, false);
    assert.deepEqual(first.article.contacted, []);
    assert.equal(first.article.words, words);
    assert.equal(first.article.minutes, Math.ceil(words / 230));
    assert.ok(first.article.paragraphs.length > 2);
    const cached = await d.cli("newsletters", "open", key, "--article");
    assert.equal(cached.fetch.cached, true);
    assert.equal(cached.fetch.article.html, first.article.html);
    assert.equal((await fetch(key, true)).cached, false);
    const saved = await get(key);
    assert.equal(saved.item.article_cached, true);
    assert.equal(saved.minutes_left, first.article.minutes);
  }
  const missing = await fetch(links[2].item_key);
  assert.match(missing.error, /nothing was fetched/);
  assert.equal((await get(links[2].item_key)).article_error, missing.error);
});

test("Marginalia verifies the connection, previews without sending and mirrors remote highlights separately", async t => {
  const { d, essay, links, get } = await articles(t);
  const key = links[0].item_key;
  const token = "mrg_disposable_test";
  const posts = [];
  let marks = [];
  let status = 200;
  let unsafe = false;
  const server = createServer(async (req, res) => {
    res.setHeader("Content-Type", "application/json");
    if (req.headers.authorization !== "Bearer " + token) return res.writeHead(401).end("{}");
    if (req.url.endsWith("/mxr-connection-check/highlights")) return res.writeHead(404).end("{}");
    if (req.method === "POST" && req.url === "/api/v1/articles") {
      let body = "";
      for await (const chunk of req) body += chunk;
      posts.push(JSON.parse(body));
      const readUrl = unsafe ? "https://wrong.example/article" : base + "/read/41";
      res.end(JSON.stringify({ articleId: "41", created: true, readUrl }));
    } else if (req.url === "/api/v1/articles/41/highlights") {
      res.writeHead(status).end(JSON.stringify({ highlights: marks }));
    } else res.writeHead(500).end("{}");
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const base = "http://127.0.0.1:" + server.address().port;
  t.after(() => { server.closeAllConnections(); server.close(); });
  const connect = value => d.request("SetMarginaliaConnection", { connection: value ? { token: value, url: base + "/account" } : null });
  const send = async (item_key, dry_run) => (await d.request("SendReadingToMarginalia", { item_key, dry_run })).send;
  const sync = async () => (await d.request("SyncMarginaliaHighlights", { item_key: key })).sync;
  await assert.rejects(send(essay, true), /isn't connected/);
  await assert.rejects(connect("invalid"), /accept the token/);
  assert.equal((await connect(token)).status.url, base + "/");
  assert.ok(!(await readFile(join(d.configDir, "config.toml"), "utf8")).includes(token));
  assert.equal((await stat(join(d.configDir, "secrets.toml"))).mode & 0o077, 0);
  const preview = await send(key, true);
  assert.equal(preview.fetch_first, links[0].domain);
  assert.equal(preview.bytes, 0);
  assert.equal((await get(key)).item.article_cached, false);
  assert.equal(posts.length, 0);
  const sent = await send(key, false);
  assert.equal(sent.view, "article");
  assert.equal(posts[0].externalId, "mxr:" + key);
  assert.equal(posts[0].url, links[0].url);
  assert.equal(Buffer.byteLength(posts[0].html), sent.bytes);
  assert.equal((await send(key, false)).already_sent, true);
  assert.equal(posts.length, 1);
  const local = (await d.request("SaveHighlight", { item_key: key, quote: "Local note", view: "article" })).highlight;
  marks = [{ id: "h-55", kind: "highlight", text: "Remote quote", createdAt: Date.now(), paragraphIndex: 2 }];
  assert.equal((await sync()).added, 1);
  const first = (await get(key)).highlights.find(h => h.origin === "marginalia");
  assert.equal(first.paragraph, 2);
  await assert.rejects(d.request("RemoveHighlight", { highlight_id: first.id, dry_run: false }), /made in Marginalia/);
  marks[0].text = "Updated quote";
  assert.equal((await sync()).added, 0);
  assert.equal((await get(key)).highlights.find(h => h.id === first.id).quote, "Updated quote");
  status = 429;
  assert.equal((await sync()).failed[0].item_key, key);
  status = 200;
  marks = [];
  assert.equal((await sync()).removed, 1);
  assert.deepEqual((await get(key)).highlights.map(h => h.id), [local.id]);
  status = 404;
  assert.equal((await sync()).forgotten, 1);
  assert.equal((await get(key)).marginalia, undefined);
  unsafe = true;
  await assert.rejects(send(essay, false), /connected Marginalia site/);
  assert.equal(posts.at(-1).author, (await get(essay)).item.source);
  assert.equal((await connect(null)).status.connected, false);
  assert.ok(!(await readFile(join(d.configDir, "secrets.toml"), "utf8")).includes(token));
  assert.ok(!d.logs.join("").includes(token));
});
