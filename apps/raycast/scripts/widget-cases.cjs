const assert = require("node:assert/strict");
const { test } = require("node:test");
const { createElement } = require("react");
const { act, create } = require("react-test-renderer");
const { waitForView } = require("./wait-for-view.cjs");

const person = (id, name) => ({
  row: {
    lane: "owed",
    thread_id: id,
    account_id: "work",
    counterparty_name: name,
    counterparty_email: "private@example.test",
    subject: "Private discussion",
    since: "2026-12-10T09:30:00Z",
  },
  why: "Private reason",
});
const task = {
  todo: {
    id: "todo_123",
    title: "Send private proposal",
    person_label: "Ada asked",
    when_label: "act by Tuesday",
  },
  why: "act by Tuesday",
};
const now = {
  first_run: { complete: true },
  people: { total: 14, rows: [person("t1", "Ada"), person("t2", "Lin")] },
  due_soon: { total: 5, todos: [task] },
  updates: { message_count: 32, headline: "Private digest" },
};
const clear = {
  first_run: { complete: true },
  people: { total: 0, rows: [] },
  due_soon: { total: 0, todos: [] },
};
const template = (name) => {
  const host =
    (type) =>
    ({ children, actions, ...props }) =>
      createElement(type, props, actions, children);
  return Object.assign(host(name), { Item: host(`${name}.Item`) });
};

