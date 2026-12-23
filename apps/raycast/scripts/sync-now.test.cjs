const { mkdtempSync, readFileSync, rmSync, writeFileSync } = require("node:fs");
const { tmpdir } = require("node:os");
const { join } = require("node:path");
const { after, afterEach, beforeEach, test } = require("node:test");
const { setTimeout: delay } = require("node:timers/promises");
const assert = require("node:assert/strict");
const Module = require("node:module");
const React = require("react");
const ts = require("typescript");
const { WORKSPACE_PATH, workspaceReply } = require("./workspace-stub.cjs");

const dataDirectory = mkdtempSync(join(tmpdir(), "mxr-sync-now-tests-"));
writeFileSync(join(dataDirectory, "bridge-port"), "42772");
after(() => rmSync(dataDirectory, { recursive: true, force: true }));

for (const extension of [".ts", ".tsx"]) {
  require.extensions[extension] = (loaded, filename) => {
    const { outputText } = ts.transpileModule(readFileSync(filename, "utf8"), {
      compilerOptions: {
        module: ts.ModuleKind.CommonJS,
        target: ts.ScriptTarget.ES2022,
        esModuleInterop: true,
        jsx: ts.JsxEmit.ReactJSX,
      },
      fileName: filename,
    });
    loaded._compile(outputText, filename);
  };
}

function host(name, statics = {}) {
  const component = (props) => React.createElement(name, props);
  return Object.assign(component, statics);
}

const metadata = (prefix) =>
  host(`${prefix}.Metadata`, {
    Label: host(`${prefix}.Metadata.Label`),
    Separator: host(`${prefix}.Metadata.Separator`),
    TagList: host(`${prefix}.Metadata.TagList`, { Item: host(`${prefix}.Metadata.TagList.Item`) }),
  });

const ListItem = ({ detail, actions, ...props }) =>
  React.createElement("List.Item", props, detail, actions);
ListItem.Detail = host("List.Item.Detail", { Metadata: metadata("List.Item.Detail") });
const EmptyView = ({ actions, ...props }) => React.createElement("List.EmptyView", props, actions);
const ListView = ({ actions, searchBarAccessory, children, ...props }) =>
  React.createElement(
    "List",
    { ...props, searchBarAccessory },
    searchBarAccessory,
    actions,
    children,
  );
ListView.Dropdown = host("List.Dropdown", {
  Item: host("List.Dropdown.Item"),
  Section: host("List.Dropdown.Section"),
});
ListView.EmptyView = EmptyView;
ListView.Item = ListItem;
ListView.Section = host("List.Section");

const DetailView = ({ metadata: panel, actions, ...props }) =>
  React.createElement("Detail", props, panel, actions);
DetailView.Metadata = metadata("Detail");

const FormView = ({ actions, children, ...props }) =>
  React.createElement("Form", props, children, actions);
FormView.TextArea = host("Form.TextArea");
FormView.Description = host("Form.Description");
FormView.Separator = host("Form.Separator");
FormView.LinkAccessory = host("Form.LinkAccessory");

const cacheNamespaces = new Map();
function cacheBucket(namespace = "") {
  let bucket = cacheNamespaces.get(namespace);
  if (!bucket) {
    bucket = { store: new Map(), listeners: new Set() };
    cacheNamespaces.set(namespace, bucket);
  }
  return bucket;
}
class Cache {
  constructor(options) {
    this.namespace = options?.namespace ?? "";
  }
  get(key) {
    return cacheBucket(this.namespace).store.get(key);
  }
  set(key, value) {
    const bucket = cacheBucket(this.namespace);
    bucket.store.set(key, value);
    for (const listener of bucket.listeners) listener(key, value);
  }
  has(key) {
    return cacheBucket(this.namespace).store.has(key);
  }
  remove(key) {
    const bucket = cacheBucket(this.namespace);
    const removed = bucket.store.delete(key);
    for (const listener of bucket.listeners) listener(key, undefined);
    return removed;
  }
  subscribe = (listener) => {
    const bucket = cacheBucket(this.namespace);
    bucket.listeners.add(listener);
    return () => {
      bucket.listeners.delete(listener);
    };
  };
}

