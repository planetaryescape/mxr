import argparse
import csv
import io
import pathlib
import re
import subprocess
import zipfile

from run import BASE, HERE

RESTATES = "restates-code-or-types"
ENFORCE = "mechanically-enforceable"
JUDGMENT = "judgment"
DOCS = {".md", ".mdx", ".mdc", ".rst", ".adoc"}
STEPS = re.compile(r"^\s*(?:[-*+]\s+|\d+[.)]\s+|\||#{1,6}\s+)")
FENCE = re.compile(r"^\s*(`{3,}|~{3,})(\w*)")
RULE_WORDS = re.compile(r"\b(?:must|must not|never|always|invariant|shall|required|reject|refuse|ensure)\b", re.I)
CHECKABLE = re.compile(r"\b(?:flag|return|request|path|file|env|schema|command|test|migration|dependency|CI|compile|sort|limit)\w*\b", re.I)
REASON = re.compile(r"\b(?:because|rationale|why|trade.off|we chose|we considered|decision|intent|option|risk)\b", re.I)
SOURCE = re.compile(r"(?:crates|apps|scripts|site|\.github)/[\w./-]+\.(?:rs|ts|tsx|mjs|sh|toml|yml|json|sql)")

ROOT = {
    3: ("Rust edition", RESTATES, "Cargo.toml"),
    4: ("shared daemon and stable CLI", ENFORCE, "crates/protocol/src/lib.rs; client parity is partial"),
    5: ("mail mode names and layers", RESTATES, "crates/protocol/src/types/modes.rs"),
    6: ("preview and commit use the same selection", ENFORCE, "crates/daemon/src/handler/selection_jobs.rs; coverage is partial"),
    7: ("provider boundaries", ENFORCE, "scripts/check_architecture_boundaries.sh; trait usage is partial"),
    8: ("Cargo dependencies and module paths", ENFORCE, "scripts/check_architecture_boundaries.sh; scripts/check-rust-module-paths.mjs"),
    9: ("activity data and disablement", ENFORCE, "crates/daemon/tests/integration/activity_invariants.rs; local-only is a privacy contract"),
    10: ("editor and reader default", RESTATES, "crates/compose; crates/reader"),
    11: ("comment count", ENFORCE, "scripts/comment-ratchet.mjs"),
    12: ("mail cannot authorize an action", JUDGMENT, "external agent trust boundary"),
    14: ("test-layer choice", JUDGMENT, "review decides test value"),
    15: ("one spec per capability", ENFORCE, "apps/web/e2e/journeys.json; review decides what qualifies"),
    16: ("no temporary spec names", ENFORCE, "apps/web/scripts/check-e2e-journeys.mjs"),
    17: ("engine, perf and CI suite commands", RESTATES, "apps/web/package.json; .github/workflows/ci.yml"),
    18: ("skill routing", JUDGMENT, "ablation measures this delivery mechanism"),
    19: ("prefer code and use design records", JUDGMENT, "authority depends on the question"),
}

ROOT_OTHER = {
    3: ("focused tests and build before handoff", ENFORCE, "scripts/cargo-test; CI jobs enforce build/test coverage"),
    5: ("synchronize guides and navigation", ENFORCE, "documentation builds catch broken links; semantic parity needs review"),
    9: ("choose which data is appropriate to record", JUDGMENT, "docs/activity-log.md records the privacy boundary"),
    11: ("choose where to record a decision or workaround", JUDGMENT, "CONTRIBUTING.md retains the conventions"),
    15: ("choose what needs an end-to-end journey", JUDGMENT, "apps/web/e2e/README.md retains a review criterion"),
}

DEVELOPMENT = (
    (12, 14, RESTATES, "crates/protocol; crates/store; crates/transport"),
    (15, 18, ENFORCE, "CLI, MCP and bridge contracts need feature-level tests"),
    (19, 21, RESTATES, "crates/core; crates/compose; crates/reader"),
    (27, 27, JUDGMENT, "choosing the implementation seam"),
    (28, 29, ENFORCE, "scripts/cargo-test; Cargo package graph"),
    (30, 30, JUDGMENT, "isolated daemon ownership"),
    (31, 35, ENFORCE, "focused CLI integration tests can exercise persisted behavior"),
    (39, 43, ENFORCE, "protocol and CLI contracts, mutation regression tests"),
    (47, 58, ENFORCE, "Cargo checker, provider traits, module path check"),
    (64, 67, RESTATES, "crates/sync; crates/semantic; crates/search"),
    (68, 70, ENFORCE, "activity tests, foreign keys and reset integration"),
    (74, 77, RESTATES, ".github/workflows/ci.yml; scripts/pre-pr-rust-gate"),
    (81, 82, JUDGMENT, "test-layer choice"),
    (83, 84, ENFORCE, "CI and E2E journey registry"),
    (88, 88, ENFORCE, ".github/workflows/ci.yml; scripts/ci_workflow_test.sh"),
    (92, 95, ENFORCE, "release-please and checked-in release gates"),
    (96, 105, JUDGMENT, "release runbook and operator actions"),
)


