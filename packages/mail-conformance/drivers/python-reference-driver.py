#!/usr/bin/env python3
"""Reference Python 3 stdlib driver for mail-conformance (IMAP/SMTP/POP3/JMAP + TLS)."""

import base64
import email
import email.header
import email.policy
import email.utils
import html.parser
import imaplib
import json
import poplib
import quopri
import re
import select
import smtplib
import ssl
import sys
import urllib.error
import urllib.parse
import urllib.request
import uuid
from email.message import EmailMessage

sys.setrecursionlimit(4000)

BIDI_RE = re.compile(r"[\u202a-\u202e\u2066-\u2069\u200e\u200f]")
CTRL_RE = re.compile(r"[\x00\r\n]")
ENCODED_WORD_RE = re.compile(r"=\?([^?]+)\?([bBqQ])\?([^?]*)\?=")
OBS_COLON_RE = re.compile(rb"^([A-Za-z0-9-]+)[ \t]+:")


def encode_mutf7(text):
    out = []
    non_ascii = []

    def flush():
        if not non_ascii:
            return
        raw = "".join(non_ascii).encode("utf-16-be")
        b64 = base64.b64encode(raw).decode("ascii").rstrip("=").replace("/", ",")
        out.append(f"&{b64}-")
        non_ascii.clear()

    for ch in text:
        cp = ord(ch)
        if 0x20 <= cp <= 0x7E:
            flush()
            out.append("&-" if ch == "&" else ch)
        else:
            non_ascii.append(ch)
    flush()
    return "".join(out)


def decode_mutf7(text):
    out = []
    i = 0
    n = len(text)
    while i < n:
        if text[i] != "&":
            out.append(text[i])
            i += 1
            continue
        if i + 1 < n and text[i + 1] == "-":
            out.append("&")
            i += 2
            continue
        end = text.find("-", i + 1)
        if end == -1:
            out.append(text[i:])
            break
        encoded = text[i + 1 : end].replace(",", "/")
        pad = (-len(encoded)) % 4
        try:
            raw = base64.b64decode(encoded + ("=" * pad))
            out.append(raw.decode("utf-16-be", errors="replace"))
        except Exception:
            out.append(text[i : end + 1])
        i = end + 1
    return "".join(out)


class TextExtractor(html.parser.HTMLParser):
    def __init__(self):
        super().__init__()
        self._skip = 0
        self.parts = []

    def handle_starttag(self, tag, attrs):
        if tag.lower() in ("script", "style", "head", "title"):
            self._skip += 1

    def handle_endtag(self, tag):
        if tag.lower() in ("script", "style", "head", "title") and self._skip > 0:
            self._skip -= 1

    def handle_data(self, data):
        if self._skip == 0:
            self.parts.append(data)

    def text(self):
        return " ".join("".join(self.parts).split())


def sanitize_html_fragment(raw_html):
    s = re.sub(r"(?is)<(script|style|iframe|object|embed|svg)[^>]*>.*?</\1>", "", raw_html)
    s = re.sub(r"(?is)<(script|style|meta|base|iframe|object|embed|svg)\b[^>]*/?>", "", s)
    s = re.sub(r'(?is)\s+on[a-z]+\s*=\s*(?:"[^"]*"|\'[^\']*\'|[^\s>]+)', "", s)
    s = re.sub(r"(?is)javascript\s*:", "blocked:", s)
    if s.count("<") > s.count(">"):
        last_lt = s.rfind("<")
        if ">" not in s[last_lt:]:
            s = s[:last_lt]
    return s


def norm_msgid(val):
    if not val:
        return None
    return val.strip().lstrip("<").rstrip(">").strip()


def extract_msgids(header_val):
    if not header_val:
        return []
    return [m.strip() for m in re.findall(r"<([^>]+)>", header_val) if m.strip()]


def decode_rfc2047(val):
    if not val:
        return ""
    unfolded = re.sub(r"\r?\n[ \t]+", " ", str(val))
    tokens = []
    pos = 0
    for m in ENCODED_WORD_RE.finditer(unfolded):
        if m.start() > pos:
            tokens.append(("text", unfolded[pos : m.start()]))
        charset = m.group(1).split("*")[0].lower()
        enc = m.group(2).upper()
        payload = m.group(3)
        if enc == "B":
            pad = (-len(payload)) % 4
            try:
                raw = base64.b64decode(payload + ("=" * pad))
            except Exception:
                raw = payload.encode("latin1", errors="replace")
        else:
            raw = quopri.decodestring(payload.replace("_", " ").encode("ascii", errors="replace"))
        tokens.append(("ew", charset, raw))
        pos = m.end()
    if pos < len(unfolded):
        tokens.append(("text", unfolded[pos:]))

    merged = []
    idx = 0
    while idx < len(tokens):
        tok = tokens[idx]
        if tok[0] == "ew":
            charset = tok[1]
            buf = bytearray(tok[2])
            j = idx + 1
            while j < len(tokens):
                if (
                    tokens[j][0] == "text"
                    and tokens[j][1].strip() == ""
                    and j + 1 < len(tokens)
                    and tokens[j + 1][0] == "ew"
                ):
                    if tokens[j + 1][1] == charset:
                        buf.extend(tokens[j + 1][2])
                        j += 2
                        continue
                    else:
                        j += 1
                        break
                elif tokens[j][0] == "ew" and tokens[j][1] == charset:
                    buf.extend(tokens[j][2])
                    j += 1
                    continue
                break
            codec = "cp1252" if charset in ("iso-8859-1", "latin-1", "latin1") else charset
            try:
                merged.append(bytes(buf).decode(codec, errors="replace"))
            except LookupError:
                merged.append(bytes(buf).decode("utf-8", errors="replace"))
            idx = j
        else:
            if (
                tok[1].strip() == ""
                and merged
                and idx > 0
                and tokens[idx - 1][0] == "ew"
                and idx + 1 < len(tokens)
                and tokens[idx + 1][0] == "ew"
            ):
                idx += 1
                continue
            merged.append(tok[1])
            idx += 1
    return "".join(merged)


def sanitize_display(val):
    s = CTRL_RE.sub("", val)
    s = BIDI_RE.sub("", s)
    return s.strip()


def sanitize_filename(name):
    if not name:
        return "attachment"
    s = CTRL_RE.sub("", name)
    s = BIDI_RE.sub("", s)
    s = s.replace("\\", "/")
    s = s.split("/")[-1]
    s = s.replace("..", "")
    s = s.lstrip(".")
    return s or "attachment"


def unwrap_flowed(text, delsp=False):
    lines = text.splitlines()
    out = []
    buf = []
    for line in lines:
        if line == "-- ":
            if buf:
                out.append("".join(buf))
                buf = []
            out.append("-- ")
            continue
        if line.startswith(" ") and not line.startswith("  "):
            line = line[1:]
        if line.endswith(" "):
            buf.append(line[:-1] if delsp else line)
        else:
            if buf:
                buf.append(line)
                out.append("".join(buf))
                buf = []
            else:
                out.append(line)
    if buf:
        out.append("".join(buf))
    return "\n".join(out)


