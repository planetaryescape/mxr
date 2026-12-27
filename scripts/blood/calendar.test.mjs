import assert from "node:assert/strict";
import { test } from "node:test";
import { createServer } from "node:http";
import { once } from "node:events";
import { writeFile, readFile } from "node:fs/promises";
import { join } from "node:path";
import { fixture } from "./daemon.mjs";

async function invitation(d, seq = 1, extra = [], uid = "planning@example.test") {
  const account = (await d.cli("accounts"))[0];
  const ics = [
    "BEGIN:VCALENDAR", "METHOD:REQUEST", "VERSION:2.0", "BEGIN:VEVENT", "UID:" + uid,
    "SUMMARY:London planning", "DTSTART;TZID=Europe/London:20260715T170000", "DTEND;TZID=Europe/London:20260715T173000",
    "ORGANIZER;CN=Team:mailto:team@example.test", "SEQUENCE:" + seq, "LOCATION:Room 4",
    "ATTENDEE;CN=Reader;PARTSTAT=NEEDS-ACTION;RSVP=TRUE:mailto:" + account.email, ...extra,
    "END:VEVENT", "END:VCALENDAR", "",
  ].join("\r\n");
  const path = join(d.rootDir, "event.ics");
  await writeFile(path, ics);
  const { local_message_id: id } = await d.cli("compose", "--to", "unit@example.test", "--subject", "Planning", "--body", "Meeting", "--attach", path, "--yes");
  return { id, ics, email: account.email };
}

test("calendar replies use the invited identity, preserve the source on export, and refuse obsolete revisions", async t => {
  const d = await fixture();
  t.after(d.stop);
  const { id, ics, email } = await invitation(d);
  const get = () => d.cli("invite", "show", id);
  const invite = await get();
  assert.equal(invite.metadata.viewer_attendee_email, email);
  assert.equal(invite.metadata.viewer_partstat, "needs_action");
  assert.equal(invite.metadata.starts_at_utc, "2026-07-15T16:00:00Z");
  const [event] = await d.cli("invites", "events", "--since-utc", String(Date.parse("2026-07-15") / 1000));
  assert.equal(event.needs_rsvp, true);
  assert.equal(event.message_id, id);
  const path = join(d.rootDir, "out.ics");
  const exported = await d.cli("invites", "ics", id, "--out", path);
  assert.equal(exported.filename, "london-planning.ics");
  assert.equal(await readFile(path, "utf8"), ics);
  const preview = await d.cli("invite", "reply", id, "accept", "--dry-run");
  assert.equal(preview.organizer_email, "team@example.test");
  assert.ok(preview.ics.includes("PARTSTAT=ACCEPTED:mailto:" + email));
  assert.equal((await get()).metadata.viewer_partstat, "needs_action");
  const sent = await d.cli("invite", "reply", id, "tentative");
  assert.equal(sent.message_id, id);
  assert.ok(sent.rfc2822_message_id);
  assert.equal((await get()).metadata.viewer_partstat, "tentative");
  await invitation(d, 2);
  await assert.rejects(d.cli("invite", "reply", id, "decline"), /newer/);
  const duplicate = await invitation(d, 3, ["ATTENDEE:mailto:" + email]);
  await assert.rejects(d.request("PrepareInviteResponse", { message_id: duplicate.id, action: "accept" }), /one attendee/);
  assert.ok((await d.cli("invites", "list")).length >= 3);
});

test("CalDAV checks credentials, keeps preview read-only, and prevents overwriting a changed event", async t => {
  const d = await fixture();
  t.after(d.stop);
  const { id, ics } = await invitation(d);
  const calls = [];
  const server = createServer(async (req, res) => {
    let body = "";
    for await (const chunk of req) body += chunk;
    const { method, headers, url } = req;
    calls.push({ method, headers, url, body });
    if (headers.authorization !== "Basic " + Buffer.from("reader:test-token").toString("base64")) res.writeHead(401);
    else if (method === "OPTIONS") res.writeHead(200, { DAV: "1, calendar-access" });
    else if (method === "PUT" && headers["if-none-match"] === "*") res.writeHead(201, { ETag: '"one"' });
    else if (method === "PUT" && headers["if-match"] === '"one"') res.writeHead(412);
    else if (method === "PUT") res.writeHead(204, { ETag: '"two"' });
    else if (method === "DELETE" && headers["if-match"] === '"two"') res.writeHead(204);
    else res.writeHead(400);
    res.end();
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  t.after(() => server.close());
  const url = "http://127.0.0.1:" + server.address().port + "/calendar";
  const set = password => d.request("SetCalDavConnection", { connection: { url, username: "reader", password } });
  await assert.rejects(set("bad"), /authentication/);
  const connected = await set("test-token");
  assert.equal(connected.status.connected, true);
  assert.ok(!JSON.stringify(connected).includes("test-token"));
  assert.ok(!(await readFile(join(d.configDir, "config.toml"), "utf8")).includes("test-token"));
  const run = (...args) => d.cli("invites", "caldav", ...args);
  const preview = await run("push", id, "--dry-run");
  assert.equal(preview.target_url, url + "/planning@example.test.ics");
  assert.equal(calls.length, 2);
  assert.equal((await run("push", id)).created, true);
  assert.equal(calls.at(-1).body, ics);
  assert.equal((await run("status")).synced_events, 1);
  await assert.rejects(run("push", id), /conflict/);
  assert.equal((await run("push", id, "--force")).etag, '"two"');
  assert.equal((await run("delete", id, "--dry-run")).action, "delete");
  assert.equal(calls.at(-1).method, "PUT");
  await run("delete", id);
  assert.equal((await run("status")).synced_events, 0);
  assert.equal((await run("disconnect")).connected, false);
  assert.ok(!(await readFile(join(d.configDir, "secrets.toml"), "utf8")).includes("test-token"));
});
