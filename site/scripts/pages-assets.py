import argparse
import base64
import json
import mimetypes
import os
from pathlib import Path
from urllib.request import Request, urlopen

from blake3 import blake3


def api(path, token, data=None):
    request = Request(
        "https://api.cloudflare.com/client/v4/" + path,
        data=json.dumps(data).encode() if data is not None else None,
        headers={"Authorization": f"Bearer {token}", "Content-Type": "application/json"},
    )
    with urlopen(request, timeout=120) as response:
        payload = json.load(response)
    if not payload["success"]:
        raise RuntimeError(f"Cloudflare rejected {path}")
    if path in {"pages/assets/upload", "pages/assets/upsert-hashes"}:
        return None
    return payload["result"]


def assets(root):
    if not (root / "index.html").is_file():
        raise ValueError("Build site/dist before uploading")
    manifest, files = {}, {}
    for path in sorted(root.rglob("*")):
        if path.is_symlink():
            raise ValueError(f"Unexpected symlink {path}")
        if not path.is_file() or path == root / "_headers":
            continue
        value = base64.b64encode(path.read_bytes()).decode("ascii")
        key = blake3((value + path.suffix[1:]).encode()).hexdigest(length=16)
        manifest["/" + path.relative_to(root).as_posix()] = key
        mime = mimetypes.guess_type(str(path))[0] or "application/octet-stream"
        files[key] = {"key": key, "value": value, "base64": True, "metadata": {"contentType": mime}}
    return manifest, files


def upload(files):
    account = os.environ["CLOUDFLARE_ACCOUNT_ID"]
    project = f"accounts/{account}/pages/projects/mxr-mail"
    token = os.environ["CLOUDFLARE_API_TOKEN"]
    info = api(project, token)
    if info["production_branch"] != "main" or "mxr.sh" not in info["domains"]:
        raise ValueError("Expected the mxr.sh project with production branch main")
    jwt = api(project + "/upload-token", token)["jwt"]
    hashes = {"hashes": list(files)}
    batch, size = [], 0
    for key in api("pages/assets/check-missing", jwt, hashes):
        entry = files[key]
        length = len(entry["value"])
        if batch and size + length > 15_000_000:
            api("pages/assets/upload", jwt, batch)
            batch, size = [], 0
        batch.append(entry)
        size += length
    if batch:
        api("pages/assets/upload", jwt, batch)
    api("pages/assets/upsert-hashes", jwt, hashes)
    if api("pages/assets/check-missing", jwt, hashes):
        raise RuntimeError("Cloudflare still reports missing files")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--upload", action="store_true")
    args = parser.parse_args()
    manifest, files = assets(Path(__file__).resolve().parents[1] / "dist")
    if args.upload:
        upload(files)
    print(json.dumps(manifest, separators=(",", ":")))
