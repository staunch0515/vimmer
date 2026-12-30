#!/bin/bash
# Checks a built Mac installer: every signature in the app is valid, and the programs it carries
# really run under the hardened runtime (a missing entitlement shows only when they start).
# Usage: check-mac-app.sh <file.dmg>
set -euo pipefail
mount="$(mktemp -d)"
out="$(mktemp -d)"
trap 'hdiutil detach -quiet "$mount" || true; rm -rf "$out"' EXIT
hdiutil attach -quiet -nobrowse -readonly -mountpoint "$mount" "$1"
app="$mount/Vimmer Studio.app"
runtime="$app/Contents/Resources/runtime"

codesign --verify --deep --strict "$app"
echo "ok: the app's signature"
codesign -d --entitlements - "$app" 2>/dev/null | grep com.apple.security.device.audio-input >/dev/null
echo "ok: the app may ask for the microphone"

node="$runtime/node/bin/node"
"$node" -e 'let n = 0; for (let i = 0; i < 1e7; i++) n += i % 7; console.log("ok: node " + process.version)'
(cd "$runtime/renderer" && "$node" -e 'require("@rspack/core"); require("esbuild").transformSync("let a: number = 1", { loader: "ts" }); console.log("ok: the renderer packages with native code")')

tools="$(dirname "$(find "$runtime/renderer/node_modules/@remotion" -path '*compositor-darwin*' -name ffprobe | head -1)")"
for tool in ffmpeg ffprobe; do
  (cd / && DYLD_LIBRARY_PATH="$tools" "$tools/$tool" -version >"$out/tool" 2>&1) || { cat "$out/tool"; exit 1; }
  echo "ok: $tool"
done

browser="$(find "$runtime/renderer/node_modules/.remotion" -type f -name chrome-headless-shell | head -1)"
"$browser" --no-sandbox --disable-gpu --user-data-dir="$out/profile" --dump-dom \
  'data:text/html,<body><script>let n=0;for(let i=0;i<1e7;i++)n+=i%7;document.body.textContent="ran:"+(n>0)</script>' >"$out/dom" 2>"$out/log" || { cat "$out/log"; exit 1; }
grep -q "ran:true" "$out/dom" || { cat "$out/dom" "$out/log"; exit 1; }
echo "ok: the headless browser"
