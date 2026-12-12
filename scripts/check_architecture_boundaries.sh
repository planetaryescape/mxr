#!/usr/bin/env bash
set -euo pipefail

python=""
for candidate in python3.14 python3.13 python3.12 python3.11 python3; do
  if command -v "$candidate" >/dev/null 2>&1 && "$candidate" -c 'import tomllib' 2>/dev/null; then
    python="$candidate"
    break
  fi
done
if [[ -z "$python" ]]; then
  echo "check_architecture_boundaries.sh needs Python 3.11 or newer (for tomllib); none was found on PATH" >&2
  exit 1
fi

"$python" - "$@" <<'PY'
import argparse
from graphlib import CycleError, TopologicalSorter
from pathlib import Path
import sys
import tomllib

parser = argparse.ArgumentParser(prog="check_architecture_boundaries.sh")
parser.add_argument("--layers", action="store_true", help="list workspace crates in dependency order, including tests")
args = parser.parse_args()
ROOT = Path.cwd()

ALLOW = {
    "mxr": {
        "mxr-assistant",
        "mxr-cli",
        "mxr-client",
        "mxr-compose",
        "mxr-composer",
        "mxr-config",
        "mxr-core",
        "mxr-deliveries",
        "mxr-export",
        "mxr-html-worker",
        "mxr-humanizer",
        "mxr-keychain",
        "mxr-keymap",
        "mxr-llm",
        "mxr-mail-parse",
        "mxr-mcp",
        "mxr-outbound",
        "mxr-protocol",
        "mxr-provider-fake",
        "mxr-provider-gmail",
        "mxr-provider-imap",
        "mxr-provider-outlook",
        "mxr-provider-smtp",
        "mxr-reader",
        "mxr-reading",
        "mxr-records",
        "mxr-relationship",
        "mxr-rules",
        "mxr-safety",
        "mxr-search",
        "mxr-semantic",
        "mxr-store",
        "mxr-sync",
        "mxr-todo",
        "mxr-transport",
        "mxr-tui",
        "mxr-updates",
        "mxr-web",
    },
    # The in-app assistant's loop, gate and prompt. It reaches mail only
    # through the tools the daemon hands it, so it may never name a store,
    # protocol or provider crate.
    "mxr-assistant": {"mxr-llm"},
    "mxr-chime-player": {"mxr-config"},
    "mxr-client": {"mxr-config", "mxr-core", "mxr-protocol", "mxr-transport"},
    "mxr-core": set(),
    # The command line. It reaches the daemon over IPC, and its in-process
    # needs through the DaemonHost trait the `mxr` binary implements, so it
    # never names the `mxr` package: a daemon edit must not rebuild it.
    "mxr-cli": {
        "mxr-client",
        "mxr-compose",
        "mxr-composer",
        "mxr-config",
        "mxr-core",
        "mxr-keymap",
        "mxr-mail-parse",
        "mxr-mcp",
        "mxr-outbound",
        "mxr-protocol",
        "mxr-provider-fake",
        "mxr-provider-gmail",
        "mxr-provider-imap",
        "mxr-reader",
        "mxr-reading",
        "mxr-rules",
        "mxr-search",
        "mxr-store",
        "mxr-todo",
        "mxr-transport",
        "mxr-tui",
        "mxr-updates",
        "mxr-web",
    },
    "mxr-compose": {"mxr-core", "mxr-mail-parse", "mxr-outbound"},
    "mxr-composer": {"mxr-compose", "mxr-humanizer", "mxr-llm", "mxr-protocol"},
    "mxr-config": {"mxr-core"},
    "mxr-deliveries": {"mxr-core", "mxr-llm", "mxr-store"},
    "mxr-export": {"mxr-core", "mxr-reader"},
    # Runs untrusted HTML parsing in a child process. Every crate that parses
    # mail HTML defines its parses against it, so it names no other mxr crate.
    "mxr-html-worker": set(),
    "mxr-humanizer": set(),
    "mxr-keychain": set(),
    # Every shortcut in every client (chapter 35). Plain data, read by the
    # daemon and the clients, so it may name no other mxr crate.
    "mxr-keymap": set(),
    "mxr-llm": set(),
    "mxr-mail-parse": {"mxr-core"},
    # Companion executable, not a core crate. The empty set is the boundary:
    # mxr-mailmerge composes with mxr by spawning the `mxr` CLI, so it can
    # never reach the store, credentials, or a provider. Adding any internal
    # dependency here fails CI, which is the point.
    "mxr-mailmerge": set(),
    "mxr-mcp": {"mxr-client", "mxr-config", "mxr-core", "mxr-mail-parse", "mxr-protocol"},
    "mxr-outbound": {"mxr-core", "mxr-html-worker"},
    "mxr-protocol": {"mxr-core"},
    "mxr-reader": {"mxr-html-worker"},
    "mxr-records": {"mxr-core", "mxr-reader", "mxr-store", "mxr-todo"},
    # Reading: extraction, fade and ranking rules, and the guarded article
    # fetch. Plain data in and out; the daemon owns the store.
    "mxr-reading": {"mxr-html-worker", "mxr-llm", "mxr-reader"},
    "mxr-relationship": {"mxr-core", "mxr-llm", "mxr-reader", "mxr-store"},
    "mxr-rules": {"mxr-core"},
    "mxr-safety": {
        "mxr-core",
        "mxr-html-worker",
        "mxr-outbound",
        "mxr-reader",
        "mxr-relationship",
    },
    "mxr-store": {"mxr-core"},
    "mxr-search": {"mxr-core", "mxr-reader"},
    "mxr-semantic": {"mxr-core", "mxr-config", "mxr-reader", "mxr-store"},
    "mxr-sync": {"mxr-core", "mxr-store", "mxr-search"},
    "mxr-provider-fake": {"mxr-core"},
    "mxr-provider-gmail": {"mxr-core", "mxr-mail-parse", "mxr-outbound"},
    "mxr-provider-imap": {"mxr-core", "mxr-mail-parse"},
    "mxr-provider-outlook": {"mxr-core", "mxr-mail-parse", "mxr-outbound"},
    "mxr-provider-smtp": {"mxr-core", "mxr-outbound"},
    "mxr-test-support": set(),
    "mxr-todo": {"mxr-core", "mxr-reader", "mxr-store"},
    "mxr-transport": set(),
    "mxr-updates": set(),
    "mxr-tui": {
        "mxr-client",
        "mxr-compose",
        "mxr-config",
        "mxr-core",
        "mxr-html-worker",
        "mxr-keymap",
        "mxr-mail-parse",
        "mxr-protocol",
        "mxr-reader",
    },
    "mxr-web": {
        "mxr-client",
        "mxr-compose",
        "mxr-config",
        "mxr-core",
        "mxr-mail-parse",
        "mxr-protocol",
    },
}