let toasts = [];
let huds = [];
const names = new Proxy({}, { get: (_, name) => String(name) });
const raycast = {
  Action: host("Action", {
    Push: host("Action.Push"),
    SubmitForm: host("Action.SubmitForm"),
    OpenInBrowser: host("Action.OpenInBrowser"),
    CopyToClipboard: host("Action.CopyToClipboard"),
  }),
  ActionPanel: host("ActionPanel", {
    Section: host("ActionPanel.Section"),
    Submenu: host("ActionPanel.Submenu"),
  }),
  Alert: { ActionStyle: names },
  Cache,
  Color: names,
  Detail: DetailView,
  Form: FormView,
  useNavigation: () => ({ pop: () => undefined }),
  Icon: names,
  LaunchType: names,
  List: ListView,
  Toast: { Style: names },
  confirmAlert: async () => false,
  environment: { appearance: "dark", launchType: "userInitiated" },
  getPreferenceValues: () => ({ dataDirectory, replyEditor: "form" }),
  showHUD: async (text) => {
    huds.push(text);
  },
  showToast: async (options = {}) => {
    const toast = {
      ...options,
      hidden: false,
      hide: async () => {
        toast.hidden = true;
      },
    };
    toasts.push(toast);
    return toast;
  },
};

const nativeEditor = {};
const loadModule = Module._load;
Module._load = function (request, parent, isMain) {
  if (request === "swift:../../ReplyComposer") return nativeEditor;
  if (request === "@raycast/api") return raycast;
  return loadModule.call(this, request, parent, isMain);
};

const consoleError = console.error;
console.error = (...args) => {
  if (!String(args[0]).includes("react-test-renderer is deprecated")) consoleError(...args);
};
globalThis.IS_REACT_ACT_ENVIRONMENT = true;
const { act, create } = require("react-test-renderer");
const { waitForView } = require("./wait-for-view.cjs");

const { default: Inbox } = require("../src/inbox.tsx");
const { default: Now } = require("../src/now.tsx");
const { default: Messages } = require("../src/messages.tsx");
const { default: Todo } = require("../src/todo.tsx");
const { default: Updates } = require("../src/updates.tsx");
const { default: Reading } = require("../src/reading.tsx");
const { default: Archive } = require("../src/archive.tsx");
const { default: syncNowCommand } = require("../src/sync-now.ts");
const { ThreadDetail } = require("../src/components/ThreadDetail.tsx");
const { syncMailNow } = require("../src/bridge/mail.ts");
const { resetSessionTarget } = require("../src/bridge/client.ts");
const { keyFor } = require("../src/components/keys.ts");

const when = "2026-11-10T09:00:00Z";
const row = (id, subject) => ({
  id: `m-${id}`,
  account_id: "work",
  thread_id: id,
  sender: "Ada Lovelace",
  sender_detail: "ada@example.test",
  subject,
  snippet: "Body",
  date: when,
  unread: true,
  starred: false,
  has_attachments: false,
  message_count: 1,
});

const originalFetch = global.fetch;
const mounted = [];

beforeEach(() => {
  toasts = [];
  huds = [];
  cacheNamespaces.clear();
  resetSessionTarget();
});

afterEach(async () => {
  await act(async () => mounted.splice(0).forEach((view) => view.unmount()));
  global.fetch = originalFetch;
});

async function render(element) {
  let view;
  await act(async () => {
    view = create(element);
  });
  mounted.push(view);
  return view;
}

async function mount(element) {
  const view = await render(element);
  await waitForView(() => {
    assert.ok(syncActions(view).length, "Sync Now is available");
    assert.equal(
      view.root.findAll((node) => node.props.isLoading === true).length,
      0,
      "initial load finished",
    );
  });
  return view;
}

function bridge(handler) {
  global.fetch = async (input, init = {}) => {
    const url = new URL(input);
    if (url.pathname === "/api/v1/auth/local-token") return Response.json({ token: "test-token" });
    if (url.pathname === WORKSPACE_PATH) return workspaceReply();
    if (url.pathname === "/api/v1/platform/accounts") {
      return Response.json({
        accounts: [
          { account_id: "work", key: "work", email: "me@work.test", name: "Work", enabled: true },
        ],
      });
    }
    return handler(url, init);
  };
}

const syncActions = (view) =>
  view.root.findAll((node) => node.type === "Action" && node.props.title === "Sync Now");

require("./mail-list-cases.cjs")({ bridge, mount, row, toasts: () => toasts });
require("./reply-cases.cjs")({ bridge, render, row, nativeEditor, raycast, toasts: () => toasts });
require("./widget-cases.cjs")({ bridge, mount, mounted, raycast, toasts: () => toasts });

