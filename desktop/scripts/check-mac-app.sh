#!/bin/bash
# Checks a built Mac installer: every signature in the app is valid, and the programs it carries
# really run under the hardened runtime (a missing entitlement shows only when they start).
# Usage: check-mac-app.sh <file.dmg>
set -euo pipefail
mount="$(mktemp -d)"
out="$(mktemp -d)"
trap 'hdiutil detach -quiet -force "$mount" || true; rm -rf "$out"' EXIT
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

# A short render, started the way the app starts one: Remotion's bundler, headless browser,
# compositor and ffmpeg. From a copy, as the installer is read-only. `alarm` ends a render that hangs.
cp -R "$runtime/renderer" "$out/renderer"
(cd "$out/renderer" && perl -e 'alarm shift; exec @ARGV or die' 240 \
  "$node" node_modules/@remotion/cli/remotion-cli.js render src/index.ts Timeline "$out/check.mp4" --frames=0-9 --muted) >"$out/log" 2>&1 \
  || { echo "the render failed or hung:"; tail -60 "$out/log"; exit 1; }
[ -s "$out/check.mp4" ]
echo "ok: a render (bundler, headless browser, compositor, ffmpeg)"
