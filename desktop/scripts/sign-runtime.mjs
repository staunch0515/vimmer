// Signs every program and library the Mac app carries in its resources (runtime/ and the text
// recognition helper). Tauri signs only the app's own program, and Apple notarizes an app only when
// everything inside it is signed with the same certificate and the hardened runtime.
//
// Run by Tauri between compiling and bundling (tauri.bundle.json's beforeBundleCommand), so the
// helper compiled by build.rs is there too. Does nothing on other systems or when
// APPLE_SIGNING_IDENTITY is not set (Tauri does not sign the app then either).
//
// APPLE_SIGNING_IDENTITY is the name of a "Developer ID Application" certificate, or "-" for a
// test build: an ad-hoc signature with the same hardened runtime, which other Macs still refuse.

import { execFileSync } from "node:child_process";
import { closeSync, existsSync, mkdtempSync, openSync, readFileSync, readSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const tauri = resolve(dirname(fileURLToPath(import.meta.url)), "../src-tauri");

/** "program", "library" (anything else that is Mach-O code), or null when `path` is not Mach-O. */
function machO(path) {
  const fd = openSync(path, "r");
  try {
    const at = (offset, length) => {
      const b = Buffer.alloc(length);
      return readSync(fd, b, 0, length, offset) === length ? b : null;
    };
    const kind = (offset) => {
      const h = at(offset, 16);
      if (!h || h.readUInt32LE(0) !== 0xfeedfacf) return null; // 64-bit, as all code for macOS 11+
      return h.readUInt32LE(12) === 2 ? "program" : "library"; // MH_EXECUTE
    };
    const head = at(0, 20);
    if (!head) return null;
    // A universal file lists its architectures first. Java classes start with the same number, then
    // their version (45 or more).
    if (head.readUInt32BE(0) === 0xcafebabe && head.readUInt32BE(4) < 20) return kind(head.readUInt32BE(16));
    return kind(0);
  } finally {
    closeSync(fd);
  }
}

function* files(dir) {
  for (const e of readdirSync(dir, { withFileTypes: true })) {
    const path = join(dir, e.name);
    if (e.isDirectory()) yield* files(path);
    else if (e.isFile()) yield path;
  }
}

const identity = process.env.APPLE_SIGNING_IDENTITY;
if (process.platform !== "darwin" || !identity) {
  console.log("sign-runtime: nothing to sign (no APPLE_SIGNING_IDENTITY, or not a Mac)");
  process.exit(0);
}

const adhoc = identity === "-";
const temp = mkdtempSync(join(tmpdir(), "vimmer-sign-"));
try {
  let entitlements = join(tauri, "Entitlements.runtime.plist");
  if (adhoc) {
    // Ad-hoc signatures carry no team, so a program may not load even our own libraries without this.
    const text = readFileSync(entitlements, "utf8");
    entitlements = join(temp, "adhoc.plist");
    writeFileSync(entitlements, text.replace("</dict>", "\t<key>com.apple.security.cs.disable-library-validation</key>\n\t<true/>\n</dict>"));
  }
  const found = { program: [], library: [] };
  for (const dir of [join(tauri, "runtime"), join(tauri, "resources")]) {
    if (!existsSync(dir)) continue;
    for (const path of files(dir)) {
      const kind = machO(path);
      if (kind) found[kind].push(path);
    }
  }
  const base = ["--force", "--sign", identity, "--options", "runtime", ...(adhoc ? [] : ["--timestamp"])];
  const sign = (args, paths) => {
    for (let i = 0; i < paths.length; i += 20) execFileSync("codesign", [...base, ...args, ...paths.slice(i, i + 20)], { stdio: "inherit" });
  };
  sign([], found.library);
  sign(["--entitlements", entitlements], found.program);
  console.log(`sign-runtime: signed ${found.program.length} programs and ${found.library.length} libraries${adhoc ? " (ad-hoc: a test build)" : ""}`);
} finally {
  rmSync(temp, { recursive: true, force: true });
}
