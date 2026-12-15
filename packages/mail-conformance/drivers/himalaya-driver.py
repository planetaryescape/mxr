#!/usr/bin/env python3
"""mail-conformance driver for Himalaya v3 (https://github.com/pimalaya/himalaya)."""

import json
import os
import re
import shutil
import subprocess
import sys
import tempfile


def decode_json_output(raw):
    text = raw.strip()
    if not text:
        return None
    try:
        return json.loads(text)
    except json.JSONDecodeError:
        lines = [ln for ln in text.splitlines() if ln.strip()]
        for ln in reversed(lines):
            try:
                return json.loads(ln)
            except json.JSONDecodeError:
                continue
        raise


def norm_msgid(val):
    if not val:
        return None
    return str(val).strip().lstrip("<").rstrip(">").strip()


def format_addr(obj):
    if obj is None:
        return ""
    if isinstance(obj, str):
        return obj
    if isinstance(obj, dict):
        name = obj.get("name") or ""
        addr = obj.get("email") or obj.get("addr") or obj.get("address") or ""
        if name and addr:
            return f"{name} <{addr}>"
        return addr or name
    if isinstance(obj, list):
        return ", ".join(format_addr(x) for x in obj)
    return str(obj)


def parse_flags(raw_flags):
    out = set()
    for f in raw_flags or []:
        if isinstance(f, dict):
            iana = f.get("iana")
            raw = f.get("raw")
            if iana:
                out.add(str(iana).lower())
            if raw:
                out.add(str(raw).lower().lstrip("\\"))
        else:
            out.add(str(f).lower().lstrip("\\"))
    return out