test("a custom data folder without a valid port never contacts the default mailbox", async () => {
  const port = join(dataDirectory, "bridge-port");
  const urls = [];
  global.fetch = async (url) => {
    urls.push(url);
    throw new Error("unexpected request");
  };
  try {
    rmSync(port);
    await assert.rejects(syncMailNow(), /data folder/);
    writeFileSync(port, "65536");
    await assert.rejects(syncMailNow(), /data folder/);
    assert.deepEqual(urls, []);
  } finally {
    writeFileSync(port, "42772");
  }
});

test("a mailbox that fails to load shows an error and can retry without reopening", async () => {
  let offline = true;
  bridge((url) => {
    assert.equal(url.pathname, "/api/v1/mail/mailbox");
    if (offline) throw new Error("Unavailable");
    const rows = [row("t1", "Back online")];
    return Response.json({ mailbox: { groups: [{ rows }], counts: { total: 1 } } });
  });
  const view = await mount(React.createElement(Inbox));
  const failure = view.root.findByType("List.EmptyView");
  assert.equal(failure.props.title, "Could not load mail");
  assert.match(failure.props.description, /mxr is not running/);
  offline = false;
  await act(async () => failure.findByProps({ title: "Try Again" }).props.onAction());
  await waitForView(() =>
    assert.equal(view.root.findAllByType("List.Item")[0]?.props.subtitle, "Back online"),
  );
  assert.ok([...cacheNamespaces.values()].every((bucket) => !bucket.store.size));
});

test("Inbox Sync Now triggers global sync, polls until done, and refreshes new mail", async () => {
  let synced = false;
  let syncCalls = 0;
  let statusPolls = 0;
  bridge((url, init) => {
    if (url.pathname === "/api/v1/mail/mailbox") {
      const rows = synced
        ? [row("t2", "Fresh arrival"), row("t1", "Older mail")]
        : [row("t1", "Older mail")];
      return Response.json({ mailbox: { groups: [{ rows }], counts: { total: rows.length } } });
    }
    if (url.pathname === "/api/v1/mail/sync/all") {
      assert.equal(init.method, "POST");
      syncCalls++;
      return Response.json({
        results: [{ account_id: "work", account_name: "Work", result: "started" }],
      });
    }
    if (url.pathname === "/api/v1/mail/sync/status") {
      statusPolls++;
      if (statusPolls === 1) {
        return Response.json({ sync: { sync_in_progress: true } });
      }
      synced = true;
      return Response.json({ sync: { sync_in_progress: false } });
    }
    throw new Error(`Unexpected bridge request: ${url.pathname}`);
  });

  const view = await mount(React.createElement(Inbox));
  assert.deepEqual(
    view.root.findAllByType("List.Item").map((item) => item.props.subtitle),
    ["Older mail"],
  );

  const action = syncActions(view)[0];
  assert.deepEqual(action.props.shortcut, keyFor("mail.sync"));

  await act(async () => {
    action.props.onAction();
    action.props.onAction();
  });
  await waitForView(() => {
    assert.equal(syncCalls, 1, "a second press while syncing does not start a duplicate sync");
    assert.equal(statusPolls, 2);
    assert.deepEqual(
      view.root.findAllByType("List.Item").map((item) => item.props.subtitle),
      ["Fresh arrival", "Older mail"],
    );
    assert.equal(toasts.at(-1).style, "Success");
    assert.equal(toasts.at(-1).title, "Mail synced");
  });
});

test("an empty Inbox still offers Sync Now and loads mail after sync", async () => {
  let synced = false;
  bridge((url) => {
    if (url.pathname === "/api/v1/mail/mailbox") {
      const rows = synced ? [row("t1", "First message")] : [];
      return Response.json({ mailbox: { groups: [{ rows }], counts: { total: rows.length } } });
    }
    if (url.pathname === "/api/v1/mail/sync/all") {
      return Response.json({
        results: [{ account_id: "work", account_name: "Work", result: "started" }],
      });
    }
    if (url.pathname === "/api/v1/mail/sync/status") {
      synced = true;
      return Response.json({ sync: { sync_in_progress: false } });
    }
    throw new Error(`Unexpected bridge request: ${url.pathname}`);
  });

  const view = await mount(React.createElement(Inbox));
  const emptyView = view.root.findByType("List.EmptyView");
  const action = emptyView.find(
    (node) => node.type === "Action" && node.props.title === "Sync Now",
  );
  await act(async () => action.props.onAction());
  await waitForView(() => {
    assert.deepEqual(
      view.root.findAllByType("List.Item").map((item) => item.props.subtitle),
      ["First message"],
    );
    assert.equal(toasts.at(-1).title, "Mail synced");
  });
});

