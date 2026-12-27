const { appendFileSync, readFileSync, writeFileSync } = require("node:fs");
const { join } = require("node:path");
const file = key => join(__dirname, key);
const prefix = process.argv.slice(2, 7);
if (prefix.join(" ") !== "--context none --format json --quiet") process.exit(2);
const args = process.argv.slice(7);
const stdin = readFileSync(0, "utf8");
const fault = readFileSync(file("fault"), "utf8");
appendFileSync(file("calls"), JSON.stringify({ args, stdin }) + "\n");
const send = value => process.stdout.write(JSON.stringify({ schema_version: 2, ...value }) + "\n");
const peer = () => JSON.parse(readFileSync(file("peer"), "utf8"));
const save = task => writeFileSync(file("peer"), JSON.stringify(task));
if (args[0] === "schema") {
  if (fault === "huge") process.stdout.write("x".repeat(1048577));
  else send({ output: { required: fault === "old" ? [] : ["defer_until"] } });
} else if (args[0] === "sync") send({});
else if (args[1] === "show") send(peer());
else if (fault === "refused") process.exit(4);
else {
  const task = args[1] === "add" ? {
    id: "task-id", title: args.at(-1), status: "notStarted", sync_state: "synced", dueDateTime: null,
    recurrence: null, defer_until: null, remoteTag: "independent",
  } : peer();
  for (const arg of args.slice(2, args.indexOf("--"))) {
    if (arg.startsWith("--due=")) task.dueDateTime = { dateTime: arg.slice(6) + "T00:00:00" };
    if (arg.startsWith("--defer=")) task.defer_until = arg.slice(8);
    if (arg.startsWith("--title=")) task.title = arg.slice(8);
    if (arg === "--clear-due") task.dueDateTime = null;
    if (arg === "--clear-defer") task.defer_until = null;
  }
  if (args[1] === "complete") task.status = "completed";
  if (args[1] === "reopen") task.status = "notStarted";
  if (fault === "mismatch") task.title = "Different";
  if (fault !== "lost-edit") save(task);
  if (fault === "lost-" + args[1]) process.exit(1);
  send({ op_id: "operation-1", items: [task] });
}
