const { WORKSPACE } = require("./workspace-stub.cjs");
const assert = require("node:assert/strict");
const { test } = require("node:test");
const { connect } = require("node:net");
const { existsSync, statSync } = require("node:fs");
const { dirname } = require("node:path");
const { createElement } = require("react");
const { act } = require("react-test-renderer");
const { waitForView } = require("./wait-for-view.cjs");
const { ReplyForm } = require("../src/components/ReplyForm.tsx");

const fields = {
  from: "alias@work.test",
  to: "ada@example.test",
  cc: "engineering@work.test",
  bcc: "my-copy@work.test",
  subject: "Re: [report](https://hidden.example)",
};
const session = {
  frontmatter: fields,
  draftPath: "/reply.md",
  revision: 1,
  accountId: "work",
  bodyMarkdown: "",
};

const editor = (view) => view.root.findByType("Form.TextArea").props;
const submit = (view) => view.root.findByType("Action.SubmitForm").props;
const description = (view, title) =>
  view.root.findAllByType("Form.Description").find((line) => line.props.title === title)?.props
    .text;
const action = (view, title) =>
  view.root.findAllByType("Action").find((item) => item.props.title === title)?.props;
const form = (props = {}) =>
  createElement(ReplyForm, { messageId: "m-a", threadId: "a", to: "Ada", ...props });

async function closeReply(view, calls) {
  await act(async () => view.update(null));
  await waitForView(() => assert.equal(calls.at(-1).path, "compose/session/discard"));
}

async function readPanel(channel) {
  const socket = connect(channel);
  const messages = [];
  for await (const chunk of socket) messages.push(chunk);
  return JSON.parse(Buffer.concat(messages).toString());
}

