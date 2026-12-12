import argparse
import json
import math
import os
import sqlite3
import statistics
import subprocess
import tempfile
import time
from email.utils import formatdate
from pathlib import Path

QUERIES = {
    "build": "from:notifications@github.com subject:failed",
    "sender": "from:leo@workbench.example",
    "subject": "subject:interview",
    "combined": "from:jon@papertrail.example subject:interview",
    "miss": "subject:nomatchxqz14972",
}


def isolated_env(root, count):
    env = {
        k: v
        for k, v in os.environ.items()
        if not k.startswith(("MXR_", "XDG_", "NOTMUCH_"))
    }
    env.update(
        HOME=str(root),
        XDG_RUNTIME_DIR=str(root),
        MXR_CONFIG_DIR=str(root / "config"),
        MXR_DATA_DIR=str(root / "data"),
        MXR_SOCKET_PATH=str(root / "m.sock"),
        MXR_INSTANCE="demo",
        MXR_FAKE_DATASET="demo",
        MXR_FAKE_MESSAGE_COUNT=str(count),
        MXR_KEYCHAIN="off",
        MXR_ACTIVITY="off",
        NOTMUCH_CONFIG=str(root / "notmuch-config"),
    )
    return env


def prepare(source, root):
    (root / "data").mkdir()
    (root / "config").mkdir()
    with sqlite3.connect(source.resolve().as_uri() + "?mode=ro", uri=True) as db:
        providers = db.execute("SELECT DISTINCT sync_provider FROM accounts").fetchall()
        if (
            providers != [('"Fake"',)]
            or not (source.parent / "demo-message-count").is_file()
        ):
            raise ValueError("Use a seeded mxr demo database with only fake providers")
        with sqlite3.connect(root / "data/mxr.db") as copy:
            db.backup(copy)
    (root / "config/config.toml").write_text(
        "[search.semantic]\nenabled = false\nauto_download_models = false\n"
        "[bridge]\nenabled = false\n[transports.tcp]\nenabled = false\n"
    )
    mail = root / "mail"
    for name in ("cur", "new", "tmp"):
        (mail / name).mkdir(parents=True)
    (root / "notmuch-config").write_text(
        f"[database]\npath={mail}\n[user]\nname=Test\nprimary_email=test@example.invalid\n"
        "[new]\ntags=inbox;\n[search]\nexclude_tags=\n"
    )
    with sqlite3.connect(root / "data/mxr.db") as db:
        count = db.execute("SELECT COUNT(*) FROM messages").fetchone()[0]
        rows = db.execute(
            "SELECT m.id, m.date, m.from_email, m.subject, m.to_addrs, b.text_plain "
            "FROM messages m JOIN bodies b ON m.id=b.message_id"
        )
        written = 0
        for key, date, sender, subject, recipients, body in rows:
            if not key.replace("-", "").isalnum() or body is None:
                raise ValueError("Expected a demo message ID and a plain-text body")
            to = ", ".join(r["email"] for r in json.loads(recipients))
            (mail / "cur" / key).write_text(
                f"Message-ID: <{key}@example.invalid>\nDate: {formatdate(date, usegmt=True)}\n"
                f"From: {sender}\nTo: {to}\nSubject: {subject}\n"
                f"Content-Type: text/plain; charset=utf-8\n\n{body}\n"
            )
            written += 1
        if written != count or count == 0:
            raise ValueError(f"Expected {count} messages, exported {written}")
    return count


def invoke(env, *cmd):
    start = time.perf_counter_ns()
    result = subprocess.run(
        cmd, env=env, capture_output=True, timeout=1800, check=False
    )
    elapsed = (time.perf_counter_ns() - start) / 1e6
    if result.returncode:
        raise RuntimeError(f"{cmd} failed: {result.stderr.decode()[-800:]}")
    return result.stdout.decode().strip(), elapsed


def wait_for_index(env, count):
    started = time.monotonic()
    while time.monotonic() - started < 1800:
        try:
            value, _ = invoke(
                env, "mxr", "count", "in:anywhere after:1990-01-01", "--quiet"
            )
        except RuntimeError as error:
            if "rebuilding" not in str(error):
                raise
        else:
            if int(value) != count:
                raise ValueError(f"mxr indexed {value} messages, expected {count}")
            return
        time.sleep(0.5)
    raise TimeoutError("mxr did not finish indexing")


