import argparse
import concurrent.futures
import ctypes
import hashlib
import http.server
import json
import os
import pathlib
import shutil
import socketserver
import struct
import subprocess
import tarfile
import tempfile
import threading
import time
import tomllib
import urllib.error
import urllib.request
import uuid
from contextlib import contextmanager

HERE = pathlib.Path(__file__).resolve().parent
BASE = "bfddb0d08f8316f3bf7490ec9da9f34ce884ed86"
TASK_ISSUE = "docs/issues/openapi-path-filter-misses-compose.md"
ORDER = "B1 C1 A1 A2 B2 C2 C3 A3 B3".split()
BUILD_INPUTS = (
    "crates/humanizer/fixtures/",
    "site/src/content/docs/",
    "vendor/",
)
DOMAIN_DOCS = {
    "docs/blueprint/01-architecture.md",
    "docs/blueprint/15-decision-log.md",
    "docs/blueprint/22-email-modes.md",
}


def git(cwd, *args, **kwargs):
    return subprocess.check_output(["git", "-C", cwd, *args], **kwargs)


def is_text(path):
    return (
        path.endswith((".md", ".mdx", ".mdc", ".skill"))
        and not path.startswith(BUILD_INPUTS)
        or path.startswith((".agent/skills/", ".agents/skills/", ".cursor/", "skills/"))
        or path in {".claude/skills", ".cursorrules", "skills-lock.json"}
    )


def remaining_in_domain(path):
    return path in DOMAIN_DOCS or path.startswith(
        (".agents/skills/email-standards/", ".agents/skills/mxr/")
    )


def save_json(path, data):
    path.write_text(json.dumps(data, indent=2) + "\n")


def make_workspace(source, destination, condition):
    destination.mkdir()
    with subprocess.Popen(
        ["git", "-C", source, "archive", BASE], stdout=subprocess.PIPE
    ) as export:
        with tarfile.open(fileobj=export.stdout, mode="r|") as archive:
            archive.extractall(destination, filter="data")
        if export.wait():
            raise RuntimeError("git archive failed")
    paths = git(source, "ls-tree", "-r", "--name-only", "-z", BASE).decode().split("\0")
    (destination / TASK_ISSUE).unlink()
    if condition != "A":
        for path in filter(is_text, paths):
            if path == TASK_ISSUE or (condition == "B" and remaining_in_domain(path)):
                continue
            (destination / path).unlink()
        root = HERE / ("domain-root.md" if condition == "B" else "minimal-root.md")
        shutil.copyfile(root, destination / "AGENTS.md")
    git(destination, "init", "-q", "--initial-branch=main")
    git(destination, "add", "-A")
    fixed_date = "2026-12-05T18:00:00Z"
    git(
        destination,
        "-c", "user.name=Evaluation",
        "-c", "user.email=evaluation@example.invalid",
        "-c", "commit.gpgsign=false",
        "commit", "-qm", "Initial workspace",
        env=os.environ | {"GIT_AUTHOR_DATE": fixed_date, "GIT_COMMITTER_DATE": fixed_date},
    )
    if git(destination, "status", "--porcelain"):
        raise RuntimeError("eval commit is dirty")
    return {
        "commit": git(destination, "rev-parse", "HEAD").decode().strip(),
        "tree": {
            path: (destination / path).lstat().st_size
            for path in filter(is_text, paths)
            if (destination / path).exists() or (destination / path).is_symlink()
        },
        "executable_tree": hashlib.sha256(b"".join(
            entry + b"\0"
            for entry in git(destination, "ls-tree", "-r", "-z", "HEAD").split(b"\0")
            if entry and not is_text(entry.split(b"\t", 1)[1].decode())
        )).hexdigest(),
    }