def decode_part_bytes(part):
    cte = (part.get("Content-Transfer-Encoding") or "").strip().lower()
    raw_payload = part.get_payload(decode=False)
    if isinstance(raw_payload, bytes):
        raw_bytes = raw_payload
    elif isinstance(raw_payload, str):
        raw_bytes = raw_payload.encode("latin1", errors="replace")
    else:
        raw_bytes = part.get_payload(decode=True) or b""
    if cte == "quoted-printable":
        cleaned = re.sub(rb"=[ \t]+\r?\n", b"", raw_bytes)
        decoded = quopri.decodestring(cleaned)
    elif cte == "base64":
        try:
            decoded = part.get_payload(decode=True) or b""
        except Exception:
            decoded = raw_bytes
    else:
        decoded = part.get_payload(decode=True)
        if decoded is None:
            decoded = raw_bytes

    charset = (part.get_content_charset() or "utf-8").strip().lower()
    if charset in ("iso-8859-1", "latin-1", "latin1", "us-ascii", "ascii"):
        codec = "cp1252"
    else:
        codec = charset
    try:
        text = decoded.decode(codec, errors="replace")
    except LookupError:
        text = decoded.decode("utf-8", errors="replace")

    ct_params = {k.lower(): (v or "").lower() for k, v in (part.get_params() or [])}
    if ct_params.get("format") == "flowed":
        text = unwrap_flowed(text, delsp=(ct_params.get("delsp") == "yes"))
    return text


def normalize_obsolete_headers(raw_bytes):
    sep_idx = raw_bytes.find(b"\r\n\r\n")
    sep_len = 4
    if sep_idx == -1:
        sep_idx = raw_bytes.find(b"\n\n")
        sep_len = 2
    if sep_idx == -1:
        head = raw_bytes
        body = b""
    else:
        head = raw_bytes[:sep_idx]
        body = raw_bytes[sep_idx:]
    fixed = []
    for line in head.splitlines(keepends=True):
        fixed.append(OBS_COLON_RE.sub(rb"\1:", line))
    return b"".join(fixed) + body


def parse_auth_results(raw_bytes):
    sep_idx = raw_bytes.find(b"\r\n\r\n")
    head = raw_bytes[:sep_idx] if sep_idx != -1 else raw_bytes
    lines = head.decode("utf-8", errors="replace").splitlines()
    headers = []
    for line in lines:
        if line.startswith((" ", "\t")) and headers:
            headers[-1] = (headers[-1][0], headers[-1][1] + " " + line.strip())
        elif ":" in line:
            k, v = line.split(":", 1)
            headers.append((k.strip().lower(), v.strip()))

    top_ar = None
    for k, v in headers:
        if k == "received":
            break
        if k == "authentication-results":
            top_ar = v
            break
    if not top_ar:
        return None
    low = top_ar.lower()
    dmarc = re.search(r"dmarc=([a-z0-9_-]+)", low)
    dkim = re.search(r"dkim=([a-z0-9_-]+)", low)
    spf = re.search(r"spf=([a-z0-9_-]+)", low)
    dmarc_v = dmarc.group(1) if dmarc else None
    dkim_v = dkim.group(1) if dkim else None
    spf_v = spf.group(1) if spf else None
    return {
        "dmarc": dmarc_v,
        "dkim": dkim_v,
        "spf": spf_v,
        "trusted": dmarc_v == "pass",
    }


def parse_unsubscribe(msg, allow_loopback_https=False):
    raw_unsub = msg.get("List-Unsubscribe") or ""
    raw_post = msg.get("List-Unsubscribe-Post") or ""
    candidates = re.findall(r"<([^>]+)>", raw_unsub)
    valid_https = []
    valid_mailto = []
    for cand in candidates:
        c = cand.strip()
        low = c.lower()
        if low.startswith("https://"):
            parsed = urllib.parse.urlparse(c)
            host = (parsed.hostname or "").lower()
            if host in ("169.254.169.254", "0.0.0.0") or host.startswith("169.254."):
                continue
            if not allow_loopback_https and host in ("127.0.0.1", "localhost", "::1"):
                continue
            valid_https.append(c)
        elif low.startswith("mailto:"):
            parsed = urllib.parse.urlparse(c)
            qs = urllib.parse.parse_qs(parsed.query, keep_blank_values=True)
            safe_qs = {k: v for k, v in qs.items() if k.lower() not in ("bcc", "cc", "to")}
            clean_query = urllib.parse.urlencode(safe_qs, doseq=True)
            rebuilt = f"mailto:{parsed.path}" + (f"?{clean_query}" if clean_query else "")
            valid_mailto.append(rebuilt)
    one_click = "list-unsubscribe=one-click" in raw_post.lower() and bool(valid_https)
    if valid_https:
        return {
            "kind": "one_click" if one_click else "http",
            "url": valid_https[0],
            "one_click": one_click,
        }
    if valid_mailto:
        return {"kind": "mailto", "url": valid_mailto[0], "one_click": False}
    return None


def parse_icalendar(text):
    method = None
    uid = None
    summary = None
    organizer = None
    in_event = False
    unfolded = re.sub(r"\r?\n[ \t]", "", text)
    for line in unfolded.splitlines():
        up = line.upper()
        if up.startswith("BEGIN:VEVENT"):
            in_event = True
            continue
        if up.startswith("END:VEVENT"):
            in_event = False
            continue
        if up.startswith("METHOD:") and not method:
            method = line.split(":", 1)[1].strip()
        elif in_event and up.startswith("UID:"):
            uid = line.split(":", 1)[1].strip()
        elif in_event and up.startswith("SUMMARY"):
            if ":" in line:
                summary = line.split(":", 1)[1].strip()
        elif in_event and up.startswith("ORGANIZER"):
            m = re.search(r"mailto:([^\s;]+)", line, flags=re.IGNORECASE)
            if m:
                organizer = m.group(1).strip()
    if method or uid or summary:
        return {"method": method, "uid": uid, "summary": summary, "organizer": organizer}
    return None


def strip_subject_prefixes(subj):
    s = subj.strip()
    while True:
        new_s = re.sub(
            r"^(?:(?:re|fwd|fw|aw|sv|antw)(?:\[\d+\])?\s*:\s*)+",
            "",
            s,
            flags=re.IGNORECASE,
        ).strip()
        if new_s == s:
            return s.lower()
        s = new_s


def extract_all_addresses(header_vals):
    addrs = []
    for raw in header_vals:
        dec = decode_rfc2047(raw)
        for name, addr in email.utils.getaddresses([dec]):
            if addr:
                addrs.append(addr.strip())
    return addrs


def parse_timestamp(date_str, internal_date=None):
    for candidate in (date_str, internal_date):
        if not candidate:
            continue
        try:
            dt = email.utils.parsedate_to_datetime(candidate)
            if dt is not None:
                return dt.timestamp()
        except Exception:
            pass
    return 0.0


def raw_header_values(raw_bytes, name):
    sep_idx = raw_bytes.find(b"\r\n\r\n")
    if sep_idx == -1:
        sep_idx = raw_bytes.find(b"\n\n")
    head = raw_bytes[:sep_idx] if sep_idx != -1 else raw_bytes
    text = head.decode("utf-8", errors="replace")
    headers = []
    for line in text.splitlines():
        if line.startswith((" ", "\t")) and headers:
            headers[-1] = (headers[-1][0], headers[-1][1] + " " + line.strip())
        elif ":" in line:
            k, v = line.split(":", 1)
            headers.append((k.strip().lower(), v.strip()))
    target = name.lower()
    return [v for k, v in headers if k == target]