def search(env, tool, query, limit):
    if tool == "mxr":
        output, ms = invoke(
            env,
            tool,
            "search",
            "in:anywhere " + query,
            "--format",
            "ids",
            "--limit",
            str(limit),
            "--sort",
            "date",
        )
        ids = output.splitlines()
    else:
        output, ms = invoke(
            env,
            tool,
            "search",
            "--output=messages",
            "--sort=newest-first",
            f"--limit={limit}",
            query,
        )
        ids = [
            row.removeprefix("id:").removesuffix("@example.invalid")
            for row in output.splitlines()
        ]
    return ids, ms


def schedule(runs, rotation):
    names = list(QUERIES)
    if rotation is None:
        for name in names:
            for i in range(runs + 2):
                yield name, i, i % 2
        return
    for i in range(runs + 2):
        start = (i + rotation) % len(names)
        for position, name in enumerate(names[start:] + names[:start]):
            yield name, i, (i + position + rotation) % 2


def compare(env, runs, rotation=None):
    tools = ("mxr", "notmuch")
    samples = {name: {tool: [] for tool in tools} for name in QUERIES}
    baseline = {}
    for name, i, reverse in schedule(runs, rotation):
        for tool in reversed(tools) if reverse else tools:
            ids, elapsed = search(env, tool, QUERIES[name], 50)
            ordered = sorted(ids)
            if ordered != baseline.setdefault(name, ordered):
                raise ValueError(f"{name} returned different IDs, refusing to compare")
            if i >= 2:
                samples[name][tool].append(elapsed)

    results = {}
    for name, query in QUERIES.items():
        returned = len(baseline[name])
        if (name == "miss") != (returned == 0):
            raise ValueError(f"Unexpected result count for {name}: {returned}")
        row = {"query": query, "returned": returned}
        for tool, values in samples[name].items():
            row[tool] = {
                "median_ms": round(statistics.median(values), 3),
                "p95_ms": round(sorted(values)[math.ceil(0.95 * runs) - 1], 3),
                "samples_ms": values,
            }
        results[name] = row
    return results


def benchmark(root, count, runs, interleave):
    env = isolated_env(root, count)
    result = {
        "messages": count,
        "runs": runs,
        "versions": {
            tool: invoke(env, tool, "--version")[0] for tool in ("mxr", "notmuch")
        },
    }
    _, ms = invoke(env, "notmuch", "new", "--quiet")
    result["notmuch_index_s"] = round(ms / 1000, 2)
    if int(invoke(env, "notmuch", "count", "*")[0]) != count:
        raise ValueError("Notmuch did not index the full mailbox")
    with (root / "daemon.log").open("w") as log:
        start = time.monotonic()
        daemon = subprocess.Popen(
            ["mxr", "daemon", "--foreground", "--no-bridge"],
            env=env,
            stdout=log,
            stderr=log,
        )
        try:
            while not (root / "m.sock").exists():
                if daemon.poll() is not None or time.monotonic() - start > 90:
                    raise RuntimeError((root / "daemon.log").read_text()[-1000:])
                time.sleep(0.05)
            wait_for_index(env, count)
            result["mxr_index_s"] = round(time.monotonic() - start, 2)
            if interleave:
                result["interleaved"] = [compare(env, runs, i) for i in range(2)]
            else:
                result["search"] = compare(env, runs)
        finally:
            if daemon.poll() is None:
                daemon.terminate()
                try:
                    daemon.wait(timeout=30)
                except subprocess.TimeoutExpired:
                    daemon.kill()
                    daemon.wait()
    return result


def main():
    parser = argparse.ArgumentParser(
        description="Compare local search on a synthetic mxr database"
    )
    parser.add_argument("demo_db", type=Path)
    parser.add_argument("--runs", type=int, default=31)
    parser.add_argument(
        "--interleave", action="store_true",
        help="Run two comparisons, rotating the starting query and tool each round",
    )
    args = parser.parse_args()
    if args.runs < 1:
        parser.error("--runs must be positive")
    with tempfile.TemporaryDirectory(dir=Path.cwd()) as directory:
        root = Path(directory)
        count = prepare(args.demo_db, root)
        print(json.dumps(benchmark(root, count, args.runs, args.interleave), indent=2))


if __name__ == "__main__":
    main()
