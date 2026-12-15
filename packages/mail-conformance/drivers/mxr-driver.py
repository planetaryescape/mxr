#!/usr/bin/env python3
"""mail-conformance driver for the real mxr daemon and CLI over loopback IMAP + SMTP."""

import json
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time


def norm_msgid(val):
    if not val:
        return None
    return val.strip().lstrip("<").rstrip(">").strip()


class MxrDriver:
    def __init__(self):
        self.mxr_bin = os.environ.get("MXR_BIN") or shutil.which("mxr") or "mxr"
        self.profile_dir = None
        self.env = None
        self.daemon = None
        self.daemon_log = None
        self.envelope_cache = {}

    def _run_mxr(self, *args, check=True):
        proc = subprocess.run(
            [self.mxr_bin, *args],
            env=self.env,
            capture_output=True,
            text=True,
            timeout=30,
        )
        if check and proc.returncode != 0:
            raise RuntimeError(
                f"mxr {' '.join(args)} failed (code {proc.returncode}): {proc.stderr.strip() or proc.stdout.strip()}"
            )
        return proc

    def _run_mxr_json(self, *args):
        proc = self._run_mxr(*args)
        text = proc.stdout.strip()
        if not text:
            return None
        return json.loads(text)

    def _version(self):
        proc = subprocess.run([self.mxr_bin, "--version"], capture_output=True, text=True, timeout=10)
        if proc.returncode == 0:
            return proc.stdout.strip()
        return None

    def _setup(self, params):
        self._teardown()
        self.profile_dir = tempfile.mkdtemp(prefix="mxr-conformance-")
        cfg_dir = os.path.join(self.profile_dir, "config")
        data_dir = os.path.join(self.profile_dir, "data")
        sock_path = os.path.join(self.profile_dir, "mxr.sock")
        os.makedirs(cfg_dir, exist_ok=True)
        os.makedirs(data_dir, exist_ok=True)

        config_toml = f"""[llm]
enabled = false

[accounts.conformance]
name = "Conformance"
email = "{params['email']}"

[accounts.conformance.sync]
type = "imap"
host = "{params['imap_host']}"
port = {int(params['imap_port'])}
username = "{params['username']}"
password_ref = "mxr/conformance-imap"
auth_required = false
use_tls = false
max_connections = 2
archive_folder = "Archive"
trash_folder = "Trash"

[accounts.conformance.send]
type = "smtp"
host = "{params['smtp_host']}"
port = {int(params['smtp_port'])}
username = "{params['username']}"
password_ref = "mxr/conformance-smtp"
auth_required = false
use_tls = false
"""
        with open(os.path.join(cfg_dir, "config.toml"), "w", encoding="utf-8") as fh:
            fh.write(config_toml)

        self.env = os.environ.copy()
        self.env.update(
            {
                "MXR_INSTANCE": f"mxr-conf-{os.getpid()}",
                "MXR_CONFIG_DIR": cfg_dir,
                "MXR_DATA_DIR": data_dir,
                "MXR_SOCKET_PATH": sock_path,
                "MXR_DAEMON_ADDR": f"unix://{sock_path}",
                "MXR_KEYCHAIN": "off",
                "MXR_ACTIVITY": "off",
                "XDG_RUNTIME_DIR": self.profile_dir,
            }
        )

        self.daemon_log = open(os.path.join(self.profile_dir, "daemon.log"), "w+", encoding="utf-8")
        self.daemon = subprocess.Popen(
            [self.mxr_bin, "daemon", "--foreground", "--no-bridge"],
            env=self.env,
            stdout=self.daemon_log,
            stderr=subprocess.STDOUT,
        )
        deadline = time.time() + 15.0
        while time.time() < deadline:
            if os.path.exists(sock_path):
                return
            if self.daemon.poll() is not None:
                self.daemon_log.seek(0)
                raise RuntimeError(f"mxr daemon exited early: {self.daemon_log.read()}")
            time.sleep(0.05)
        raise RuntimeError("timed out waiting for mxr daemon socket")

    def _teardown(self):
        if self.daemon is not None:
            try:
                self.daemon.send_signal(signal.SIGINT)
                self.daemon.wait(timeout=5)
            except Exception:
                try:
                    self.daemon.kill()
                except Exception:
                    pass
            self.daemon = None
        if self.daemon_log is not None:
            try:
                self.daemon_log.close()
            except Exception:
                pass
            self.daemon_log = None
        if self.profile_dir and os.path.isdir(self.profile_dir):
            shutil.rmtree(self.profile_dir, ignore_errors=True)
            self.profile_dir = None

    def _parse_unsubscribe(self, raw):
        if not raw or raw == "None":
            return None
        if isinstance(raw, dict):
            if "OneClick" in raw and isinstance(raw["OneClick"], dict):
                return {
                    "kind": "one_click",
                    "url": str(raw["OneClick"].get("url") or ""),
                    "one_click": True,
                }
            if "HttpLink" in raw and isinstance(raw["HttpLink"], dict):
                return {
                    "kind": "http",
                    "url": str(raw["HttpLink"].get("url") or ""),
                    "one_click": False,
                }
            if "Mailto" in raw and isinstance(raw["Mailto"], dict):
                addr = str(raw["Mailto"].get("address") or "")
                url = addr if addr.lower().startswith("mailto:") else f"mailto:{addr}"
                return {
                    "kind": "mailto",
                    "url": url,
                    "one_click": False,
                }
            if "BodyLink" in raw and isinstance(raw["BodyLink"], dict):
                return {
                    "kind": "body_link",
                    "url": str(raw["BodyLink"].get("url") or ""),
                    "one_click": False,
                }
        return None

    def _parse_flags(self, item):
        flags = item.get("flags")
        if isinstance(flags, int):
            is_unread = (flags & 0b0000_0001) == 0
            is_starred = (flags & 0b0000_0010) != 0
            return is_unread, is_starred
        if isinstance(flags, str):
            tokens = {t.strip().upper() for t in re.split(r"[|,\s]+", flags) if t.strip()}
            return ("READ" not in tokens and "SEEN" not in tokens), (
                "STARRED" in tokens or "FLAGGED" in tokens
            )
        if isinstance(flags, list):
            tokens = {str(t).strip().upper() for t in flags}
            return ("READ" not in tokens and "SEEN" not in tokens), (
                "STARRED" in tokens or "FLAGGED" in tokens
            )
        if "read" in item:
            is_unread = not bool(item["read"])
        elif "is_read" in item:
            is_unread = not bool(item["is_read"])
        else:
            is_unread = bool(item.get("is_unread", False))
        is_starred = bool(item.get("starred", item.get("is_starred", False)))
        return is_unread, is_starred

    def _extract_messages(self, data):
        if isinstance(data, list):
            items = data
        elif isinstance(data, dict):
            items = (
                data.get("messages")
                or data.get("results")
                or data.get("items")
                or data.get("envelopes")
                or []
            )
        else:
            items = []
        out = []
        for item in items:
            if not isinstance(item, dict):
                continue
            mid = item.get("id") or item.get("message_id")
            if not mid:
                continue
            from_field = item.get("from")
            if isinstance(from_field, dict):
                name = from_field.get("name") or ""
                addr = from_field.get("email") or from_field.get("address") or ""
                from_str = f"{name} <{addr}>".strip() if name else addr
            elif isinstance(from_field, list) and from_field:
                first = from_field[0]
                if isinstance(first, dict):
                    name = first.get("name") or ""
                    addr = first.get("email") or first.get("address") or ""
                    from_str = f"{name} <{addr}>".strip() if name else addr
                else:
                    from_str = str(first)
            else:
                from_str = str(from_field or "")

            rfc_id = (
                item.get("message_id_header")
                or item.get("rfc_message_id")
                or item.get("internet_message_id")
                or item.get("header_message_id")
            )
            if not rfc_id:
                rfc_id = self._fetch_rfc_msgid(mid)
            is_unread, is_starred = self._parse_flags(item)
            unsub = self._parse_unsubscribe(item.get("unsubscribe"))
            entry = {
                "id": str(mid),
                "message_id": norm_msgid(rfc_id),
                "subject": str(item.get("subject") or ""),
                "from": from_str,
                "is_unread": is_unread,
                "is_starred": is_starred,
                "folder": None,
            }
            self.envelope_cache[str(mid)] = {
                **entry,
                "unsubscribe": unsub,
            }
            out.append(entry)
        return out

    def _fetch_rfc_msgid(self, msg_id):
        proc = self._run_mxr("headers", str(msg_id), "--format", "json", check=False)
        if proc.returncode != 0 or not proc.stdout.strip():
            return None
        try:
            payload = json.loads(proc.stdout)
        except Exception:
            return None
        headers = payload if isinstance(payload, list) else payload.get("headers") or []
        if isinstance(headers, dict):
            for k, v in headers.items():
                if k.lower() == "message-id":
                    return str(v)
        elif isinstance(headers, list):
            for entry in headers:
                if isinstance(entry, dict):
                    k = str(entry.get("name") or entry.get("key") or "").lower()
                    if k == "message-id":
                        return str(entry.get("value") or "")
                    if "headers" in entry:
                        sub = entry["headers"]
                        if isinstance(sub, dict):
                            for sk, sv in sub.items():
                                if sk.lower() == "message-id":
                                    return str(sv)
                        elif isinstance(sub, list):
                            for pair in sub:
                                if isinstance(pair, dict) and str(pair.get("name", "")).lower() == "message-id":
                                    return str(pair.get("value") or "")
        return None

    def handle(self, req):
        op = req["op"]
        if op == "capabilities":
            return {
                "name": "mxr",
                "version": self._version(),
                "core": True,
                "flags": True,
                "folders": True,
                "threading": True,
                "sync_recovery": True,
                "search": True,
                "search_unread": True,
                "drafts": True,
                "draft_sync": True,
                "send": True,
                "reply": True,
                "unsubscribe": True,
            }
        if op == "setup":
            self.envelope_cache = {}
            self._setup(req)
            return {}
        if op == "sync":
            self._run_mxr("sync", "--wait")
            return {}
        if op == "list_messages":
            folder = req.get("folder")
            if folder:
                data = self._run_mxr_json(
                    "search",
                    f"label:{folder.lower()}",
                    "--format",
                    "json",
                    "--limit",
                    "100",
                )
                return self._extract_messages(data)
            threads_data = self._run_mxr_json("threads", "--format", "json", "--limit", "200")
            raw_threads = (
                threads_data
                if isinstance(threads_data, list)
                else (threads_data.get("threads") or threads_data.get("items") or [])
                if isinstance(threads_data, dict)
                else []
            )
            seen = set()
            all_items = []
            for t in raw_threads:
                if not isinstance(t, dict):
                    continue
                tid = t.get("id") or t.get("thread_id")
                if not tid:
                    continue
                detail = self._run_mxr_json("thread", str(tid), "--format", "json")
                msgs = self._extract_messages(detail)
                for m in msgs:
                    if m["id"] not in seen:
                        seen.add(m["id"])
                        all_items.append(m)
            return all_items
        if op == "read_message":
            mid = req["id"]
            data = self._run_mxr_json("cat", str(mid), "--format", "json")
            msg = data.get("message") if isinstance(data, dict) and "message" in data else data
            body = ""
            if isinstance(msg, dict):
                body = (
                    msg.get("text_plain")
                    or msg.get("body_text")
                    or msg.get("text")
                    or msg.get("plain_body")
                    or msg.get("body")
                    or ""
                )
                if isinstance(body, dict):
                    body = body.get("text_plain") or body.get("text") or body.get("plain") or ""
                if not body and msg.get("text_html"):
                    rendered = self._run_mxr("cat", str(mid), "--format", "table", check=False)
                    if rendered.returncode == 0 and rendered.stdout.strip():
                        body = rendered.stdout
            raw_atts = (msg.get("attachments") if isinstance(msg, dict) else None) or []
            atts = []
            for a in raw_atts:
                if isinstance(a, dict):
                    atts.append(
                        {
                            "filename": str(a.get("filename") or a.get("name") or ""),
                            "content_type": a.get("mime_type") or a.get("content_type"),
                            "size": a.get("size_bytes") or a.get("size"),
                        }
                    )
            cached = self.envelope_cache.get(str(mid), {})
            unsub = cached.get("unsubscribe")
            return {
                "id": str(mid),
                "message_id": cached.get("message_id") or norm_msgid(self._fetch_rfc_msgid(mid)),
                "subject": cached.get("subject") or str((msg or {}).get("subject") or ""),
                "from": cached.get("from") or str((msg or {}).get("from") or ""),
                "body_text": str(body),
                "attachments": atts,
                "unsubscribe": unsub,
            }
        if op == "list_threads":
            data = self._run_mxr_json("threads", "--format", "json", "--limit", "100")
            items = data if isinstance(data, list) else (data.get("threads") or data.get("items") or [])
            out = []
            for t in items:
                if not isinstance(t, dict):
                    continue
                tid = str(t.get("id") or t.get("thread_id") or "")
                if not tid:
                    continue
                detail = self._run_mxr_json("thread", tid, "--format", "json")
                t_msgs = detail.get("messages") if isinstance(detail, dict) else []
                mids = []
                for m in t_msgs or []:
                    if isinstance(m, dict):
                        cid = m.get("id")
                        rfc = m.get("rfc_message_id") or m.get("message_id") or (self._fetch_rfc_msgid(cid) if cid else None)
                        if rfc:
                            mids.append(norm_msgid(rfc))
                out.append(
                    {
                        "id": tid,
                        "subject": str(t.get("subject") or ""),
                        "message_ids": mids,
                    }
                )
            return out
        if op == "search":
            data = self._run_mxr_json("search", req["query"], "--format", "json", "--limit", "100")
            return self._extract_messages(data)
        if op == "mutate":
            mid = str(req["id"])
            action = req["action"]
            if action == "mark_read":
                self._run_mxr("read", mid, "--yes")
            elif action == "mark_unread":
                self._run_mxr("unread", mid, "--yes")
            elif action == "star":
                self._run_mxr("star", mid, "--yes")
            elif action == "unstar":
                self._run_mxr("unstar", mid, "--yes")
            elif action == "archive":
                self._run_mxr("archive", mid, "--yes")
            elif action == "trash":
                self._run_mxr("trash", mid, "--yes")
            else:
                raise ValueError(f"unsupported action {action}")
            return {}
        if op == "save_draft":
            args = ["compose", "--draft", "--format", "json", "--subject", req["subject"], "--body", req["body"]]
            for to in req.get("to", []):
                args.extend(["--to", to])
            for cc in req.get("cc", []):
                args.extend(["--cc", cc])
            for bcc in req.get("bcc", []):
                args.extend(["--bcc", bcc])
            data = self._run_mxr_json(*args)
            draft_id = str((data or {}).get("draft_id") or (data or {}).get("id") or "")
            if not draft_id:
                drafts = self._run_mxr_json("drafts", "--format", "json")
                items = drafts if isinstance(drafts, list) else (drafts.get("drafts") or [])
                if items:
                    draft_id = str(items[0].get("id") or "")
            if draft_id:
                self._run_mxr("drafts", "push", draft_id, check=False)
            return {"draft_id": draft_id}
        if op == "send":
            args = ["compose", "--yes", "--subject", req["subject"], "--body", req["body"]]
            for to in req.get("to", []):
                args.extend(["--to", to])
            for cc in req.get("cc", []):
                args.extend(["--cc", cc])
            for bcc in req.get("bcc", []):
                args.extend(["--bcc", bcc])
            self._run_mxr(*args)
            return {}
        if op == "reply":
            self._run_mxr("reply", str(req["message_id"]), "--body", req["body"], "--no-signature", "--yes")
            return {}
        if op == "teardown":
            self._teardown()
            return {}
        raise ValueError(f"unknown op: {op}")


def main():
    driver = MxrDriver()
    try:
        for raw_line in sys.stdin:
            raw_line = raw_line.strip()
            if not raw_line:
                continue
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
    finally:
        driver._teardown()


if __name__ == "__main__":
    main()
