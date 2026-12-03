#!/usr/bin/env python3
"""Time local read-only mail views without printing mail or authentication data."""

import argparse
import json
import math
import statistics
import subprocess
import time


def messages_shape(turn=None, unread=False):
    rows = [{"id": str, "topics": [{"thread_id": str}]}]
    return {
        "filter": {"turn": turn, "unread": unread, "past_pace": False},
        "matched": int,
        "your_turn": rows,
        "pinned": rows,
        "recent": rows,
        "quiet": rows,
    }


UPDATE_LINES = [{"id": str, "source_key": str, "count": int}]
READING_ITEMS = [{"item_key": str}]
RAIL_IDS = {"now", "messages", "todo", "updates", "reading", "archive", "inbox"}
CASES = {
    "status": (["status"], {
        "accounts": [str], "total_messages": int, "uptime_secs": int,
        "sync_statuses": [{"account_id": str, "sync_in_progress": bool}], "degraded": False,
    }),
    "attention": (["messages", "list"], messages_shape()),
    "all": (["messages", "list", "--turn", "all"], messages_shape(turn="all")),
    "mine": (["messages", "list", "--turn", "mine"], messages_shape(turn="mine")),
    "theirs": (["messages", "list", "--turn", "theirs"], messages_shape(turn="theirs")),
    "unread": (["messages", "list", "--unread"], messages_shape(unread=True)),
    "now": (["now"], {
        "item_count": int,
        "people": {"rows": [{"row": {"thread_id": str}}], "total": int},
        "due_soon": {"todos": [{"todo": {"id": str}}], "total": int},
    }),
    "rail": (["modes", "rail"], {
        "entries": [{"id": str, "group": str}], "more": [{"id": str}],
    }),
    "todo": (["todo", "list", "--state", "open"], [{"id": str, "state": "open"}]),
    "updates": (["updates"], {
        "cut": {"at": str}, "message_count": int,
        "needs_a_look": UPDATE_LINES, "changed": UPDATE_LINES, "routine": UPDATE_LINES,
        "since": {"lines": UPDATE_LINES},
    }),
    "reading": (["reading", "edition", "--peek"], {
        "bands": [{"band": str, "items": READING_ITEMS}],
        "later": READING_ITEMS, "sources": [{"sender_email": str}],
    }),
    "archive": (["records", "list"], {
        "total": int, "matching": int, "records": [{"id": str, "kind": str}],
        "months": [{"month": str, "count": int}],
    }),
    "search": (["search", "is:unread", "--limit", "50"], {
        "results": [{"message_id": str, "read": bool}],
        "paging": {"limit": 50, "offset": 0, "total": int, "has_more": bool},
    }),
}


def matches_shape(value, shape):
    if isinstance(shape, dict):
        return isinstance(value, dict) and all(
            key in value and matches_shape(value[key], expected) for key, expected in shape.items()
        )
    if isinstance(shape, list):
        return isinstance(value, list) and all(matches_shape(row, shape[0]) for row in value)
    if isinstance(shape, type):
        return type(value) is shape
    return type(value) is type(shape) and value == shape


def reply_error(name, shape, output):
    reply = json.loads(output)
    if isinstance(reply, dict) and "error" in reply:
        return "mxr returned an error"
    if not matches_shape(reply, shape):
        return "unexpected reply for this view"
    if name == "rail" and not RAIL_IDS.issubset(entry["id"] for entry in reply["entries"]):
        return "missing entries in the mode rail"
    return None


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", default="mxr")
    parser.add_argument("--repeat", type=int, default=3)
    parser.add_argument("--budget-ms", type=float, default=250)
    parser.add_argument("--timeout", type=float, default=30)
    parser.add_argument("--case", action="append", choices=CASES)
    args = parser.parse_args()
    if args.repeat < 1 or args.timeout <= 0 or args.budget_ms <= 0:
        parser.error("repeat, timeout and budget must be positive")
    passed = True
    for name, (command, shape) in CASES.items():
        if args.case and name not in args.case:
            continue
        samples = []
        failures = []
        for run in range(args.repeat):
            started = time.perf_counter()
            try:
                result = subprocess.run(
                    [args.binary, *command, "--format", "json"],
                    capture_output=True, timeout=args.timeout, check=False,
                )
                if result.returncode:
                    failures.append({"run": run + 1, "exit": result.returncode})
                else:
                    error = reply_error(name, shape, result.stdout)
                    if error is not None:
                        failures.append({"run": run + 1, "error": error})
            except subprocess.TimeoutExpired:
                failures.append({"run": run + 1, "error": "timeout"})
            except (OSError, ValueError):
                failures.append({"run": run + 1, "error": "invalid command or JSON reply"})
            samples.append(round((time.perf_counter() - started) * 1000, 2))
        ordered = sorted(samples)
        within_budget = not failures and max(samples) <= args.budget_ms
        passed = passed and within_budget
        print(json.dumps({
            "case": name, "samples_ms": samples,
            "median_ms": statistics.median(samples),
            "p95_ms": ordered[math.ceil(len(ordered) * 0.95) - 1],
            "within_budget": within_budget, "failures": failures,
        }), flush=True)
    return 0 if passed else 1


if __name__ == "__main__":
    raise SystemExit(main())