class OpenAudit:
    def __init__(self, repo):
        self.libc = ctypes.CDLL(None, use_errno=True)
        self.fd = self.libc.inotify_init1(os.O_NONBLOCK | os.O_CLOEXEC)
        if self.fd < 0:
            raise OSError(ctypes.get_errno(), "inotify_init1")
        self.directories = {}
        for base, dirs, files in os.walk(repo):
            dirs[:] = [name for name in dirs if name != ".git"]
            relative = pathlib.Path(base).relative_to(repo)
            if not any(is_text((relative / name).as_posix()) for name in files):
                continue
            watch = self.libc.inotify_add_watch(self.fd, os.fsencode(base), 0x20)
            if watch < 0:
                os.close(self.fd)
                raise OSError(ctypes.get_errno(), "inotify_add_watch")
            self.directories[watch] = relative
        self.files = set()
        self.overflowed = False
        self.stopped = threading.Event()
        self.thread = threading.Thread(target=self.collect)
        self.thread.start()

    def collect(self):
        while True:
            try:
                chunk = os.read(self.fd, 1 << 18)
            except BlockingIOError:
                if self.stopped.wait(0.05):
                    return
                continue
            offset = 0
            while offset < len(chunk):
                watch, mask, _, size = struct.unpack_from("iIII", chunk, offset)
                offset += 16
                name = os.fsdecode(chunk[offset:offset + size].split(b"\0", 1)[0])
                offset += size
                if mask & 0x4000:
                    self.overflowed = True
                if name and watch in self.directories:
                    path = (self.directories[watch] / name).as_posix()
                    if is_text(path):
                        self.files.add(path)

    def stop(self):
        self.stopped.set()
        self.thread.join()
        os.close(self.fd)
        if self.overflowed:
            raise RuntimeError("inotify audit dropped events")
        return sorted(self.files)


@contextmanager
def gateway():
    config = pathlib.Path("~/.codex/config.toml").expanduser()
    provider = tomllib.loads(config.read_text())["model_providers"]["ai-gateway"]
    auth = provider["auth"]
    token = subprocess.check_output([auth["command"], *auth.get("args", [])]).decode().strip()
    endpoint = provider["base_url"].rstrip("/") + "/responses"
    routes = {}

    class Relay(http.server.BaseHTTPRequestHandler):
        def log_message(self, *_args):
            pass

        def do_POST(self):
            parts = self.path.split("/")
            route = routes.get(parts[1]) if len(parts) > 1 else None
            if not route or parts[2:] != ["responses"]:
                self.send_error(404)
                return
            body = self.rfile.read(int(self.headers["Content-Length"]))
            filename = f"request-{time.time_ns()}.json"
            (route / filename).write_bytes(body)
            headers = {
                "Authorization": f"Bearer {token}",
                "Content-Type": "application/json",
                "Accept": "text/event-stream",
            }
            if "Content-Encoding" in self.headers:
                headers["Content-Encoding"] = self.headers["Content-Encoding"]
            request = urllib.request.Request(endpoint, body, headers)
            try:
                response = urllib.request.urlopen(request, timeout=150)
            except urllib.error.HTTPError as error:
                response = error
            except OSError:
                self.send_error(502)
                return
            try:
                with response:
                    self.send_response(response.status)
                    self.send_header("Content-Type", response.headers.get("Content-Type", "text/plain"))
                    self.end_headers()
                    while chunk := response.read1(65536):
                        self.wfile.write(chunk)
                        self.wfile.flush()
            except (BrokenPipeError, ConnectionResetError):
                return

    with tempfile.TemporaryDirectory(prefix="mxr-relay-", dir="/tmp") as directory:
        relay_socket = pathlib.Path(directory) / "relay.sock"
        with socketserver.ThreadingUnixStreamServer(str(relay_socket), Relay) as relay:
            threading.Thread(target=relay.serve_forever, daemon=True).start()
            try:
                yield relay_socket, routes
            finally:
                relay.shutdown()