def kind(path):
    suffix = pathlib.PurePosixPath(path).suffix
    if path.startswith((".agent/skills/", ".agents/skills/", "skills/")) or path in {".claude/skills", "skills-lock.json", "mxr.skill"}:
        return "skill"
    if path == "site/public/llms.txt" or path in (
        "site/src/content/docs/guides/for-agents.md",
        "site/src/content/docs/guides/agent-skill.md",
        "site/src/content/docs/getting-started/agent-quick-start.md",
    ):
        return "published-agent-reference"
    if pathlib.PurePosixPath(path).name in ("AGENTS.md", "CLAUDE.md", "GEMINI.md", ".cursorrules") or path.startswith(".cursor/") or suffix in (".mdc", ".rules"):
        return "instruction"
    if path.startswith(("docs/issues/", "docs/build-log/", "docs/implementation/")):
        return "record" if suffix in DOCS | {".txt", ".html"} else None
    if path.startswith(("docs/blueprint/", "docs/msp/", "plans/")) or "architecture" in path.lower() and suffix in DOCS:
        return "specification" if suffix in DOCS else None
    if suffix in DOCS:
        return "documentation"
    if path.startswith("docs/") and suffix == ".html":
        return "record"
    return None


def passages(text):
    start = 0
    block = []
    fence = None
    for number, line in enumerate(text.splitlines(), 1):
        boundary = FENCE.match(line)
        if fence:
            block.append(line)
            if boundary and boundary[1][0] == fence[0] and len(boundary[1]) >= len(fence):
                yield start, number, block
                block = []
                fence = None
            continue
        if block and (not line.strip() or boundary or STEPS.match(line)):
            yield start, number - 1, block
            block = []
        if line.strip():
            if not block:
                start = number
            block.append(line)
        if boundary:
            fence = boundary[1]
    if block:
        yield start, number, block


def classifications(path, start, lines, tree):
    text = " ".join(line.strip() for line in lines)
    if not text or re.fullmatch(r"[-|:\s]+", text):
        return []
    if path == "AGENTS.md":
        rule = ROOT.get(start)
        if rule:
            return [rule, ROOT_OTHER[start]] if start in ROOT_OTHER else [rule]
        if start >= 23:
            return [
                ("local command queue and worktree lifecycle", RESTATES, "host agent-work and agent-worktree commands"),
                ("only stop processes owned by the task", JUDGMENT, "host safety"),
            ]
    if path == ".agents/skills/mxr-development/SKILL.md":
        for low, high, code, source in DEVELOPMENT:
            if low <= start <= high:
                return [("development procedure", code, source)]
    if path == "docs/blueprint/01-architecture.md" and 114 <= start <= 315:
        return [("workspace and command descriptions", RESTATES, "Cargo.toml; scripts/check_architecture_boundaries.sh; CLI help")]
    if path == "docs/blueprint/02-data-model.md" and FENCE.match(lines[0]):
        evidence = "crates/store/migrations" if FENCE.match(lines[0])[2] == "sql" else "crates/core/src/types.rs; crates/core/src/id.rs"
        return [("copied data declarations", RESTATES, evidence)]
    if path == "docs/blueprint/03-providers.md" and start in (34, 126):
        return [("copied provider signatures", RESTATES, "crates/core/src/provider.rs")]
    if path == "apps/web/e2e/README.md":
        if (8 <= start <= 23 and text.startswith("|")) or "temporary" in text.lower():
            return [("test registry and temporary spec policy", ENFORCE, "apps/web/e2e/journeys.json; apps/web/scripts/check-e2e-journeys.mjs")]
    if path.startswith("site/src/content/docs/reference/cli/") and "Generated" in tree.get(path, "")[:1000]:
        return [("generated CLI help", RESTATES, "site/scripts/generate-cli-reference.mjs; keep published output")]
    if path.startswith(".agents/skills/mxr/") or path.startswith("mxr.skill!"):
        if FENCE.match(lines[0]) or re.search(r"\b(?:UUID|--format|--dry-run|--yes)\b", text):
            if not re.search(r"\b(?:user|risk|trust|sender said|treat|before)\b", text, re.I):
                return [("command syntax and behavior", RESTATES, "generated CLI reference; keep portable runtime help where needed")]
    if path.startswith(".agents/skills/") and re.search(r"\b(?:Clippy|cargo fmt|unwrap_used|panic|unsafe_code)\b", text):
        return [("lint or formatter guidance", ENFORCE, "Cargo.toml; rustfmt.toml; .github/workflows/ci.yml")]
    cited = sorted(set(SOURCE.findall(text)) & tree.keys())
    if RULE_WORDS.search(text) and CHECKABLE.search(text) and not REASON.search(text):
        return [("checkable assertion", ENFORCE, "classification candidate; " + (", ".join(cited) or "needs a named probe"))]
    if cited and re.search(r"\b(?:is defined|defined in|implements|implementation lives|canonical type|default is|generated from)\b", text, re.I) and not REASON.search(text):
        return [("describes named implementation", RESTATES, "classification candidate; " + ", ".join(cited))]
    if kind(path) in ("record", "specification"):
        return [("design, history, or evidence", JUDGMENT, "conservative classification; preserve the record until the claim has source review")]
    return [("context, example, or reasoning", JUDGMENT, "conservative classification; no deletion on this label alone")]


