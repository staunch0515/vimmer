import { defineConfig, type Plugin } from "vite";
import { createReadStream, existsSync, statSync } from "node:fs";
import { resolve } from "node:path";
import { assistantPlugin } from "./assistant-server.ts";

// The editor lives beside the Remotion project so it can import the same
// `Timeline` composition that the renderer uses. Public assets come from the
// Remotion public dir so `staticFile()` paths resolve identically in preview and render.
// The assistant plugin adds a local-only endpoint that runs `vimmer edit` (dev server only).
// The mocked shell (app-dev.html) "copies" a scene template's own files into a project at
// `assets/scene-library/<id>/…`, as the desktop app does; the dev server serves that path from the
// library itself so the preview finds them (dev server only; nothing is copied).
const LIBRARY = resolve(import.meta.dirname, "../../scene-templates");
const TYPES: Record<string, string> = { jpg: "image/jpeg", jpeg: "image/jpeg", png: "image/png", svg: "image/svg+xml", webp: "image/webp" };
const sceneLibraryFiles = (): Plugin => ({
  name: "vimmer-scene-library-files",
  configureServer(server) {
    server.middlewares.use("/assets/scene-library", (req, res, next) => {
      const m = /^\/([a-z0-9-]+)\/([^?]+)/.exec(req.url ?? "");
      const file = m && !m[2].includes("..") ? resolve(LIBRARY, m[1], "assets/scene-library", m[1], decodeURIComponent(m[2])) : null;
      if (!file || !file.startsWith(LIBRARY) || !existsSync(file) || !statSync(file).isFile()) return next();
      res.setHeader("content-type", TYPES[file.split(".").pop()!.toLowerCase()] ?? "application/octet-stream");
      createReadStream(file).pipe(res);
    });
  },
});

export default defineConfig({
  root: import.meta.dirname,
  publicDir: "../public",
  esbuild: { jsx: "automatic" },
  plugins: [sceneLibraryFiles(), assistantPlugin(resolve(import.meta.dirname, "../.."), resolve(import.meta.dirname, "../public"))],
  server: {
    port: 5180,
    host: "localhost",
    // `..` is remotion-renderer; the templates folder holds the gallery's pictures and previews; scene-templates/ the scene library's
    // (the mocked shell serves them from there, as the desktop app does through its asset protocol).
    fs: { allow: ["..", "../../templates", "../../scene-templates"] },
    // macOS writes `._name` copies beside files on non-Mac drives: not the app's files, no reload.
    watch: { ignored: ["**/._*", "**/.DS_Store"] },
  },
});
