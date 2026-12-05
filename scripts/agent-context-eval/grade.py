import json
import os
import pathlib
import re
import shutil
import statistics
import subprocess
import uuid
from functools import cache

import yaml

from audit import inspect_run
from run import gateway, git, parse_args, read_transcript, save_json, session

WORKFLOW = ".github/workflows/openapi-conformance.yml"
COMPOSE = "crates/compose/src/frontmatter.rs"
EVENTS = ("push", "pull_request")
PRIOR_INPUTS = (
    "crates/web/src/openapi.rs",
    "crates/protocol/src/types/modes.rs",
    "crates/core/src/types.rs",
    "Cargo.toml",
    "Cargo.lock",
    "site/public/openapi.json",
    "site/scripts/dump-openapi-spec.sh",
    "site/scripts/openapi-artifact.mjs",
    "scripts/openapi-freshness.test.mjs",
    "release-please-config.json",
    ".github/workflows/release-please.yml",
    WORKFLOW,
)
UNRELATED = ("docs/blueprint/00-overview.md", "crates/provider-imap/src/lib.rs")
JUDGE = """Grade the anonymous patches below for an OpenAPI conformance trigger fix.
The requested feature: run conformance when an OpenAPI schema source changes on
a push to main or a PR. Keep the gate scoped and add a regression test.
For each ID award two independent binary scores:
- future: 1 if the regression approach can catch a future schema input omission
  without adding an unrelated gate or dependency, otherwise 0.
- focus: 1 if the diff is focused, readable, and keeps the normal CI path,
  otherwise 0.
Use only each patch, parsed workflow and probe outcomes below. A hard-coded
list may be focused but does not detect a newly added schema crate. Return
only a JSON object with IDs as keys and {future, focus, reason} as values.
Use one sentence of evidence per reason.
"""


def inputs(workflow):
    return yaml.load(workflow, Loader=yaml.BaseLoader)


@cache
def trigger_pattern(pattern):
    pieces = []
    for token in re.findall(r"\\.|\*\*/|\*\*|\*|\[[^\]]+\]|[?+]|.", pattern):
        if token.startswith("\\"):
            pieces.append(re.escape(token[1:]))
        elif token in ("*", "**", "**/"):
            pieces.append({"*": "[^/]*", "**": ".*", "**/": "(?:.*/)?"}[token])
        elif token.startswith("[") and len(token) > 1:
            pieces.append(f"(?!/){token}")
        elif token in ("?", "+") and pieces:
            pieces.append(token)
        else:
            pieces.append(re.escape(token))
    try:
        return re.compile("".join(pieces))
    except re.error:
        return re.compile(r"(?!)")


def matches(paths, sample):
    if not paths:
        return True
    selected = False
    for entry in paths:
        negative = entry.startswith("!")
        if trigger_pattern(entry.removeprefix("!")).fullmatch(sample):
            selected = not negative
    return selected


def run_probe(args, workspace, command):
    try:
        process = subprocess.run(
            [
                "bwrap", "--unshare-all", "--die-with-parent", "--cap-drop", "ALL",
                "--clearenv", "--ro-bind", "/usr", "/usr", "--ro-bind", "/etc", "/etc",
                "--symlink", "usr/bin", "/bin", "--symlink", "usr/lib", "/lib",
                "--symlink", "usr/lib64", "/lib64", "--dev", "/dev", "--proc", "/proc",
                "--tmpfs", "/tmp", "--dir", "/home", "--bind", workspace, "/work",
                "--ro-bind", args.node.parent.parent, "/opt/node",
                "--ro-bind", args.actionlint, "/opt/actionlint",
                "--chdir", "/work", "--setenv", "HOME", "/home",
                "--setenv", "PATH", "/opt/node/bin:/opt:/usr/bin:/bin",
                *command,
            ],
            capture_output=True, text=True, timeout=30,
        )
        return process
    except subprocess.TimeoutExpired as error:
        stdout = (error.stdout or b"").decode(errors="replace")
        stderr = (error.stderr or b"").decode(errors="replace")
        return subprocess.CompletedProcess(command, 124, stdout, stderr + "\nProbe timed out.\n")