test("partial sync refreshes finished accounts immediately and reports the failing account", async () => {
  let inboxFetches = 0;
  let personalPolls = 0;
  bridge((url) => {
    if (url.pathname === "/api/v1/mail/mailbox") {
      inboxFetches++;
      return Response.json({
        mailbox: { groups: [{ rows: [row("t1", "Hello")] }], counts: { total: 1 } },
      });
    }
    if (url.pathname === "/api/v1/mail/sync/all") {
      return Response.json({
        results: [
          { account_id: "work", account_name: "Work", result: "started" },
          { account_id: "personal", account_name: "Personal", result: "joined" },
        ],
      });
    }
    if (url.pathname === "/api/v1/mail/sync/status") {
      const id = url.searchParams.get("account_id");
      if (id === "work") return Response.json({ sync: { sync_in_progress: false } });
      personalPolls++;
      if (personalPolls === 1) return Response.json({ sync: { sync_in_progress: true } });
      return Response.json({ sync: { sync_in_progress: false, last_error: "Auth expired" } });
    }
    throw new Error(`Unexpected bridge request: ${url.pathname}`);
  });

  const view = await mount(React.createElement(Inbox));
  const before = inboxFetches;
  await act(async () => syncActions(view)[0].props.onAction());
  await waitForView(() => {
    assert.ok(inboxFetches >= before + 2, "revalidates after fast account and again at end");
    assert.equal(toasts.at(-1).style, "Failure");
    assert.equal(toasts.at(-1).title, "Some accounts could not sync");
    assert.match(toasts.at(-1).message, /Personal: Auth expired/);
  });
});

test("old daemon 404 tells the user to update mxr", async () => {
  bridge((url) => {
    if (url.pathname === "/api/v1/mail/mailbox") {
      return Response.json({
        mailbox: { groups: [{ rows: [row("t1", "Hello")] }], counts: { total: 1 } },
      });
    }
    if (url.pathname === "/api/v1/mail/sync/all") {
      return new Response(JSON.stringify({ error: "Not Found" }), { status: 404 });
    }
    throw new Error(`Unexpected bridge request: ${url.pathname}`);
  });

  const view = await mount(React.createElement(Inbox));
  await act(async () => syncActions(view)[0].props.onAction());
  await waitForView(() => {
    assert.equal(toasts.at(-1).style, "Failure");
    assert.equal(toasts.at(-1).title, "Sync failed");
    assert.match(toasts.at(-1).message, /Update mxr to the latest version/);
  });
});

test("syncMailNow reports still_running instead of failing when sync outlives the wait", async () => {
  bridge((url) => {
    if (url.pathname === "/api/v1/mail/sync/all") {
      return Response.json({
        results: [{ account_id: "work", account_name: "Work", result: "started" }],
      });
    }
    if (url.pathname === "/api/v1/mail/sync/status") {
      return Response.json({ sync: { sync_in_progress: true } });
    }
    throw new Error(`Unexpected bridge request: ${url.pathname}`);
  });

  const result = await syncMailNow({ timeoutMs: 40 });
  assert.equal(result.outcome, "still_running");
  assert.equal(result.pendingCount, 1);
  assert.deepEqual(result.failures, []);
});

test("a status poll that times out after sync starts reports still_running", async (t) => {
  const schedule = global.setTimeout;
  t.mock.method(global, "setTimeout", (run, ms, ...args) =>
    schedule(run, ms === 20_000 ? 50 : ms, ...args),
  );
  let timedOut = 0;
  bridge(async (url, init) => {
    if (url.pathname === "/api/v1/mail/sync/all") {
      return Response.json({
        results: [{ account_id: "work", account_name: "Work", result: "started" }],
      });
    }
    if (url.pathname === "/api/v1/mail/sync/status") {
      await new Promise((resolve) => init.signal.addEventListener("abort", resolve));
      timedOut++;
      init.signal.throwIfAborted();
    }
    throw new Error(`Unexpected bridge request: ${url.pathname}`);
  });

  const result = await syncMailNow({ timeoutMs: 600 });
  assert.ok(timedOut > 1, "a timed-out poll is retried");
  assert.equal(result.outcome, "still_running");
  assert.equal(result.pendingCount, 1);
  assert.deepEqual(result.failures, []);
});

test("a daemon that stops answering after sync starts still reports a failure", async () => {
  bridge((url) => {
    if (url.pathname === "/api/v1/mail/sync/all") {
      return Response.json({
        results: [{ account_id: "work", account_name: "Work", result: "started" }],
      });
    }
    if (url.pathname === "/api/v1/mail/sync/status") throw new TypeError("fetch failed");
    throw new Error(`Unexpected bridge request: ${url.pathname}`);
  });

  await assert.rejects(syncMailNow(), /mxr is not running/);
});

