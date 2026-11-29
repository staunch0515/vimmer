// Fetches files through a headless Chrome, for shops that refuse curl but serve browsers
// (`vimmer product import` falls back to it on HTTP 403/429). Embedded in the vimmer binary and
// run with Node (18 or later; Node 22's built-in WebSocket when there is one, else the small
// client below).
//
//   node browser_fetch.mjs --chrome <path to Chrome>
//
// Reads one request per line on stdin: {"url": "...", "to": "/path/file"}, and answers one line
// (with "render": true and "wait_css": "<selector>", the page itself as Chrome shows it after its
// scripts ran: it is opened, the element waited for (15 s at most), and its HTML written),
// on stdout per request: {"ok": true, "status": 200, "bytes": 12345} or {"ok": false, "error": "..."}.
// For each request it opens the page's origin in a tab first (once per origin, as a visitor
// would), then fetches the address from inside that page, so the request carries the browser's
// own headers and cookies. A file from another origin that refuses such a fetch (CORS) is
// opened in the tab itself. Nothing else is sent; the profile is a new empty folder, deleted at
// the end.

import { spawn } from "node:child_process";
import { request } from "node:http";
import { randomBytes } from "node:crypto";
import { mkdtempSync, readFileSync, rmSync, writeFileSync, existsSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import readline from "node:readline";

const args = process.argv.slice(2);
const chrome = args[args.indexOf("--chrome") + 1];
if (!chrome || !existsSync(chrome)) {
  console.log(JSON.stringify({ ok: false, error: `Chrome not found: ${chrome}` }));
  process.exit(2);
}
const profile = mkdtempSync(join(tmpdir(), "vimmer-chrome-"));
const UA = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36";
const proc = spawn(chrome, [
  "--headless=new", "--remote-debugging-port=0", `--user-data-dir=${profile}`, `--user-agent=${UA}`,
  "--no-first-run", "--no-default-browser-check", "--disable-extensions", "--mute-audio", "about:blank",
], { stdio: ["ignore", "ignore", "pipe"] });
proc.stderr.on("data", () => {});

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const cleanup = () => {
  try { proc.kill(); } catch {}
  try { rmSync(profile, { recursive: true, force: true }); } catch {}
};
process.on("exit", cleanup);

async function devtoolsPort() {
  const file = join(profile, "DevToolsActivePort");
  for (let i = 0; i < 150; i++) {
    if (existsSync(file)) {
      const port = readFileSync(file, "utf8").split("\n")[0].trim();
      if (port) return port;
    }
    await sleep(100);
  }
  throw new Error("Chrome did not start");
}

// A minimal WebSocket client (text frames, for Chrome's DevTools on 127.0.0.1) for a Node without
// the built-in one. Same surface as used here: onopen, onerror, onmessage({data}), send(text).
class MiniSocket {
  constructor(url) {
    const u = new URL(url);
    const key = randomBytes(16).toString("base64");
    const req = request({ host: u.hostname, port: u.port, path: u.pathname + u.search, headers: { Connection: "Upgrade", Upgrade: "websocket", "Sec-WebSocket-Version": "13", "Sec-WebSocket-Key": key } });
    req.on("upgrade", (_res, socket) => {
      this.socket = socket;
      let buf = Buffer.alloc(0);
      let parts = [];
      socket.on("data", (chunk) => {
        buf = Buffer.concat([buf, chunk]);
        for (;;) {
          if (buf.length < 2) return;
          const fin = (buf[0] & 0x80) !== 0, op = buf[0] & 0x0f;
          let len = buf[1] & 0x7f, at = 2;
          if (len === 126) { if (buf.length < 4) return; len = buf.readUInt16BE(2); at = 4; }
          else if (len === 127) { if (buf.length < 10) return; len = Number(buf.readBigUInt64BE(2)); at = 10; }
          if (buf.length < at + len) return;
          const payload = buf.subarray(at, at + len);
          buf = buf.subarray(at + len);
          if (op === 8) { socket.end(); return; }
          if (op === 9) { this.frame(10, payload); continue; }
          if (op === 1 || op === 2 || op === 0) {
            parts.push(Buffer.from(payload));
            if (fin) { const data = Buffer.concat(parts).toString("utf8"); parts = []; this.onmessage && this.onmessage({ data }); }
          }
        }
      });
      socket.on("error", (e) => this.onerror && this.onerror(e));
      this.onopen && this.onopen();
    });
    req.on("error", (e) => this.onerror && this.onerror(e));
    req.end();
  }
  frame(op, payload) {
    const mask = randomBytes(4);
    const n = payload.length;
    const head = n < 126 ? Buffer.from([0x80 | op, 0x80 | n]) : n < 65536 ? Buffer.from([0x80 | op, 0x80 | 126, n >> 8, n & 255]) : Buffer.concat([Buffer.from([0x80 | op, 0x80 | 127]), (() => { const b = Buffer.alloc(8); b.writeBigUInt64BE(BigInt(n)); return b; })()]);
    const body = Buffer.alloc(n);
    for (let i = 0; i < n; i++) body[i] = payload[i] ^ mask[i & 3];
    this.socket.write(Buffer.concat([head, mask, body]));
  }
  send(text) {
    this.frame(1, Buffer.from(text, "utf8"));
  }
}
const Socket = typeof WebSocket === "function" ? WebSocket : MiniSocket;

let ws, nextId = 1;
const pending = new Map();
const waiters = [];
function send(method, params = {}) {
  const id = nextId++;
  ws.send(JSON.stringify({ id, method, params }));
  return new Promise((resolve, reject) => pending.set(id, { resolve, reject }));
}
function waitEvent(name, ms) {
  return new Promise((resolve) => {
    const w = { name, resolve };
    waiters.push(w);
    setTimeout(() => { const i = waiters.indexOf(w); if (i >= 0) { waiters.splice(i, 1); resolve(null); } }, ms);
  });
}

async function connect() {
  const port = await devtoolsPort();
  const target = await (await fetch(`http://127.0.0.1:${port}/json/new?about:blank`, { method: "PUT" })).json();
  ws = new Socket(target.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => { ws.onopen = resolve; ws.onerror = reject; });
  ws.onmessage = (m) => {
    const msg = JSON.parse(m.data);
    if (msg.id && pending.has(msg.id)) {
      const p = pending.get(msg.id);
      pending.delete(msg.id);
      msg.error ? p.reject(new Error(msg.error.message)) : p.resolve(msg.result);
    } else if (msg.method) {
      for (const w of waiters.filter((w) => w.name === msg.method)) {
        waiters.splice(waiters.indexOf(w), 1);
        w.resolve(msg.params);
      }
    }
  };
  await send("Page.enable");
}

async function open(url) {
  const loaded = waitEvent("Page.loadEventFired", 45000);
  await send("Page.navigate", { url });
  await loaded;
  await sleep(800);
}

// In the page: fetch, then the body as base64 in pieces (a large picture is several MB).
const FETCH = `async (url) => {
  const r = await fetch(url, { credentials: "include" });
  const buf = new Uint8Array(await r.arrayBuffer());
  let s = "";
  for (let i = 0; i < buf.length; i += 0x8000) s += String.fromCharCode.apply(null, buf.subarray(i, i + 0x8000));
  return { status: r.status, body: btoa(s) };
}`;

async function inPage(url) {
  const res = await send("Runtime.evaluate", { expression: `(${FETCH})(${JSON.stringify(url)})`, awaitPromise: true, returnByValue: true });
  if (res.exceptionDetails) throw new Error(res.exceptionDetails.exception?.description || "fetch failed in the page");
  return res.result.value;
}

// The page as shown: open it, wait for `waitCss`, write the document's HTML.
async function render(url, to, waitCss) {
  await open(url);
  const wanted = JSON.stringify(waitCss || "body");
  for (let i = 0; i < 75; i++) {
    const r = await send("Runtime.evaluate", { expression: `!!document.querySelector(${wanted})`, returnByValue: true });
    if (r.result && r.result.value) break;
    await sleep(200);
  }
  const r = await send("Runtime.evaluate", { expression: "document.documentElement.outerHTML", returnByValue: true });
  const html = "<!DOCTYPE html>\n" + (r.result && r.result.value ? r.result.value : "");
  writeFileSync(to, html);
  origin = new URL(url).origin;
  return { ok: true, status: 200, bytes: Buffer.byteLength(html) };
}

let origin = null;
async function get(url, to) {
  const o = new URL(url).origin;
  if (origin === null) {
    await open(o + "/");
    origin = o;
  }
  let got;
  try {
    got = await inPage(url);
  } catch (e) {
    // Another origin that does not allow it: open the file in the tab, then fetch it there.
    await open(url);
    got = await inPage(url);
    await open(origin + "/");
  }
  if (got.status >= 200 && got.status < 300) writeFileSync(to, Buffer.from(got.body, "base64"));
  return { ok: got.status >= 200 && got.status < 300, status: got.status, bytes: Math.floor((got.body.length * 3) / 4) };
}

try {
  await connect();
} catch (e) {
  console.log(JSON.stringify({ ok: false, error: String(e.message || e) }));
  cleanup();
  process.exit(2);
}
console.log(JSON.stringify({ ok: true, ready: true }));
const rl = readline.createInterface({ input: process.stdin });
for await (const line of rl) {
  if (!line.trim()) continue;
  let reply;
  try {
    const req = JSON.parse(line);
    reply = req.render ? await render(req.url, req.to, req.wait_css) : await get(req.url, req.to);
  } catch (e) {
    reply = { ok: false, error: String(e.message || e) };
  }
  console.log(JSON.stringify(reply));
}
cleanup();
process.exit(0);
