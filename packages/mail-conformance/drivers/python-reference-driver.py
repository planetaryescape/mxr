#!/usr/bin/env python3
"""Reference Python 3 stdlib driver for mail-conformance (imaplib + smtplib + email)."""

import email
import email.header
import email.policy
import email.utils
import html.parser
import imaplib
import json
import re
import smtplib
import sys
import uuid
from email.message import EmailMessage


class TextExtractor(html.parser.HTMLParser):
    def __init__(self):
        super().__init__()
        self._skip = 0
        self.parts = []

    def handle_starttag(self, tag, attrs):
        if tag.lower() in ("script", "style"):
            self._skip += 1

    def handle_endtag(self, tag):
        if tag.lower() in ("script", "style") and self._skip > 0:
            self._skip -= 1

    def handle_data(self, data):
        if self._skip == 0:
            self.parts.append(data)

    def text(self):
        return " ".join("".join(self.parts).split())


def norm_msgid(val):
    if not val:
        return None
    return val.strip().lstrip("<").rstrip(">").strip()


def extract_msgids(header_val):
    if not header_val:
        return []
    return [m.strip() for m in re.findall(r"<([^>]+)>", header_val) if m.strip()]


def decode_hdr(val):
    if not val:
        return ""
    try:
        return str(email.header.make_header(email.header.decode_header(val)))
    except Exception:
        return str(val)


def strip_subject_prefixes(subj):
    s = subj.strip()
    while True:
        new_s = re.sub(r"^(?:re|fwd|fw)\s*:\s*", "", s, flags=re.IGNORECASE).strip()
        if new_s == s:
            return s.lower()
        s = new_s


def parse_unsubscribe(msg):
    raw_unsub = msg.get("List-Unsubscribe") or ""
    raw_post = msg.get("List-Unsubscribe-Post") or ""
    candidates = re.findall(r"<([^>]+)>", raw_unsub)
    https_urls = [c.strip() for c in candidates if c.strip().lower().startswith(("https://", "http://"))]
    mailto_urls = [c.strip() for c in candidates if c.strip().lower().startswith("mailto:")]
    one_click = "list-unsubscribe=one-click" in raw_post.lower() and bool(https_urls)
    if https_urls:
        return {
            "kind": "one_click" if one_click else "http",
            "url": https_urls[0],
            "one_click": one_click,
        }
    if mailto_urls:
        return {"kind": "mailto", "url": mailto_urls[0], "one_click": False}
    return None


def parse_message(folder, uid, flags_set, raw_bytes):
    msg = email.message_from_bytes(raw_bytes, policy=email.policy.default)
    msgid = norm_msgid(msg.get("Message-ID"))
    subject = decode_hdr(msg.get("Subject") or "")
    sender = decode_hdr(msg.get("From") or "")
    in_reply_to = extract_msgids(msg.get("In-Reply-To") or "")
    references = extract_msgids(msg.get("References") or "")

    plain_parts = []
    html_parts = []
    attachments = []

    if msg.is_multipart():
        for part in msg.walk():
            ctype = part.get_content_type()
            disp = (part.get_content_disposition() or "").lower()
            fname = part.get_filename()
            if fname or disp == "attachment":
                payload = part.get_payload(decode=True) or b""
                attachments.append(
                    {
                        "filename": decode_hdr(fname or "attachment"),
                        "content_type": ctype,
                        "size": len(payload),
                    }
                )
                continue
            if ctype == "text/plain":
                try:
                    plain_parts.append(part.get_content())
                except Exception:
                    payload = part.get_payload(decode=True) or b""
                    plain_parts.append(payload.decode("utf-8", errors="replace"))
            elif ctype == "text/html":
                try:
                    html_parts.append(part.get_content())
                except Exception:
                    payload = part.get_payload(decode=True) or b""
                    html_parts.append(payload.decode("utf-8", errors="replace"))
    else:
        ctype = msg.get_content_type()
        try:
            content = msg.get_content()
            if isinstance(content, bytes):
                content = content.decode("utf-8", errors="replace")
        except Exception:
            payload = msg.get_payload(decode=True) or b""
            content = payload.decode("utf-8", errors="replace")
        if ctype == "text/html":
            html_parts.append(content)
        else:
            plain_parts.append(content)

    if plain_parts:
        body_text = "\n".join(plain_parts)
    elif html_parts:
        extractor = TextExtractor()
        extractor.feed("\n".join(html_parts))
        body_text = extractor.text()
    else:
        body_text = ""

    return {
        "id": f"{folder}:{uid}",
        "folder": folder,
        "uid": uid,
        "message_id": msgid,
        "subject": subject,
        "from": sender,
        "is_unread": "\\seen" not in flags_set,
        "is_starred": "\\flagged" in flags_set,
        "in_reply_to": in_reply_to,
        "references": references,
        "body_text": body_text,
        "attachments": attachments,
        "unsubscribe": parse_unsubscribe(msg),
    }