test("Sync Now in the thread reader refreshes the thread and its one-time codes", async () => {
  const requests = { thread: 0, codes: 0 };
  bridge((url) => {
    if (url.pathname === "/api/v1/mail/threads/t1") {
      requests.thread++;
      return Response.json({
        thread: { id: "t1", account_id: "work", subject: "Subject", message_count: 1 },
        messages: [row("t1", "Subject")],
        bodies: [{ message_id: "m-t1", text_plain: "Body", attachments: [] }],
      });
    }
    if (url.pathname === "/api/v1/mail/codes") {
      requests.codes++;
      return Response.json({ codes: [] });
    }
    if (url.pathname === "/api/v1/mail/mutations/read") return Response.json({});
    if (url.pathname === "/api/v1/mail/sync/all") {
      return Response.json({
        results: [{ account_id: "work", account_name: "Work", result: "started" }],
      });
    }
    if (url.pathname === "/api/v1/mail/sync/status") {
      return Response.json({ sync: { sync_in_progress: false } });
    }
    throw new Error(`Unexpected bridge request: ${url.pathname}`);
  });

  const view = await mount(
    React.createElement(ThreadDetail, { threadId: "t1", webPath: "/m/inbox/t1" }),
  );
  const before = { ...requests };
  await act(async () => {
    void syncActions(view)[0].props.onAction();
  });
  await waitForView(() => {
    assert.ok(requests.thread > before.thread, "thread reloads after sync");
    assert.ok(requests.codes > before.codes, "one-time codes reload after sync");
  });
});

test("one account's failed status poll keeps the other accounts' results", async () => {
  bridge((url) => {
    if (url.pathname === "/api/v1/mail/sync/all") {
      return Response.json({
        results: [
          { account_id: "work", account_name: "Work", result: "started" },
          { account_id: "home", account_name: "Home", result: "started" },
        ],
      });
    }
    if (url.pathname === "/api/v1/mail/sync/status") {
      if (url.searchParams.get("account_id") === "home") {
        return Response.json({ error: "account not found" }, { status: 404 });
      }
      return Response.json({ sync: { sync_in_progress: false } });
    }
    throw new Error(`Unexpected bridge request: ${url.pathname}`);
  });

  const result = await syncMailNow();
  assert.equal(result.outcome, "partial");
  assert.equal(result.syncedCount, 1);
  assert.deepEqual(result.failures, ["Home: account not found"]);
});

test("a failed sync still reloads the view, since a failed account can store mail first", async () => {
  let mailboxRequests = 0;
  bridge((url) => {
    if (url.pathname === "/api/v1/mail/mailbox") {
      mailboxRequests++;
      return Response.json({
        mailbox: { groups: [{ rows: [row("t1", "Hello")] }], counts: { total: 1 } },
      });
    }
    if (url.pathname === "/api/v1/mail/sync/all") {
      return Response.json({
        results: [{ account_id: "work", account_name: "Work", result: "started" }],
      });
    }
    if (url.pathname === "/api/v1/mail/sync/status") {
      return Response.json({ sync: { sync_in_progress: false, last_error: "index failed" } });
    }
    throw new Error(`Unexpected bridge request: ${url.pathname}`);
  });

  const view = await mount(React.createElement(Inbox));
  const before = mailboxRequests;
  await act(async () => {
    void syncActions(view)[0].props.onAction();
  });
  await waitForView(() => {
    assert.ok(mailboxRequests > before, "the list reloads after a failed sync");
    assert.equal(toasts.at(-1).title, "Sync failed");
    assert.equal(toasts.at(-1).message, "Work: index failed");
  });
});

