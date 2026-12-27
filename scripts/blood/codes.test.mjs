import assert from "node:assert/strict";
import test from "node:test";
import { join } from "node:path";
import { writeFile } from "node:fs/promises";
import { fixture } from "./daemon.mjs";

test("only eligible incoming mail yields sign-in codes with source and expiry", async t => {
  const d = await fixture();
  t.after(d.stop);
  const account_id = d.status.sync_statuses[0].account_id;
  const owner = (await d.cli("accounts"))[0].email;
  const add = (label, code, age) => writeFile(join(d.rootDir, "spool", label + ".msg"), [
    "Labels: " + label,
    label === "SENT" ? "From: " + owner : "From: Acme Notifications <verify@auth.acme.example>",
    "Date: " + new Date(Date.now() - age).toISOString().replace(/\.\d+Z$/, "Z"),
    "Subject: Your Acme sign-in code",
    "",
    "Your verification code is " + code + ". Valid for 30 minutes.",
  ].join("\n"));
  await add("INBOX", "314159", 90000);
  await add("Archive", "271828", 100000);
  await add("SPAM", "555333", 0);
  await add("TRASH", "778855", 0);
  await add("SENT", "668811", 0);
  await add("Old", "172911", 2 * 86400000);
  await d.request("SyncNow", { account_id, background: false });
  const { codes } = await d.request("ListOneTimeCodes", { account_id });
  assert.deepEqual(codes.map(c => c.code), ["314159", "271828"]);
  for (const item of codes) {
    assert.equal(item.sender_host, "auth.acme.example");
    assert.equal(item.sender_name, "Acme");
    assert.equal(item.current, true);
    assert.equal(Date.parse(item.expires_at) - Date.parse(item.received_at), 30 * 60000);
  }
  assert.deepEqual(await d.cli("code", "--all"), codes);
  assert.deepEqual(await d.cli("code"), codes[0]);
  const one = await d.request("ListOneTimeCodes", { account_id, limit: 0 });
  assert.deepEqual(one.codes, [codes[0]]);
});
