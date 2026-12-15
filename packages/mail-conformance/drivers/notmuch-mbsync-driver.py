#!/usr/bin/env python3
"""mail-conformance driver for notmuch + mbsync (isync)."""

import json
import os
import re
import shutil
import subprocess
import sys
import tempfile


def norm_msgid(val):
    if not val:
        return None
    return str(val).strip().lstrip("<").rstrip(">").strip()


def folder_from_path(maildir_root, path):
    rel = os.path.relpath(path, maildir_root)
    parts = rel.split(os.sep)
    return parts[0] if parts else "INBOX"


def walk_notmuch_forest(forest, out):
    if not isinstance(forest, list):
        return
    for item in forest:
        if isinstance(item, dict) and "id" in item:
            out.append(item)
        elif isinstance(item, list):
            walk_notmuch_forest(item, out)


def extract_body_and_attachments(body_parts):
    plain = []
    html_parts = []
    attachments = []

    def visit(parts):
        if not isinstance(parts, list):
            return
        for part in parts:
            if not isinstance(part, dict):
                continue
            ctype = str(part.get("content-type") or "").lower()
            fname = part.get("filename")
            disp = str(part.get("content-disposition") or "").lower()
            content = part.get("content")
            if fname or disp == "attachment":
                size = int(part.get("content-length") or 0)
                if not size and isinstance(content, str):
                    size = len(content.encode("utf-8", errors="ignore"))
                attachments.append(
                    {
                        "filename": fname or "attachment",
                        "content_type": ctype,
                        "size": size,
                    }
                )
            elif isinstance(content, list):
                visit(content)
            elif isinstance(content, str):
                if ctype == "text/plain":
                    plain.append(content)
                elif ctype == "text/html":
                    html_parts.append(content)

    visit(body_parts)
    if plain:
        return "\n".join(plain), attachments
    if html_parts:
        raw_html = "\n".join(html_parts)
        stripped = re.sub(r"<(script|style)[^>]*>.*?</\1>", " ", raw_html, flags=re.I | re.S)
        stripped = re.sub(r"<[^>]+>", " ", stripped)
        return " ".join(stripped.split()), attachments
    return "", attachments