def parse_message(folder, uid, flags_set, raw_bytes, internal_date=None):
    norm_raw = normalize_obsolete_headers(raw_bytes)
    msg = email.message_from_bytes(norm_raw, policy=email.policy.compat32)
    msgid = norm_msgid(msg.get("Message-ID"))
    raw_subjects = raw_header_values(norm_raw, "Subject")
    subject = sanitize_display(decode_rfc2047(raw_subjects[0] if raw_subjects else (msg.get("Subject") or "")))

    raw_froms = raw_header_values(norm_raw, "From") or (msg.get_all("From") or [])
    from_all = [sanitize_display(decode_rfc2047(f)) for f in raw_froms]
    sender_display = from_all[0] if from_all else ""
    raw_senders = raw_header_values(norm_raw, "Sender")
    sender_hdr = sanitize_display(decode_rfc2047(raw_senders[0])) if raw_senders else None
    raw_reply_to = raw_header_values(norm_raw, "Reply-To")
    reply_to_hdr = sanitize_display(decode_rfc2047(raw_reply_to[0])) if raw_reply_to else None
    to_addrs = extract_all_addresses(raw_header_values(norm_raw, "To") or (msg.get_all("To") or []))
    cc_addrs = extract_all_addresses(raw_header_values(norm_raw, "Cc") or (msg.get_all("Cc") or []))
    date_hdr = (msg.get("Date") or "").strip() or internal_date

    in_reply_to = extract_msgids(msg.get("In-Reply-To") or "")
    references = extract_msgids(msg.get("References") or "")

    plain_parts = []
    html_parts = []
    attachments = []
    attachment_blobs = {}
    inline_cids = []
    nested_messages = []
    calendar_info = None
    smime_wrapped_mixed = False

    stack = [(msg, 0, False)]
    while stack:
        part, depth, inside_signed = stack.pop()
        if depth > 64:
            continue
        ctype = (part.get_content_type() or "text/plain").lower()
        disp = (part.get_content_disposition() or "").lower()
        cid = (part.get("Content-ID") or "").strip().lstrip("<").rstrip(">")

        if ctype == "message/rfc822":
            payload = part.get_payload()
            if isinstance(payload, list) and payload:
                inner_id = norm_msgid(payload[0].get("Message-ID"))
                if inner_id:
                    nested_messages.append(inner_id)
            continue

        if part.is_multipart():
            children = part.get_payload() or []
            if not isinstance(children, list):
                continue
            if ctype == "multipart/signed":
                if depth > 0:
                    smime_wrapped_mixed = True
                for child in reversed(children):
                    stack.append((child, depth + 1, True))
                continue
            for child in reversed(children):
                stack.append((child, depth + 1, inside_signed))
            continue

        fname = part.get_filename()
        if fname:
            fname = decode_rfc2047(fname)
        if cid and (disp == "inline" or not disp):
            inline_cids.append(cid)
            continue
        if ctype == "text/calendar":
            cal_text = decode_part_bytes(part)
            parsed_cal = parse_icalendar(cal_text)
            if parsed_cal:
                calendar_info = parsed_cal
            continue
        if ctype in ("application/pgp-signature", "application/pkcs7-signature", "application/pgp-encrypted"):
            continue
        if fname or disp == "attachment":
            clean_name = sanitize_filename(fname or "attachment")
            blob = part.get_payload(decode=True) or b""
            attachments.append(
                {
                    "filename": clean_name,
                    "content_type": ctype,
                    "size": len(blob),
                }
            )
            attachment_blobs[clean_name] = blob
            continue
        if ctype == "text/plain":
            plain_parts.append(decode_part_bytes(part))
        elif ctype == "text/html":
            html_parts.append(sanitize_html_fragment(decode_part_bytes(part)))

    plain_joined = "\n".join(p for p in plain_parts if p.strip())
    html_joined = "\n".join(html_parts) if html_parts else None
    if plain_joined.strip():
        body_text = plain_joined
    elif html_joined:
        extractor = TextExtractor()
        extractor.feed(html_joined)
        body_text = extractor.text()
    else:
        body_text = ""

    keywords = sorted(f for f in flags_set if not f.startswith("\\"))
    auth_results = parse_auth_results(norm_raw)
    headers_map = {}
    if smime_wrapped_mixed:
        headers_map["x-smime-verified"] = "partial-wrapped"

    return {
        "id": f"{folder}:{uid}",
        "folder": folder,
        "uid": uid,
        "raw_bytes": raw_bytes,
        "message_id": msgid,
        "subject": subject,
        "from": sender_display,
        "from_all": from_all,
        "sender": sender_hdr,
        "reply_to": reply_to_hdr,
        "to": to_addrs,
        "cc": cc_addrs,
        "date": date_hdr,
        "ts": parse_timestamp(date_hdr, internal_date),
        "is_unread": "\\seen" not in {f.lower() for f in flags_set},
        "is_starred": "\\flagged" in {f.lower() for f in flags_set},
        "keywords": keywords,
        "in_reply_to": in_reply_to,
        "references": references,
        "body_text": body_text,
        "body_html": html_joined,
        "attachments": attachments,
        "attachment_blobs": attachment_blobs,
        "inline_cids": inline_cids,
        "nested_messages": nested_messages,
        "unsubscribe": parse_unsubscribe(msg, allow_loopback_https=False),
        "unsubscribe_live": parse_unsubscribe(msg, allow_loopback_https=True),
        "calendar": (
            {
                "method": calendar_info["method"],
                "uid": calendar_info["uid"],
                "summary": calendar_info["summary"],
            }
            if calendar_info
            else None
        ),
        "calendar_organizer": calendar_info["organizer"] if calendar_info else None,
        "auth_results": auth_results,
        "headers": headers_map,
    }


def make_ssl_context(pem):
    ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
    ctx.check_hostname = True
    ctx.verify_mode = ssl.CERT_REQUIRED
    if pem:
        ctx.load_verify_locations(cadata=pem)
    else:
        ctx.load_default_certs()
    return ctx