test("Sync Now reloads the open reading pane in the view that ran it", async () => {
  let threadRequests = 0;
  bridge((url) => {
    if (url.pathname === "/api/v1/mail/mailbox") {
      return Response.json({
        mailbox: { groups: [{ rows: [row("t1", "Hello")] }], counts: { total: 1 } },
      });
    }
    if (url.pathname === "/api/v1/mail/threads/t1") {
      threadRequests++;
      return Response.json({
        thread: { id: "t1", account_id: "work", subject: "Hello", message_count: 1 },
        messages: [row("t1", "Hello")],
        bodies: [{ message_id: "m-t1", text_plain: "Body", attachments: [] }],
      });
    }
    if (url.pathname === "/api/v1/mail/sync/all") {
      return Response.json({
        results: [{ account_id: "work", account_name: "Work", result: "started" }],
      });
    }
    if (url.pathname === "/api/v1/mail/sync/status") {
      return Response.json({ sync: { sync_in_progress: false } });
    }
    throw new Error(`Unexpected bridge request: ${url.pathname}`);
  });

  const view = await mount(React.createElement(Inbox));
  await act(async () => view.root.findByType("List").props.onSelectionChange("t1"));
  const paneAction = view.root.find(
    (node) => node.type === "Action" && /Reading Pane$/.test(node.props.title ?? ""),
  );
  await act(async () => paneAction.props.onAction());
  await waitForView(() =>
    assert.ok(threadRequests > 0, "the open pane loads the selected conversation"),
  );
  const before = threadRequests;

  await act(async () => {
    void syncActions(view)[0].props.onAction();
  });
  await waitForView(() => {
    assert.ok(threadRequests > before, "the open pane reloads after sync");
  });
});

test("unmounting a view while syncing aborts polling cleanly", async () => {
  let statusPolls = 0;
  bridge(async (url, init) => {
    if (url.pathname === "/api/v1/mail/mailbox") {
      return Response.json({
        mailbox: { groups: [{ rows: [row("t1", "Hello")] }], counts: { total: 1 } },
      });
    }
    if (url.pathname === "/api/v1/mail/sync/all") {
      return Response.json({
        results: [{ account_id: "work", account_name: "Work", result: "started" }],
      });
    }
    if (url.pathname === "/api/v1/mail/sync/status") {
      statusPolls++;
      await delay(500, undefined, { signal: init.signal });
      return Response.json({ sync: { sync_in_progress: true } });
    }
    throw new Error(`Unexpected bridge request: ${url.pathname}`);
  });

  const view = await mount(React.createElement(Inbox));
  await act(async () => {
    void syncActions(view)[0].props.onAction();
  });
  await waitForView(() => assert.equal(statusPolls, 1));
  await act(async () => view.unmount());
  mounted.pop();
  await waitForView(() => assert.equal(toasts.at(-1).hidden, true));
  assert.equal(statusPolls, 1);
});

test("every mode view and ThreadDetail exposes Sync Now with the mail.sync shortcut", async () => {
  const routes = {
    "/api/v1/mail/now": {
      now: {
        header: "Now",
        item_count: 0,
        empty_state: "Nothing needs you",
        people: { rows: [] },
        due_soon: { todos: [] },
        coming_up: [],
      },
    },
    "/api/v1/mail/people": {
      messages: {
        your_turn: [],
        pinned: [],
        recent: [],
        quiet: [],
        recent_total: 0,
        quiet_total: 0,
        row_count: 0,
      },
    },
    "/api/v1/mail/todos": {
      runway: { now: [], coming_up: [], later: [], whenever: [], empty_state: "All clear" },
    },
    "/api/v1/mail/updates": {
      digest: { needs_a_look: [], changed: [], routine: [], empty_state: "Quiet" },
    },
    "/api/v1/mail/reading": {
      edition: { bands: [], later: [], later_count: 0, empty: { line: "Nothing to read" } },
    },
    "/api/v1/mail/records": {
      ledger: { records: [], matching: 0, total: 0, empty_state: "No records" },
    },
    "/api/v1/mail/threads/t1": {
      thread: { id: "t1", account_id: "work", subject: "Subject", message_count: 1 },
      messages: [row("t1", "Subject")],
      bodies: [{ message_id: "m-t1", text_plain: "Body", attachments: [] }],
    },
    "/api/v1/mail/codes": { codes: [] },
    "/api/v1/mail/mutations/read": {},
  };
  bridge((url) => {
    if (url.pathname in routes) return Response.json(routes[url.pathname]);
    throw new Error(`Unexpected bridge request: ${url.pathname}`);
  });

  const expectedShortcut = keyFor("mail.sync");
  for (const [name, element] of [
    ["Now", React.createElement(Now)],
    ["Messages", React.createElement(Messages)],
    ["Todos", React.createElement(Todo)],
    ["Notices", React.createElement(Updates)],
    ["Newsletters", React.createElement(Reading)],
    ["Records", React.createElement(Archive)],
    ["ThreadDetail", React.createElement(ThreadDetail, { threadId: "t1", webPath: "/m/inbox/t1" })],
  ]) {
    cacheNamespaces.clear();
    const view = await mount(element);
    const actions = syncActions(view);
    assert.ok(actions.length > 0, `${name} must expose Sync Now`);
    assert.deepEqual(
      actions[0].props.shortcut,
      expectedShortcut,
      `${name} uses mail.sync shortcut`,
    );
    await act(async () => view.unmount());
    mounted.pop();
  }
});