module.exports = ({ bridge, mount, mounted, raycast, toasts }) => {
  raycast.Widget = {
    List: template("Widget.List"),
    EmptyState: "Widget.EmptyState",
  };
  raycast.launchCommand = async () => {};
  raycast.openExtensionPreferences = async () => {};

  const { default: Overview } = require("../src/widgets/mail-overview.tsx");
  const { default: YourTurn } = require("../src/widgets/your-turn.tsx");
  const { default: DueSoon } = require("../src/widgets/due-soon.tsx");
  const { default: Now } = require("../src/now.tsx");
  const cards = [Overview, YourTurn, DueSoon];
  const items = (view) => view.root.findAllByType("Widget.List.Item");
  const empty = (view) => view.root.findByType("Widget.EmptyState").props.title;
  const primary = (item) => item.findAllByType("Action")[0].props.onAction();
  const root = (view) => view.root.findByType("Widget.List");
  async function render(Card) {
    let view;
    await act(async () => {
      view = create(createElement(Card));
    });
    mounted.push(view);
    return view;
  }
  const ready = (view) => waitForView(() => assert.equal(root(view).props.isLoading, false));

  test("the overview uses full totals, reads only Now and opens each native command on request", async (t) => {
    const calls = [];
    const launch = t.mock.method(raycast, "launchCommand");
    const gate = Promise.withResolvers();
    bridge(async (url, init) => {
      calls.push([url.pathname, init.method]);
      await gate.promise;
      return Response.json({ now });
    });
    const view = await render(Overview);
    assert.equal(root(view).props.isLoading, true);
    gate.resolve();
    await ready(view);
    assert.deepEqual(calls, [["/api/v1/mail/now", "GET"]]);
    assert.equal(launch.mock.callCount(), 0);
    assert.deepEqual(
      items(view).map((item) => item.props.accessories[0].text),
      ["14", "5", "32"],
    );
    for (const item of [root(view), ...items(view)]) await primary(item);
    assert.deepEqual(
      launch.mock.calls.map(({ arguments: [options] }) => options.name),
      ["now", "messages", "todo", "updates"],
    );
    assert.doesNotMatch(JSON.stringify(view.toJSON()), /Ada|private|Lin\b/i);
  });

  test("the overview waits for the first scan before showing a zero count", async () => {
    const partial = { ...now, due_soon: clear.due_soon };
    let complete = false;
    bridge(async () => Response.json({ now: { ...partial, first_run: { complete } } }));
    const view = await render(Overview);
    await ready(view);
    const counts = () => items(view).map((item) => item.props.accessories[0].text);
    assert.deepEqual(counts(), ["14", "Sorting", "32"]);
    complete = true;
    const refresh = root(view)
      .findAllByType("Action")
      .find((action) => action.props.title === "Refresh");
    await act(async () => refresh.props.onAction());
    await ready(view);
    assert.deepEqual(counts(), ["14", "0", "32"]);
  });

  for (const [Card, preference, title, id] of [
    [YourTurn, "showNames", "Lin", "t2"],
    [DueSoon, "showTaskTitles", task.todo.title, task.todo.id],
  ]) {
    test(`${preference} is opt-in and its row opens the matching item in Now`, async (t) => {
      bridge(async () => Response.json({ now }));
      const launch = t.mock.method(raycast, "launchCommand");
      const hidden = await render(Card);
      await ready(hidden);
      assert.doesNotMatch(JSON.stringify(hidden.toJSON()), /Ada|private|Lin\b/i);
      const prefs = raycast.getPreferenceValues();
      t.mock.method(raycast, "getPreferenceValues", () => ({ ...prefs, [preference]: true }));
      const shown = await render(Card);
      await ready(shown);
      const selected = items(shown).find((item) => item.props.title === title);
      assert.ok(selected);
      assert.equal(selected.props.id, id);
      assert.equal(launch.mock.callCount(), 0);
      await primary(selected);
      const [launchOptions] = launch.mock.calls[0].arguments;
      assert.deepEqual(launchOptions, {
        name: "now",
        type: raycast.LaunchType.UserInitiated,
        context: { itemId: id },
      });
      const command = await mount(createElement(Now, { launchContext: launchOptions.context }));
      assert.equal(command.root.findByType("List").props.selectedItemId, id);
      const rows = command.root.findAllByType("List.Item").filter((row) => row.props.id === id);
      assert.equal(rows.length, 1);
      if (Card === DueSoon) {
        assert.equal(rows[0].props.subtitle, task.todo.person_label);
        assert.equal(rows[0].props.accessories.at(-1).text, task.todo.when_label);
      }
    });
  }

  test("widgets finish loading offline, retry without toasts and distinguish empty mail", async () => {
    let offline = true;
    bridge(async () => {
      if (offline) return new Response("Private server error", { status: 503 });
      return Response.json({ now: clear });
    });
    for (const Card of cards) {
      offline = true;
      const view = await render(Card);
      await ready(view);
      assert.match(empty(view), /unavailable|could not|couldn’t/i);
      assert.doesNotMatch(JSON.stringify(view.toJSON()), /Private server error/);
      offline = false;
      await act(async () => primary(root(view)));
      await ready(view);
      assert.match(empty(view), /no |nothing|clear/i);
      assert.equal(items(view).length, 0);
    }
    assert.deepEqual(toasts(), []);
  });

  test("a failed refresh drops sender names and a retry reports first sync", async (t) => {
    const prefs = raycast.getPreferenceValues();
    t.mock.method(raycast, "getPreferenceValues", () => ({ ...prefs, showNames: true }));
    const replies = [
      Response.json({ now }),
      new Response("Private error", { status: 503 }),
      Response.json({ now: { ...clear, first_run: { complete: false } } }),
    ];
    bridge(async () => replies.shift());
    const view = await render(YourTurn);
    await ready(view);
    assert.equal(items(view)[0].props.title, "Ada");
    const refresh = root(view)
      .findAllByType("Action")
      .find((action) => action.props.title === "Refresh");
    await act(async () => refresh.props.onAction());
    await ready(view);
    assert.equal(items(view).length, 0);
    assert.match(empty(view), /unavailable/i);
    assert.doesNotMatch(JSON.stringify(view.toJSON()), /Ada|private/i);
    await act(async () => primary(root(view)));
    await ready(view);
    assert.equal(empty(view), "Sorting mail");
    assert.deepEqual(toasts(), []);
  });
};
