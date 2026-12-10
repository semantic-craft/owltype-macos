#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
HOST_HELPER="$ROOT/scripts/ime-acceptance-host.swift"

if [[ ! -f "$HOST_HELPER" ]]; then
  printf 'missing host helper: %s\n' "$HOST_HELPER" >&2
  exit 2
fi

WORK_DIR="$(mktemp -d "${TMPDIR:-/tmp}/owltype-perf-sanity.XXXXXX")"
DOC_PATH="$WORK_DIR/owltype-perf-sanity.txt"
BINDING_JSON="$WORK_DIR/binding.json"
INSPECT_JSON="$WORK_DIR/inspect.json"
LOG_FILE="$WORK_DIR/latency.log"
LOG_PID=""

cleanup() {
  if [[ -n "$LOG_PID" ]] && kill -0 "$LOG_PID" 2>/dev/null; then
    kill "$LOG_PID" 2>/dev/null || true
    wait "$LOG_PID" 2>/dev/null || true
  fi
  rm -rf "$WORK_DIR"
}
trap cleanup EXIT

: > "$DOC_PATH"
xcrun swift "$HOST_HELPER" new "$DOC_PATH" > "$BINDING_JSON"
xcrun swift "$HOST_HELPER" focus "$BINDING_JSON" > /dev/null

/usr/bin/log stream --signpost --predicate 'subsystem == "im.owltype.inputmethod.Owltype" && category == "latency"' --style compact > "$LOG_FILE" 2>&1 &
LOG_PID=$!
sleep 0.3

printf '请在刚打开的 TextEdit 窗口切到 Owltype 输入：jintiantianqizhenhaowomenqugongyuan + 空格\n'
printf '输完后切回本终端按 Enter 结束采集并输出结论（绝不重启或改动 Owltype）：'
IFS= read -r _ || true

if [[ -n "$LOG_PID" ]] && kill -0 "$LOG_PID" 2>/dev/null; then
  kill "$LOG_PID" 2>/dev/null || true
  wait "$LOG_PID" 2>/dev/null || true
  LOG_PID=""
fi

xcrun swift "$HOST_HELPER" inspect "$BINDING_JSON" > "$INSPECT_JSON"

COMMITTED_TEXT="$(
  xcrun swift - "$BINDING_JSON" <<'SWIFT'
import AppKit
import ApplicationServices
import Foundation

struct Binding: Decodable {
  let pid: Int32
  let title: String
}

func attr(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
  var value: CFTypeRef?
  guard AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success else { return nil }
  return value
}

func readText(_ element: AXUIElement, depth: Int = 0) -> String? {
  guard depth < 12 else { return nil }
  if attr(element, kAXRoleAttribute) as? String == kAXTextAreaRole,
     let text = attr(element, kAXValueAttribute) as? String {
    return text
  }
  for child in (attr(element, kAXChildrenAttribute) as? [AXUIElement] ?? []).prefix(128) {
    if let text = readText(child, depth: depth + 1) { return text }
  }
  return nil
}

let binding = try JSONDecoder().decode(Binding.self, from: Data(contentsOf: URL(fileURLWithPath: CommandLine.arguments[1])))
let app = AXUIElementCreateApplication(binding.pid)
let windows = attr(app, kAXWindowsAttribute) as? [AXUIElement] ?? []
if let win = windows.first(where: { attr($0, kAXTitleAttribute) as? String == binding.title }),
   let text = readText(win) {
  FileHandle.standardOutput.write(Data(text.utf8))
}
SWIFT
)"

python3 - "$INSPECT_JSON" "$LOG_FILE" "$COMMITTED_TEXT" <<'PY'
from datetime import datetime
import json
import math
import re
import sys

inspect_path, log_path, committed_text = sys.argv[1:4]
inspect = json.loads(open(inspect_path, encoding="utf-8").read())
log_lines = open(log_path, encoding="utf-8", errors="replace").read().splitlines()

SP_RE = re.compile(
    r"^(\d{4}-\d{2}-\d{2}\s+\d{2}:\d{2}:\d{2}\.\d+)\s+\S+\s+\S+\s+\[[^\]]+\]\s+"
    r"\[spid\s+(0x[0-9a-fA-F]+),\s*[^,]+,\s*(begin|end|event)\]\s+([^\s:]+)"
)

starts = {}
intervals = {}
event_counts = {}
signpost_total = 0

for line in log_lines:
    match = SP_RE.match(line)
    if not match:
        continue
    ts_str, spid, kind, name = match.groups()
    signpost_total += 1
    ts = datetime.strptime(ts_str, "%Y-%m-%d %H:%M:%S.%f").timestamp() * 1000.0
    if kind == "event":
        event_counts[name] = event_counts.get(name, 0) + 1
    elif kind == "begin":
        starts[(spid, name)] = ts
    elif kind == "end":
        t0 = starts.pop((spid, name), None)
        if t0 is not None and ts >= t0:
            intervals.setdefault(name, []).append(ts - t0)

def pct(vals, p):
    if not vals:
        return None
    s = sorted(vals)
    idx = p * (len(s) - 1)
    lo, hi = math.floor(idx), math.ceil(idx)
    return s[lo] if lo == hi else s[lo] + (s[hi] - s[lo]) * (idx - lo)

source = inspect.get("source", "")
clean_text = committed_text.strip()
has_cjk = any("\u4e00" <= ch <= "\u9fff" for ch in clean_text)
expected_hit = ("今天天气真好" in clean_text and "公园" in clean_text) or (has_cjk and len(clean_text) >= 6)

handle_ms = intervals.get("handle", [])
process_ms = intervals.get("session.process", [])
handle_p95 = pct(handle_ms, 0.95)
process_p95 = pct(process_ms, 0.95)
key_events = event_counts.get("key.received", len(handle_ms))

reasons = []
if not expected_hit:
    reasons.append(f"committed={clean_text!r}")
if signpost_total == 0:
    reasons.append("0 latency signposts")
if handle_p95 is not None and handle_p95 > 8.33:
    reasons.append(f"handle_p95={handle_p95:.2f}ms>8.33ms")

ok = len(reasons) == 0
use_color = sys.stdout.isatty()
green = "\033[1;37;42m" if use_color else ""
red = "\033[1;37;41m" if use_color else ""
reset = "\033[0m" if use_color else ""

h_str = f"{handle_p95:.2f}ms" if handle_p95 is not None else "n/a"
p_str = f"{process_p95:.2f}ms" if process_p95 is not None else "n/a"
preview = clean_text[:20] if clean_text else "<empty>"

if ok:
    print(
        f"{green} PASS · 实机手感达标 {reset} "
        f"text=\"{preview}\" | keys={key_events} | handle_p95={h_str} | process_p95={p_str} | signposts={signpost_total} | source={source}"
    )
    raise SystemExit(0)

print(
    f"{red} FAIL · 实机异常或超帧 {reset} "
    f"reasons=({'; '.join(reasons)}) | text=\"{preview}\" | keys={key_events} | handle_p95={h_str} | signposts={signpost_total} | source={source}"
)
raise SystemExit(1)
PY