class ReferenceDriver:
    def __init__(self):
        self.cfg = None
        self.uidvalidity = {}
        self.messages = {}

    def _imap(self):
        conn = imaplib.IMAP4(self.cfg["imap_host"], int(self.cfg["imap_port"]))
        conn.login(self.cfg["username"], self.cfg["password"])
        return conn

    def _sync_folder(self, conn, folder):
        typ, data = conn.select(f'"{folder}"')
        if typ != "OK":
            return
        uidv = None
        for item in conn.response("UIDVALIDITY")[1] or []:
            if item:
                uidv = item.decode("ascii", errors="ignore").strip()
        if self.uidvalidity.get(folder) != uidv:
            self.messages = {k: v for k, v in self.messages.items() if v["folder"] != folder}
            self.uidvalidity[folder] = uidv

        typ, search_data = conn.uid("SEARCH", None, "ALL")
        if typ != "OK":
            return
        uids = [int(x) for x in (search_data[0] or b"").split() if x.isdigit()]
        live_keys = {f"{folder}:{u}" for u in uids}
        self.messages = {
            k: v
            for k, v in self.messages.items()
            if v["folder"] != folder or k in live_keys
        }
        if not uids:
            return

        uid_set = ",".join(str(u) for u in uids)
        typ, fetch_data = conn.uid("FETCH", uid_set, "(UID FLAGS BODY.PEEK[])")
        if typ != "OK":
            raise RuntimeError(f"IMAP UID FETCH failed: {fetch_data}")
        for entry in fetch_data:
            if not isinstance(entry, tuple):
                continue
            meta = entry[0].decode("latin1", errors="ignore")
            raw = entry[1]
            m_uid = re.search(r"UID\s+(\d+)", meta, flags=re.IGNORECASE)
            if not m_uid:
                continue
            uid = int(m_uid.group(1))
            m_flags = re.search(r"FLAGS\s+\(([^)]*)\)", meta, flags=re.IGNORECASE)
            flags_set = set()
            if m_flags:
                flags_set = {f.lower() for f in m_flags.group(1).split()}
            parsed = parse_message(folder, uid, flags_set, raw)
            self.messages[parsed["id"]] = parsed

    def handle(self, req):
        op = req["op"]
        if op == "capabilities":
            return {
                "name": "python-reference",
                "version": f"python-{sys.version_info.major}.{sys.version_info.minor}",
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
            self.cfg = req
            self.uidvalidity = {}
            self.messages = {}
            return {}
        if op == "sync":
            conn = self._imap()
            try:
                for folder in ("INBOX", "Archive", "Trash", "Drafts", "Sent"):
                    self._sync_folder(conn, folder)
            finally:
                try:
                    conn.logout()
                except Exception:
                    pass
            return {}
        if op == "list_messages":
            folder = req.get("folder")
            out = []
            for m in self.messages.values():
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
            m = self.messages[req["id"]]
            return {
                "id": m["id"],
                "message_id": m["message_id"],
                "subject": m["subject"],
                "from": m["from"],
                "body_text": m["body_text"],
                "attachments": m["attachments"],
                "unsubscribe": m["unsubscribe"],
            }
        if op == "list_threads":
            parent = {}

            def find(x):
                while parent.get(x, x) != x:
                    parent[x] = parent[parent[x]]
                    x = parent[x]
                return x

            def union(a, b):
                ra, rb = find(a), find(b)
                if ra != rb:
                    parent[rb] = ra

            by_msgid = {}
            for m in self.messages.values():
                mid = m["message_id"] or m["id"]
                by_msgid[mid] = m
                parent.setdefault(mid, mid)

            for m in self.messages.values():
                mid = m["message_id"] or m["id"]
                refs = list(m["references"])
                for irt in m["in_reply_to"]:
                    if irt not in refs:
                        refs.append(irt)
                prev = None
                for r in refs:
                    if r == mid:
                        continue
                    parent.setdefault(r, r)
                    if prev is not None and prev != r:
                        union(prev, r)
                    prev = r
                if prev is not None and prev != mid:
                    union(prev, mid)

            groups = {}
            for m in self.messages.values():
                mid = m["message_id"] or m["id"]
                root = find(mid)
                groups.setdefault(root, []).append(m)

            out = []
            for root, items in groups.items():
                out.append(
                    {
                        "id": root,
                        "subject": items[0]["subject"],
                        "message_ids": [m["message_id"] or m["id"] for m in items],
                    }
                )
            return out
        if op == "search":
            tokens = req["query"].split()
            hits = []
            for m in self.messages.values():
                matched = True
                hay = f"{m['from']} {m['subject']} {m['body_text']}".lower()
                for tok in tokens:
                    tl = tok.lower()
                    if tl == "is:unread":
                        if not m["is_unread"]:
                            matched = False
                    elif tl == "is:read":
                        if m["is_unread"]:
                            matched = False
                    elif tl.startswith("from:"):
                        if tl[5:] not in m["from"].lower():
                            matched = False
                    elif tl not in hay:
                        matched = False
                if matched:
                    hits.append(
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
            return hits
        if op == "mutate":
            m = self.messages[req["id"]]
            action = req["action"]
            conn = self._imap()
            try:
                conn.select(f'"{m["folder"]}"')
                uid_str = str(m["uid"])
                if action == "mark_read":
                    conn.uid("STORE", uid_str, "+FLAGS.SILENT", r"(\Seen)")
                    m["is_unread"] = False
                elif action == "mark_unread":
                    conn.uid("STORE", uid_str, "-FLAGS.SILENT", r"(\Seen)")
                    m["is_unread"] = True
                elif action == "star":
                    conn.uid("STORE", uid_str, "+FLAGS.SILENT", r"(\Flagged)")
                    m["is_starred"] = True
                elif action == "unstar":
                    conn.uid("STORE", uid_str, "-FLAGS.SILENT", r"(\Flagged)")
                    m["is_starred"] = False
                elif action == "archive":
                    conn.uid("MOVE", uid_str, '"Archive"')
                    del self.messages[m["id"]]
                elif action == "trash":
                    conn.uid("MOVE", uid_str, '"Trash"')
                    del self.messages[m["id"]]
                else:
                    raise ValueError(f"unsupported action {action}")
            finally:
                try:
                    conn.logout()
                except Exception:
                    pass
            return {}
        if op == "save_draft":
            draft_id = str(uuid.uuid4())
            em = EmailMessage()
            em["From"] = self.cfg["email"]
            if req.get("to"):
                em["To"] = ", ".join(req["to"])
            em["Subject"] = re.sub(r"[\r\n]+", " ", req["subject"])
            em["Message-ID"] = f"<{draft_id}@conformance.test>"
            em.set_content(req["body"])
            conn = self._imap()
            try:
                conn.append('"Drafts"', r"(\Draft)", None, em.as_bytes())
            finally:
                try:
                    conn.logout()
                except Exception:
                    pass
            return {"draft_id": draft_id}
        if op == "send":
            if re.search(r"[\r\n]", req["subject"]):
                raise ValueError("refusing CR/LF in outbound Subject header")
            em = EmailMessage()
            em["From"] = self.cfg["email"]
            em["To"] = ", ".join(req["to"])
            if req.get("cc"):
                em["Cc"] = ", ".join(req["cc"])
            em["Subject"] = req["subject"]
            em["Message-ID"] = f"<{uuid.uuid4()}@conformance.test>"
            em.set_content(req["body"])
            all_rcpts = list(req["to"]) + list(req.get("cc", [])) + list(req.get("bcc", []))
            with smtplib.SMTP(
                self.cfg["smtp_host"],
                int(self.cfg["smtp_port"]),
                local_hostname="localhost",
            ) as smtp:
                smtp.sendmail(self.cfg["email"], all_rcpts, em.as_bytes())
            return {}
        if op == "reply":
            orig = self.messages[req["message_id"]]
            parent_mid = orig["message_id"]
            em = EmailMessage()
            em["From"] = self.cfg["email"]
            _, addr = email.utils.parseaddr(orig["from"])
            to_addr = addr or orig["from"]
            em["To"] = to_addr
            subj = orig["subject"]
            em["Subject"] = subj if subj.lower().startswith("re:") else f"Re: {subj}"
            if parent_mid:
                em["In-Reply-To"] = f"<{parent_mid}>"
                refs = [f"<{r}>" for r in orig["references"]] + [f"<{parent_mid}>"]
                em["References"] = " ".join(refs)
            em["Message-ID"] = f"<{uuid.uuid4()}@conformance.test>"
            em.set_content(req["body"])
            with smtplib.SMTP(
                self.cfg["smtp_host"],
                int(self.cfg["smtp_port"]),
                local_hostname="localhost",
            ) as smtp:
                smtp.sendmail(self.cfg["email"], [to_addr], em.as_bytes())
            return {}
        if op == "teardown":
            return {}
        raise ValueError(f"unknown op: {op}")


def main():
    driver = ReferenceDriver()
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


if __name__ == "__main__":
    main()