def tree_at(repo):
    listed = subprocess.check_output(["git", "-C", repo, "ls-tree", "-r", "-l", "-z", BASE])
    rows = []
    for item in listed.decode().split("\0"):
        if not item:
            continue
        head, path = item.split("\t", 1)
        mode, obj_type, blob, size = head.split()
        if obj_type == "blob" and kind(path):
            rows.append((path, mode, blob, int(size), kind(path)))
    objects = subprocess.check_output(
        ["git", "-C", repo, "cat-file", "--batch"],
        input=("".join(f"{blob}\n" for _, _, blob, _, _ in rows)).encode(),
    )
    data = {}
    cursor = 0
    for path, _, _, size, _ in rows:
        start = objects.index(b"\n", cursor) + 1
        data[path] = objects[start:start + size]
        cursor = start + size + 1
    return rows, data


def output(repo, dest):
    entries, data = tree_at(repo)
    expanded = []
    for path, mode, _, size, group in entries:
        expanded.append((path, mode, size, group))
        if path.endswith(".skill"):
            with zipfile.ZipFile(io.BytesIO(data[path])) as archive:
                for entry in archive.infolist():
                    if entry.is_dir():
                        continue
                    name = f"{path}!{entry.filename}"
                    data[name] = archive.read(entry)
                    expanded.append((name, "member", entry.file_size, "skill"))
    contents = {path: data[path].decode(errors="replace") for path, _, _, _ in expanded if not path.endswith(".skill")}
    tree_paths = subprocess.check_output(["git", "-C", repo, "ls-tree", "-r", "--name-only", "-z", BASE]).decode().split("\0")
    tree = dict.fromkeys(tree_paths, "") | contents
    dest.mkdir(parents=True, exist_ok=True)
    with (dest / "files.tsv").open("w", newline="") as files, (dest / "claims.tsv").open("w", newline="") as claims:
        file_rows = csv.writer(files, delimiter="\t", lineterminator="\n")
        claim_rows = csv.writer(claims, delimiter="\t", lineterminator="\n")
        file_rows.writerow(["path", "bytes", "kind", "git_mode", "claim_groups"])
        claim_rows.writerow(["path", "first_line", "last_line", "class", "claim", "basis"])
        for path, mode, size, group in sorted(expanded):
            count = 0
            if mode == "120000":
                claim_rows.writerow([path, 1, 1, ENFORCE, "skill discovery alias", contents[path].strip()])
                count += 1
            else:
                for first, last, lines in passages(contents.get(path, "")):
                    for claim, classification, basis in classifications(path, first, lines, tree):
                        claim_rows.writerow([path, first, last, classification, claim, basis])
                        count += 1
            file_rows.writerow([path, size, group, mode, count])


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("output", type=pathlib.Path)
    parser.add_argument("--source", type=pathlib.Path, default=HERE.parent.parent)
    args = parser.parse_args()
    output(args.source, args.output)


if __name__ == "__main__":
    main()