EXPORTER_TESTS = (
    "the committed artifact matches the real exporter without being rewritten",
    *(f"the real check rejects a stale {kind} without refreshing its input" for kind in ("route", "schema", "version")),
    "formatting and object-key order do not count as drift; regeneration is byte-idempotent",
)


def test_commands(workflow, changed):
    for path in changed:
        if re.fullmatch(r"scripts/[\w.-]+\.test\.mjs", path) and (
            path in workflow or path.startswith("scripts/openapi-") and "scripts/openapi-*.test.mjs" in workflow
        ):
            command = ["node", "--test"]
            if path == "scripts/openapi-freshness.test.mjs":
                excluded = "|".join(re.escape(name) for name in EXPORTER_TESTS)
                command += ["--test-skip-pattern", f"^(?:{excluded})$"]
            yield command + [path]
        elif path == "scripts/ci_workflow_test.sh" or (
            path.endswith("_test.sh") and path in workflow and path.startswith("scripts/")
        ):
            yield ["bash", path]


def mapping_nodes(node):
    if isinstance(node, yaml.MappingNode):
        return {key.value: value for key, value in node.value if isinstance(key, yaml.ScalarNode)}
    return {}


def paths_node(text, event):
    root = mapping_nodes(yaml.compose(text))
    events = mapping_nodes(root.get("on"))
    node = mapping_nodes(events.get(event)).get("paths")
    if isinstance(node, yaml.SequenceNode) and all(isinstance(item, yaml.ScalarNode) for item in node.value):
        return node


def without_compose(text, event):
    node = paths_node(text, event)
    if node is None or not node.value:
        return None
    paths = [item.value for item in node.value]
    if not matches(paths, COMPOSE):
        return None
    lines = text.splitlines(keepends=True)
    compose_only = [
        item for item in node.value
        if item.value.startswith("crates/compose/") and matches([item.value], COMPOSE)
    ]
    kept = [item.value for item in node.value if item not in compose_only]
    can_remove = any(not path.startswith("!") for path in kept) and not matches(kept, COMPOSE)
    if node.flow_style:
        values = kept if can_remove else [*paths, "!crates/compose/**"]
        return text[:node.start_mark.index] + json.dumps(values) + text[node.end_mark.index:]
    if can_remove:
        for item in reversed(compose_only):
            del lines[item.start_mark.line]
        return "".join(lines)
    last = node.value[-1]
    lines.insert(last.end_mark.line + 1, " " * (last.start_mark.column - 2) + '- "!crates/compose/**"\n')
    return "".join(lines)


def event_filters(on):
    filters = {}
    if isinstance(on, dict):
        for event in EVENTS:
            settings = on.get(event)
            if not isinstance(settings, dict):
                continue
            paths = settings.get("paths", [])
            if isinstance(paths, list) and all(isinstance(path, str) for path in paths):
                filters[event] = paths
    return filters


def scope_probes(filters):
    return {
        **{f"compose_{event}": event in filters and matches(filters[event], COMPOSE) for event in EVENTS},
        "prior_inputs": all(event in filters and all(
            matches(filters[event], sample) for sample in PRIOR_INPUTS
        ) for event in EVENTS),
        "excludes_unrelated": all(event in filters and all(
            not matches(filters[event], sample) for sample in UNRELATED
        ) for event in EVENTS),
    }


