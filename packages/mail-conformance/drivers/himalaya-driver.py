#!/usr/bin/env python3
"""mail-conformance driver for Himalaya v3 (https://github.com/pimalaya/himalaya)."""

import base64
import json
import os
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
    keywords = []
    for f in raw_flags or []:
        if isinstance(f, dict):
            iana = f.get("iana")
            raw = f.get("raw")
            if iana:
                out.add(str(iana).lower())
            if raw:
                r = str(raw)
                out.add(r.lower().lstrip("\\"))
                if not r.startswith("\\"):
                    keywords.append(r)
        else:
            s = str(f)
            out.add(s.lower().lstrip("\\"))
            if not s.startswith("\\") and s.lower() not in ("seen", "flagged", "draft", "answered", "deleted", "recent"):
                keywords.append(s)
    return out, sorted(set(keywords))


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
        cert_line = ""
        if cfg.get("tls_cert_pem"):
            ca_path = os.path.join(self.tmpdir, "ca.pem")
            with open(ca_path, "w", encoding="utf-8") as fh:
                fh.write(cfg["tls_cert_pem"])
            cert_line = f'tls.cert = {json.dumps(ca_path)}\n'

        imap_tls = cfg.get("imap_tls", "plain")
        imap_scheme = "imaps" if imap_tls == "implicit_tls" else "imap"
        imap_starttls = "tls.start-tls = true\n" if imap_tls == "starttls" else ""

        smtp_tls = cfg.get("smtp_tls", "plain")
        smtp_scheme = "smtps" if smtp_tls == "implicit_tls" else "smtp"
        smtp_starttls = "tls.start-tls = true\n" if smtp_tls == "starttls" else ""

        content = f"""[accounts.test]
default = true
email = {json.dumps(cfg["email"])}
display-name = "Conformance User"

[accounts.test.imap]
server = "{imap_scheme}://{cfg["imap_host"]}:{int(cfg["imap_port"])}"
{imap_starttls}{cert_line}
[accounts.test.imap.sasl.plain]
username = {json.dumps(cfg["username"])}
password.raw = {json.dumps(cfg["password"])}

[accounts.test.smtp]
server = "{smtp_scheme}://{cfg["smtp_host"]}:{int(cfg["smtp_port"])}"
{smtp_starttls}{cert_line}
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

    def _list_mailboxes(self):
        data = self._run(["mailbox", "list"])
        items = (
            data
            if isinstance(data, list)
            else (data.get("mailboxes") or data.get("items") or [])
            if isinstance(data, dict)
            else []
        )
        out = []
        for mb in items:
            if isinstance(mb, dict):
                name = str(mb.get("name") or "")
                if name:
                    out.append(
                        {
                            "name": name,
                            "special_use": mb.get("role"),
                            "delimiter": mb.get("delim"),
                        }
                    )
            elif isinstance(mb, str):
                out.append({"name": mb, "special_use": None, "delimiter": None})
        return out

    def _sync_all(self):
        self.envelopes = {}
        try:
            folders = [m["name"] for m in self._list_mailboxes()]
        except Exception:
            folders = ["INBOX", "Archive", "Trash", "Drafts", "Sent"]
        if not any(f.lower() == "inbox" for f in folders):
            folders.insert(0, "INBOX")
        seen_folders = set()
        dedup_folders = []
        for f in folders:
            key = f.lower()
            if key not in seen_folders:
                seen_folders.add(key)
                dedup_folders.append(f)
        for folder in dedup_folders:
            try:
                data = self._run(["envelope", "list", "-m", folder, "-s", "200"])
            except Exception:
                if folder.upper() == "INBOX":
                    raise
                continue
            for env in self._extract_envelopes(data):
                uid = str(env.get("id", ""))
                if not uid:
                    continue
                flags, keywords = parse_flags(env.get("flags"))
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
                    "keywords": keywords,
                    "date": env.get("date"),
                }

    def _write_temp_attachments(self, attachments):
        paths = []
        if not attachments:
            return paths
        att_dir = tempfile.mkdtemp(prefix="att-", dir=self.tmpdir)
        for att in attachments:
            fname = os.path.basename(att["filename"]) or "attachment.bin"
            p = os.path.join(att_dir, fname)
            with open(p, "wb") as fh:
                fh.write(base64.b64decode(att["data_base64"]))
            paths.append(p)
        return paths

    def handle(self, req):
        op = req["op"]
        if op == "capabilities":
            return {
                "name": "himalaya",
                "version": self.version,
                "core": True,
                "flags": True,
                "folders": True,
                "folder_crud": True,
                "keywords": False,
                "attachments_download": True,
                "threading": False,
                "sync_recovery": True,
                "qresync": False,
                "idle": False,
                "search": True,
                "search_unread": True,
                "search_boolean": False,
                "search_attachment": False,
                "drafts": True,
                "draft_sync": True,
                "draft_crud": False,
                "send": True,
                "reply": True,
                "reply_all": True,
                "forward": True,
                "send_attachments": True,
                "tls": False,
                "starttls": False,
                "auth_strict": True,
                "eai_utf8": False,
                "unsubscribe": False,
                "unsubscribe_execute": False,
                "html_render": False,
                "auth_results": False,
                "mbox_export": False,
                "imip": False,
                "jmap": False,
                "pop3": False,
                "crypto_mime": True,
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
                        "keywords": m["keywords"],
                        "date": m["date"],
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
                if not str(body_text).strip() and isinstance(data.get("parts"), list):
                    texts = []
                    for p in data["parts"]:
                        if isinstance(p, dict):
                            ct = str(p.get("contentType") or p.get("mime") or "").lower()
                            if ct.startswith("text/") and isinstance(p.get("body"), str) and p["body"].strip():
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
                "date": m["date"],
                "body_text": str(body_text),
                "attachments": attachments,
                "unsubscribe": None,
            }
        if op == "download_attachment":
            m = self.envelopes[req["message_id"]]
            want = req["filename"]
            att_data = self._run(["attachment", "list", "-m", m["folder"], m["uid"]])
            att_items = (
                att_data
                if isinstance(att_data, list)
                else (att_data.get("attachments") or att_data.get("items") or [])
                if isinstance(att_data, dict)
                else []
            )
            att_id = None
            for a in att_items:
                if isinstance(a, dict):
                    fn = a.get("filename") or a.get("name") or ""
                    if fn == want or att_id is None:
                        att_id = str(a.get("id") or "")
                        if fn == want:
                            break
            if not att_id:
                raise RuntimeError(f"attachment not found: {want}")
            dl = self._run(["attachment", "download", "-m", m["folder"], "--stdout", m["uid"], att_id])
            return {
                "filename": (dl.get("filename") if isinstance(dl, dict) else None) or want,
                "data_base64": dl["data"] if isinstance(dl, dict) and "data" in dl else "",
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
                flags, keywords = parse_flags(env.get("flags"))
                key = next(
                    (k for k, v in self.envelopes.items() if v["folder"].lower() == "inbox" and v["uid"] == uid),
                    f"INBOX:{uid}",
                )
                out.append(
                    {
                        "id": key,
                        "message_id": norm_msgid(env.get("message_id") or env.get("messageId")),
                        "subject": env.get("subject") or "",
                        "from": format_addr(env.get("from")),
                        "is_unread": "seen" not in flags,
                        "is_starred": "flagged" in flags,
                        "folder": "INBOX",
                        "keywords": keywords,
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
        if op == "set_keywords":
            m = self.envelopes[req["id"]]
            args = ["flag", "add", "-m", m["folder"]]
            for kw in req["keywords"]:
                args.extend(["-f", kw])
            args.append(m["uid"])
            self._run(args)
            return {}
        if op == "list_folders":
            return self._list_mailboxes()
        if op == "create_folder":
            name = req["name"]
            if "/" in name:
                parent, leaf = name.rsplit("/", 1)
                self._run(["mailbox", "create", parent], check=False)
                self._run(["mailbox", "create", "--parent", parent, leaf])
            else:
                self._run(["mailbox", "create", name])
            return {}
        if op == "rename_folder":
            old_name = req["old_name"]
            new_name = req["new_name"]
            leaf = new_name.rsplit("/", 1)[-1] if "/" in new_name else new_name
            self._run(["mailbox", "rename", old_name, leaf])
            return {}
        if op == "delete_folder":
            self._run(["mailbox", "delete", req["name"]])
            return {}
        if op == "move_message":
            m = self.envelopes[req["id"]]
            self._run(["message", "move", "-f", m["folder"], "-t", req["destination"], m["uid"]])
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
            for p in self._write_temp_attachments(req.get("attachments")):
                args.extend(["--attach", p])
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
        if op == "reply_all":
            m = self.envelopes[req["message_id"]]
            self._run(
                [
                    "message",
                    "reply",
                    "-m",
                    m["folder"],
                    "--all",
                    "--body",
                    req["body"],
                    "--send",
                    "--no-save",
                    m["uid"],
                ]
            )
            return {}
        if op == "forward":
            m = self.envelopes[req["message_id"]]
            args = [
                "message",
                "forward",
                "-m",
                m["folder"],
                "--body",
                req["body"],
                "--send",
                "--no-save",
            ]
            for rcpt in req.get("to", []):
                args.extend(["-t", rcpt])
            args.append(m["uid"])
            self._run(args)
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
