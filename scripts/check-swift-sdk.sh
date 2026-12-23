#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

python3 - <<'PY'
import pathlib, re, sys

root = pathlib.Path("sdks/swift")
errors = []
for path in sorted(list(root.glob("Sources/**/*.swift")) + list(root.glob("Tests/**/*.swift"))):
    text = path.read_text(encoding="utf-8")
    in_string = False
    escape = False
    i = 0
    line = 1
    n = len(text)
    while i < n:
        c = text[i]
        if c == "\n":
            line += 1
            in_string = False
            escape = False
            i += 1
            continue
        if in_string:
            if escape:
                escape = False
            elif c == "\\":
                escape = True
            elif c == '"':
                in_string = False
            i += 1
            continue
        if c == '"':
            if text[i:i+3] == '"""':
                end = text.find('"""', i + 3)
                if end == -1:
                    break
                line += text[i:end+3].count("\n")
                i = end + 3
                continue
            in_string = True
            i += 1
            continue
        if c == "#" and text[i:i+2] == '#"':
            end = text.find('"#', i + 2)
            if end == -1:
                break
            line += text[i:end+2].count("\n")
            i = end + 2
            continue
        if c == "/" and i + 1 < n and text[i + 1] in ("/", "*"):
            errors.append(f"{path}:{line}: comments are disallowed in Swift SDK sources")
            break
        i += 1

if errors:
    for err in errors:
        print(err, file=sys.stderr)
    sys.exit(1)
PY

swift test --package-path sdks/swift -Xswiftc -warnings-as-errors
swift build --package-path sdks/swift --product MxrIPCExample -Xswiftc -warnings-as-errors
