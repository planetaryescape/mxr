import assert from "node:assert/strict";
import test from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { fixture } from "./daemon.mjs";

async function newsletters(t) {
  const d = await fixture(110);
  t.after(d.stop);
  await d.request("GetDesk");
  const edition = async () => (await d.request("GetReadingEdition", { mark_visit: false })).edition;
  const detail = async item_key => (await d.request("GetReadingItem", { item_key })).item;
  const first = await edition();
  const items = first.bands.flatMap(group => group.items);
  const digest = items.find(i => i.shape === "digest" && i.links.length === 6);
  const essay = items.find(i => i.shape === "single");
  const teaser = items.find(i => i.shape === "teaser");
  return { d, edition, detail, first, digest, essay, teaser };
}

test("an edition ranks new issues and keeps both a story and an individual link on Later", async t => {
  const { d, edition, detail, first, digest, essay, teaser } = await newsletters(t);
  assert.equal(first.pace_wpm, 230);
  assert.equal(first.left_off_here, true);
  assert.deepEqual(first.bands.map(b => b.band), ["since_last_visit", "earlier", "fading"]);
  assert.ok(first.bands[0].items.slice(0, 3).every(i => i.lead));
  assert.equal(essay.words, 341);
  assert.equal(essay.minutes, 2);
  const read = await detail(teaser.item_key);
  assert.match(read.html, /©/);
  assert.ok(read.item.url.startsWith("https://"));
  const link = digest.links[0];
  assert.doesNotMatch(link.url, /utm_/);
  assert.equal((await detail(link.item_key)).item.kind, "link");
  const set = (later, dry_run) => d.request("SetReadingLater", { item_keys: [link.item_key, essay.item_key], later, dry_run });
  const preview = await set(true, true);
  assert.equal(preview.later_count, 0);
  const result = await set(true, false);
  assert.deepEqual(result.items, preview.items);
  assert.equal(result.later_count, 2);
  const saved = await edition();
  assert.ok(saved.later.every(i => i.on_later && !i.expires_at && !i.fades));
  assert.equal((await detail(digest.item_key)).item.links[0].on_later, true);
  assert.ok((await set(true, true)).items.every(i => !i.changed));
  assert.equal((await set(false, false)).later_count, 0);
  const pref = await d.request("SetReadingSource", {
    account_id: digest.account_id, sender_email: digest.sender_email,
    original_layout: true, dismiss_unsubscribe_offer: false,
  });
  assert.equal(pref.source.original_layout, true);
  assert.equal((await detail(digest.item_key)).source_data.original_layout, true);
});

test("progress never goes backwards and a finished issue counts once for its source", async t => {
  const { d, detail, essay } = await newsletters(t);
  const report = progress => d.request("RecordReadingEngagement", { item_key: essay.item_key, opened: true, dwell_ms: 35000, progress });
  assert.equal((await report(0.83)).finished, false);
  assert.equal((await detail(essay.item_key)).minutes_left, 1);
  assert.equal((await report(0.91)).finished, true);
  await report(1);
  await report(0.21);
  const open = await detail(essay.item_key);
  assert.equal(open.minutes_left, 0);
  assert.equal(open.item.progress, 1);
  assert.equal(open.source_data.finished, 1);
  assert.equal(open.source_data.opened, 1);
});

test("turning off activity leaves reading progress and visits alone", async t => {
  const previous = process.env.MXR_ACTIVITY;
  process.env.MXR_ACTIVITY = "off";
  t.after(() => {
    if (previous === undefined) delete process.env.MXR_ACTIVITY;
    else process.env.MXR_ACTIVITY = previous;
  });
  const { d, detail, essay, edition } = await newsletters(t);
  const first = await edition();
  const result = await d.request("RecordReadingEngagement", { item_key: essay.item_key, opened: true, dwell_ms: 50000, progress: 1 });
  assert.equal(result.recorded, false);
  const marked = await d.request("GetReadingEdition", { mark_visit: true });
  assert.equal(marked.edition.last_visit_at, first.last_visit_at);
  assert.equal((await detail(essay.item_key)).item.opened, false);
});

