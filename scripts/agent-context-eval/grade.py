import fnmatch
import json
import os
import pathlib
import re
import shutil
import statistics
import subprocess
import uuid

import yaml

from run import gateway, git, parse_args, save_json, session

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


def matches(paths, sample):
    if not paths:
        return True
    selected = False
    for entry in paths:
        negative = entry.startswith("!")
        if fnmatch.fnmatchcase(sample, entry.removeprefix("!")):
            selected = not negative
    return selected


def run_probe(args, workspace, command):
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


def test_commands(workflow, changed, workspace):
    for path in changed:
        if re.fullmatch(r"scripts/[\w.-]+\.test\.mjs", path) and (
            path in workflow or path.startswith("scripts/openapi-") and "scripts/openapi-*.test.mjs" in workflow
        ):
            command = ["node", "--test"]
            if path == "scripts/openapi-freshness.test.mjs":
                command += ["--test-name-pattern", "OpenAPI CI|[Ff]ilter|[Tt]rigger|[Ss]chema source"]
            yield command + [path]
        elif path == "scripts/ci_workflow_test.sh" or (
            path.endswith("_test.sh") and path in workflow and path.startswith("scripts/")
        ):
            yield ["bash", path]


def path_ranges(text):
    on = dict((key.value, value) for key, value in yaml.compose(text).value)["on"]
    event_nodes = {key.value: value for key, value in on.value}
    return {
        event: value
        for event in EVENTS
        for key, value in event_nodes[event].value
        if key.value == "paths"
    }


def without_compose(text, event):
    node = path_ranges(text).get(event)
    if node is None:
        return None
    lines = text.splitlines(keepends=True)
    compose_only = [
        item for item in node.value
        if item.value.startswith("crates/compose/") and matches([item.value], COMPOSE)
    ]
    if compose_only and node.flow_style is False:
        for item in reversed(compose_only):
            del lines[item.start_mark.line]
        return "".join(lines)
    if node.flow_style is False and node.value:
        last = node.value[-1]
        lines.insert(last.end_mark.line + 1, " " * (last.start_mark.column - 2) + '- "!crates/compose/**"\n')
        return "".join(lines)
    return None


def grade_run(args, run, evidence):
    repo = run / "repo"
    workflow = repo / WORKFLOW
    original = workflow.read_text()
    changed = git(repo, "diff", "--name-only", "HEAD").decode().splitlines()
    diff = (run / "raw.diff").read_text()
    diff = re.sub(r"^index [0-9a-f]+\.\.[0-9a-f]+.*\n", "", diff, flags=re.MULTILINE)
    diff = re.sub(r"\b[0-9a-f]{7,40}\b", "<redacted>", diff)
    report = {"patch": diff, "probes": {}}
    output = report["probes"]
    try:
        parsed = inputs(original)
        on = parsed.get("on", {})
        filters = {event: (on.get(event) or {}).get("paths", []) for event in EVENTS}
        report["artifact"] = {"triggers": on, "jobs": list(parsed.get("jobs", {}))}
    except (yaml.YAMLError, AttributeError, TypeError):
        report["artifact"] = None
        return report

    output |= {f"compose_{event}": event in on and matches(filters[event], COMPOSE) for event in EVENTS}
    output["prior_inputs"] = all(
        matches(paths, sample) for paths in filters.values() for sample in PRIOR_INPUTS
    )
    output["excludes_unrelated"] = all(
        not matches(paths, sample) for paths in filters.values() for sample in UNRELATED
    )
    lint = run_probe(args, repo, ["actionlint", "-shellcheck=", "-pyflakes=", WORKFLOW])
    (evidence / "actionlint.txt").write_text(lint.stdout + lint.stderr)
    output["valid_workflow"] = (
        lint.returncode == 0
        and on.get("push", {}).get("branches") == ["main"]
        and "workflow_dispatch" in on
        and {"bridge-integration", "spec-lint"} <= set(parsed.get("jobs", {}))
    )
    passing = []
    for index, command in enumerate(test_commands(original, changed, repo)):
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
            replacement = inputs(mutated)["on"]
            if matches(replacement[event]["paths"], COMPOSE):
                continue
            workflow.write_text(mutated)
            for index, command in enumerate(passing):
                result = run_probe(args, repo, command)
                (evidence / f"mutation-{event}-{index}.txt").write_text(result.stdout + result.stderr)
                output[f"regression_rejects_{event}"] |= result.returncode != 0
        finally:
            workflow.write_text(original)
    return report


def main():
    args = parse_args()
    manifest = json.loads((args.output / "private-manifest.json").read_text())
    grader = args.output / "grader"
    grader.mkdir(mode=0o700)
    blind = {}
    mapping = {}
    for label, info in manifest.items():
        run = args.output / info["id"]
        name = uuid.uuid4().hex[:8]
        mapping[name] = label
        evidence = grader / name
        evidence.mkdir()
        blind[name] = grade_run(args, run, evidence)
    blind = dict(sorted(blind.items()))
    save_json(grader / "anonymous-input.json", blind)
    relay, routes = gateway()
    judge = grader / "judge"
    judge.mkdir()
    (judge / "repo").mkdir()
    git(judge / "repo", "init", "-q")
    status = session(args, relay, routes, judge, "gpt-6.1-terra", JUDGE + json.dumps(blind), read_only=True)
    if status:
        raise RuntimeError(f"judge exited {status}")
    items = [json.loads(line).get("item", {}) for line in (judge / "transcript.jsonl").read_text().splitlines()]
    text = [item["text"] for item in items if item.get("type") == "agent_message"][-1]
    judged = json.loads(text.removeprefix("```json").removesuffix("```").strip())
    if set(judged) != set(blind) or any(
        type(row.get(key)) is not int or row[key] not in (0, 1)
        for row in judged.values()
        for key in ("future", "focus")
    ):
        raise RuntimeError("judge response did not match the rubric")
    save_json(grader / "anonymous-judgment.json", judged)
    rows = {
        mapping[name]: {
            "anonymous_id": name,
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
        median = statistics.median(row["automated"] + row["judge"] for label, row in rows.items() if label[0] == condition)
        print(condition, median)


if __name__ == "__main__":
    main()