module.exports = ({ bridge, render, row, nativeEditor, raycast, toasts }) => {
  const source = {
    messages: [
      { ...row("a", "Report"), snippet: "Is the table ready?" },
      { ...row("a", "Report"), id: "m-b", snippet: "A newer message" },
    ],
    bodies: [
      { message_id: "m-b", text_plain: "A later reply", attachments: [] },
      { message_id: "m-a", text_plain: "Please check the last column.", attachments: [] },
    ],
  };

  function serve({
    thread = () => source,
    open = () => Response.json({ session }),
    report = { allowed: false, issues: [{ code: "unfilled_gap" }] },
  } = {}) {
    const calls = [];
    bridge(async (url, init) => {
      const path = url.pathname.slice("/api/v1/mail/".length);
      const data = init.body && JSON.parse(init.body);
      calls.push({ path, data, query: Object.fromEntries(url.searchParams) });
      switch (path) {
        case "compose/models":
          return Response.json({ models: { choices: [] } });
        case "threads/a":
          return Response.json(await thread());
        case "compose/session":
          return open(data);
        case "compose/session/update":
          return Response.json({ session: { ...session, bodyMarkdown: data.body, revision: 2 } });
        case "compose/session/safety-check":
          return Response.json({ report });
        case "compose/session/schedule":
          return Response.json({ draft_id: "queued" });
        case "scheduled-sends/queued":
          assert.equal(init.method, "DELETE");
          if (init.headers.get("x-mxr-workspace") !== JSON.stringify(WORKSPACE)) {
            return Response.json({ code: "workspace_owner_required" }, { status: 409 });
          }
          return Response.json({});
        case "compose/session/save":
          return Response.json({ draft_id: "kept" });
        case "compose/session/discard":
          return Response.json({});
        default:
          throw new Error(`Unexpected request to ${path}`);
      }
    });
    return calls;
  }

  test("the split editor receives only this reply and returns edits without sending", async (t) => {
    const calls = serve();
    const { dataDirectory } = raycast.getPreferenceValues();
    t.mock.method(raycast, "getPreferenceValues", () => ({ dataDirectory }));
    let folder;
    let payload;
    let permissions;
    const body = "First line\n**明日**\n";
    nativeEditor.editReply = async (channel) => {
      folder = dirname(channel);
      permissions = statSync(folder).mode & 0o777;
      payload = await readPanel(channel);
      return { body, send: false };
    };
    const view = await render(form({ kind: "reply_all" }));
    await waitForView(() => assert.ok(payload));
    await waitForView(() => assert.equal(view.root.findAllByType("Form.TextArea").length, 1));
    assert.deepEqual(payload, {
      ...fields,
      body: "",
      replyAll: true,
      original: "Please check the last column.",
    });
    assert.equal(permissions, 0o700);
    assert.equal(existsSync(folder), false);
    assert.equal(editor(view).value.startsWith(body), true);
    assert.equal(
      calls.some(({ path }) => path.startsWith("compose/session/")),
      false,
    );
    await closeReply(view, calls);
  });

  test("the split editor shows the full HTML-only message without loading remote images", async () => {
    const calls = serve({
      thread: () => ({
        messages: source.messages,
        bodies: [
          {
            message_id: "m-a",
            text_html: '<p>Check the column.</p><script>ignored()</script><p>New totals &amp; dates</p><img src="https://tracker.example/pixel">',
            attachments: [],
          },
        ],
      }),
    });
    const view = await render(form());
    await waitForView(() => assert.ok(action(view, "Write Side by Side")));
    let input;
    nativeEditor.editReply = async (channel) => {
      input = await readPanel(channel);
      return { body: "", send: false };
    };
    await act(async () => action(view, "Write Side by Side").onAction());
    assert.equal(input.original, "Check the column.\n\nNew totals & dates");
    await closeReply(view, calls);
  });

  test("a send from the split editor uses the same checks and stops at an unfilled gap", async () => {
    const calls = serve();
    const view = await render(form());
    await waitForView(() => assert.ok(action(view, "Write Side by Side")));
    const text = "Keep the table";
    await act(async () => editor(view).onChange(text));
    let input;
    nativeEditor.editReply = async (channel) => {
      input = await readPanel(channel);
      return { body: text + " [date]", send: true };
    };
    await act(async () => action(view, "Write Side by Side").onAction());
    assert.equal(input.body, text);
    assert.equal(
      calls.find(({ path }) => path === "compose/session/update").data.body,
      text + " [date]",
    );
    assert.equal(calls.at(-1).path, "compose/session/safety-check");
    await closeReply(view, calls);
  });

  test("a checked side-by-side reply schedules the exact draft and supports Undo Send", async () => {
    const calls = serve({ report: { allowed: true, issues: [] } });
    const view = await render(form());
    await waitForView(() => assert.ok(action(view, "Write Side by Side")));
    const body = "Ready for **review**.\n";
    nativeEditor.editReply = async (channel) => {
      await readPanel(channel);
      return { body, send: true };
    };
    await act(async () => action(view, "Write Side by Side").onAction());
    const actions = calls.filter(({ path }) => path.startsWith("compose/session/"));
    assert.deepEqual(
      actions.map(({ path }) => path),
      ["compose/session/update", "compose/session/safety-check", "compose/session/schedule"],
    );
    assert.equal(actions[0].data.body, body);
    assert.equal(actions[1].data.expected_revision, 2);
    assert.equal(actions[2].data.expected_revision, 2);
    const queued = toasts().at(-1);
    assert.equal(queued.primaryAction.title, "Undo Send");
    await queued.primaryAction.onAction(queued);
    assert.equal(queued.title, "Not sent; kept as a draft in mxr");
    assert.equal(calls.at(-1).path, "scheduled-sends/queued");
    await act(async () => view.update(null));
    assert.equal(
      calls.some(({ path }) => path.endsWith("/discard")),
      false,
    );
  });

  test("a missing editor keeps the current text and clears the private channel", async () => {
    const calls = serve();
    const view = await render(form());
    await waitForView(() => assert.ok(action(view, "Write Side by Side")));
    await act(async () => editor(view).onChange("Keep this text"));
    let folder;
    nativeEditor.editReply = (channel) => {
      folder = dirname(channel);
      throw new Error("Editor unavailable");
    };
    await act(async () => action(view, "Write Side by Side").onAction());
    assert.equal(editor(view).value, "Keep this text");
    assert.equal(existsSync(folder), false);
    await closeReply(view, calls);
  });

  test("an invalid editor response cannot send or replace the reply", async () => {
    const calls = serve();
    const view = await render(form());
    await waitForView(() => assert.ok(action(view, "Write Side by Side")));
    await act(async () => editor(view).onChange("Keep this text"));
    nativeEditor.editReply = async (channel) => {
      await readPanel(channel);
      return { body: "Bad result", send: "false" };
    };
    await act(async () => action(view, "Write Side by Side").onAction());
    assert.equal(editor(view).value, "Keep this text");
    assert.equal(
      calls.some(({ path }) => path.startsWith("compose/session/")),
      false,
    );
    await closeReply(view, calls);
  });

  test("leaving Raycast during editing keeps the reply as a draft and never sends it", async () => {
    const calls = serve();
    const view = await render(form());
    await waitForView(() => assert.ok(action(view, "Write Side by Side")));
    const finished = Promise.withResolvers();
    let opened = false;
    let folder;
    nativeEditor.editReply = async (channel) => {
      folder = dirname(channel);
      await readPanel(channel);
      opened = true;
      return finished.promise;
    };
    let writing;
    await act(async () => {
      writing = action(view, "Write Side by Side").onAction();
    });
    await waitForView(() => assert.ok(opened));
    await waitForView(() => assert.equal(existsSync(folder), false));
    await act(async () => view.update(null));
    finished.resolve({ body: "Draft only", send: true });
    await writing;
    assert.deepEqual(
      calls.filter(({ path }) => path.startsWith("compose/session/")).map(({ path }) => path),
      ["compose/session/update", "compose/session/save"],
    );
    assert.equal(calls.at(-1).data.save_to_server, false);
  });

  test("Reply All previews only the selected message and never includes it in the reply", async () => {
    const calls = serve();
    const view = await render(form({ kind: "reply_all" }));
    await waitForView(() =>
      assert.match(description(view, "Original"), /“Is the table ready[?]”$/),
    );
    assert.deepEqual(calls.find(({ path }) => path === "threads/a").query, {
      focus: "m-a",
      limit: "1",
    });
    assert.deepEqual(calls.find(({ path }) => path === "compose/session").data, {
      kind: "reply_all",
      message_id: "m-a",
    });
    assert.equal(submit(view).title, "Send Reply to All");
    const text = "Check **totals** in *April*.\n![private](https://images.example/track)";
    await act(async () => editor(view).onChange(text));
    const preview = await render(view.root.findByType("Action.Push").props.target);
    const markdown = preview.root.findByType("Detail").props.markdown;
    assert.match(markdown, /\*\*totals\*\* in \*April\*/);
    assert.match(markdown, /Please check the last column/);
    assert.doesNotMatch(markdown, /A later reply|!\[private\]|\[report\]/);
    const addresses = Object.fromEntries(
      preview.root
        .findAllByType("Detail.Metadata.Label")
        .map(({ props }) => [props.title, props.text]),
    );
    assert.deepEqual(addresses, {
      To: fields.to,
      From: fields.from,
      Cc: fields.cc,
      Bcc: fields.bcc,
    });
    assert.equal(editor(view).value, text);
    assert.equal(
      calls.some(({ path }) => path.includes("mutations/") || path.includes("session/")),
      false,
    );
    await act(async () => submit(view).onSubmit());
    assert.equal(calls.find(({ path }) => path === "compose/session/update").data.body, text);
    assert.equal(calls.at(-1).path, "compose/session/safety-check");
    await closeReply(view, calls);
  });

  test("the writing space stays out of the preview and the draft", async () => {
    const calls = serve();
    const view = await render(form());
    await waitForView(() => assert.equal(view.root.findAllByType("Form.TextArea").length, 1));
    const preview = () => view.root.findByType("Action.Push").props.target.props.text;
    const space = editor(view).value;
    assert.equal(space.trim(), "");
    assert.ok(space.length > 0);
    assert.equal(preview(), "");
    await act(async () => submit(view).onSubmit());
    assert.match(editor(view).error, /Write a reply/);
    const reply = "Hi Ada,\n\nThe new totals look good.  \nAlex\n";
    await act(async () => editor(view).onChange(reply + space));
    assert.equal(preview(), reply);
    await act(async () => editor(view).onChange(""));
    assert.equal(preview(), "");
    await act(async () => editor(view).onChange(reply + space));
    assert.equal(preview(), reply);
    await act(async () => submit(view).onSubmit());
    assert.equal(calls.find(({ path }) => path === "compose/session/update").data.body, reply);
    await closeReply(view, calls);
  });

  test("replacing the reply keeps Raycast's last blank line out of the whole edit", async () => {
    const calls = serve();
    const view = await render(form());
    await waitForView(() => assert.equal(view.root.findAllByType("Form.TextArea").length, 1));
    const space = editor(view).value;
    await act(async () => editor(view).onChange("Hello Jon" + space));
    const remaining = space.slice(-1);
    const text = "A replacement\n\nI’ll follow up tomorrow.\n";
    for (const typed of ["A", "A ", text]) {
      await act(async () => editor(view).onChange(typed + remaining));
      assert.equal(view.root.findByType("Action.Push").props.target.props.text, typed);
    }
    await act(async () => editor(view).onChange("Hello Jon" + space));
    assert.equal(view.root.findByType("Action.Push").props.target.props.text, "Hello Jon");
    await act(async () => editor(view).onChange(text + remaining));
    await act(async () => submit(view).onSubmit());
    assert.equal(calls.find(({ path }) => path === "compose/session/update").data.body, text);
    await closeReply(view, calls);
  });

  test("typing at the bottom of the space adds only the typed text", async () => {
    const calls = serve();
    const view = await render(form());
    await waitForView(() => assert.equal(view.root.findAllByType("Form.TextArea").length, 1));
    const space = editor(view).value;
    const before = "The total is ";
    await act(async () => editor(view).onChange(before + space));
    await act(async () =>
      editor(view).onChange(before + space.slice(0, 4) + "£40." + space.slice(4)),
    );
    assert.equal(editor(view).value, before + "£40.");
    await act(async () => editor(view).onChange(before + space));
    await act(async () => editor(view).onChange(before + space + "£40."));
    assert.equal(editor(view).value, before + "£40.");
    await act(async () => submit(view).onSubmit());
    assert.equal(
      calls.find(({ path }) => path === "compose/session/update").data.body,
      before + "£40.",
    );
    await closeReply(view, calls);
  });

  test("editing a long reply after preview preserves the paragraphs and signature", async () => {
    const signature = "\n\n-- \nAlex";
    const calls = serve({
      open: () => Response.json({ session: { ...session, bodyMarkdown: signature } }),
    });
    const view = await render(form());
    await waitForView(() => assert.equal(view.root.findAllByType("Form.TextArea").length, 1));
    assert.ok(editor(view).value.startsWith(signature));
    assert.equal(view.root.findByType("Action.Push").props.target.props.text, signature);
    const space = editor(view).value.slice(signature.length);
    const paragraphs = Array.from({ length: 16 }, (_, i) => `Item ${i + 1} is ready for review.`);
    const text = paragraphs.join("\n\n") + signature;
    await act(async () => editor(view).onChange(text + space));
    const preview = await render(view.root.findByType("Action.Push").props.target);
    const markdown = preview.root.findByType("Detail").props.markdown;
    assert.ok(paragraphs.every((line) => markdown.includes(line)));
    await act(async () => preview.update(null));
    assert.equal(editor(view).value, text + space);
    const edited = text.replace("Item 8 is ready", "Item 8 is almost ready");
    await act(async () => editor(view).onChange(edited + space));
    await act(async () => submit(view).onSubmit());
    assert.equal(calls.find(({ path }) => path === "compose/session/update").data.body, edited);
    await closeReply(view, calls);
  });

  test("an unavailable original can be reloaded without replacing a reply", async () => {
    let thread = { messages: [source.messages[1]], bodies: [] };
    const calls = serve({ thread: () => thread });
    const view = await render(form());
    await waitForView(() => assert.ok(action(view, "Reload Original Message")));
    assert.match(description(view, "Original"), /Message unavailable$/);
    await act(async () => editor(view).onChange("My reply"));
    thread = { messages: [{ ...source.messages[0], account_id: "other" }], bodies: [] };
    await act(async () => action(view, "Reload Original Message").onAction());
    assert.match(description(view, "Original"), /Message unavailable$/);
    thread = { ...source, bodies: [] };
    await act(async () => action(view, "Reload Original Message").onAction());
    await waitForView(() =>
      assert.match(description(view, "Original"), /“Is the table ready[?]”$/),
    );
    assert.equal(editor(view).value, "My reply");
    assert.equal(calls.filter(({ path }) => path === "compose/session").length, 1);
    await closeReply(view, calls);
  });

  test("a failed reply can be retried and an empty reply stays in the editor", async () => {
    let attempt = 0;
    const pending = Promise.withResolvers();
    const calls = serve({
      open: () => (++attempt === 1 ? pending.promise : Response.json({ session })),
    });
    const view = await render(form());
    await waitForView(() => assert.equal(attempt, 1));
    assert.equal(view.root.findAllByType("Form.TextArea").length, 0);
    await act(async () => pending.resolve(Response.json({ error: "Offline" }, { status: 503 })));
    await waitForView(() => assert.ok(action(view, "Try Again")));
    assert.equal(view.root.findAllByType("Action.SubmitForm").length, 0);
    await act(async () => action(view, "Try Again").onAction());
    await waitForView(() => assert.equal(view.root.findAllByType("Form.TextArea").length, 1));
    await act(async () => editor(view).onChange("   \n"));
    await act(async () => submit(view).onSubmit());
    assert.match(editor(view).error, /Write a reply/);
    assert.equal(
      calls.some(({ path }) => path.startsWith("compose/session/")),
      false,
    );
    await act(async () => editor(view).onChange("Ready"));
    assert.equal(editor(view).error, undefined);
    await closeReply(view, calls);
  });

  test("clearing or changing a reply as the send check starts stops the submission", async () => {
    const calls = serve();
    const view = await render(form());
    await waitForView(() => assert.equal(view.root.findAllByType("Form.TextArea").length, 1));
    for (const change of ["  \n", "A different reply"]) {
      await act(async () => editor(view).onChange("Ready"));
      await act(async () => {
        const sending = submit(view).onSubmit();
        editor(view).onChange(change);
        await sending;
      });
      assert.equal(
        calls.some(({ path }) => path.startsWith("compose/session/")),
        false,
      );
      assert.match(editor(view).error, change.trim() ? /changed/ : /Write a reply/);
    }
    await act(async () => submit(view).onSubmit());
    assert.equal(
      calls.find(({ path }) => path === "compose/session/update").data.body,
      "A different reply",
    );
    await closeReply(view, calls);
  });

  test("preview respects escaped asterisks and still formats emphasis", async () => {
    const calls = serve();
    const view = await render(form());
    await waitForView(() => assert.equal(view.root.findAllByType("Form.TextArea").length, 1));
    const text = "Use \\*literal\\*, *italic*, **bold**, \\\\*two* and \\\\\\*three\\*.";
    await act(async () => editor(view).onChange(text + editor(view).value));
    const preview = await render(view.root.findByType("Action.Push").props.target);
    assert.ok(preview.root.findByType("Detail").props.markdown.includes(text));
    await act(async () => preview.update(null));
    await act(async () => submit(view).onSubmit());
    assert.equal(calls.find(({ path }) => path === "compose/session/update").data.body, text);
    await closeReply(view, calls);
  });

  test("undoing a partial deletion leaves the extra editor lines out of the reply", async () => {
    const calls = serve();
    const view = await render(form());
    await waitForView(() => assert.equal(view.root.findAllByType("Form.TextArea").length, 1));
    const space = editor(view).value;
    const text = "Hi\u2028Ada,\n\nI’ll follow up.\n";
    for (const count of [space.length, space.length - 2, space.length - 1, 1, 0, 1, space.length]) {
      await act(async () => editor(view).onChange(text + space.slice(0, count)));
      assert.equal(view.root.findByType("Action.Push").props.target.props.text, text);
    }
    await act(async () => submit(view).onSubmit());
    assert.equal(calls.find(({ path }) => path === "compose/session/update").data.body, text);
    await closeReply(view, calls);
  });
};