class ReferenceDriver:
    def __init__(self):
        self.cfg = None
        self.uidvalidity = {}
        self.highest_modseq = {}
        self.messages = {}
        self.namespace_prefix = ""
        self.delimiter = "/"
        self.has_move = True
        self.has_utf8 = False
        self.has_qresync = False
        self.jmap_api_url = None
        self.jmap_account_id = None
        self.jmap_state = None
        self.jmap_mailboxes = {}
        self.pop3_seen_uidls = {}

    def _ssl_ctx(self):
        return make_ssl_context(self.cfg.get("tls_cert_pem"))

    def _imap_wire_folder(self, name):
        if self.has_utf8:
            return f'"{name}"'
        return f'"{encode_mutf7(name)}"'

    def _imap_decode_folder(self, wire_name):
        if self.has_utf8:
            return wire_name
        return decode_mutf7(wire_name)

    def _imap(self):
        host = self.cfg["imap_host"]
        port = int(self.cfg["imap_port"])
        tls_mode = self.cfg.get("imap_tls", "plain")
        if tls_mode == "implicit_tls":
            conn = imaplib.IMAP4_SSL(host, port, ssl_context=self._ssl_ctx())
        elif tls_mode == "starttls":
            conn = imaplib.IMAP4(host, port)
            if "STARTTLS" not in conn.capabilities:
                try:
                    conn.logout()
                except Exception:
                    pass
                raise RuntimeError("STARTTLS required but server did not advertise STARTTLS")
            conn.starttls(ssl_context=self._ssl_ctx())
            conn.untagged_responses.clear()
            typ, cap_data = conn.capability()
            if typ == "OK" and cap_data and cap_data[0]:
                conn.capabilities = tuple(cap_data[0].decode("ascii", errors="ignore").upper().split())
        else:
            conn = imaplib.IMAP4(host, port)

        typ, _ = conn.login(self.cfg["username"], self.cfg["password"])
        if typ != "OK":
            raise RuntimeError("IMAP login failed")
        typ, cap_data = conn.capability()
        if typ == "OK" and cap_data and cap_data[0]:
            conn.capabilities = tuple(cap_data[0].decode("ascii", errors="ignore").upper().split())
        caps = set(conn.capabilities)
        self.has_move = "MOVE" in caps
        self.has_qresync = "QRESYNC" in caps
        self.has_utf8 = "UTF8=ACCEPT" in caps
        if self.has_qresync:
            conn._simple_command("ENABLE", "QRESYNC")
        if self.has_utf8:
            conn._simple_command("ENABLE", "UTF8=ACCEPT")
            conn._encoding = "utf-8"
        self._discover_namespace(conn)
        return conn

    def _discover_namespace(self, conn):
        try:
            typ, data = conn.namespace()
            if typ == "OK" and data and data[0]:
                raw = data[0].decode("utf-8", errors="replace")
                m = re.search(r'\(\("([^"]*)"\s+"([^"]*)"\)\)', raw)
                if m:
                    self.namespace_prefix = m.group(1)
                    self.delimiter = m.group(2)
        except Exception:
            pass

    def _resolve_special_folder(self, conn, role):
        typ, data = conn.list('""', '"*"')
        candidates = []
        if typ == "OK" and data:
            for item in data:
                if not item:
                    continue
                line = item.decode("utf-8", errors="replace") if isinstance(item, bytes) else str(item)
                m = re.match(r'\(([^)]*)\)\s+"([^"]*)"\s+(.*)', line)
                if not m:
                    continue
                attrs = m.group(1).lower()
                raw_name = m.group(3).strip().strip('"')
                decoded_name = self._imap_decode_folder(raw_name)
                if f"\\{role.lower()}" in attrs:
                    return decoded_name
                candidates.append(decoded_name)
        for c in candidates:
            if c.lower() == role.lower() or c.lower().endswith(f"{self.delimiter}{role.lower()}".lower()):
                return c
        return f"{self.namespace_prefix}{role}"

    def _list_imap_folders(self, conn):
        typ, data = conn.list('""', '"*"')
        folders = []
        if typ == "OK" and data:
            for item in data:
                if not item:
                    continue
                line = item.decode("utf-8", errors="replace") if isinstance(item, bytes) else str(item)
                m = re.match(r'\(([^)]*)\)\s+"([^"]*)"\s+(.*)', line)
                if not m:
                    continue
                attrs = m.group(1)
                delim = m.group(2)
                raw_name = m.group(3).strip().strip('"')
                decoded_name = self._imap_decode_folder(raw_name)
                special = None
                for sp in ("\\Inbox", "\\Archive", "\\Sent", "\\Drafts", "\\Trash", "\\Junk"):
                    if sp.lower() in attrs.lower():
                        special = sp
                        break
                folders.append({"name": decoded_name, "special_use": special, "delimiter": delim})
        return folders

    def _sync_imap_folder(self, conn, folder):
        wire = self._imap_wire_folder(folder)
        if self.has_qresync and folder in self.uidvalidity and folder in self.highest_modseq:
            uidv = self.uidvalidity[folder]
            hms = self.highest_modseq[folder]
            typ, _ = conn._simple_command("SELECT", f"{wire} (QRESYNC ({uidv} {hms}))")
            if typ == "OK":
                conn.state = "SELECTED"
            else:
                typ, _ = conn.select(wire)
        else:
            typ, _ = conn.select(wire)
        if typ != "OK":
            return

        uidv = None
        for item in conn.response("UIDVALIDITY")[1] or []:
            if item:
                uidv = item.decode("ascii", errors="ignore").strip()
        for item in conn.response("HIGHESTMODSEQ")[1] or []:
            if item:
                try:
                    self.highest_modseq[folder] = int(item.decode("ascii", errors="ignore").strip())
                except ValueError:
                    pass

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

        new_uids = [u for u in uids if f"{folder}:{u}" not in self.messages]
        existing_uids = [u for u in uids if f"{folder}:{u}" in self.messages]

        if existing_uids:
            uid_set = ",".join(str(u) for u in existing_uids)
            typ, flag_data = conn.uid("FETCH", uid_set, "(UID FLAGS)")
            if typ == "OK" and flag_data:
                for entry in flag_data:
                    raw_meta = entry[0] if isinstance(entry, tuple) else entry
                    if not raw_meta:
                        continue
                    meta = raw_meta.decode("latin1", errors="ignore")
                    m_uid = re.search(r"UID\s+(\d+)", meta, flags=re.IGNORECASE)
                    if not m_uid:
                        continue
                    uid = int(m_uid.group(1))
                    key = f"{folder}:{uid}"
                    if key in self.messages:
                        m_flags = re.search(r"FLAGS\s+\(([^)]*)\)", meta, flags=re.IGNORECASE)
                        flags_set = set(m_flags.group(1).split()) if m_flags else set()
                        low = {f.lower() for f in flags_set}
                        self.messages[key]["is_unread"] = "\\seen" not in low
                        self.messages[key]["is_starred"] = "\\flagged" in low
                        self.messages[key]["keywords"] = sorted(
                            f for f in flags_set if not f.startswith("\\")
                        )

        if new_uids:
            uid_set = ",".join(str(u) for u in new_uids)
            typ, fetch_data = conn.uid("FETCH", uid_set, "(UID FLAGS INTERNALDATE BODY.PEEK[])")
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
                flags_set = set(m_flags.group(1).split()) if m_flags else set()
                m_date = re.search(r'INTERNALDATE\s+"([^"]+)"', meta, flags=re.IGNORECASE)
                internal_date = m_date.group(1) if m_date else None
                parsed = parse_message(folder, uid, flags_set, raw, internal_date=internal_date)
                self.messages[parsed["id"]] = parsed

    def _sync_pop3(self):
        conn = poplib.POP3(self.cfg["pop3_host"], int(self.cfg["pop3_port"]))
        try:
            conn.user(self.cfg["username"])
            conn.pass_(self.cfg["password"])
            _, lines, _ = conn.uidl()
            live = {}
            for line in lines:
                parts = line.decode("ascii", errors="ignore").split()
                if len(parts) >= 2:
                    live[parts[1]] = int(parts[0])
            for uidl in list(self.pop3_seen_uidls.keys()):
                if uidl not in live:
                    key = self.pop3_seen_uidls.pop(uidl)
                    self.messages.pop(key, None)
            for uidl, num in live.items():
                if uidl in self.pop3_seen_uidls:
                    continue
                _, raw_lines, _ = conn.retr(num)
                raw_bytes = b"\r\n".join(raw_lines) + b"\r\n"
                uid_int = int(re.sub(r"\D", "", uidl) or str(num))
                parsed = parse_message("INBOX", uid_int, set(), raw_bytes)
                parsed["pop3_uidl"] = uidl
                self.messages[parsed["id"]] = parsed
                self.pop3_seen_uidls[uidl] = parsed["id"]
        finally:
            try:
                conn.quit()
            except Exception:
                pass

    def _jmap_call(self, method_calls):
        payload = json.dumps(
            {
                "using": [
                    "urn:ietf:params:jmap:core",
                    "urn:ietf:params:jmap:mail",
                    "urn:ietf:params:jmap:submission",
                ],
                "methodCalls": method_calls,
            }
        ).encode("utf-8")
        req = urllib.request.Request(
            self.jmap_api_url,
            data=payload,
            headers={"Content-Type": "application/json"},
            method="POST",
        )
        with urllib.request.urlopen(req, timeout=15) as resp:
            return json.loads(resp.read().decode("utf-8"))

    def _sync_jmap(self):
        if not self.jmap_api_url:
            with urllib.request.urlopen(self.cfg["jmap_url"], timeout=15) as resp:
                session = json.loads(resp.read().decode("utf-8"))
            self.jmap_api_url = session["apiUrl"]
            self.jmap_account_id = session["primaryAccounts"]["urn:ietf:params:jmap:mail"]

        full_resync = self.jmap_state is None
        if not full_resync:
            res = self._jmap_call(
                [
                    [
                        "Email/changes",
                        {"accountId": self.jmap_account_id, "sinceState": self.jmap_state},
                        "c0",
                    ]
                ]
            )
            name, args, _ = res["methodResponses"][0]
            if name == "error" and args.get("type") == "cannotCalculateChanges":
                full_resync = True
            else:
                self.jmap_state = args.get("newState", self.jmap_state)
                if args.get("created") or args.get("updated") or args.get("destroyed"):
                    full_resync = True

        if full_resync:
            res = self._jmap_call(
                [
                    ["Mailbox/get", {"accountId": self.jmap_account_id}, "m0"],
                    ["Email/query", {"accountId": self.jmap_account_id}, "q0"],
                    [
                        "Email/get",
                        {
                            "accountId": self.jmap_account_id,
                            "#ids": {"resultOf": "q0", "name": "Email/query", "path": "/ids"},
                        },
                        "g0",
                    ],
                ]
            )
            self.jmap_mailboxes = {}
            self.messages = {}
            for name, args, _ in res["methodResponses"]:
                if name == "Mailbox/get":
                    for mb in args.get("list", []):
                        self.jmap_mailboxes[mb["id"]] = mb["name"]
                elif name == "Email/get":
                    self.jmap_state = args.get("state", self.jmap_state)
                    for em in args.get("list", []):
                        mb_ids = list((em.get("mailboxIds") or {}).keys())
                        folder = self.jmap_mailboxes.get(mb_ids[0], "INBOX") if mb_ids else "INBOX"
                        kws = em.get("keywords") or {}
                        flags_set = set()
                        if kws.get("$seen"):
                            flags_set.add("\\Seen")
                        if kws.get("$flagged"):
                            flags_set.add("\\Flagged")
                        raw_b64 = em.get("rawBase64")
                        if raw_b64:
                            raw_bytes = base64.b64decode(raw_b64)
                            uid_num = int(re.sub(r"\D", "", em["id"]) or "1")
                            parsed = parse_message(folder, uid_num, flags_set, raw_bytes)
                            parsed["id"] = em["id"]
                            self.messages[em["id"]] = parsed
                        else:
                            mids = em.get("messageId") or []
                            frm_list = em.get("from") or []
                            frm_str = frm_list[0].get("email", "") if frm_list else ""
                            self.messages[em["id"]] = {
                                "id": em["id"],
                                "folder": folder,
                                "uid": 0,
                                "raw_bytes": b"",
                                "message_id": norm_msgid(mids[0]) if mids else None,
                                "subject": em.get("subject") or "",
                                "from": frm_str,
                                "from_all": [frm_str] if frm_str else [],
                                "sender": None,
                                "reply_to": None,
                                "to": [],
                                "cc": [],
                                "date": em.get("receivedAt"),
                                "ts": 0.0,
                                "is_unread": not bool(kws.get("$seen")),
                                "is_starred": bool(kws.get("$flagged")),
                                "keywords": [],
                                "in_reply_to": [],
                                "references": [],
                                "body_text": em.get("preview") or "",
                                "body_html": None,
                                "attachments": [],
                                "attachment_blobs": {},
                                "inline_cids": [],
                                "nested_messages": [],
                                "unsubscribe": None,
                                "unsubscribe_live": None,
                                "calendar": None,
                                "calendar_organizer": None,
                                "auth_results": None,
                                "headers": {},
                            }

    def _build_outbound_email(
        self,
        to_list,
        cc_list,
        subject,
        body,
        html_body=None,
        attachments=None,
        in_reply_to=None,
        references=None,
        extra_headers=None,
    ):
        for field_name, vals in (("to", to_list), ("cc", cc_list), ("subject", [subject])):
            for v in vals:
                if "\r" in v or "\n" in v:
                    raise ValueError(f"CRLF injection rejected in {field_name}")

        policy = email.policy.SMTP.clone(max_line_length=78, linesep="\r\n")
        msg = EmailMessage(policy=policy)
        msg["From"] = self.cfg["email"]
        if to_list:
            msg["To"] = ", ".join(to_list)
        if cc_list:
            msg["Cc"] = ", ".join(cc_list)
        msg["Subject"] = subject
        msg["Date"] = email.utils.formatdate(usegmt=True)
        msg["Message-ID"] = f"<{uuid.uuid4()}@conformance.test>"
        if in_reply_to:
            msg["In-Reply-To"] = in_reply_to
        if references:
            msg["References"] = references
        if extra_headers:
            for k, v in extra_headers.items():
                msg[k] = v

        norm_body = body.replace("\r\n", "\n").replace("\r", "\n")
        long_line = any(len(line.encode("utf-8")) > 900 for line in norm_body.split("\n"))
        if long_line:
            msg.set_content(norm_body, charset="utf-8", cte="quoted-printable")
        else:
            msg.set_content(norm_body, charset="utf-8")

        if html_body:
            msg.add_alternative(html_body, subtype="html", charset="utf-8")

        for att in attachments or []:
            raw = base64.b64decode(att["data_base64"])
            ctype = att.get("content_type") or "application/octet-stream"
            maintype, _, subtype = ctype.partition("/")
            msg.add_attachment(
                raw,
                maintype=maintype or "application",
                subtype=subtype or "octet-stream",
                filename=att["filename"],
            )
        return msg

    def _smtp_send(self, msg, all_rcpts):
        for r in all_rcpts:
            if "\r" in r or "\n" in r:
                raise ValueError("CRLF injection rejected in recipient")

        has_non_ascii = any(not r.isascii() for r in all_rcpts) or (not self.cfg["email"].isascii())
        host = self.cfg["smtp_host"]
        port = int(self.cfg["smtp_port"])
        tls_mode = self.cfg.get("smtp_tls", "plain")

        if tls_mode == "implicit_tls":
            smtp = smtplib.SMTP_SSL(
                host, port, local_hostname="localhost", context=self._ssl_ctx(), timeout=15
            )
        else:
            smtp = smtplib.SMTP(host, port, local_hostname="localhost", timeout=15)
        try:
            smtp.ehlo()
            if tls_mode == "starttls":
                if not smtp.has_extn("starttls"):
                    raise RuntimeError("STARTTLS required on SMTP but not advertised")
                smtp.starttls(context=self._ssl_ctx())
                smtp.ehlo()
            if self.cfg.get("auth_required"):
                smtp.login(self.cfg["username"], self.cfg["password"])
            mail_opts = []
            if has_non_ascii:
                if smtp.has_extn("smtputf8"):
                    mail_opts.append("SMTPUTF8")
                else:
                    raise RuntimeError("SMTP server does not advertise SMTPUTF8 for non-ASCII address")
            raw_bytes = msg.as_bytes()
            raw_bytes = raw_bytes.replace(b"\r\n", b"\n").replace(b"\r", b"\n").replace(b"\n", b"\r\n")
            refused = smtp.sendmail(self.cfg["email"], all_rcpts, raw_bytes, mail_options=mail_opts)
            if refused:
                raise RuntimeError(f"SMTP rejected recipients: {refused}")
        finally:
            try:
                smtp.quit()
            except Exception:
                pass

    def _summary(self, m):
        return {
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

    def handle(self, req):
        op = req["op"]
        if op == "capabilities":
            return {
                "name": "python-reference",
                "version": f"python-{sys.version_info.major}.{sys.version_info.minor}",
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
                "html_render": True,
                "auth_results": True,
                "mbox_export": True,
                "imip": True,
                "jmap": True,
                "pop3": True,
                "crypto_mime": True,
            }
        if op == "setup":
            self.cfg = req
            self.uidvalidity = {}
            self.highest_modseq = {}
            self.messages = {}
            self.namespace_prefix = ""
            self.delimiter = "/"
            self.jmap_api_url = None
            self.jmap_account_id = None
            self.jmap_state = None
            self.jmap_mailboxes = {}
            self.pop3_seen_uidls = {}
            return {}
        if op == "sync":
            if self.cfg.get("jmap_url"):
                self._sync_jmap()
                return {}
            if self.cfg.get("pop3_host") and self.cfg.get("pop3_port"):
                self._sync_pop3()
                return {}
            conn = self._imap()
            try:
                folders = self._list_imap_folders(conn)
                names = [f["name"] for f in folders] or ["INBOX"]
                for folder in names:
                    self._sync_imap_folder(conn, folder)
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
                out.append(self._summary(m))
            return out
        if op == "read_message":
            m = self.messages[req["id"]]
            return {
                "id": m["id"],
                "message_id": m["message_id"],
                "subject": m["subject"],
                "from": m["from"],
                "from_all": m["from_all"],
                "sender": m["sender"],
                "reply_to": m["reply_to"],
                "to": m["to"],
                "cc": m["cc"],
                "date": m["date"],
                "body_text": m["body_text"],
                "body_html": m["body_html"],
                "attachments": m["attachments"],
                "inline_cids": m["inline_cids"],
                "nested_messages": m["nested_messages"],
                "unsubscribe": m["unsubscribe"],
                "calendar": m["calendar"],
                "auth_results": m["auth_results"],
                "headers": m["headers"],
            }
        if op == "download_attachment":
            m = self.messages[req["message_id"]]
            fname = req["filename"]
            blob = m["attachment_blobs"].get(fname)
            if blob is None:
                clean = sanitize_filename(fname)
                blob = m["attachment_blobs"].get(clean)
            if blob is None:
                raise KeyError(f"attachment not found: {fname}")
            return {
                "filename": fname,
                "data_base64": base64.b64encode(blob).decode("ascii"),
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

            msgs = sorted(self.messages.values(), key=lambda x: (x["ts"], x["uid"], x["id"]))
            msgid_to_node = {}
            for m in msgs:
                node_key = m["id"]
                parent[node_key] = node_key
                if m["message_id"]:
                    mid_key = f"mid:{m['message_id']}"
                    parent.setdefault(mid_key, mid_key)
                    if m["message_id"] not in msgid_to_node:
                        msgid_to_node[m["message_id"]] = node_key
                        union(mid_key, node_key)
                    else:
                        union(mid_key, node_key)

            for m in msgs:
                node_key = m["id"]
                mid = m["message_id"]
                refs = list(m["references"]) if m["references"] else list(m["in_reply_to"])
                prev = None
                for r in refs:
                    if r == mid:
                        continue
                    r_key = f"mid:{r}"
                    parent.setdefault(r_key, r_key)
                    if prev is not None and prev != r_key:
                        union(prev, r_key)
                    prev = r_key
                if prev is not None:
                    union(prev, node_key)

            subject_roots = {}
            for m in msgs:
                base_subj = strip_subject_prefixes(m["subject"])
                if not base_subj:
                    continue
                is_reply_subj = base_subj != m["subject"].strip().lower()
                if not is_reply_subj:
                    subject_roots.setdefault(base_subj, m["id"])
            for m in msgs:
                if m["references"] or m["in_reply_to"]:
                    continue
                base_subj = strip_subject_prefixes(m["subject"])
                if not base_subj:
                    continue
                is_reply_subj = base_subj != m["subject"].strip().lower()
                if is_reply_subj and base_subj in subject_roots:
                    union(subject_roots[base_subj], m["id"])

            groups = {}
            for m in msgs:
                root = find(m["id"])
                groups.setdefault(root, []).append(m)

            out = []
            for root, items in groups.items():
                items.sort(key=lambda x: (x["ts"], x["uid"], x["id"]))
                out.append(
                    {
                        "id": root,
                        "subject": items[0]["subject"],
                        "message_ids": [m["message_id"] or m["id"] for m in items],
                    }
                )
            return out
        if op == "search":
            q = req["query"].strip()
            or_clauses = re.split(r"\s+OR\s+", q)
            hits = []
            for m in self.messages.values():
                att_names = " ".join(a["filename"] for a in m["attachments"])
                hay = f"{m['from']} {' '.join(m['from_all'])} {m['subject']} {m['body_text']} {att_names}".lower()
                clause_matched = False
                for clause in or_clauses:
                    tokens = clause.split()
                    ok = True
                    for tok in tokens:
                        neg = False
                        if tok.startswith("-") and len(tok) > 1:
                            neg = True
                            tok = tok[1:]
                        tl = tok.lower()
                        if tl == "is:unread":
                            cond = m["is_unread"]
                        elif tl == "is:read":
                            cond = not m["is_unread"]
                        elif tl == "is:starred":
                            cond = m["is_starred"]
                        elif tl.startswith("from:"):
                            cond = tl[5:] in m["from"].lower()
                        elif tl.startswith("filename:"):
                            cond = tl[9:] in att_names.lower()
                        else:
                            cond = tl in hay
                        if neg:
                            cond = not cond
                        if not cond:
                            ok = False
                            break
                    if ok:
                        clause_matched = True
                        break
                if clause_matched:
                    hits.append(self._summary(m))
            return hits
        if op == "mutate":
            m = self.messages[req["id"]]
            action = req["action"]
            if self.cfg.get("pop3_host") and self.cfg.get("pop3_port") and action == "delete_permanent":
                conn = poplib.POP3(self.cfg["pop3_host"], int(self.cfg["pop3_port"]))
                try:
                    conn.user(self.cfg["username"])
                    conn.pass_(self.cfg["password"])
                    _, lines, _ = conn.uidl()
                    target_uidl = m.get("pop3_uidl")
                    for line in lines:
                        parts = line.decode("ascii", errors="ignore").split()
                        if len(parts) >= 2 and parts[1] == target_uidl:
                            conn.dele(int(parts[0]))
                            break
                    conn.quit()
                except Exception:
                    try:
                        conn.quit()
                    except Exception:
                        pass
                    raise
                self.pop3_seen_uidls.pop(m.get("pop3_uidl"), None)
                del self.messages[m["id"]]
                return {}

            conn = self._imap()
            try:
                conn.select(self._imap_wire_folder(m["folder"]))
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
                elif action in ("archive", "trash"):
                    role = "Archive" if action == "archive" else "Trash"
                    dest = self._resolve_special_folder(conn, role)
                    wire_dest = self._imap_wire_folder(dest)
                    if self.has_move:
                        typ, _ = conn.uid("MOVE", uid_str, wire_dest)
                        if typ != "OK":
                            raise RuntimeError(f"MOVE failed: {typ}")
                    else:
                        typ, _ = conn.uid("COPY", uid_str, wire_dest)
                        if typ != "OK":
                            raise RuntimeError(f"COPY failed: {typ}")
                        conn.uid("STORE", uid_str, "+FLAGS.SILENT", r"(\Deleted)")
                        conn.expunge()
                    del self.messages[m["id"]]
                elif action == "delete_permanent":
                    conn.uid("STORE", uid_str, "+FLAGS.SILENT", r"(\Deleted)")
                    conn.expunge()
                    del self.messages[m["id"]]
                else:
                    raise ValueError(f"unsupported action {action}")
            finally:
                try:
                    conn.logout()
                except Exception:
                    pass
            return {}
        if op == "set_keywords":
            m = self.messages[req["id"]]
            kws = req["keywords"]
            conn = self._imap()
            try:
                conn.select(self._imap_wire_folder(m["folder"]))
                flag_list = []
                if not m["is_unread"]:
                    flag_list.append("\\Seen")
                if m["is_starred"]:
                    flag_list.append("\\Flagged")
                flag_list.extend(kws)
                conn.uid("STORE", str(m["uid"]), "FLAGS.SILENT", "(" + " ".join(flag_list) + ")")
                m["keywords"] = sorted(kws)
            finally:
                try:
                    conn.logout()
                except Exception:
                    pass
            return {}
        if op == "list_folders":
            conn = self._imap()
            try:
                return self._list_imap_folders(conn)
            finally:
                try:
                    conn.logout()
                except Exception:
                    pass
        if op == "create_folder":
            conn = self._imap()
            try:
                typ, data = conn.create(self._imap_wire_folder(req["name"]))
                if typ != "OK":
                    raise RuntimeError(f"CREATE failed: {data}")
            finally:
                try:
                    conn.logout()
                except Exception:
                    pass
            return {}
        if op == "rename_folder":
            conn = self._imap()
            try:
                typ, data = conn.rename(
                    self._imap_wire_folder(req["old_name"]),
                    self._imap_wire_folder(req["new_name"]),
                )
                if typ != "OK":
                    raise RuntimeError(f"RENAME failed: {data}")
            finally:
                try:
                    conn.logout()
                except Exception:
                    pass
            return {}
        if op == "delete_folder":
            conn = self._imap()
            try:
                typ, data = conn.delete(self._imap_wire_folder(req["name"]))
                if typ != "OK":
                    raise RuntimeError(f"DELETE failed: {data}")
            finally:
                try:
                    conn.logout()
                except Exception:
                    pass
            return {}
        if op == "move_message":
            m = self.messages[req["id"]]
            conn = self._imap()
            try:
                conn.select(self._imap_wire_folder(m["folder"]))
                wire_dest = self._imap_wire_folder(req["destination"])
                uid_str = str(m["uid"])
                if self.has_move:
                    conn.uid("MOVE", uid_str, wire_dest)
                else:
                    conn.uid("COPY", uid_str, wire_dest)
                    conn.uid("STORE", uid_str, "+FLAGS.SILENT", r"(\Deleted)")
                    conn.expunge()
                del self.messages[m["id"]]
            finally:
                try:
                    conn.logout()
                except Exception:
                    pass
            return {}
        if op == "save_draft":
            msg = self._build_outbound_email(
                req.get("to") or [],
                req.get("cc") or [],
                req["subject"],
                req["body"],
                attachments=req.get("attachments"),
            )
            conn = self._imap()
            try:
                drafts_folder = self._resolve_special_folder(conn, "Drafts")
                typ, data = conn.append(
                    self._imap_wire_folder(drafts_folder),
                    r"(\Draft)",
                    None,
                    msg.as_bytes(),
                )
                if typ != "OK":
                    raise RuntimeError(f"IMAP APPEND draft failed: {data}")
                self._sync_imap_folder(conn, drafts_folder)
                draft_uid = None
                target_mid = norm_msgid(msg["Message-ID"])
                for key, item in self.messages.items():
                    if item["folder"].lower() == drafts_folder.lower() and item["message_id"] == target_mid:
                        draft_uid = key
                        break
                return {"draft_id": draft_uid or target_mid}
            finally:
                try:
                    conn.logout()
                except Exception:
                    pass
        if op == "update_draft":
            old_key = req["draft_id"]
            draft = req["draft"]
            msg = self._build_outbound_email(
                draft.get("to") or [],
                draft.get("cc") or [],
                draft["subject"],
                draft["body"],
                attachments=draft.get("attachments"),
            )
            conn = self._imap()
            try:
                drafts_folder = self._resolve_special_folder(conn, "Drafts")
                wire_drafts = self._imap_wire_folder(drafts_folder)
                if old_key in self.messages:
                    old_m = self.messages[old_key]
                    conn.select(wire_drafts)
                    conn.uid("STORE", str(old_m["uid"]), "+FLAGS.SILENT", r"(\Deleted)")
                    conn.expunge()
                    del self.messages[old_key]
                typ, data = conn.append(wire_drafts, r"(\Draft)", None, msg.as_bytes())
                if typ != "OK":
                    raise RuntimeError(f"IMAP APPEND updated draft failed: {data}")
                self._sync_imap_folder(conn, drafts_folder)
                target_mid = norm_msgid(msg["Message-ID"])
                for key, item in self.messages.items():
                    if item["folder"].lower() == drafts_folder.lower() and item["message_id"] == target_mid:
                        return {"draft_id": key}
                return {"draft_id": target_mid}
            finally:
                try:
                    conn.logout()
                except Exception:
                    pass
        if op == "delete_draft":
            old_key = req["draft_id"]
            conn = self._imap()
            try:
                drafts_folder = self._resolve_special_folder(conn, "Drafts")
                wire_drafts = self._imap_wire_folder(drafts_folder)
                if old_key in self.messages:
                    old_m = self.messages[old_key]
                    conn.select(wire_drafts)
                    conn.uid("STORE", str(old_m["uid"]), "+FLAGS.SILENT", r"(\Deleted)")
                    conn.expunge()
                    del self.messages[old_key]
            finally:
                try:
                    conn.logout()
                except Exception:
                    pass
            return {}
        if op == "send":
            if self.cfg.get("jmap_url"):
                if not self.jmap_api_url:
                    self._sync_jmap()
                all_rcpts = list(req.get("to") or []) + list(req.get("cc") or []) + list(req.get("bcc") or [])
                self._jmap_call(
                    [
                        [
                            "Email/set",
                            {
                                "accountId": self.jmap_account_id,
                                "create": {
                                    "e1": {
                                        "from": [{"email": self.cfg["email"]}],
                                        "to": [{"email": r} for r in (req.get("to") or [])],
                                        "subject": req["subject"],
                                        "textBody": [{"partId": "1", "type": "text/plain"}],
                                        "bodyValues": {"1": {"value": req["body"]}},
                                    }
                                },
                            },
                            "e0",
                        ],
                        [
                            "EmailSubmission/set",
                            {
                                "accountId": self.jmap_account_id,
                                "create": {
                                    "s1": {
                                        "emailId": "#e1",
                                        "envelope": {
                                            "mailFrom": {"email": self.cfg["email"]},
                                            "rcptTo": [{"email": r} for r in all_rcpts],
                                        },
                                    }
                                },
                            },
                            "s0",
                        ],
                    ]
                )
                return {}
            to_list = req.get("to") or []
            cc_list = req.get("cc") or []
            bcc_list = req.get("bcc") or []
            msg = self._build_outbound_email(
                to_list,
                cc_list,
                req["subject"],
                req["body"],
                html_body=req.get("html_body"),
                attachments=req.get("attachments"),
            )
            self._smtp_send(msg, list(to_list) + list(cc_list) + list(bcc_list))
            return {}
        if op == "reply":
            orig = self.messages[req["message_id"]]
            target_raw = orig["reply_to"] or orig["from"]
            _, target_addr = email.utils.parseaddr(target_raw)
            subj = orig["subject"]
            if not subj.lower().startswith("re:"):
                subj = f"Re: {subj}"
            orig_mid = orig["message_id"]
            refs = list(orig["references"])
            if orig_mid and orig_mid not in refs:
                refs.append(orig_mid)
            msg = self._build_outbound_email(
                [target_addr],
                [],
                subj,
                req["body"],
                in_reply_to=f"<{orig_mid}>" if orig_mid else None,
                references=" ".join(f"<{r}>" for r in refs) if refs else None,
            )
            self._smtp_send(msg, [target_addr])
            return {}
        if op == "reply_all":
            orig = self.messages[req["message_id"]]
            self_set = {self.cfg["email"].lower()} | {a.lower() for a in (self.cfg.get("aliases") or [])}
            primary_raw = orig["reply_to"] or orig["from"]
            _, primary_addr = email.utils.parseaddr(primary_raw)
            to_list = []
            cc_list = []
            seen = set(self_set)
            if primary_addr and primary_addr.lower() not in seen:
                to_list.append(primary_addr)
                seen.add(primary_addr.lower())
            for addr in orig["to"]:
                if addr.lower() not in seen:
                    to_list.append(addr)
                    seen.add(addr.lower())
            for addr in orig["cc"]:
                if addr.lower() not in seen:
                    cc_list.append(addr)
                    seen.add(addr.lower())
            subj = orig["subject"]
            if not subj.lower().startswith("re:"):
                subj = f"Re: {subj}"
            orig_mid = orig["message_id"]
            refs = list(orig["references"])
            if orig_mid and orig_mid not in refs:
                refs.append(orig_mid)
            msg = self._build_outbound_email(
                to_list,
                cc_list,
                subj,
                req["body"],
                in_reply_to=f"<{orig_mid}>" if orig_mid else None,
                references=" ".join(f"<{r}>" for r in refs) if refs else None,
            )
            self._smtp_send(msg, to_list + cc_list)
            return {}
        if op == "forward":
            orig = self.messages[req["message_id"]]
            subj = orig["subject"]
            if not subj.lower().startswith("fwd:"):
                subj = f"Fwd: {subj}"
            atts = []
            for a in orig["attachments"]:
                blob = orig["attachment_blobs"].get(a["filename"])
                if blob is not None:
                    atts.append(
                        {
                            "filename": a["filename"],
                            "content_type": a.get("content_type") or "application/octet-stream",
                            "data_base64": base64.b64encode(blob).decode("ascii"),
                        }
                    )
            body = f"{req['body']}\n\n---------- Forwarded message ----------\n{orig['body_text']}"
            msg = self._build_outbound_email(req["to"], [], subj, body, attachments=atts)
            self._smtp_send(msg, list(req["to"]))
            return {}
        if op == "unsubscribe_execute":
            m = self.messages[req["message_id"]]
            unsub = m.get("unsubscribe_live")
            if not unsub or not unsub.get("url") or not unsub.get("one_click"):
                raise RuntimeError("message has no RFC 8058 one-click HTTPS unsubscribe URL")
            url = unsub["url"]
            http_req = urllib.request.Request(
                url,
                data=b"List-Unsubscribe=One-Click",
                headers={"Content-Type": "application/x-www-form-urlencoded"},
                method="POST",
            )
            with urllib.request.urlopen(http_req, context=self._ssl_ctx(), timeout=15) as resp:
                if resp.status >= 400:
                    raise RuntimeError(f"unsubscribe POST failed with HTTP {resp.status}")
            return {}
        if op == "export_mbox":
            folder = req.get("folder")
            chunks = []
            for m in self.messages.values():
                if folder and m["folder"].lower() != folder.lower():
                    continue
                _, addr = email.utils.parseaddr(m["from"])
                env_sender = addr or "MAILER-DAEMON"
                raw_text = m["raw_bytes"].decode("utf-8", errors="replace").replace("\r\n", "\n")
                escaped_lines = []
                for line in raw_text.split("\n"):
                    if re.match(r"^>*From ", line):
                        escaped_lines.append(">" + line)
                    else:
                        escaped_lines.append(line)
                chunks.append(f"From {env_sender} Tue Dec 15 12:00:00 2026\n" + "\n".join(escaped_lines) + "\n")
            return {"mbox": "\n".join(chunks)}
        if op == "reply_invite":
            m = self.messages[req["message_id"]]
            cal = m.get("calendar") or {}
            org = m.get("calendar_organizer")
            if not org:
                _, org = email.utils.parseaddr(m["from"])
            uid = cal.get("uid") or "unknown"
            summary = cal.get("summary") or "Event"
            partstat = req["status"].upper()
            ics = (
                "BEGIN:VCALENDAR\r\n"
                "VERSION:2.0\r\n"
                "PRODID:-//python-reference//iMIP//EN\r\n"
                "METHOD:REPLY\r\n"
                "BEGIN:VEVENT\r\n"
                f"UID:{uid}\r\n"
                f"SUMMARY:{summary}\r\n"
                f"ATTENDEE;PARTSTAT={partstat}:mailto:{self.cfg['email']}\r\n"
                "END:VEVENT\r\n"
                "END:VCALENDAR\r\n"
            )
            policy = email.policy.SMTP.clone(max_line_length=78, linesep="\r\n")
            msg = EmailMessage(policy=policy)
            msg["From"] = self.cfg["email"]
            msg["To"] = org
            msg["Subject"] = f"Re: {summary}"
            msg["Date"] = email.utils.formatdate(usegmt=True)
            msg["Message-ID"] = f"<{uuid.uuid4()}@conformance.test>"
            msg.set_content(ics, subtype="calendar", charset="utf-8", params={"method": "REPLY"})
            self._smtp_send(msg, [org])
            return {}
        if op == "idle_check":
            timeout_s = max(0.2, int(req.get("timeout_ms", 2000)) / 1000.0)
            conn = self._imap()
            try:
                conn.select('"INBOX"')
                tag = conn._new_tag().decode("ascii")
                conn.send(f"{tag} IDLE\r\n".encode("ascii"))
                conn._get_line()
                ready, _, _ = select.select([conn.socket()], [], [], timeout_s)
                if ready:
                    conn._get_line()
                conn.send(b"DONE\r\n")
                while True:
                    line = conn._get_line().decode("ascii", errors="ignore")
                    if line.startswith(tag):
                        break
                self._sync_imap_folder(conn, "INBOX")
            finally:
                try:
                    conn.logout()
                except Exception:
                    pass
            return {}
        if op == "teardown":
            return {}
        raise ValueError(f"unknown op: {op}")


def main():
    driver = ReferenceDriver()
    for raw_line in sys.stdin:
        line = raw_line.strip()
        if not line:
            continue
        try:
            req = json.loads(line)
            res = driver.handle(req)
            out = {"ok": True, "result": res}
        except Exception as exc:
            out = {"ok": False, "error": str(exc)}
        sys.stdout.write(json.dumps(out) + "\n")
        sys.stdout.flush()
        if line and '"teardown"' in line:
            break


if __name__ == "__main__":
    main()
