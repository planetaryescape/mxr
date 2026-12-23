const assert = require("node:assert/strict");
const { test } = require("node:test");
const { createElement } = require("react");
const { act } = require("react-test-renderer");
const { waitForView } = require("./wait-for-view.cjs");
const { default: Messages } = require("../src/messages.tsx");
const { default: Inbox } = require("../src/inbox.tsx");
const { default: Archive } = require("../src/archive.tsx");
const { default: Todo } = require("../src/todo.tsx");
const { default: Now } = require("../src/now.tsx");
const { default: Updates } = require("../src/updates.tsx");

const items = (view) => view.root.findAllByType("List.Item");
const list = (view) => view.root.findByType("List").props;
const record = {
  id: "r1",
  account_id: "work",
  kind: "invoice",
  kind_label: "Invoice",
  issuer: "Acme",
};
const ledger = { records: [record], matching: 1, total: 1 };

module.exports = ({ bridge, mount, row, toasts }) => {
  test("Messages hides read conversations while the Unread filter loads", async () => {
    const next = Promise.withResolvers();
    bridge(async (url) => {
      assert.equal(url.pathname, "/api/v1/mail/people");
      const unread = url.searchParams.has("unread");
      if (unread) await next.promise;
      const person = {
        id: "1",
        account_id: "work",
        title: unread ? "Kim" : "Sam",
        topics: [],
        last_at: "2026-11-10T09:00:00Z",
        unread,
      };
      return Response.json({
        messages: { your_turn: [person], recent: [], quiet: [], pinned: [], row_count: 1 },
      });
    });
    const view = await mount(createElement(Messages));
    assert.equal(items(view)[0]?.props.title, "Sam");
    const action = view.root.findAllByType("Action").find((node) => node.props.title === "Unread");
    await act(async () => action.props.onAction());
    try {
      assert.equal(list(view).isLoading, true);
      assert.equal(items(view).length, 0);
    } finally {
      next.resolve();
    }
    await waitForView(() => assert.equal(items(view)[0]?.props.title, "Kim"));
  });

  for (const [name, Command] of [
    ["Inbox", Inbox],
    ["Records", Archive],
  ]) {
    test(`${name} hides the previous account's rows while switching accounts`, async () => {
      const next = Promise.withResolvers();
      bridge(async (url) => {
        const home = url.searchParams.get("account") === "home";
        if (home) await next.promise;
        if (url.pathname === "/api/v1/mail/records") {
          return Response.json({ ledger: home ? { records: [], matching: 0, total: 0 } : ledger });
        }
        assert.equal(url.pathname, "/api/v1/mail/mailbox");
        const rows = home ? [] : [row("t1", "Work only")];
        return Response.json({ mailbox: { groups: [{ rows }] } });
      });
      const view = await mount(createElement(Command));
      assert.equal(items(view).length, 1);
      await act(async () => list(view).searchBarAccessory.props.onChange("home"));
      try {
        assert.equal(list(view).isLoading, true);
        assert.equal(items(view).length, 0);
      } finally {
        next.resolve();
      }
      await waitForView(() => assert.equal(list(view).isLoading, false));
      assert.equal(items(view).length, 0);
    });
  }

  for (const [name, Command] of [
    ["Inbox", Inbox],
    ["Records", Archive],
  ]) {
    test(`${name} hides old search results until the new query returns`, async () => {
      const next = Promise.withResolvers();
      bridge(async (url) => {
        if (url.pathname === "/api/v1/mail/records") return Response.json({ ledger });
        if (url.pathname === "/api/v1/mail/mailbox")
          return Response.json({ mailbox: { groups: [] } });
        assert.equal(url.pathname, "/api/v1/mail/search");
        const query = url.searchParams.get("q");
        if (query === "February") await next.promise;
        return Response.json({ groups: [{ rows: [row("t1", query)] }], total: 1 });
      });
      const view = await mount(createElement(Command));
      await act(async () => list(view).onSearchTextChange("January"));
      await waitForView(() => assert.equal(items(view)[0]?.props.subtitle, "January"));
      await act(async () => list(view).onSearchTextChange("February"));
      try {
        assert.equal(list(view).isLoading, true);
        assert.equal(items(view).length, 0);
      } finally {
        next.resolve();
      }
      await waitForView(() => assert.equal(items(view)[0]?.props.subtitle, "February"));
    });
  }

  test("Records keeps a failed all-mail search visible beside matching records and can retry", async () => {
    let attempts = 0;
    bridge((url) => {
      if (url.pathname === "/api/v1/mail/records") return Response.json({ ledger });
      assert.equal(url.pathname, "/api/v1/mail/search");
      attempts++;
      if (attempts === 1) throw new Error("Unavailable");
      return Response.json({ groups: [{ rows: [row("t1", "Invoice copy")] }], total: 1 });
    });
    const view = await mount(createElement(Archive));
    await act(async () => list(view).onSearchTextChange("invoice"));
    await waitForView(() => assert.equal(list(view).isLoading, false));
    assert.equal(items(view)[0]?.props.title, "Acme");
    const error = items(view).find((node) => node.props.title === "Could not search all mail");
    assert.ok(error, "show the failed search as a row");
    await act(async () => error.findByProps({ title: "Try Again" }).props.onAction());
    await waitForView(() => assert.equal(items(view)[1]?.props.subtitle, "Invoice copy"));
    assert.equal(attempts, 2);
  });

  test("Todo puts overdue rows first and highlights their due label in red", async () => {
    bridge((url) => {
      assert.equal(url.pathname, "/api/v1/mail/todos");
      return Response.json({
        runway: {
          now: [
            {
              id: "in-time",
              account_id: "work",
              title: "Fix failed payment",
              when_label: "act now",
              overdue: false,
            },
            {
              id: "late",
              account_id: "work",
              title: "Pay levy invoice",
              when_label: "was due Sun 1 Nov",
              overdue: true,
            },
          ],
          coming_up: [],
          later: [],
          whenever: [],
          done_this_week: [],
        },
      });
    });
    const view = await mount(createElement(Todo));
    const rows = items(view);
    assert.equal(rows[0]?.props.title, "Pay levy invoice");
    assert.equal(rows[1]?.props.title, "Fix failed payment");
    const overdueTag = rows[0]?.props.accessories?.find(
      (a) => a.tag?.value === "was due Sun 1 Nov",
    );
    assert.equal(overdueTag?.tag?.color, "Red");
    const inTimeText = rows[1]?.props.accessories?.find((a) => a.text === "act now");
    assert.ok(inTimeText);
  });

  const flagged = (message_id) => ({
    message_id,
    thread_id: "t1",
    account_id: "work",
    sender_name: "Sam",
    sender_email: "sam@example.test",
    subject: "Contract",
    why: "Needs a signature today",
    level: "urgent",
    home: "messages",
    date: "2026-11-10T09:00:00Z",
  });
  const person = {
    why: "Sam asked you a question",
    row: {
      thread_id: "t1",
      message_id: "m2",
      account_id: "work",
      counterparty_name: "Sam",
      counterparty_email: "sam@example.test",
      subject: "Contract",
      since: "2026-11-10T09:00:00Z",
      overdue: false,
    },
  };
  for (const [name, people, itemId, expected] of [
    ["the People row when its conversation is also flagged", [person], "t1", "t1"],
    ["the flagged row once its conversation leaves People", [], "t1", "breakthrough-m1"],
    ["a to-do by its own id", [], "todo1", "todo1"],
  ]) {
    test(`Show in Now selects ${name}`, async () => {
      bridge((url) => {
        assert.equal(url.pathname, "/api/v1/mail/now");
        return Response.json({
          now: {
            item_count: 1,
            breakthroughs: [flagged("m1"), flagged("m2")],
            breakthrough_total: 2,
            people: { rows: people },
            due_soon: {
              todos: [
                {
                  why: "Due today",
                  todo: { id: "todo1", account_id: "work", title: "Sign", when_label: "today" },
                },
              ],
            },
            coming_up: [],
          },
        });
      });
      const view = await mount(createElement(Now, { launchContext: { itemId } }));
      await waitForView(() => assert.equal(items(view).length, 3 + people.length));
      const ids = items(view).map((node) => node.props.id);
      assert.equal(new Set(ids).size, ids.length);
      assert.equal(list(view).selectedItemId, expected);
      assert.ok(ids.includes(expected));
    });
  }

  test("Dismiss Alert says so when the alert could not be dismissed", async () => {
    bridge((url) => {
      if (url.pathname === "/api/v1/mail/now/breakthroughs/dismiss")
        return Response.json({ error: "Store is busy", code: "internal" }, { status: 500 });
      assert.equal(url.pathname, "/api/v1/mail/now");
      return Response.json({
        now: {
          item_count: 0,
          breakthroughs: [flagged("m1")],
          breakthrough_total: 1,
          people: { rows: [] },
          due_soon: { todos: [] },
          coming_up: [],
        },
      });
    });
    const view = await mount(createElement(Now, {}));
    await waitForView(() => assert.equal(items(view).length, 1));
    const action = items(view)[0]
      .findAllByType("Action")
      .find((node) => node.props.title === "Dismiss Alert");
    await act(async () => action.props.onAction());
    assert.equal(toasts().at(-1).style, "Failure");
    assert.equal(toasts().at(-1).title, "Alert not dismissed");
  });

  test("Notices offers Let Go of This Digest only on mail in the digest", async () => {
    const line = (id, source_name) => ({
      id,
      account_id: "work",
      source_name,
      sender_email: "bot@example.test",
      fact: "Run failed",
      count: 1,
      latest_at: "2026-11-10T09:00:00Z",
      latest_thread_id: id,
      thread_ids: [id],
    });
    bridge((url) => {
      assert.equal(url.pathname, "/api/v1/mail/updates");
      return Response.json({
        digest: {
          needs_a_look: [],
          changed: [],
          routine: [line("old", "In digest")],
          since: { label: "Since 9:00", lines: [line("new", "New arrival")] },
        },
      });
    });
    const view = await mount(createElement(Updates));
    await waitForView(() => assert.equal(items(view).length, 2));
    const actions = (title) =>
      items(view)
        .find((node) => node.props.title === title)
        .findAllByType("Action")
        .map((node) => node.props.title);
    assert.ok(actions("In digest").includes("Let Go of This Digest"));
    assert.ok(!actions("New arrival").includes("Let Go of This Digest"));
    assert.ok(actions("New arrival").includes("Done Here"));
  });
};
