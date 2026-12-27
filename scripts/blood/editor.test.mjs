import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { test } from "node:test";
import { readFile, readdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { fixture } from "./daemon.mjs";

function compose(d, args, editor, input = "") {
  return new Promise((resolve, reject) => {
    const child = spawn(process.env.MXR_BIN, [...args, "--format", "json"], {
      env: { ...process.env, MXR_SOCKET_PATH: d.socketPath, EDITOR: editor, TMPDIR: d.rootDir },
      timeout: 10000,
    });
    let result = "", message = "";
    child.stdout.on("data", part => result += part);
    child.stderr.on("data", part => message += part);
    child.once("error", reject);
    child.once("close", code => {
      if (code !== 0) return reject(new Error(message));
      try { resolve(JSON.parse(result)); } catch (error) { reject(error); }
    });
    child.stdin.on("error", error => { if (error.code !== "EPIPE") reject(error); });
    child.stdin.end(input);
  });
}

test("compose uses a quoted editor command, strips context and preserves an invalid edit", async t => {
  const d = await fixture();
  t.after(d.stop);
  const path = join(d.rootDir, "my editor.mjs");
  const cmd = '"' + process.execPath + '" "' + path + '"';
  const note = '---\nto: "paper@example.test"\nfrom: ""\nsubject: "May: planning"\nattach: []\n---\n\nBody changed\n\n# --- context (stripped before sending) ---\n# Previous reply';
  const setup = text => writeFile(path, 'import {writeFile} from "node:fs/promises"; await writeFile(process.argv[2], ' + JSON.stringify(text) + ');');
  await setup(note);
  const id = (await compose(d, ["compose", "--subject", "Before"], cmd)).draft_id;
  const get = async () => d.cli("drafts", "get", id);
  const draft = await get();
  assert.equal(draft.body_markdown, "Body changed");
  assert.equal(draft.to[0].email, "paper@example.test");
  assert.equal(draft.subject, "May: planning");
  await setup(note.replace("Body changed", "Another edit"));
  await compose(d, ["drafts", "edit", id], cmd);
  assert.equal((await get()).body_markdown, "Another edit");
  const files = async () => (await readdir(d.rootDir)).filter(name => name.endsWith(".md"));
  assert.deepEqual(await files(), []);
  await setup("An unfinished edit");
  await assert.rejects(compose(d, ["drafts", "edit", id], cmd), /Draft kept at/);
  assert.equal((await get()).body_markdown, "Another edit");
  const [file] = await files();
  assert.equal(await readFile(join(d.rootDir, file), "utf8"), "An unfinished edit");
});

test("stdin is read as UTF-8 across pipe boundaries and draft edits keep the other fields", async t => {
  const d = await fixture();
  t.after(d.stop);
  const text = "Hallo 世界\n".repeat(18000);
  const { draft_id } = await compose(d, ["compose", "--subject", "Testing", "--body-stdin"], "false", text);
  const get = () => d.cli("drafts", "get", draft_id);
  assert.ok(Buffer.from((await get()).body_markdown).equals(Buffer.from(text)));
  await compose(d, ["drafts", "edit", draft_id, "--body-stdin"], "false", "OK");
  const updated = await get();
  assert.equal(updated.body_markdown, "OK");
  assert.equal(updated.subject, "Testing");
  await assert.rejects(compose(d, ["compose", "--body", "text", "--body-stdin"], "false"), /Choose/);
});