class NotmuchMbsyncDriver:
    def __init__(self):
        self.notmuch_bin = os.environ.get("NOTMUCH_BIN") or shutil.which("notmuch")
        self.mbsync_bin = os.environ.get("MBSYNC_BIN") or shutil.which("mbsync")
        self.docker_image = os.environ.get("NOTMUCH_DOCKER_IMAGE", "mail-conformance-clients:local")
        self.tmpdir = None
        self.maildir = None
        self.notmuch_cfg = None
        self.mbsync_cfg = None
        self.cfg = None
        self.version = self._detect_version()

    def _run_tool(self, tool, args, check=True):
        if self.notmuch_bin and self.mbsync_bin:
            bin_path = self.notmuch_bin if tool == "notmuch" else self.mbsync_bin
            cmd = [bin_path] + args
            env = dict(os.environ)
            if self.notmuch_cfg:
                env["NOTMUCH_CONFIG"] = self.notmuch_cfg
            proc = subprocess.run(cmd, capture_output=True, text=True, timeout=35, env=env)
        else:
            cmd = ["docker", "run", "--rm", "--network=host"]
            if self.tmpdir:
                cmd.extend(["-v", f"{self.tmpdir}:{self.tmpdir}"])
            if self.notmuch_cfg:
                cmd.extend(["-e", f"NOTMUCH_CONFIG={self.notmuch_cfg}"])
            cmd.extend([self.docker_image, tool] + args)
            proc = subprocess.run(cmd, capture_output=True, text=True, timeout=35)
        if check and proc.returncode != 0:
            detail = (proc.stderr or proc.stdout or "").strip()
            raise RuntimeError(f"{tool} {' '.join(args)} exited {proc.returncode}: {detail}")
        return proc.stdout

    def _detect_version(self):
        try:
            nm = self._run_tool("notmuch", ["--version"]).strip().splitlines()[0]
            mb = self._run_tool("mbsync", ["--version"]).strip().splitlines()[0]
            return f"{nm} + {mb}"
        except Exception:
            return "notmuch + mbsync"

    def _setup_workspace(self, cfg):
        if self.tmpdir:
            shutil.rmtree(self.tmpdir, ignore_errors=True)
        self.tmpdir = tempfile.mkdtemp(prefix="notmuch-conformance-")
        self.maildir = os.path.join(self.tmpdir, "maildir")
        for folder in ("INBOX", "Archive", "Trash", "Drafts", "Sent"):
            for sub in ("cur", "new", "tmp"):
                os.makedirs(os.path.join(self.maildir, folder, sub), exist_ok=True)

        self.notmuch_cfg = os.path.join(self.tmpdir, "notmuch-config")
        with open(self.notmuch_cfg, "w", encoding="utf-8") as fh:
            fh.write(
                f"""[database]
path={self.maildir}

[user]
name=Conformance User
primary_email={cfg["email"]}

[new]
tags=new
ignore=

[maildir]
synchronize_flags=true
"""
            )

        self.mbsync_cfg = os.path.join(self.tmpdir, "mbsyncrc")
        with open(self.mbsync_cfg, "w", encoding="utf-8") as fh:
            fh.write(
                f"""IMAPAccount conformance
Host {cfg["imap_host"]}
Port {int(cfg["imap_port"])}
User {cfg["username"]}
Pass {cfg["password"]}
AuthMechs LOGIN
SSLType None

IMAPStore conformance-remote
Account conformance

MaildirStore conformance-local
Path {self.maildir}/
Inbox {self.maildir}/INBOX
SubFolders Verbatim

Channel conformance-inbox
Far :conformance-remote:INBOX
Near :conformance-local:INBOX
Create Both
Expunge Both
Sync All
SyncState *

Channel conformance-archive
Far :conformance-remote:Archive
Near :conformance-local:Archive
Create Both
Expunge Both
Sync All
SyncState *

Channel conformance-trash
Far :conformance-remote:Trash
Near :conformance-local:Trash
Create Both
Expunge Both
Sync All
SyncState *

Channel conformance-drafts
Far :conformance-remote:Drafts
Near :conformance-local:Drafts
Create Both
Expunge Both
Sync All
SyncState *

Channel conformance-sent
Far :conformance-remote:Sent
Near :conformance-local:Sent
Create Both
Expunge Both
Sync All
SyncState *

Group conformance
Channel conformance-inbox
Channel conformance-archive
Channel conformance-trash
Channel conformance-drafts
Channel conformance-sent
"""
            )

    def _sync(self):
        self._run_tool("mbsync", ["-c", self.mbsync_cfg, "conformance"])
        self._run_tool("notmuch", ["new", "--quiet"])

    def _show_messages(self, query):
        raw = self._run_tool(
            "notmuch",
            ["show", "--format=json", "--entire-thread=false", "--body=true", query],
        )
        forest = json.loads(raw or "[]")
        msgs = []
        walk_notmuch_forest(forest, msgs)
        return msgs

    def _to_summary(self, m):
        headers = m.get("headers") or {}
        tags = set(m.get("tags") or [])
        filenames = m.get("filename") or []
        folder = folder_from_path(self.maildir, filenames[0]) if filenames else "INBOX"
        mid = norm_msgid(m.get("id"))
        return {
            "id": mid,
            "message_id": mid,
            "subject": headers.get("Subject") or "",
            "from": headers.get("From") or "",
            "is_unread": "unread" in tags,
            "is_starred": "flagged" in tags,
            "folder": folder,
        }

    def handle(self, req):
        op = req["op"]
        if op == "capabilities":
            return {
                "name": "notmuch+mbsync",
                "version": self.version,
                "core": True,
                "flags": True,
                "folders": True,
                "threading": True,
                "sync_recovery": True,
                "search": True,
                "search_unread": True,
                "drafts": False,
                "draft_sync": False,
                "send": False,
                "reply": False,
                "unsubscribe": False,
            }
        if op == "setup":
            self.cfg = req
            self._setup_workspace(req)
            return {}
        if op == "sync":
            self._sync()
            return {}
        if op == "list_messages":
            folder = req.get("folder")
            query = f"folder:{folder}" if folder else "*"
            msgs = self._show_messages(query)
            return [self._to_summary(m) for m in msgs]
        if op == "read_message":
            mid = req["id"]
            msgs = self._show_messages(f"id:{mid}")
            if not msgs:
                raise RuntimeError(f"message not found: {mid}")
            m = msgs[0]
            headers = m.get("headers") or {}
            body_text, attachments = extract_body_and_attachments(m.get("body") or [])
            return {
                "id": norm_msgid(m.get("id")),
                "message_id": norm_msgid(m.get("id")),
                "subject": headers.get("Subject") or "",
                "from": headers.get("From") or "",
                "body_text": body_text,
                "attachments": attachments,
                "unsubscribe": None,
            }
        if op == "list_threads":
            raw = self._run_tool("notmuch", ["search", "--format=json", "--output=threads", "*"])
            thread_ids = json.loads(raw or "[]")
            threads = []
            for tid in thread_ids:
                raw_t = self._run_tool(
                    "notmuch",
                    ["show", "--format=json", "--entire-thread=true", "--body=false", f"thread:{tid}"],
                )
                msgs = []
                walk_notmuch_forest(json.loads(raw_t or "[]"), msgs)
                threads.append(
                    {
                        "id": str(tid),
                        "message_ids": [norm_msgid(m.get("id")) for m in msgs if m.get("id")],
                    }
                )
            return threads
        if op == "search":
            q = req["query"].strip()
            mapped = []
            for tok in q.split():
                tl = tok.lower()
                if tl == "is:unread":
                    mapped.append("tag:unread")
                elif tl == "is:read":
                    mapped.append("not tag:unread")
                else:
                    mapped.append(tok)
            nm_query = " ".join(mapped)
            msgs = self._show_messages(nm_query)
            return [self._to_summary(m) for m in msgs]
        if op == "mutate":
            mid = req["id"]
            action = req["action"]
            if action == "mark_read":
                self._run_tool("notmuch", ["tag", "-unread", "--", f"id:{mid}"])
            elif action == "mark_unread":
                self._run_tool("notmuch", ["tag", "+unread", "--", f"id:{mid}"])
            elif action == "star":
                self._run_tool("notmuch", ["tag", "+flagged", "--", f"id:{mid}"])
            elif action == "unstar":
                self._run_tool("notmuch", ["tag", "-flagged", "--", f"id:{mid}"])
            elif action in ("archive", "trash"):
                dest_folder = "Archive" if action == "archive" else "Trash"
                msgs = self._show_messages(f"id:{mid}")
                if not msgs:
                    raise RuntimeError(f"message not found: {mid}")
                filenames = msgs[0].get("filename") or []
                for src in filenames:
                    base = os.path.basename(src)
                    clean_base = re.sub(r",U=\d+", "", base)
                    dest = os.path.join(self.maildir, dest_folder, "cur", clean_base)
                    shutil.move(src, dest)
                self._run_tool("notmuch", ["new", "--quiet"])
            else:
                raise ValueError(f"unsupported action: {action}")
            self._sync()
            return {}
        if op == "teardown":
            if self.tmpdir:
                shutil.rmtree(self.tmpdir, ignore_errors=True)
                self.tmpdir = None
            return {}
        raise ValueError(f"unknown op: {op}")


def main():
    driver = NotmuchMbsyncDriver()
    for raw_line in sys.stdin:
        raw_line = raw_line.strip()
        if not raw_line:
            continue
        req = {}
        try:
            req = json.loads(raw_line)
            result = driver.handle(req)
            resp = {"ok": True, "result": result}
        except Exception as exc:
            resp = {"ok": False, "error": str(exc)}
        sys.stdout.write(json.dumps(resp) + "\n")
        sys.stdout.flush()
        if req.get("op") == "teardown":
            break


if __name__ == "__main__":
    main()