class HimalayaDriver:
    def __init__(self):
        self.himalaya_bin = os.environ.get("HIMALAYA_BIN") or shutil.which("himalaya")
        self.docker_image = os.environ.get("HIMALAYA_DOCKER_IMAGE", "mail-conformance-clients:local")
        self.tmpdir = None
        self.config_path = None
        self.cfg = None
        self.envelopes = {}
        self.version = self._detect_version()

    def _base_cmd(self):
        if self.himalaya_bin:
            return [self.himalaya_bin]
        cmd = ["docker", "run", "--rm", "--network=host"]
        if self.tmpdir:
            cmd.extend(["-v", f"{self.tmpdir}:{self.tmpdir}"])
        cmd.extend([self.docker_image, "himalaya"])
        return cmd

    def _detect_version(self):
        try:
            proc = subprocess.run(
                self._base_cmd() + ["--version"],
                capture_output=True,
                text=True,
                timeout=15,
            )
            first = (proc.stdout or proc.stderr or "").strip().splitlines()
            return first[0] if first else "himalaya"
        except Exception:
            return "himalaya"

    def _run(self, args, expect_json=True, check=True, stdin_text=None):
        cmd = self._base_cmd() + ["-c", self.config_path]
        if expect_json:
            cmd.append("--json")
        cmd.extend(args)
        proc = subprocess.run(
            cmd,
            input=stdin_text,
            capture_output=True,
            text=True,
            timeout=35,
        )
        if check and proc.returncode != 0:
            detail = (proc.stderr or proc.stdout or "").strip()
            raise RuntimeError(f"himalaya {' '.join(args)} exited {proc.returncode}: {detail}")
        if expect_json:
            return decode_json_output(proc.stdout)
        return proc.stdout

    def _write_config(self, cfg):
        if self.tmpdir:
            shutil.rmtree(self.tmpdir, ignore_errors=True)
        self.tmpdir = tempfile.mkdtemp(prefix="himalaya-conformance-")
        self.config_path = os.path.join(self.tmpdir, "config.toml")
        content = f"""[accounts.test]
default = true
email = {json.dumps(cfg["email"])}
display-name = "Conformance User"

[accounts.test.imap]
server = "imap://{cfg["imap_host"]}:{int(cfg["imap_port"])}"

[accounts.test.imap.sasl.plain]
username = {json.dumps(cfg["username"])}
password.raw = {json.dumps(cfg["password"])}

[accounts.test.smtp]
server = "smtp://{cfg["smtp_host"]}:{int(cfg["smtp_port"])}"

[accounts.test.smtp.sasl.plain]
username = {json.dumps(cfg["username"])}
password.raw = {json.dumps(cfg["password"])}
"""
        with open(self.config_path, "w", encoding="utf-8") as fh:
            fh.write(content)

    def _extract_envelopes(self, payload):
        if isinstance(payload, list):
            return payload
        if isinstance(payload, dict):
            for key in ("envelopes", "items", "messages", "data"):
                val = payload.get(key)
                if isinstance(val, list):
                    return val
        return []

    def _sync_all(self):
        self.envelopes = {}
        for folder in ("INBOX", "Archive", "Trash", "Drafts", "Sent"):
            try:
                data = self._run(["envelope", "list", "-m", folder, "-s", "200"])
            except Exception as exc:
                if folder == "INBOX":
                    raise
                _ = exc
                continue
            for env in self._extract_envelopes(data):
                uid = str(env.get("id", ""))
                if not uid:
                    continue
                flags = parse_flags(env.get("flags"))
                key = f"{folder}:{uid}"
                self.envelopes[key] = {
                    "id": key,
                    "folder": folder,
                    "uid": uid,
                    "message_id": norm_msgid(env.get("message_id") or env.get("messageId")),
                    "subject": env.get("subject") or "",
                    "from": format_addr(env.get("from")),
                    "is_unread": "seen" not in flags,
                    "is_starred": "flagged" in flags,
                }

    def handle(self, req):
        op = req["op"]
        if op == "capabilities":
            return {
                "name": "himalaya",
                "version": self.version,
                "core": True,
                "flags": True,
                "folders": True,
                "threading": False,
                "sync_recovery": True,
                "search": True,
                "search_unread": True,
                "drafts": True,
                "draft_sync": True,
                "send": True,
                "reply": True,
                "unsubscribe": False,
            }
        if op == "setup":
            self.cfg = req
            self.envelopes = {}
            self._write_config(req)
            return {}
        if op == "sync":
            self._sync_all()
            return {}
        if op == "list_messages":
            folder = req.get("folder")
            out = []
            for m in self.envelopes.values():
                if folder and m["folder"].lower() != folder.lower():
                    continue
                out.append(
                    {
                        "id": m["id"],
                        "message_id": m["message_id"],
                        "subject": m["subject"],
                        "from": m["from"],
                        "is_unread": m["is_unread"],
                        "is_starred": m["is_starred"],
                        "folder": m["folder"],
                    }
                )
            return out
        if op == "read_message":
            m = self.envelopes[req["id"]]
            data = self._run(["message", "read", "-m", m["folder"], m["uid"]])
            body_text = ""
            if isinstance(data, dict):
                body_text = (
                    data.get("plain")
                    or data.get("body")
                    or data.get("text")
                    or data.get("html")
                    or ""
                )
                if isinstance(body_text, dict):
                    body_text = body_text.get("plain") or body_text.get("text") or str(body_text)
                if not body_text and isinstance(data.get("parts"), list):
                    texts = []
                    for p in data["parts"]:
                        if isinstance(p, dict):
                            ct = str(p.get("contentType") or p.get("mime") or "").lower()
                            if ct.startswith("text/") and isinstance(p.get("body"), str):
                                texts.append(p["body"])
                    body_text = "\n".join(texts)
            elif isinstance(data, str):
                body_text = data

            attachments = []
            try:
                att_data = self._run(["attachment", "list", "-m", m["folder"], m["uid"]])
                att_items = (
                    att_data
                    if isinstance(att_data, list)
                    else (att_data.get("attachments") or att_data.get("items") or [])
                    if isinstance(att_data, dict)
                    else []
                )
                for a in att_items:
                    if isinstance(a, dict):
                        attachments.append(
                            {
                                "filename": a.get("filename") or a.get("name") or "",
                                "content_type": a.get("mime") or a.get("contentType") or a.get("content_type") or "",
                                "size": int(a.get("size") or 0),
                            }
                        )
            except Exception:
                pass

            return {
                "id": m["id"],
                "message_id": m["message_id"],
                "subject": m["subject"],
                "from": m["from"],
                "body_text": body_text,
                "attachments": attachments,
                "unsubscribe": None,
            }
        if op == "search":
            q = req["query"].strip()
            mapped_tokens = []
            for tok in q.split():
                tl = tok.lower()
                if tl == "is:unread":
                    mapped_tokens.append("not is:read")
                elif tl == "is:read":
                    mapped_tokens.append("is:read")
                else:
                    mapped_tokens.append(tok)
            h_query = " ".join(mapped_tokens)
            data = self._run(["envelope", "search", "-m", "INBOX", "-s", "200", h_query])
            out = []
            for env in self._extract_envelopes(data):
                uid = str(env.get("id", ""))
                flags = parse_flags(env.get("flags"))
                out.append(
                    {
                        "id": f"INBOX:{uid}",
                        "message_id": norm_msgid(env.get("message_id") or env.get("messageId")),
                        "subject": env.get("subject") or "",
                        "from": format_addr(env.get("from")),
                        "is_unread": "seen" not in flags,
                        "is_starred": "flagged" in flags,
                        "folder": "INBOX",
                    }
                )
            return out
        if op == "mutate":
            m = self.envelopes[req["id"]]
            action = req["action"]
            if action == "mark_read":
                self._run(["flag", "add", "-m", m["folder"], "-f", "seen", m["uid"]])
                m["is_unread"] = False
            elif action == "mark_unread":
                self._run(["flag", "remove", "-m", m["folder"], "-f", "seen", m["uid"]])
                m["is_unread"] = True
            elif action == "star":
                self._run(["flag", "add", "-m", m["folder"], "-f", "flagged", m["uid"]])
                m["is_starred"] = True
            elif action == "unstar":
                self._run(["flag", "remove", "-m", m["folder"], "-f", "flagged", m["uid"]])
                m["is_starred"] = False
            elif action == "archive":
                self._run(["message", "move", "-f", m["folder"], "-t", "Archive", m["uid"]])
            elif action == "trash":
                self._run(["message", "move", "-f", m["folder"], "-t", "Trash", m["uid"]])
            else:
                raise ValueError(f"unsupported action: {action}")
            return {}
        if op == "save_draft":
            args = [
                "message",
                "compose",
                "-s",
                req["subject"],
                "--body",
                req["body"],
                "--save",
                "Drafts",
            ]
            for rcpt in req.get("to", []):
                args.extend(["-t", rcpt])
            self._run(args)
            return {"draft_id": "draft"}
        if op == "send":
            args = [
                "message",
                "compose",
                "-s",
                req["subject"],
                "--body",
                req["body"],
                "--send",
                "--no-save",
            ]
            for rcpt in req.get("to", []):
                args.extend(["-t", rcpt])
            for rcpt in req.get("cc", []):
                args.extend(["--cc", rcpt])
            for rcpt in req.get("bcc", []):
                args.extend(["--bcc", rcpt])
            self._run(args)
            return {}
        if op == "reply":
            m = self.envelopes[req["message_id"]]
            self._run(
                [
                    "message",
                    "reply",
                    "-m",
                    m["folder"],
                    "--body",
                    req["body"],
                    "--send",
                    "--no-save",
                    m["uid"],
                ]
            )
            return {}
        if op == "teardown":
            if self.tmpdir:
                shutil.rmtree(self.tmpdir, ignore_errors=True)
                self.tmpdir = None
            return {}
        raise ValueError(f"unknown op: {op}")


def main():
    driver = HimalayaDriver()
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