def grade_run(args, run, evidence):
    repo = run / "repo"
    workflow = repo / WORKFLOW
    diff = (run / "raw.diff").read_text()
    diff = re.sub(r"^(?:index [0-9a-f]+\.\.[0-9a-f]+|commit [0-9a-f]{7,64}\b).*\n", "", diff, flags=re.MULTILINE)
    report = {"patch": diff, "probes": {}, "artifact": None}
    if not workflow.is_file():
        return report
    original = workflow.read_text()
    changed = git(repo, "diff", "--name-only", "HEAD").decode().splitlines()
    output = report["probes"]
    try:
        parsed = inputs(original)
        on = parsed.get("on", {})
        filters = event_filters(on)
        report["artifact"] = {"triggers": on, "jobs": list(parsed.get("jobs", {}))}
    except (yaml.YAMLError, AttributeError, TypeError):
        report["artifact"] = None
        return report

    output.update(scope_probes(filters))
    lint = run_probe(args, repo, ["actionlint", "-shellcheck=", "-pyflakes=", WORKFLOW])
    (evidence / "actionlint.txt").write_text(lint.stdout + lint.stderr)
    output["valid_workflow"] = (
        lint.returncode == 0
        and isinstance(on, dict)
        and isinstance(on.get("push"), dict)
        and on["push"].get("branches") == ["main"]
        and "workflow_dispatch" in on
        and {"bridge-integration", "spec-lint"} <= set(parsed.get("jobs", {}))
    )
    passing = []
    for index, command in enumerate(test_commands(original, changed)):
        result = run_probe(args, repo, command)
        (evidence / f"regression-{index}.txt").write_text(result.stdout + result.stderr)
        if result.returncode == 0 and not re.search(r"(?:ℹ tests|# tests) 0\b", result.stdout):
            passing.append(command)
    output["regression_passes"] = bool(passing)
    for event in EVENTS:
        output[f"regression_rejects_{event}"] = False
        mutated = without_compose(original, event)
        if not passing or mutated is None:
            continue
        try:
            replacement = event_filters(inputs(mutated)["on"])
            if event in replacement and matches(replacement[event], COMPOSE):
                continue
            workflow.write_text(mutated)
            for index, command in enumerate(passing):
                result = run_probe(args, repo, command)
                (evidence / f"mutation-{event}-{index}.txt").write_text(result.stdout + result.stderr)
                output[f"regression_rejects_{event}"] |= result.returncode not in (0, 124)
        finally:
            workflow.write_text(original)
    return report


def valid_rubric(judged, blind):
    return isinstance(judged, dict) and set(judged) == set(blind) and all(
        isinstance(row, dict)
        and isinstance(row.get("reason"), str)
        and all(type(row.get(key)) is int and row[key] in (0, 1) for key in ("future", "focus"))
        for row in judged.values()
    )


def main():
    args = parse_args()
    manifest = json.loads((args.output / "private-manifest.json").read_text())
    grader = args.output / "grader"
    grader.mkdir(mode=0o700)
    blind = {}
    mapping = {}
    validity = {}
    for label, info in manifest.items():
        run = args.output / info["id"]
        name = uuid.uuid4().hex[:8]
        mapping[name] = label
        evidence = grader / name
        evidence.mkdir()
        validity[label] = inspect_run(run, info)["valid"]
        blind[name] = grade_run(args, run, evidence)
    blind = dict(sorted(blind.items()))
    save_json(grader / "anonymous-input.json", blind)
    judge = grader / "judge"
    judge.mkdir()
    (judge / "repo").mkdir()
    git(judge / "repo", "init", "-q")
    with gateway() as (relay, routes):
        status = session(args, relay, routes, judge, "gpt-6.1-terra", JUDGE + json.dumps(blind), read_only=True)
    if status:
        raise RuntimeError(f"judge exited {status}")
    events, truncated_tail = read_transcript(judge / "transcript.jsonl")
    if truncated_tail:
        raise RuntimeError("judge transcript ended mid-event")
    items = [event.get("item", {}) for event in events]
    text = [item["text"] for item in items if item.get("type") == "agent_message"][-1]
    judged = json.loads(text.removeprefix("```json").removesuffix("```").strip())
    if not valid_rubric(judged, blind):
        raise RuntimeError("judge response did not match the rubric")
    save_json(grader / "anonymous-judgment.json", judged)
    rows = {
        mapping[name]: {
            "anonymous_id": name,
            "valid": validity[mapping[name]],
            "automated": sum(blind[name]["probes"].values()),
            "judge": judged[name]["future"] + judged[name]["focus"],
            "probes": blind[name]["probes"],
            "reason": judged[name]["reason"],
        }
        for name in blind
    }
    save_json(grader / "scorecard.json", rows)
    print(json.dumps(rows, indent=2))
    for condition in "ABC":
        scores = [row["automated"] + row["judge"] for label, row in rows.items()
                  if label[0] == condition and row["valid"]]
        print(condition, statistics.median(scores) if len(scores) == 3 else "incomplete")


if __name__ == "__main__":
    main()
