// The live map of the timeline's clip sources and their derived files (mediaInfo.ts), for the
// preview: proxy URL, preview audio, length, display size. Desktop app only.
//
// For a file of the open project it asks `media_manifest` (one call for every file; it also
// queues what is missing), for any other file `media_derived`. It listens to `media-progress`, and
// asks a file again when its event says it is ready (an event carries no paths). An older shell
// without these commands gives `unsupported` for every file: the preview then does exactly what it
// did before (hidden-<video> lengths, `clip_audio`, the original file frame by frame).
// The React side (the one store of the editor, `useClipMedia`) is clipMedia.ts.

import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import type { StudioApi } from "./studio/api";
import {
  applyProgress,
  dirOf,
  fromAsset,
  fromDerived,
  isMissingCommand,
  readMeta,
  unknownSource,
  type SourceMedia,
} from "./mediaInfo";
import type { MediaAsset } from "./studio/types";

/** While a file is pending and no event came, ask again this often (events are the main path). */
const POLL_MS = 8000;

export class MediaStore {
  private map = new Map<string, SourceMedia>();
  private version = 0;
  private listeners = new Set<() => void>();
  /** False once a command turned out missing: every file is `unsupported` from then on. */
  private supported = true;
  private manifestAsked = new Map<string, Set<string>>();
  private manifestBusy = false;
  private derivedBusy = new Set<string>();
  private legacyAsked = new Set<string>();
  private metaAsked = new Set<string>();
  private wanted = new Set<string>();
  /** What each user of the store wants (the preview, the timeline): `wanted` is their union. */
  private wantedBy = new Map<string, Set<string>>();
  private listening = false;
  private poll: ReturnType<typeof setTimeout> | null = null;

  constructor(private api: Pick<StudioApi, "mediaManifest" | "mediaDerived" | "onMediaProgress">) {}

  subscribe = (l: () => void): (() => void) => {
    this.listeners.add(l);
    return () => void this.listeners.delete(l);
  };

  getVersion = (): number => this.version;

  get(file: string): SourceMedia | undefined {
    return this.map.get(file);
  }

  private set(file: string, m: SourceMedia): void {
    this.map.set(file, m);
    this.changed();
  }

  private changed(): void {
    this.version += 1;
    this.listeners.forEach((l) => l());
  }

  /**
   * The files the timeline uses now. `projectDir` and `inProject` tell which are the open
   * project's (asked through its manifest). Asks only what was not asked yet. `owner`: who wants
   * them (each owner's list replaces its previous one; the store wants all owners' files).
   */
  want(files: { file: string; path: string; inProject: boolean }[], projectDir: string | null, owner = "preview"): void {
    this.wantedBy.set(owner, new Set(files.map((f) => f.file)));
    this.wanted = new Set([...this.wantedBy.values()].flatMap((s) => [...s]));
    this.listen();
    const fresh = files.filter((f) => !this.map.has(f.file));
    if (fresh.length === 0) return this.schedulePoll();
    if (!this.supported) {
      fresh.forEach((f) => this.unsupported(f.file));
      return;
    }
    for (const f of fresh) this.map.set(f.file, unknownSource(f.file));
    this.changed();
    const viaManifest = projectDir ? fresh.filter((f) => f.inProject) : [];
    const direct = fresh.filter((f) => !viaManifest.includes(f));
    if (projectDir && viaManifest.length) this.askManifest(projectDir, viaManifest.map((f) => f.path));
    for (const f of direct) this.askDerived(f.file);
    this.schedulePoll();
  }

  private listen(): void {
    if (this.listening) return;
    this.listening = true;
    this.api
      .onMediaProgress((p) => {
        const { map, refresh } = applyProgress(this.map, p);
        this.map = map;
        this.changed();
        refresh.forEach((file) => this.askDerived(file));
      })
      .catch((e: unknown) => console.warn("media-progress", e));
  }

  private askManifest(dir: string, paths: string[]): void {
    const asked = this.manifestAsked.get(dir) ?? new Set<string>();
    this.manifestAsked.set(dir, asked);
    paths.forEach((p) => asked.add(p));
    if (this.manifestBusy) return;
    this.manifestBusy = true;
    this.api
      .mediaManifest(dir)
      .then(
        (assets: MediaAsset[]) => {
          const byPath = new Map(assets.map((a) => [a.path, a]));
          for (const path of asked) {
            const file = `${dir}/${path}`;
            const a = byPath.get(path);
            // A file the manifest does not list (yet): ask for it alone.
            if (!a) this.askDerived(file);
            else this.map.set(file, fromAsset(a, file, this.map.get(file)));
          }
          this.changed();
          asked.forEach((path) => this.askMeta(`${dir}/${path}`));
        },
        (e: unknown) => {
          if (isMissingCommand(e)) this.supported = false;
          else console.warn("media_manifest", e);
          for (const path of asked) this.unsupported(`${dir}/${path}`);
        },
      )
      .finally(() => {
        this.manifestBusy = false;
        asked.clear();
      });
  }

