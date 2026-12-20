#!/usr/bin/env python3
"""Lint an OpenAPI document with Schemathesis using one process per CPU.

Schemathesis 3.x generates Hypothesis examples in Python threads, so `--workers`
does not speed up this CPU-bound dry run. This helper keeps the same
`schemathesis run --dry-run --validate-schema=true` checks and splits operations
across processes by `operationId`.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor, as_completed
from pathlib import Path

HTTP_METHODS = {"get", "put", "post", "delete", "options", "head", "patch", "trace"}
PASSED_RE = re.compile(r"(\d+) passed in ([0-9.]+)s")
SCHEMATHESIS_PREFIX = "schemathesis run --dry-run --validate-schema=true --experimental=openapi-3.1"


def operation_ids(spec_path: Path) -> list[str]:
    """Return every OpenAPI operationId in document order.

    Raises ValueError when an operation is missing an id or two operations share
    one, because sharding filters by operationId.
    """
    spec = json.loads(spec_path.read_text())
    ids: list[str] = []
    missing: list[str] = []
    for path, item in spec.get("paths", {}).items():
        if not isinstance(item, dict):
            continue
        for method, operation in item.items():
            if method not in HTTP_METHODS or not isinstance(operation, dict):
                continue
            operation_id = operation.get("operationId")
            if not operation_id:
                missing.append(f"{method.upper()} {path}")
                continue
            ids.append(operation_id)
    if missing:
        raise ValueError("operations missing operationId: " + ", ".join(missing))
    duplicates = sorted({operation_id for operation_id in ids if ids.count(operation_id) > 1})
    if duplicates:
        raise ValueError("duplicate operationId values: " + ", ".join(duplicates))
    if not ids:
        raise ValueError(f"no operations found in {spec_path}")
    return ids


def shard_ids(ids: list[str], workers: int) -> list[list[str]]:
    """Round-robin operation ids across `workers` non-empty shards."""
    worker_count = max(1, min(workers, len(ids)))
    shards: list[list[str]] = [[] for _ in range(worker_count)]
    for index, operation_id in enumerate(ids):
        shards[index % worker_count].append(operation_id)
    return [shard for shard in shards if shard]


def schemathesis_command(spec_path: Path, operation_ids_for_shard: list[str] | None) -> list[str]:
    """Build the Schemathesis CLI for the full spec or one operation shard."""
    command = SCHEMATHESIS_PREFIX.split()
    if operation_ids_for_shard is not None:
        for operation_id in operation_ids_for_shard:
            command.extend(["--include-operation-id", operation_id])
    command.append(str(spec_path))
    return command


def run_shard(spec_path: Path, shard: list[str] | None, log_path: Path) -> tuple[int, str]:
    """Run one Schemathesis process and write its combined output to `log_path`."""
    with log_path.open("w") as log:
        completed = subprocess.run(
            schemathesis_command(spec_path, shard),
            stdout=log,
            stderr=subprocess.STDOUT,
            check=False,
        )
    return completed.returncode, log_path.read_text(errors="replace")


def parse_args(argv: list[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("spec", type=Path, help="OpenAPI JSON document to lint")
    parser.add_argument(
        "--workers",
        type=int,
        default=os.cpu_count() or 1,
        help="process count (default: CPU count)",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(sys.argv[1:] if argv is None else argv)
    spec_path = args.spec
    if not spec_path.is_file():
        print(f"OpenAPI spec not found: {spec_path}", file=sys.stderr)
        return 2
    if args.workers < 1:
        print("--workers must be >= 1", file=sys.stderr)
        return 2

    try:
        ids = operation_ids(spec_path)
    except (OSError, ValueError, json.JSONDecodeError) as error:
        print(error, file=sys.stderr)
        return 2

    shards = shard_ids(ids, args.workers)
    print(
        f"Schemathesis spec lint: {len(ids)} operations across {len(shards)} process(es)",
        flush=True,
    )

    failures = 0
    passed = 0
    with tempfile.TemporaryDirectory(prefix="mxr-schemathesis-") as tmp:
        tmp_path = Path(tmp)
        with ThreadPoolExecutor(max_workers=len(shards)) as pool:
            futures = {
                pool.submit(
                    run_shard,
                    spec_path,
                    None if len(shards) == 1 else shard,
                    tmp_path / f"shard-{index}.log",
                ): index
                for index, shard in enumerate(shards)
            }
            results: dict[int, tuple[int, str]] = {}
            for future in as_completed(futures):
                results[futures[future]] = future.result()

        for index in range(len(shards)):
            returncode, output = results[index]
            sys.stdout.write(output)
            if not output.endswith("\n"):
                sys.stdout.write("\n")
            match = PASSED_RE.search(output)
            if match:
                passed += int(match.group(1))
            if returncode != 0:
                failures += 1
                print(f"shard {index} failed with exit {returncode}", file=sys.stderr)

    if failures:
        return 1
    if passed != len(ids):
        print(
            f"Schemathesis shard coverage mismatch: passed {passed} of {len(ids)} operations",
            file=sys.stderr,
        )
        return 1
    print(f"Schemathesis spec lint passed {passed} operations", flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