test("highlight previews leave the export alone, and undo restores notes and deleted highlights", async t => {
  const { d, detail, essay } = await newsletters(t);
  const item_key = essay.item_key;
  const save = quote => d.request("SaveHighlight", { item_key, view: "issue", paragraph: 0, quote, note: "  Why it matters  " });
  await assert.rejects(save(" "), /select the text/i);
  await assert.rejects(save("x".repeat(4001)), /4000/);
  const { highlight } = await save(" A first line.\n\nA second line. ");
  const highlights = () => d.request("ExportReadingHighlights");
  assert.equal(highlight.note, "Why it matters");
  const before = await highlights();
  assert.match(before.markdown, /> A first line\.\n> A second line\.\n\nNote: Why it matters/);
  const edit = async (cmd, dry_run) => {
    const args = { highlight_id: highlight.id, dry_run };
    if (cmd === "UpdateHighlight") args.note = "Edited";
    return (await d.request(cmd, args)).change;
  };
  for (const cmd of ["UpdateHighlight", "RemoveHighlight"]) {
    const preview = await edit(cmd, true);
    assert.equal(preview.dry_run, true);
    assert.deepEqual(await highlights(), before);
    const change = await edit(cmd, false);
    assert.deepEqual(change.highlight, preview.highlight);
    const marks = (await detail(item_key)).highlights;
    if (cmd === "UpdateHighlight") assert.equal(marks[0].note, "Edited");
    else assert.equal(marks.length, 0);
    const mutation_id = change.mutation_id;
    const { preview: undo } = await d.request("UndoPreview", { mutation_id });
    assert.equal(undo.kind, "highlight");
    await d.request("UndoMutation", { mutation_id });
    assert.deepEqual(await highlights(), before);
  }
});


test("newsletter commands share selection across output formats, previews and mutations", async t => {
  const { d, edition, detail, essay, digest } = await newsletters(t);
  const cli = (...args) => d.cli("newsletters", ...args);
  const page = await cli("edition", "--peek");
  const items = page.bands.flatMap(b => b.items);
  const rows = async format => (await d.text("reading", "edition", "--peek", "--format", format)).trim().split("\n");
  assert.deepEqual(await rows("ids"), items.map(i => i.item_key));
  assert.deepEqual((await rows("jsonl")).map(s => JSON.parse(s)), items);
  const csv = await rows("csv");
  assert.equal(csv[0], "band,item_key,source,title,minutes,shape,links");
  assert.deepEqual(csv.slice(1).map(s => s.split(",")[1]), items.map(i => i.item_key));
  const text = (await rows("table")).join("\n");
  for (const item of items) assert.ok(text.includes(item.title));
  const { item: read } = await cli("open", essay.item_key);
  assert.deepEqual(read, await detail(essay.item_key));
  const args = ["later", "--add", essay.item_key, "--add", digest.links[0].item_key];
  assert.equal((await cli(...args, "--dry-run")).later_count, 0);
  assert.equal((await cli(...args)).later_count, 2);
  assert.equal((await cli("later")).length, 2);
  const h = await cli("highlight", essay.item_key, "Some words", "--note", "test", "--paragraph", "1");
  assert.equal((await cli("note", h.id, "edited")).previous_note, "test");
  assert.equal((await cli("unhighlight", h.id, "--dry-run")).highlight.note, "edited");
  assert.equal((await cli("export"))[0].paragraph, 1);
  assert.deepEqual(await cli("sources"), (await edition()).sources);
  const preview = await cli("let-go", essay.item_key, "--dry-run");
  assert.equal(preview.items.length, 1);
  assert.equal(preview.items[0].thread_id, essay.thread_id);
  assert.ok((await edition()).bands.some(b => b.items.some(i => i.item_key === essay.item_key)));
  const actual = await cli("let-go", essay.item_key);
  assert.equal(actual.items[0].thread_id, essay.thread_id);
  assert.ok(!(await edition()).bands.some(b => b.items.some(i => i.item_key === essay.item_key)));
  assert.ok((await cli("later")).some(i => i.item_key === essay.item_key));
});



test("activity records reading actions without saving highlighted text, notes or page visits", async t => {
  const { d, essay, detail } = await newsletters(t);
  const item_key = essay.item_key;
  const activity = async () => (await d.request("ListActivity", { filter: { action_prefix: "reading." }, limit: 100 })).entries;
  await detail(item_key);
  await d.request("RecordReadingEngagement", { item_key, opened: false, dwell_ms: 20, progress: 0.1 });
  await d.request("SetReadingLater", { item_keys: [item_key], later: true, dry_run: true });
  assert.equal((await activity()).length, 0);
  await d.request("RecordReadingEngagement", { item_key, opened: true, dwell_ms: 20000, progress: 0.536 });
  const quote = "Quoting a private sentence";
  const note = "Keep this note private";
  await d.request("SaveHighlight", { item_key, quote, note });
  let rows = await activity();
  const deadline = Date.now() + 5000;
  while (rows.length < 2 && Date.now() < deadline) {
    await delay(50);
    rows = await activity();
  }
  assert.equal(rows.length, 2, JSON.stringify(rows));
  assert.ok(rows.every(r => r.target_id === item_key && r.target_kind === "reading_item"));
  const open = rows.find(r => r.action === "reading.open");
  assert.equal(open.context.progress_pct, 54);
  assert.equal(rows.find(r => r.action === "reading.highlight").context.quote_chars, quote.length);
  assert.ok(!JSON.stringify(rows).includes(quote));
  assert.ok(!JSON.stringify(rows).includes(note));
});
