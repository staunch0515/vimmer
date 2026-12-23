// Builds desktop/src-tauri/runtime/: the files an installed Vimmer carries (see
// desktop/src-tauri/src/runtime.rs). Run before `tauri build` (tauri.conf.json's
// beforeBuildCommand); works on macOS and Windows.
//
//   templates/ recipes/ scene-templates/ photo-library/
//                                          copies of the repository's folders
//   renderer/                              the Remotion project: src/, public/ (without the render
//                                          cache, generated/), package files, production packages
//                                          and Remotion's headless browser; VERSION
//   node/                                  Node from nodejs.org, this version (bin/node, node.exe)
//
// Usage: node desktop/scripts/stage-runtime.mjs [--skip-install]
//   --skip-install  keep the renderer's node_modules from the last staging (faster rebuilds)

import { execFileSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, readFileSync, rmSync, statSync, writeFileSync, readdirSync } from "node:fs";
import { basename, dirname, join, resolve } from "node:path";
import { createHash } from "node:crypto";
import { tmpdir } from "node:os";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const repo = resolve(here, "../..");
const out = resolve(here, "../src-tauri/runtime");
const skipInstall = process.argv.includes("--skip-install");
const windows = process.platform === "win32";

// Files a copy leaves out: macOS's "._name" copies, Finder's notes, the render cache, tests.
const skip = (src) => {
  const name = basename(src);
  return !(name.startsWith("._") || name === ".DS_Store" || name === "generated" || name === "test" || name === "out");
};

const step = (what) => console.log(`stage-runtime: ${what}`);

function copy(from, to) {
  rmSync(to, { recursive: true, force: true });
  cpSync(from, to, { recursive: true, filter: skip, dereference: false });
}

function npm(args, cwd) {
  execFileSync(windows ? "npm.cmd" : "npm", args, { cwd, stdio: "inherit", shell: windows });
}

function npx(args, cwd) {
  execFileSync(windows ? "npx.cmd" : "npx", args, { cwd, stdio: "inherit", shell: windows });
}

mkdirSync(out, { recursive: true });

// 1. Folders read where they are.
for (const name of ["templates", "recipes", "scene-templates", "photo-library"]) {
  step(name);
  copy(join(repo, name), join(out, name));
}

// 2. The renderer.
const src = join(repo, "remotion-renderer");
const renderer = join(out, "renderer");
const modules = join(renderer, "node_modules");
const keepModules = skipInstall && existsSync(modules);
step("renderer");
if (keepModules) {
  for (const entry of readdirSync(renderer)) if (entry !== "node_modules") rmSync(join(renderer, entry), { recursive: true, force: true });
} else {
  rmSync(renderer, { recursive: true, force: true });
}
mkdirSync(renderer, { recursive: true });
for (const name of ["src", "public", "package.json", "package-lock.json", "tsconfig.json"]) {
  const from = join(src, name);
  if (existsSync(from)) cpSync(from, join(renderer, name), { recursive: true, filter: skip });
}
// Root.tsx takes its default props from the repo's fixtures folder (shared with the Rust tests),
// outside the renderer: the staged copy carries the file beside it and imports it from there.
{
  const root = join(renderer, "src", "Root.tsx");
  const from = '"../../fixtures/sample-timeline.json"';
  const text = readFileSync(root, "utf8");
  if (!text.includes(from)) throw new Error(`Root.tsx no longer imports ${from}: update stage-runtime.mjs`);
  writeFileSync(root, text.replace(from, '"./sample-timeline.json"'));
  cpSync(join(repo, "fixtures", "sample-timeline.json"), join(renderer, "src", "sample-timeline.json"));
}
for (const name of readdirSync(src)) {
  if (/^remotion\.config\.(ts|js|mjs)$/.test(name)) cpSync(join(src, name), join(renderer, name));
}
if (!keepModules) {
  step("renderer packages (production only)");
  npm(["ci", "--omit=dev", "--no-audit", "--no-fund"], renderer);
  step("Remotion's headless browser");
  npx(["remotion", "browser", "ensure"], renderer);
}
const pkg = JSON.parse(readFileSync(join(src, "package.json"), "utf8"));
const app = JSON.parse(readFileSync(resolve(here, "../src-tauri/tauri.conf.json"), "utf8"));
// The installed app copies the renderer again when this changes (a new build).
writeFileSync(join(renderer, "VERSION"), `${app.version}+${pkg.version}+${Date.now()}\n`);

// 3. Node: the official build from nodejs.org (one file that runs anywhere; a package manager's
// node often needs libraries beside it), the same version as this one, checked against
// nodejs.org's published SHA-256 list and kept in a cache for the next build.
const version = process.version;
const arch = process.arch === "arm64" ? "arm64" : "x64";
const dist = windows ? `node-${version}-win-${arch}` : `node-${version}-${process.platform === "darwin" ? "darwin" : "linux"}-${arch}`;
const archive = windows ? `${dist}.zip` : `${dist}.tar.gz`;
const cache = join(tmpdir(), "vimmer-node-cache");
mkdirSync(cache, { recursive: true });
const archivePath = join(cache, archive);
if (!existsSync(archivePath)) {
  step(`downloading ${archive}`);
  execFileSync("curl", ["-fsSL", "-o", archivePath, `https://nodejs.org/dist/${version}/${archive}`], { stdio: "inherit" });
}
const sums = execFileSync("curl", ["-fsSL", `https://nodejs.org/dist/${version}/SHASUMS256.txt`]).toString();
const want = sums.split("\n").find((l) => l.trim().endsWith(` ${archive}`))?.split(/\s+/)[0];
const got = createHash("sha256").update(readFileSync(archivePath)).digest("hex");
if (!want || want !== got) {
  rmSync(archivePath, { force: true });
  throw new Error(`${archive}: its SHA-256 does not match nodejs.org's list; deleted, run again`);
}
step(`node ${version} (${archive}, checked)`);
const node = join(out, "node");
rmSync(node, { recursive: true, force: true });
const unpack = join(cache, `${dist}-unpacked`);
rmSync(unpack, { recursive: true, force: true });
mkdirSync(unpack, { recursive: true });
// Windows' own tar (bsdtar) opens the .zip; Git's GNU tar, often first on a build machine's PATH, cannot.
const tar = windows ? join(process.env.SystemRoot ?? "C:\\Windows", "System32", "tar.exe") : "tar";
execFileSync(tar, ["-xf", archivePath, "-C", unpack], { stdio: "inherit" });
mkdirSync(windows ? node : join(node, "bin"), { recursive: true });
if (windows) cpSync(join(unpack, dist, "node.exe"), join(node, "node.exe"));
else cpSync(join(unpack, dist, "bin", "node"), join(node, "bin", "node"));
rmSync(unpack, { recursive: true, force: true });

const size = (p) => {
  let n = 0;
  const walk = (q) => {
    const s = statSync(q, { throwIfNoEntry: false });
    if (!s) return;
    if (s.isDirectory()) for (const e of readdirSync(q)) walk(join(q, e));
    else n += s.size;
  };
  walk(p);
  return n;
};
step(`done: ${out} (${Math.round(size(out) / 1e6)} MB)`);