test("standalone Sync Now command reports completion, partial failure, and old daemons via HUD", async () => {
  bridge((url) => {
    if (url.pathname === "/api/v1/mail/sync/all") {
      return Response.json({
        results: [{ account_id: "work", account_name: "Work", result: "started" }],
      });
    }
    if (url.pathname === "/api/v1/mail/sync/status") {
      return Response.json({ sync: { sync_in_progress: false } });
    }
    throw new Error(`Unexpected bridge request: ${url.pathname}`);
  });
  await syncNowCommand();
  assert.deepEqual(huds, ["Syncing mail…", "Mail synced"]);

  huds = [];
  bridge((url) => {
    if (url.pathname === "/api/v1/mail/sync/all") {
      return Response.json({
        results: [
          { account_id: "work", account_name: "Work", result: "started" },
          {
            account_id: "personal",
            account_name: "Personal",
            result: "failed",
            error: "Auth expired",
          },
        ],
      });
    }
    if (url.pathname === "/api/v1/mail/sync/status") {
      return Response.json({ sync: { sync_in_progress: false } });
    }
    throw new Error(`Unexpected bridge request: ${url.pathname}`);
  });
  await syncNowCommand();
  assert.equal(huds.at(-1), "Some accounts could not sync: Personal: Auth expired");

  huds = [];
  bridge((url) => {
    if (url.pathname === "/api/v1/mail/sync/all") {
      return new Response(JSON.stringify({ error: "Not Found" }), { status: 404 });
    }
    throw new Error(`Unexpected bridge request: ${url.pathname}`);
  });
  await syncNowCommand();
  assert.equal(huds.at(-1), "Update mxr to the latest version to sync all accounts");
});

test("reopening a command in a warm worker starts a fresh session after selection_changed", async () => {
  const connPath = join(dataDirectory, "client-connection.json");
  const secret = "a".repeat(64);
  global.fetch = async (input) => {
    const url = new URL(input);
    if (url.origin === "http://127.0.0.1:42772") {
      if (url.pathname === "/api/v1/auth/local-token")
        return Response.json({ token: "test-token" });
      if (url.pathname === "/api/v1/platform/accounts") return Response.json({ accounts: [] });
      if (url.pathname === "/api/v1/mail/mailbox") {
        return Response.json({
          mailbox: { groups: [{ rows: [row("local-1", "Local mail")] }], counts: { total: 1 } },
        });
      }
      if (url.pathname === "/api/v1/mail/archive-operations/workspace") {
        return Response.json({
          kind: "ArchiveWorkspace",
          workspace: { workspace_id: "local-ws", recovery_generation: "local-gen" },
        });
      }
    }
    if (url.origin === "https://remote.example.test") {
      if (url.pathname === "/api/v1/remote/ready") {
        return Response.json({
          protocol_version: 36,
          min_protocol_version: 35,
          host_id: "host-r",
          client_id: "mac",
          workspace: { workspace_id: "remote-ws", recovery_generation: "remote-gen" },
          capabilities: ["mail_read", "mail_triage"],
          accepting_mail: true,
          web_enabled: true,
        });
      }
      if (url.pathname === "/api/v1/platform/accounts") return Response.json({ accounts: [] });
      if (url.pathname === "/api/v1/mail/mailbox") {
        return Response.json({
          mailbox: { groups: [{ rows: [row("remote-1", "Remote mail")] }], counts: { total: 1 } },
        });
      }
      if (url.pathname === "/api/v1/mail/sync/all") {
        return Response.json({ results: [] });
      }
    }
    throw new Error(`Unexpected request: ${url}`);
  };
  try {
    const first = await mount(React.createElement(Inbox));
    assert.equal(first.root.findByType("List.Item").props.subtitle, "Local mail");

    writeFileSync(
      connPath,
      JSON.stringify({
        generation: 1,
        selected: {
          origin: "https://remote.example.test",
          client_id: "mac",
          host_id: "host-r",
          workspace_id: "remote-ws",
          recovery_generation: "remote-gen",
          capabilities: ["mail_read", "mail_triage"],
          mail_secret: secret,
          cleanup_secret: "b".repeat(64),
        },
        pending_pairing: null,
        cleanup: [],
      }),
    );

    await assert.rejects(syncMailNow(), /Saved mxr connection changed/);

    await act(async () => first.unmount());
    mounted.splice(mounted.indexOf(first), 1);

    const reopened = await mount(React.createElement(Inbox));
    assert.equal(reopened.root.findByType("List.Item").props.subtitle, "Remote mail");

    huds = [];
    await syncNowCommand();
    assert.equal(huds.at(-1), "No enabled accounts to sync");
  } finally {
    rmSync(connPath, { force: true });
  }
});