def resolve_dep_package(name, spec, workspace_deps):
    if isinstance(spec, dict):
        if "package" in spec:
            return spec["package"]
        if spec.get("workspace") is True:
            ws_spec = workspace_deps.get(name)
            if isinstance(ws_spec, dict) and "package" in ws_spec:
                return ws_spec["package"]
    return name


def is_internal_dep(dep_name, key, spec, workspace_deps, internal_packages):
    if isinstance(spec, dict):
        if "path" in spec:
            return (
                dep_name in internal_packages
                or dep_name == "mxr"
                or dep_name.startswith("mxr-")
            )
        if spec.get("workspace") is True:
            ws_spec = workspace_deps.get(key)
            if isinstance(ws_spec, dict):
                return "path" in ws_spec and (
                    dep_name in internal_packages
                    or dep_name == "mxr"
                    or dep_name.startswith("mxr-")
                )
            return dep_name in internal_packages
    return False


manifests = []
root_manifest = ROOT / "Cargo.toml"
root_data = {}
if root_manifest.exists():
    manifests.append(root_manifest)
    root_data = tomllib.loads(root_manifest.read_text())

members = root_data.get("workspace", {}).get("members", [])
if members:
    member_manifests = {
        path
        for member in members
        for path in ROOT.glob(f"{member}/Cargo.toml")
        if path != root_manifest
    }
    manifests.extend(sorted(member_manifests))
else:
    manifests.extend(sorted((ROOT / "crates").glob("*/Cargo.toml")))

loaded = [
    (path, root_data if path == root_manifest else tomllib.loads(path.read_text()))
    for path in manifests
]
workspace_deps = root_data.get("workspace", {}).get("dependencies", {})

workspace_packages = {
    data.get("package", {}).get("name")
    for _, data in loaded
    if data.get("package", {}).get("name")
}
internal_packages = set(ALLOW) | workspace_packages

errors = []
graph = {}
for cargo_toml, data in loaded:
    package = data.get("package", {}).get("name")
    if package is None:
        if cargo_toml != root_manifest:
            rel = cargo_toml.relative_to(ROOT)
            errors.append(f"{rel}: missing [package].name")
        continue
    if package not in ALLOW:
        rel = cargo_toml.relative_to(ROOT)
        errors.append(f"{rel}: {package} has no entry in ALLOW")
        continue

    deps = set()
    test_deps = set()
    for config in (data, *data.get("target", {}).values()):
        for kind in ("dependencies", "build-dependencies", "dev-dependencies"):
            for key, spec in config.get(kind, {}).items():
                resolved = resolve_dep_package(key, spec, workspace_deps)
                if is_internal_dep(resolved, key, spec, workspace_deps, internal_packages):
                    target = test_deps if kind == "dev-dependencies" else deps
                    target.add(resolved)

    graph[package] = sorted((deps | test_deps) & workspace_packages)
    disallowed = sorted(deps - ALLOW[package])
    if disallowed:
        rel = cargo_toml.relative_to(ROOT)
        errors.append(f"{rel}: {package} has disallowed internal deps: {', '.join(disallowed)}")

order = TopologicalSorter(graph)
try:
    order.prepare()
except CycleError as error:
    cycle = " -> ".join(reversed(error.args[1]))
    errors.append(f"workspace dependency cycle: {cycle}")

if errors:
    print("Architecture boundary violations:", file=sys.stderr)
    for error in errors:
        print(f"  - {error}", file=sys.stderr)
    sys.exit(1)

edges = sum(map(len, graph.values()))
print(f"Architecture boundaries ok: {len(graph)} crates, {edges} internal dependencies including tests, no cycles")
if args.layers:
    layer = 0
    while order.is_active():
        ready = sorted(order.get_ready())
        print(f"Layer {layer}: {', '.join(ready)}")
        order.done(*ready)
        layer += 1
PY
