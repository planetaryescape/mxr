#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

python3 - <<'PY'
import pathlib, sys

roots = [
    pathlib.Path("sdks/swift"),
    pathlib.Path("sdks/conformance/drivers/swift-driver"),
]
errors = []
for root in roots:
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
swift build --package-path sdks/conformance/drivers/swift-driver -Xswiftc -warnings-as-errors

if [[ "${MXR_SWIFT_SKIP_CONFORMANCE:-0}" != "1" ]] && command -v node >/dev/null 2>&1; then
  mxr_bin=""
  for candidate in "${MXR_BIN:-}" "${repo_root}/target-cli/debug/mxr" "${repo_root}/target/debug/mxr" "$(command -v mxr 2>/dev/null || true)"; do
    if [[ -n "$candidate" && -x "$candidate" ]]; then
      mxr_bin="$candidate"
      break
    fi
  done
  if [[ -n "$mxr_bin" ]]; then
    swift_bin_dir="$(swift build --package-path sdks/conformance/drivers/swift-driver --show-bin-path)"
    printf -v swift_http_driver '%q' "${swift_bin_dir}/MxrSwiftHTTPDriver"
    printf -v swift_ipc_driver '%q' "${swift_bin_dir}/MxrSwiftIPCDriver"
    MXR_BIN="$mxr_bin" node sdks/conformance/runner.mjs run --driver "$swift_http_driver"
    MXR_BIN="$mxr_bin" node sdks/conformance/runner.mjs run --driver "$swift_ipc_driver"
  fi
fi