  private askDerived(file: string): void {
    if (this.derivedBusy.has(file)) return;
    if (!this.supported) return this.unsupported(file);
    this.derivedBusy.add(file);
    this.api
      .mediaDerived(file)
      .then(
        (d) => {
          this.set(file, fromDerived(file, d, this.map.get(file)));
          this.askMeta(file);
        },
        (e: unknown) => {
          if (isMissingCommand(e)) this.supported = false;
          else console.warn("media_derived", file, e);
          this.unsupported(file);
        },
      )
      .finally(() => this.derivedBusy.delete(file));
  }

  /** Length and size of a file that has a proxy but no manifest entry, from its cache's meta.json. */
  private askMeta(file: string): void {
    const m = this.map.get(file);
    if (!m?.proxy || m.durationMs != null || this.metaAsked.has(file)) return;
    this.metaAsked.add(file);
    let url: string;
    try {
      url = convertFileSrc(`${dirOf(m.proxy)}/meta.json`);
    } catch {
      return;
    }
    fetch(url)
      .then((r) => (r.ok ? r.json() : null))
      .then((json) => {
        const meta = readMeta(json);
        const now = this.map.get(file);
        if (!now || meta.durationMs == null) return;
        this.set(file, { ...now, durationMs: now.durationMs ?? meta.durationMs, width: now.width ?? meta.width, height: now.height ?? meta.height });
      })
      .catch(() => undefined);
  }

  /** No derived files for this file: fall back to what the preview did before them. */
  private unsupported(file: string): void {
    const prev = this.map.get(file) ?? unknownSource(file);
    this.set(file, { ...prev, state: "unsupported", proxy: null, audio: null });
  }

  /**
   * The sound of an audible clip without derived files (an older shell, or processing failed), as
   * before them: the `clip_audio` extraction, asked once. Lands in `legacyAudio`.
   */
  legacyAudioFor(file: string): void {
    const m = this.map.get(file);
    if (!m || this.legacyAsked.has(file)) return;
    if (m.state !== "unsupported" && m.state !== "failed") return;
    this.legacyAsked.add(file);
    invoke<string | null>("clip_audio", { file }).then(
      (path) => {
        const now = this.map.get(file);
        if (now) this.set(file, { ...now, legacyAudio: path ?? null });
      },
      (e: unknown) => {
        console.warn("clip_audio", e);
        const now = this.map.get(file);
        if (now) this.set(file, { ...now, legacyAudio: null });
      },
    );
  }

  /** A safety net for a missed event: while a wanted file is pending, ask it again now and then. */
  private schedulePoll(): void {
    if (this.poll !== null) return;
    const pending = () => [...this.wanted].filter((f) => this.map.get(f)?.state === "pending");
    if (pending().length === 0) return;
    this.poll = setTimeout(() => {
      this.poll = null;
      pending().forEach((f) => this.askDerived(f));
      this.schedulePoll();
    }, POLL_MS);
  }

  /**
   * The file's content changed under the same name (a "Replace file…"): what was known of it is
   * dropped and, when the timeline uses it, its derived files are asked for again (they are made
   * for the new content's key).
   */
  forget(file: string): void {
    if (!this.map.has(file)) return;
    this.map.delete(file);
    this.metaAsked.delete(file);
    this.legacyAsked.delete(file);
    for (const asked of this.manifestAsked.values()) asked.forEach((p) => file.endsWith(`/${p}`) && asked.delete(p));
    this.changed();
    if (this.wanted.has(file)) {
      this.map.set(file, unknownSource(file));
      this.askDerived(file);
      this.schedulePoll();
    }
  }

  /** The preview failed to play a proxy (decode error): use the original file for it from now on. */
  proxyBroken(file: string, error: string): void {
    const m = this.map.get(file);
    if (!m || m.state !== "ready") return;
    this.set(file, { ...m, state: "failed", proxy: null, error });
  }
}