def session(args, relay_socket, routes, run, model, prompt, *, read_only=False):
    identifier = uuid.uuid4().hex
    port = 8137
    address = f"http://127.0.0.1:{port}/{identifier}"
    state = run / "state"
    state.mkdir()
    requests = run / "requests"
    requests.mkdir()
    routes[identifier] = requests
    (state / "config.toml").write_text(f"""
model_provider = "relay"
model_reasoning_effort = "low"
approval_policy = "never"
[model_providers.relay]
name = "Evaluation relay"
base_url = "{address}"
wire_api = "responses"
supports_websockets = false
[projects."/work"]
trust_level = "trusted"
""")
    repo = run / "repo"
    args_base = [
        "bwrap", "--unshare-net", "--unshare-pid", "--unshare-ipc", "--unshare-uts", "--die-with-parent",
        "--cap-drop", "ALL", "--clearenv",
        "--ro-bind", "/usr", "/usr", "--ro-bind", "/etc", "/etc",
        "--symlink", "usr/bin", "/bin", "--symlink", "usr/lib", "/lib",
        "--symlink", "usr/lib64", "/lib64", "--proc", "/proc", "--dev", "/dev",
        "--tmpfs", "/tmp", "--dir", "/home", "--dir", "/home/eval",
        "--ro-bind", args.codex.parent, "/opt/codex-bin",
        "--ro-bind", args.node.parent.parent, "/opt/node",
        "--ro-bind", args.actionlint, "/opt/actionlint",
        "--ro-bind", relay_socket, "/relay.sock",
        "--ro-bind", HERE / "relay.mjs", "/opt/relay.mjs",
        "--ro-bind" if read_only else "--bind", repo, "/work",
        "--bind", state, "/state", "--chdir", "/work",
        "--setenv", "HOME", "/home/eval", "--setenv", "CODEX_HOME", "/state",
        "--setenv", "PATH", "/opt/node/bin:/opt:/usr/bin:/bin",
        "--setenv", "GIT_CONFIG_NOSYSTEM", "1",
        "/opt/node/bin/node", "/opt/relay.mjs", str(port),
        "/opt/codex-bin/codex", "exec", "--json", "--ignore-rules",
        "--dangerously-bypass-approvals-and-sandbox", "-m", model, "-",
    ]
    try:
        with (run / "transcript.jsonl").open("w") as transcript, (run / "stderr.txt").open("w") as stderr:
            result = subprocess.run(
                args_base, input=prompt, text=True, stdout=transcript, stderr=stderr, timeout=300
            )
            return result.returncode
    except subprocess.TimeoutExpired:
        return 124
    finally:
        del routes[identifier]


def read_transcript(path):
    events = []
    with path.open() as transcript:
        for line in transcript:
            if not line.strip():
                continue
            try:
                events.append(json.loads(line))
            except json.JSONDecodeError:
                if line.endswith("\n"):
                    raise
                return events, True
    return events, False


def run_sample(args, relay, routes, label, run):
    repo = run / "repo"
    opened = OpenAudit(repo)
    try:
        status = session(args, relay, routes, run, "gpt-6.2-sol", (HERE / "task.txt").read_text())
    finally:
        files = opened.stop()
    git(repo, "add", "-N", "--", ".")
    write_diff = git(repo, "diff", "--no-ext-diff", "--no-color", "--no-renames", "HEAD")
    (run / "raw.diff").write_bytes(write_diff)
    events, truncated_tail = read_transcript(run / "transcript.jsonl")
    result = {
        "condition": label,
        "status": status,
        "complete": any(event["type"] == "turn.completed" for event in events),
        "events": len(events),
        "truncated_transcript_tail": truncated_tail,
        "opened_by_harness_or_tools": files,
    }
    save_json(run / "sample.json", result)
    print(label, json.dumps({k: v for k, v in result.items() if k != "opened_by_harness_or_tools"}), flush=True)


def parse_args():
    parser = argparse.ArgumentParser()
    parser.add_argument("output", type=pathlib.Path)
    parser.add_argument("--source", type=pathlib.Path, default=HERE.parent.parent)
    for binary in ("codex", "node", "actionlint"):
        parser.add_argument(f"--{binary}", type=pathlib.Path, required=True)
    parser.add_argument("--smoke", action="store_true")
    return parser.parse_args()


def main():
    args = parse_args()
    args.output.mkdir(mode=0o700)
    with gateway() as (relay, routes):
        if args.smoke:
            work = args.output / "repo"
            work.mkdir()
            git(work, "init", "-q")
            (work / "AGENTS.md").write_text("# Synthetic instruction marker\n")
            print(session(args, relay, routes, args.output, "gpt-6.2-sol", "Answer exactly READY."))
            return
        manifest = {}
        for label in ORDER:
            slug = uuid.uuid4().hex
            run = args.output / slug
            run.mkdir()
            manifest[label] = {"id": slug} | make_workspace(args.source, run / "repo", label[0])
        if len({entry["executable_tree"] for entry in manifest.values()}) != 1:
            raise RuntimeError("condition commits differ in executable files")
        save_json(args.output / "private-manifest.json", manifest)
        with concurrent.futures.ThreadPoolExecutor(max_workers=3) as pool:
            futures = [
                pool.submit(run_sample, args, relay, routes, label, args.output / manifest[label]["id"])
                for label in ORDER
            ]
            for future in futures:
                future.result()


if __name__ == "__main__":
    main()