test("Try Again after selection_changed remounts the whole command so rows, accounts, and webBase all switch together", async () => {
  const connPath = join(dataDirectory, "client-connection.json");
  const secret = "a".repeat(64);
  const writeHost = (generation, host, workspaceId) =>
    writeFileSync(
      connPath,
      JSON.stringify({
        generation,
        selected: {
          origin: `https://${host}.example.test`,
          client_id: "mac",
          host_id: host,
          workspace_id: workspaceId,
          recovery_generation: "gen-1",
          capabilities: ["mail_read"],
          mail_secret: secret,
          cleanup_secret: "b".repeat(64),
        },
        pending_pairing: null,
        cleanup: [],
      }),
    );

  global.fetch = async (input) => {
    const url = new URL(input);
    if (url.origin === "http://127.0.0.1:42772") throw new TypeError("ECONNREFUSED");
    const isA = url.origin === "https://host-a.example.test";
    const isB = url.origin === "https://host-b.example.test";
    if (!isA && !isB) throw new Error(`Unexpected origin: ${url}`);
    const label = isA ? "A" : "B";
    if (url.pathname === "/api/v1/remote/ready") {
      return Response.json({
        protocol_version: 36,
        min_protocol_version: 35,
        host_id: isA ? "host-a" : "host-b",
        client_id: "mac",
        workspace: { workspace_id: isA ? "ws-a" : "ws-b", recovery_generation: "gen-1" },
        capabilities: ["mail_read"],
        accepting_mail: true,
        web_enabled: true,
      });
    }
    if (url.pathname === "/api/v1/platform/accounts") {
      return Response.json({
        accounts: [
          {
            account_id: `acct-${label}-1`,
            key: `acct-${label}-1`,
            email: `${label.toLowerCase()}1@example.test`,
            name: `Host ${label} Primary`,
            enabled: true,
          },
          {
            account_id: `acct-${label}-2`,
            key: `acct-${label}-2`,
            email: `${label.toLowerCase()}2@example.test`,
            name: `Host ${label} Secondary`,
            enabled: true,
          },
        ],
      });
    }
    if (url.pathname === "/api/v1/mail/mailbox") {
      return Response.json({
        mailbox: {
          groups: [{ rows: [row(`t-${label}`, `Host ${label} mail`)] }],
          counts: { total: 1 },
        },
      });
    }
    if (url.pathname === "/api/v1/mail/search") {
      return Response.json({ groups: [], total: 0 });
    }
    throw new Error(`Unexpected request: ${url}`);
  };

  try {
    writeHost(1, "host-a", "ws-a");
    const view = await mount(React.createElement(Inbox));
    await waitForView(() => {
      const items = view.root.findAllByType("List.Item");
      assert.equal(items.length, 1);
      assert.equal(items[0].props.subtitle, "Host A mail");
      const openActions = view.root.findAllByType("Action.OpenInBrowser");
      assert.equal(openActions.length, 1);
      assert.match(openActions[0].props.url, /^https:\/\/host-a\.example\.test\//);
    });

    writeHost(2, "host-b", "ws-b");
    await act(async () => {
      view.root.findByType("List").props.onSearchTextChange("invoice");
    });
    await waitForView(() => {
      const empties = view.root.findAllByType("List.EmptyView");
      assert.equal(empties.length, 1);
      assert.match(empties[0].props.description, /Saved mxr connection changed/);
    });

    const retryAction = view.root.findByType("List.EmptyView").findByProps({ title: "Try Again" });
    await act(async () => retryAction.props.onAction());

    await waitForView(() => {
      const items = view.root.findAllByType("List.Item");
      assert.equal(items.length, 1);
      assert.equal(items[0].props.subtitle, "Host B mail");
      const openActions = view.root.findAllByType("Action.OpenInBrowser");
      assert.equal(openActions.length, 1);
      assert.match(openActions[0].props.url, /^https:\/\/host-b\.example\.test\//);
      const dropdownItems = view.root.findAllByType("List.Dropdown.Item");
      assert.ok(dropdownItems.some((item) => item.props.title.includes("Host B Primary")));
      assert.ok(!dropdownItems.some((item) => item.props.title.includes("Host A Primary")));
    });
  } finally {
    rmSync(connPath, { force: true });
  }
});
