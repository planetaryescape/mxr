const assert = require("node:assert/strict");
const { test } = require("node:test");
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

module.exports = ({ bridge, render, row }) => {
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

  function serve({ thread = () => source, open = () => Response.json({ session }) } = {}) {
    const calls = [];
    bridge(async (url, init) => {
      const path = url.pathname.slice("/api/v1/mail/".length);
      const data = init.body && JSON.parse(init.body);
      calls.push({ path, data, query: Object.fromEntries(url.searchParams) });
      switch (path) {
        case "archive-operations/workspace":
          return Response.json({ workspace: { workspace_id: "work" } });
        case "compose/models":
          return Response.json({ models: { choices: [] } });
        case "threads/a":
          return Response.json(await thread());
        case "compose/session":
          return open(data);
        case "compose/session/update":
          return Response.json({ session: { ...session, bodyMarkdown: data.body, revision: 2 } });
        case "compose/session/safety-check":
          return Response.json({ report: { allowed: false, issues: [{ code: "unfilled_gap" }] } });
        case "compose/session/discard":
          return Response.json({});
        default:
          throw new Error(`Unexpected request to ${path}`);
      }
    });
    return calls;
  }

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
