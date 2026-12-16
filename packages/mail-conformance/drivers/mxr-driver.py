#!/usr/bin/env python3
"""mail-conformance driver for the real mxr daemon and CLI over loopback IMAP + SMTP."""

import base64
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
        self.last_inbox_ids = set()
        self.cfg = None

    def _run_mxr(self, *args, check=True):
        proc = subprocess.run(
            [self.mxr_bin, *args],
            env=self.env,
            capture_output=True,
            text=True,
            timeout=35,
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
        self.cfg = params
        self.profile_dir = tempfile.mkdtemp(prefix="mxr-conformance-")
        cfg_dir = os.path.join(self.profile_dir, "config")
        data_dir = os.path.join(self.profile_dir, "data")
        sock_path = os.path.join(self.profile_dir, "mxr.sock")
        os.makedirs(cfg_dir, exist_ok=True)
        os.makedirs(data_dir, exist_ok=True)

        imap_tls_param = params.get("imap_tls", "plain")
        smtp_tls_param = params.get("smtp_tls", "plain")
        tls_map = {"implicit_tls": "implicit", "starttls": "starttls", "plain": "none"}
        imap_tls_mode = tls_map.get(imap_tls_param, "none")
        smtp_tls_mode = tls_map.get(smtp_tls_param, "none")
        imap_tls = imap_tls_mode != "none"
        smtp_tls = smtp_tls_mode != "none"
        auth_required = bool(params.get("auth_required", False))
        imap_pin_line = ""
        smtp_pin_line = ""
        if imap_tls and params.get("tls_cert_sha256"):
            imap_pin_line = f'tls_cert_sha256 = "{params["tls_cert_sha256"]}"\n'
        if smtp_tls and params.get("tls_cert_sha256"):
            smtp_pin_line = f'tls_cert_sha256 = "{params["tls_cert_sha256"]}"\n'

        instance = f"mxr-conf-{os.getpid()}"
        if params.get("jmap_url"):
            sync_section = (
                "[accounts.conformance.sync]\n"
                'type = "jmap"\n'
                f"session_url = {json.dumps(str(params['jmap_url']))}\n"
                f"username = {json.dumps(str(params['username']))}\n"
                'password_ref = "conformance-jmap"\n'
                f"auth_required = {str(auth_required).lower()}"
            )
            send_section = '[accounts.conformance.send]\ntype = "jmap"'
            secret_refs = ["conformance-jmap"]
        elif params.get("pop3_host"):
            sync_section = (
                "[accounts.conformance.sync]\n"
                'type = "pop3"\n'
                f"host = {json.dumps(str(params['pop3_host']))}\n"
                f"port = {int(params['pop3_port'])}\n"
                f"username = {json.dumps(str(params['username']))}\n"
                'password_ref = "conformance-pop3"\n'
                f"auth_required = {str(auth_required).lower()}\n"
                "use_tls = false\n"
                'tls_mode = "none"\n'
                "leave_on_server = true"
            )
            send_section = (
                "[accounts.conformance.send]\n"
                'type = "smtp"\n'
                f"host = \"{params['smtp_host']}\"\n"
                f"port = {int(params['smtp_port'])}\n"
                f"username = \"{params['username']}\"\n"
                'password_ref = "mxr/conformance-smtp"\n'
                f"auth_required = {str(auth_required).lower()}\n"
                f"use_tls = {str(smtp_tls).lower()}\n"
                f'tls_mode = "{smtp_tls_mode}"\n'
                f"{smtp_pin_line}"
            ).rstrip()
            secret_refs = ["conformance-pop3", "mxr/conformance-smtp"]
        else:
            sync_section = (
                "[accounts.conformance.sync]\n"
                'type = "imap"\n'
                f"host = \"{params['imap_host']}\"\n"
                f"port = {int(params['imap_port'])}\n"
                f"username = \"{params['username']}\"\n"
                'password_ref = "mxr/conformance-imap"\n'
                f"auth_required = {str(auth_required).lower()}\n"
                f"use_tls = {str(imap_tls).lower()}\n"
                f'tls_mode = "{imap_tls_mode}"\n'
                f"{imap_pin_line}max_connections = 2"
            )
            send_section = (
                "[accounts.conformance.send]\n"
                'type = "smtp"\n'
                f"host = \"{params['smtp_host']}\"\n"
                f"port = {int(params['smtp_port'])}\n"
                f"username = \"{params['username']}\"\n"
                'password_ref = "mxr/conformance-smtp"\n'
                f"auth_required = {str(auth_required).lower()}\n"
                f"use_tls = {str(smtp_tls).lower()}\n"
                f'tls_mode = "{smtp_tls_mode}"\n'
                f"{smtp_pin_line}"
            ).rstrip()
            secret_refs = ["mxr/conformance-imap", "mxr/conformance-smtp"]

        config_toml = f"""[llm]
enabled = false

[accounts.conformance]
name = "Conformance"
email = "{params['email']}"

{sync_section}

{send_section}
"""
        with open(os.path.join(cfg_dir, "config.toml"), "w", encoding="utf-8") as fh:
            fh.write(config_toml)

        if params.get("password"):
            secrets_path = os.path.join(cfg_dir, "secrets.toml")
            user_esc = json.dumps(str(params["username"]))
            pass_esc = json.dumps(str(params["password"]))
            secrets_toml = "\n".join(
                (
                    "[[secret]]\n"
                    f"service = {json.dumps(f'{instance}/{ref}')}\n"
                    f"account = {user_esc}\n"
                    f"secret = {pass_esc}\n"
                )
                for ref in secret_refs
            )
            with open(secrets_path, "w", encoding="utf-8") as fh:
                fh.write(secrets_toml)
            os.chmod(secrets_path, 0o600)

        self.env = os.environ.copy()
        self.env.pop("MXR_UNSUBSCRIBE_LOOPBACK_CA_CERT_PATH", None)
        self.env.update(
            {
                "MXR_INSTANCE": instance,
                "MXR_CONFIG_DIR": cfg_dir,
                "MXR_DATA_DIR": data_dir,
                "MXR_SOCKET_PATH": sock_path,
                "MXR_DAEMON_ADDR": f"unix://{sock_path}",
                "MXR_KEYCHAIN": "off",
                "MXR_ACTIVITY": "off",
                "XDG_RUNTIME_DIR": self.profile_dir,
            }
        )
        if params.get("tls_cert_pem"):
            ca_path = os.path.join(self.profile_dir, "loopback-ca.pem")
            with open(ca_path, "w", encoding="utf-8") as fh:
                fh.write(params["tls_cert_pem"])
            self.env["MXR_UNSUBSCRIBE_LOOPBACK_CA_CERT_PATH"] = ca_path

        self.daemon_log = open(os.path.join(self.profile_dir, "daemon.log"), "w+", encoding="utf-8")
        self.daemon = subprocess.Popen(
            [self.mxr_bin, "daemon", "--foreground", "--no-bridge"],
            env=self.env,
            stdout=self.daemon_log,
            stderr=subprocess.STDOUT,
        )
        deadline = time.time() + 30.0
        while time.time() < deadline:
            if os.path.exists(sock_path):
                for alias in params.get("aliases") or []:
                    self._run_mxr(
                        "accounts",
                        "addresses",
                        "add",
                        alias,
                        "--account",
                        "conformance",
                        check=False,
                    )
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
            date_val = item.get("date") or item.get("received_at") or item.get("sent_at")
            entry = {
                "id": str(mid),
                "message_id": norm_msgid(rfc_id),
                "subject": str(item.get("subject") or ""),
                "from": from_str,
                "is_unread": is_unread,
                "is_starred": is_starred,
                "keywords": [str(k) for k in (item.get("keywords") or [])],
                "folder": None,
                "date": str(date_val) if date_val is not None else None,
            }
            self.envelope_cache[str(mid)] = {
                **entry,
                "thread_id": item.get("thread_id"),
                "unsubscribe": unsub,
            }
            out.append(entry)
        return out

    def _fetch_headers_and_auth(self, msg_id):
        proc = self._run_mxr("headers", str(msg_id), "--format", "json", check=False)
        if proc.returncode != 0 or not proc.stdout.strip():
            return [], None
        try:
            payload = json.loads(proc.stdout)
        except Exception:
            return [], None
        out = []
        auth_results = None
        if isinstance(payload, dict) and isinstance(payload.get("auth_results"), dict):
            ar = payload["auth_results"]
            auth_results = {
                "dmarc": ar.get("dmarc"),
                "dkim": ar.get("dkim"),
                "spf": ar.get("spf"),
                "trusted": bool(ar.get("trusted", False)),
            }
        items = payload if isinstance(payload, list) else payload.get("headers") or []
        if isinstance(items, dict):
            for k, v in items.items():
                out.append((str(k), str(v)))
        elif isinstance(items, list):
            for entry in items:
                if isinstance(entry, dict):
                    if "name" in entry or "key" in entry:
                        out.append((str(entry.get("name") or entry.get("key") or ""), str(entry.get("value") or "")))
                    elif "headers" in entry:
                        sub = entry["headers"]
                        if isinstance(sub, dict):
                            for sk, sv in sub.items():
                                out.append((str(sk), str(sv)))
                        elif isinstance(sub, list):
                            for pair in sub:
                                if isinstance(pair, dict):
                                    out.append((str(pair.get("name") or ""), str(pair.get("value") or "")))
        return out, auth_results

    def _fetch_headers_list(self, msg_id):
        hdrs, _ = self._fetch_headers_and_auth(msg_id)
        return hdrs

    def _fetch_rfc_msgid(self, msg_id):
        for k, v in self._fetch_headers_list(msg_id):
            if k.lower() == "message-id":
                return v
        return None

    def _write_temp_attachments(self, attachments):
        paths = []
        if not attachments:
            return paths
        att_dir = tempfile.mkdtemp(prefix="att-", dir=self.profile_dir)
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
                "name": "mxr",
                "version": self._version(),
                "core": True,
                "flags": True,
                "folders": True,
                "folder_crud": True,
                "keywords": True,
                "attachments_download": True,
                "threading": True,
                "sync_recovery": True,
                "qresync": True,
                "idle": True,
                "search": True,
                "search_unread": True,
                "search_boolean": True,
                "search_attachment": True,
                "drafts": True,
                "draft_sync": True,
                "draft_crud": True,
                "send": True,
                "reply": True,
                "reply_all": True,
                "forward": True,
                "send_attachments": True,
                "tls": True,
                "starttls": True,
                "auth_strict": True,
                "eai_utf8": True,
                "unsubscribe": True,
                "unsubscribe_execute": True,
                "html_render": False,
                "auth_results": True,
                "mbox_export": True,
                "imip": True,
                "jmap": True,
                "pop3": True,
                "crypto_mime": True,
            }
        if op == "setup":
            self.envelope_cache = {}
            self.last_inbox_ids = set()
            self._setup(req)
            return {}
        if op == "sync":
            self._run_mxr("sync", "--all", "--wait")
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
                msgs = self._extract_messages(data)
                if folder.lower() == "inbox":
                    self.last_inbox_ids = {m["id"] for m in msgs}
                return msgs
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
                if (not str(body).strip()) and msg.get("text_html"):
                    rendered = self._run_mxr("cat", str(mid), "--format", "table", check=False)
                    if rendered.returncode == 0 and rendered.stdout.strip():
                        body = rendered.stdout
            raw_atts = (msg.get("attachments") if isinstance(msg, dict) else None) or []
            atts = []
            inline_cids = []
            for a in raw_atts:
                if isinstance(a, dict):
                    cid = a.get("content_id")
                    is_inline = bool(a.get("is_inline")) or str(a.get("disposition") or "").lower() == "inline"
                    if is_inline and cid:
                        inline_cids.append(str(cid).strip().lstrip("<").rstrip(">"))
                        continue
                    atts.append(
                        {
                            "filename": str(a.get("filename") or a.get("name") or ""),
                            "content_type": a.get("mime_type") or a.get("content_type"),
                            "size": a.get("size_bytes") or a.get("size"),
                        }
                    )
            cached = self.envelope_cache.get(str(mid), {})
            hdrs, auth_results = self._fetch_headers_and_auth(mid)
            unsub = cached.get("unsubscribe")
            if unsub is None and isinstance(msg, dict):
                unsub = self._parse_unsubscribe(msg.get("unsubscribe"))
            if unsub is None:
                threads_data = self._run_mxr_json("threads", "--format", "json", "--limit", "100")
                raw_threads = (
                    threads_data
                    if isinstance(threads_data, list)
                    else (threads_data.get("threads") or threads_data.get("items") or [])
                    if isinstance(threads_data, dict)
                    else []
                )
                for t in raw_threads:
                    if not isinstance(t, dict):
                        continue
                    tid = t.get("id") or t.get("thread_id")
                    if not tid:
                        continue
                    td = self._run_mxr_json("thread", str(tid), "--format", "json")
                    for tm in (
                        (td.get("messages") or td.get("envelopes") or [])
                        if isinstance(td, dict)
                        else []
                    ):
                        if isinstance(tm, dict) and str(tm.get("id") or "") == str(mid):
                            unsub = self._parse_unsubscribe(tm.get("unsubscribe"))
                            break
                    if unsub is not None:
                        break
            cal_summary = None
            raw_cal = (msg.get("metadata") or {}).get("calendar") if isinstance(msg, dict) else None
            if isinstance(raw_cal, dict):
                cal_summary = {
                    "method": raw_cal.get("method"),
                    "uid": raw_cal.get("uid"),
                    "summary": raw_cal.get("summary"),
                }
            from_all = [v for k, v in hdrs if k.lower() == "from"]
            date_val = cached.get("date") or (str(msg.get("date")) if isinstance(msg, dict) and msg.get("date") else None)
            return {
                "id": str(mid),
                "message_id": cached.get("message_id") or norm_msgid(self._fetch_rfc_msgid(mid)),
                "subject": cached.get("subject") or str((msg or {}).get("subject") or ""),
                "from": cached.get("from") or str((msg or {}).get("from") or ""),
                "from_all": from_all,
                "date": date_val,
                "body_text": str(body),
                "attachments": atts,
                "inline_cids": inline_cids,
                "unsubscribe": unsub,
                "calendar": cal_summary,
                "auth_results": auth_results,
            }
        if op == "download_attachment":
            mid = str(req["message_id"])
            want = req["filename"]
            dl_dir = tempfile.mkdtemp(prefix="dl-", dir=self.profile_dir)
            self._run_mxr("attachments", "download", mid, "--dir", dl_dir)
            target_path = None
            for root, _, files in os.walk(dl_dir):
                for f in files:
                    if f == want or os.path.basename(want) == f:
                        target_path = os.path.join(root, f)
                        break
                if target_path:
                    break
            if not target_path:
                for root, _, files in os.walk(dl_dir):
                    if files:
                        target_path = os.path.join(root, files[0])
                        break
            if not target_path:
                raise RuntimeError(f"downloaded attachment not found for {want}")
            with open(target_path, "rb") as fh:
                raw = fh.read()
            return {
                "filename": os.path.basename(target_path),
                "data_base64": base64.b64encode(raw).decode("ascii"),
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
            elif action in ("trash", "delete_permanent"):
                self._run_mxr("trash", mid, "--yes")
            else:
                raise ValueError(f"unsupported action {action}")
            return {}
        if op == "list_folders":
            data = self._run_mxr_json("labels", "--format", "json")
            items = data if isinstance(data, list) else (data.get("labels") or data.get("items") or []) if isinstance(data, dict) else []
            out = []
            for lb in items:
                if isinstance(lb, dict):
                    name = str(lb.get("name") or lb.get("id") or "")
                    if name:
                        out.append({"name": name, "special_use": None, "delimiter": None})
            return out
        if op == "create_folder":
            self._run_mxr("labels", "create", req["name"])
            return {}
        if op == "rename_folder":
            self._run_mxr("labels", "rename", req["old_name"], req["new_name"], "--yes")
            return {}
        if op == "delete_folder":
            self._run_mxr("labels", "delete", req["name"], "--yes")
            return {}
        if op == "move_message":
            self._run_mxr("move", req["destination"], str(req["id"]), "--yes")
            return {}
        if op == "set_keywords":
            mid = str(req["id"])
            kws = [str(k) for k in (req.get("keywords") or [])]
            if kws:
                self._run_mxr("keywords", mid, "--set", *kws)
            else:
                self._run_mxr("keywords", mid, "--clear")
            return {}
        if op == "save_draft":
            args = ["compose", "--draft", "--format", "json", "--subject", req["subject"], "--body", req["body"]]
            if req.get("to"):
                args.extend(["--to", ", ".join(req["to"])])
            if req.get("cc"):
                args.extend(["--cc", ", ".join(req["cc"])])
            if req.get("bcc"):
                args.extend(["--bcc", ", ".join(req["bcc"])])
            for p in self._write_temp_attachments(req.get("attachments")):
                args.extend(["--attach", p])
            data = self._run_mxr_json(*args)
            draft_id = str((data or {}).get("draft_id") or (data or {}).get("id") or "")
            if not draft_id:
                drafts = self._run_mxr_json("drafts", "--format", "json")
                items = drafts if isinstance(drafts, list) else (drafts.get("drafts") or [])
                if items:
                    draft_id = str(items[0].get("id") or "")
            if draft_id:
                self._run_mxr("drafts", "push", draft_id, check=True)
            return {"draft_id": draft_id}
        if op == "update_draft":
            draft_id = str(req["draft_id"])
            d = req["draft"]
            args = [
                "drafts",
                "--format",
                "json",
                "edit",
                draft_id,
                "--subject",
                d["subject"],
                "--body",
                d["body"],
                "--to",
                ", ".join(d.get("to") or []),
                "--cc",
                ", ".join(d.get("cc") or []),
                "--bcc",
                ", ".join(d.get("bcc") or []),
            ]
            for p in self._write_temp_attachments(d.get("attachments")):
                args.extend(["--attach", p])
            self._run_mxr(*args)
            self._run_mxr("drafts", "push", draft_id, check=True)
            return {"draft_id": draft_id}
        if op == "delete_draft":
            self._run_mxr("drafts", "delete", str(req["draft_id"]))
            return {}
        if op == "send":
            args = ["compose", "--yes", "--subject", req["subject"], "--body", req["body"]]
            if req.get("to"):
                args.extend(["--to", ", ".join(req["to"])])
            if req.get("cc"):
                args.extend(["--cc", ", ".join(req["cc"])])
            if req.get("bcc"):
                args.extend(["--bcc", ", ".join(req["bcc"])])
            for p in self._write_temp_attachments(req.get("attachments")):
                args.extend(["--attach", p])
            self._run_mxr(*args)
            return {}
        if op == "reply_invite":
            mid = str(req["message_id"])
            status = str(req.get("status") or "ACCEPTED").strip().upper()
            action_map = {
                "ACCEPTED": "accept",
                "ACCEPT": "accept",
                "TENTATIVE": "tentative",
                "DECLINED": "decline",
                "DECLINE": "decline",
            }
            action = action_map.get(status, "accept")
            self._run_mxr("invite", "reply", mid, action)
            return {}
        if op == "idle_check":
            timeout_s = max(0.2, int(req.get("timeout_ms") or 3000) / 1000.0)
            deadline = time.monotonic() + timeout_s
            baseline = set(self.last_inbox_ids)
            if not baseline:
                init_data = self._run_mxr_json("search", "label:inbox", "--format", "json", "--limit", "100")
                baseline = {m["id"] for m in self._extract_messages(init_data)}
            while time.monotonic() < deadline:
                cur_data = self._run_mxr_json("search", "label:inbox", "--format", "json", "--limit", "100")
                cur_ids = {m["id"] for m in self._extract_messages(cur_data)}
                if cur_ids != baseline:
                    self.last_inbox_ids = cur_ids
                    break
                time.sleep(0.05)
            return {}
        if op == "unsubscribe_execute":
            self._run_mxr("unsubscribe", str(req["message_id"]), "--yes")
            return {}
        if op == "reply":
            self._run_mxr("reply", str(req["message_id"]), "--body", req["body"], "--no-signature", "--yes")
            return {}
        if op == "reply_all":
            self._run_mxr("reply-all", str(req["message_id"]), "--body", req["body"], "--no-signature", "--yes")
            return {}
        if op == "forward":
            args = ["forward", str(req["message_id"]), "--body", req["body"], "--no-signature", "--yes"]
            for to in req.get("to", []):
                args.extend(["--to", to])
            self._run_mxr(*args)
            return {}
        if op == "export_mbox":
            folder = req.get("folder")
            query = f"label:{folder.lower()}" if folder else "is:inbox OR is:archive OR is:sent"
            out_path = os.path.join(self.profile_dir, "export.mbox")
            self._run_mxr("export", "--search", query, "--format", "mbox", "--output", out_path)
            with open(out_path, "r", encoding="utf-8", errors="replace") as fh:
                return {"mbox": fh.read()}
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
    finally:
        driver._teardown()


if __name__ == "__main__":
    main()
