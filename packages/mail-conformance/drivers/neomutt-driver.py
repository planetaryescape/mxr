#!/usr/bin/env python3
"""mail-conformance driver for NeoMutt (batch SMTP send profile)."""

import base64
import json
import os
import shutil
import subprocess
import sys
import tempfile


class NeoMuttDriver:
    def __init__(self):
        self.neomutt_bin = os.environ.get("NEOMUTT_BIN") or shutil.which("neomutt")
        self.docker_image = os.environ.get("NEOMUTT_DOCKER_IMAGE", "mail-conformance-clients:local")
        self.tmpdir = None
        self.rc_path = None
        self.cfg = None
        self.version = self._detect_version()

    def _base_cmd(self, interactive=False):
        if self.neomutt_bin:
            return [self.neomutt_bin]
        cmd = ["docker", "run", "--rm"]
        if interactive:
            cmd.append("-i")
        cmd.append("--network=host")
        if self.tmpdir:
            cmd.extend(["-v", f"{self.tmpdir}:{self.tmpdir}"])
        cmd.extend([self.docker_image, "neomutt"])
        return cmd

    def _detect_version(self):
        try:
            proc = subprocess.run(
                self._base_cmd() + ["-v"],
                capture_output=True,
                text=True,
                timeout=15,
            )
            first = (proc.stdout or proc.stderr or "").strip().splitlines()
            return first[0] if first else "neomutt"
        except Exception:
            return "neomutt"

    def _write_config(self, cfg):
        if self.tmpdir:
            shutil.rmtree(self.tmpdir, ignore_errors=True)
        self.tmpdir = tempfile.mkdtemp(prefix="neomutt-conformance-")
        self.rc_path = os.path.join(self.tmpdir, "neomuttrc")

        smtp_tls = cfg.get("smtp_tls", "plain")
        scheme = "smtps" if smtp_tls == "implicit_tls" else "smtp"
        auth_part = ""
        if cfg.get("auth_required"):
            auth_part = f"{cfg['username']}:{cfg['password']}@"
        ssl_lines = ""
        if cfg.get("tls_cert_pem"):
            ca_path = os.path.join(self.tmpdir, "ca.pem")
            with open(ca_path, "w", encoding="utf-8") as fh:
                fh.write(cfg["tls_cert_pem"])
            ssl_lines += f'set ssl_ca_certificates_file = "{ca_path}"\n'
            ssl_lines += f'set certificate_file = "{ca_path}"\n'
        if smtp_tls == "starttls":
            ssl_lines += "set ssl_starttls = yes\nset ssl_force_tls = yes\n"
        elif smtp_tls == "implicit_tls":
            ssl_lines += "set ssl_starttls = no\nset ssl_force_tls = yes\n"
        else:
            ssl_lines += "set ssl_starttls = no\nset ssl_force_tls = no\n"

        rc = f"""set realname = "Conformance User"
set from = "{cfg["email"]}"
set use_from = yes
set copy = no
{ssl_lines}set smtp_url = "{scheme}://{auth_part}{cfg["smtp_host"]}:{int(cfg["smtp_port"])}/"
"""
        with open(self.rc_path, "w", encoding="utf-8") as fh:
            fh.write(rc)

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
                "name": "neomutt",
                "version": self.version,
                "core": False,
                "flags": False,
                "folders": False,
                "folder_crud": False,
                "keywords": False,
                "attachments_download": False,
                "threading": False,
                "sync_recovery": False,
                "qresync": False,
                "idle": False,
                "search": False,
                "search_unread": False,
                "search_boolean": False,
                "search_attachment": False,
                "drafts": False,
                "draft_sync": False,
                "draft_crud": False,
                "send": True,
                "reply": False,
                "reply_all": False,
                "forward": False,
                "send_attachments": True,
                "tls": True,
                "starttls": True,
                "auth_strict": False,
                "eai_utf8": False,
                "unsubscribe": False,
                "unsubscribe_execute": False,
                "html_render": False,
                "auth_results": False,
                "mbox_export": False,
                "imip": False,
                "jmap": False,
                "pop3": False,
                "crypto_mime": False,
            }
        if op == "setup":
            self.cfg = req
            self._write_config(req)
            return {}
        if op == "sync":
            return {}
        if op == "send":
            args = ["-n", "-F", self.rc_path, "-s", req["subject"]]
            for cc in req.get("cc", []):
                args.extend(["-c", cc])
            for bcc in req.get("bcc", []):
                args.extend(["-b", bcc])
            att_paths = self._write_temp_attachments(req.get("attachments"))
            if att_paths:
                args.append("-a")
                args.extend(att_paths)
            args.append("--")
            args.extend(req["to"])
            proc = subprocess.run(
                self._base_cmd(interactive=True) + args,
                input=req["body"],
                capture_output=True,
                text=True,
                timeout=30,
            )
            if proc.returncode != 0:
                detail = (proc.stderr or proc.stdout or "").strip()
                raise RuntimeError(f"neomutt exited {proc.returncode}: {detail}")
            return {}
        if op == "teardown":
            if self.tmpdir:
                shutil.rmtree(self.tmpdir, ignore_errors=True)
                self.tmpdir = None
            return {}
        raise ValueError(f"unsupported op: {op}")


def main():
    driver = NeoMuttDriver()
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
