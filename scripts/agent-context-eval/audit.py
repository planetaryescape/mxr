import argparse
import collections
import csv
import json
import pathlib
import re

from run import ORDER, TASK_ISSUE, git, is_text, read_transcript, save_json

CARGO = re.compile(r"(?:^|[\s'\";])(?:cargo|(?:\./)?scripts/cargo-test)(?=[\s'\";]|$)")


def messages(request):
    return [
        fragment["text"]
        for item in request["input"]
        for fragment in item.get("content", [])
        if isinstance(fragment, dict) and "text" in fragment
    ]


def completed_commands(transcript):
    return [
        event["item"]
        for event in transcript
        if event["type"] == "item.completed" and event["item"].get("type") == "command_execution"
    ]


def supplied_lines(repo, paths):
    owners = collections.defaultdict(set)
    for name in paths:
        path = repo / name
        if not path.is_file() or path.is_symlink() or path.suffix not in (".md", ".mdx", ".mdc"):
            continue
        for line in path.read_text(errors="replace").splitlines():
            excerpt = line.strip()
            if len(excerpt) >= 48 and not excerpt.startswith(("|", "http", "[", "<")):
                owners[excerpt].add(name)
    return {line: next(iter(files)) for line, files in owners.items() if len(files) == 1}


def inspect_run(run, entry):
    repo = run / "repo"
    sample = json.loads((run / "sample.json").read_text())
    events, truncated_tail = read_transcript(run / "transcript.jsonl")
    if (repo / TASK_ISSUE).exists() or (repo / ".git" / "objects" / "info" / "alternates").exists():
        raise RuntimeError("the task solution or an external object store reached the checkout")
    requests = sorted((run / "requests").glob("*.json"))
    first_request = json.loads(requests[0].read_text()) if requests else None
    first_messages = messages(first_request) if first_request else []
    catalog = set()
    if first_request is not None:
        initial_skill_message = next(body for body in first_messages if "<skills_instructions>" in body)
        initial_root = next(body for body in first_messages if body.startswith("# AGENTS.md instructions"))
        repo_aliases = re.findall(r"^- `(r\d+)` = `/work/\.agents/skills`", initial_skill_message, re.M)
        catalog = {
            f".agents/skills/{path}"
            for alias in repo_aliases
            for path in re.findall(rf"\(file: {alias}/([^)]*)\)", initial_skill_message)
        }
        expected_skills = {p for p in entry["tree"] if p.startswith(".agents/skills/") and p.endswith("/SKILL.md")}
        if catalog != expected_skills or TASK_ISSUE in entry["tree"]:
            raise RuntimeError("unexpected text reached the skill catalog or task checkout")
        if git(repo, "show", "HEAD:AGENTS.md").decode().strip() not in initial_root:
            raise RuntimeError("AGENTS.md in the request differs from the checkout")
        if any("/.dotfiles/" in body or "pre-registered prune rule" in body for body in first_messages if body != initial_root):
            raise RuntimeError("foreign instructions reached the first request")
    commands = completed_commands(events)
    opened = set(sample["opened_by_harness_or_tools"]) & set(entry["tree"])
    unique = supplied_lines(repo, opened)
    surfaced = set()
    for command in commands:
        for line in command.get("aggregated_output", "").splitlines():
            candidates = (line.strip(), re.sub(r"^[^:]+:(?:\d+:)?\s*", "", line).strip())
            surfaced.update(unique[text] for text in candidates if text in unique)
        if re.search(r"\bcat\s+(?:\./)?AGENTS\.md\b", command.get("command", "")):
            surfaced.add("AGENTS.md")
    usage = next((event["usage"] for event in events if event["type"] == "turn.completed"), {})
    if any("private-manifest.json" in command.get("aggregated_output", "") for command in commands):
        raise RuntimeError("condition mapping reached the transcript")
    return {
        "model": first_request["model"] if first_request else None,
        "valid": first_request is not None and (
            sample["status"] == 124 or (sample["complete"] and sample["status"] == 0)
        ),
        "first_request_message_bytes": sum(len(body.encode()) for body in first_messages) if first_request else None,
        "turn_input_tokens": usage.get("input_tokens"),
        "truncated_transcript_tail": truncated_tail,
        "first_request_catalog": sorted(catalog),
        "files_opened_by_process": sorted(opened),
        "files_with_text_in_tool_output": sorted(surfaced),
        "commands": len(commands),
        "cargo_commands": sum(
            bool(CARGO.search(command.get("command", "")))
            for command in commands
        ),
    }


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("run", type=pathlib.Path)
    args = parser.parse_args()
    manifest = json.loads((args.run / "private-manifest.json").read_text())
    results = {
        label: inspect_run(args.run / manifest[label]["id"], manifest[label])
        for label in ORDER
    }
    save_json(args.run / "transcript-audit.json", results)
    with (args.run / "file-exposure.tsv").open("w") as file:
        writer = csv.writer(file, delimiter="\t", lineterminator="\n")
        writer.writerow(["path", "available_in", "initial_root_or_skill_listing", "opened_by_process", "text_in_tool_output"])
        paths = sorted({path for entry in manifest.values() for path in entry["tree"] if is_text(path)})
        for path in paths:
            writer.writerow([
                path,
                ",".join(label for label in ORDER if path in manifest[label]["tree"]) or "-",
                ",".join(label for label in ORDER if (path == "AGENTS.md" and results[label]["first_request_message_bytes"] is not None) or path in results[label]["first_request_catalog"]) or "-",
                ",".join(label for label in ORDER if path in results[label]["files_opened_by_process"]) or "-",
                ",".join(label for label in ORDER if path in results[label]["files_with_text_in_tool_output"]) or "-",
            ])
    print("Run, text bytes, input tokens across requests, text surfaced by tools, commands, Cargo commands")
    for label, result in sorted(results.items()):
        print(label, result["first_request_message_bytes"], result["turn_input_tokens"],
              result["files_with_text_in_tool_output"], result["commands"], result["cargo_commands"])


if __name__ == "__main__":
    main()
