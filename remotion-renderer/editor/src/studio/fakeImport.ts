// "Import a video…" in the mocked desktop shell (app-dev.tsx, fake.ts): canned analyses of two
// made-up videos, enough to click through the dialog without the shell.
//
// - `garden-words.mp4` (52 s, landscape): a title, a card whose four rows light up in turn, three
//   word cards of one layout (one group), a long slide (shortened), a scene whose speech is
//   unknown, an ending with text left out.
// - `long-course.mp4` (35 min): 165 word cards of one layout between a title and an ending, made in
//   four parts.
//
// The analysis plays its stages over a few seconds (Cancel stops it); a video analysed once opens
// at once the next time. "Ask Claude" never calls anything: it answers with a canned mapping. The
// library is the real one (fakeScenes.ts). The shell (video_import.rs) is the authority.
import type { StudioApi } from "./api";
import { fakeSceneTemplates } from "./fakeScenes";
import type {
  ImportAnalysed,
  ImportLibraryScene,
  ImportMapping,
  ImportModelPreview,
  ImportProgress,
  ImportReview,
  ImportScene,
  ImportSceneEdit,
  ImportStep,
  ImportText,
  Orientation,
  ProjectSummary,
} from "./types";

export const FAKE_SHORT_VIDEO = "/Users/you/Movies/garden-words.mp4";
export const FAKE_LONG_VIDEO = "/Users/you/Movies/long-course.mp4";

type Handlers = Parameters<StudioApi["onVideoImport"]>[0];

export type FakeImportOptions = {
  /** Milliseconds per stage of the pretend analysis. */
  stageMs?: number;
  /** No API key: the confirmation says so and Send is off. */
  noApiKey?: boolean;
  /** Makes the project (as `createProject` does in the fake). */
  makeProject: (name: string, orientation: Orientation, durationMs: number, timeline: unknown) => ProjectSummary;
};

/** A picture standing for the video's frame: a card with its main line (an SVG data URL). */
const frameOf = (lines: string[], portrait: boolean, hue: number): string => {
  const [w, h] = portrait ? [270, 480] : [480, 270];
  const esc = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
  const text = lines
    .slice(0, 4)
    .map(
      (l, i) =>
        `<text x="50%" y="${38 + i * 16}%" font-family="Helvetica" font-size="${i === 0 ? 22 : 15}" fill="${i === 0 ? "#1d2b22" : "#4b5a50"}" text-anchor="middle">${esc(l.slice(0, 34))}</text>`,
    )
    .join("");
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}"><rect width="100%" height="100%" fill="hsl(${hue} 35% 92%)"/><rect x="6%" y="8%" width="88%" height="84%" rx="14" fill="none" stroke="hsl(${hue} 30% 70%)"/>${text}</svg>`;
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
};

const library = (format: Orientation): ImportLibraryScene[] =>
  fakeSceneTemplates
    .filter((t) => t.formats[format])
    .map((t) => ({
      id: t.id,
      name: t.name,
      summary: t.summary,
      category: t.category,
      thumb: t.formats[format]?.thumb ?? null,
      slots: t.slots
        .filter((s) => s.kind === "text" && !s.spoken)
        .map((s) => ({
          id: s.id,
          label: s.label,
          max: s.max ?? null,
          required: s.required !== false,
        })),
      spoken: t.slots.some((s) => s.spoken),
    }))
    .sort((a, b) => a.category.localeCompare(b.category) || a.name.localeCompare(b.name));

/** The rules' placement, roughly: the texts into the scene's text fields in order. */
const place = (lib: ImportLibraryScene[], scene: number, template: string, texts: string[], extra: Partial<ImportMapping> = {}): ImportMapping => {
  const l = lib.find((x) => x.id === template);
  const values: Record<string, unknown> = {};
  const left: string[] = [];
  const shortened: string[] = [];
  const slots = l?.slots ?? [];
  texts.forEach((t, i) => {
    const slot = slots[i];
    if (!slot) return left.push(t);
    let v = t;
    if (slot.max !== null && [...t].length > slot.max) {
      v =
        [...t]
          .slice(0, slot.max - 1)
          .join("")
          .replace(/\s+\S*$/, "") + "…";
      shortened.push(`${slot.label}: ${[...t].length} → ${[...v].length} characters`);
    }
    values[slot.id] = v;
  });
  for (const s of slots) if (!(s.id in values)) values[s.id] = "";
  return {
    scene,
    template,
    shape: "card",
    values,
    gap: null,
    leftOut: left,
    shortened,
    examples: [],
    by: "rules",
    ...extra,
  };
};

type Spec = {
  texts: ImportText[];
  template: string;
  ms: number;
  starts?: string;
  layout?: string;
  speech: string | null;
  steps?: ImportStep[];
  uncertain?: string[];
  place?: string[];
  extra?: Partial<ImportMapping>;
};

const t = (text: string, role = "body", phonetic = false): ImportText => ({
  role,
  text,
  phonetic,
});

const build = (source: string, video: string, orientation: Orientation, specs: Spec[], name: string): ImportReview => {
  const lib = library(orientation);
  let at = 0;
  const scenes: ImportScene[] = specs.map((s, i) => {
    const n = i + 1;
    const scene: ImportScene = {
      n,
      startMs: at,
      durationMs: s.ms,
      starts: i === 0 ? "start" : (s.starts ?? "cut"),
      layout: s.layout ?? null,
      frame: frameOf(
        s.texts.map((x) => x.text),
        orientation === "portrait",
        (n * 37) % 360,
      ),
      texts: s.texts,
      steps: (s.steps ?? []).map((st) => ({ ...st })),
      speech: s.speech,
      speechNotes: [],
      uncertain: s.uncertain ?? [],
      mapping: place(lib, n, s.template, s.place ?? s.texts.filter((x) => !x.phonetic || s.template === "phrase-card").map((x) => x.text), s.extra),
    };
    at += s.ms;
    return scene;
  });
  const layouts = [...new Set(scenes.filter((s) => s.layout).map((s) => s.layout!))].map((id) => ({
    id,
    slots: ["label", "title", "body 1", "body 2"],
    scenes: scenes.filter((s) => s.layout === id).map((s) => s.n),
  }));
  // Parts: runs of scenes of at most 9.5 minutes.
  const parts: ImportReview["parts"] = [];
  let first = 0;
  while (first < scenes.length) {
    let total = 0;
    let end = first;
    while (end < scenes.length && (total + scenes[end].durationMs <= 570_000 || end === first)) total += scenes[end++].durationMs;
    parts.push({
      part: parts.length + 1,
      first: scenes[first].n,
      last: scenes[end - 1].n,
      scenes: end - first,
      durationMs: total,
    });
    first = end;
  }
  return {
    id: "",
    source,
    video,
    durationMs: at,
    orientation,
    cached: false,
    analysedMs: Math.round(15_000 + at * 0.22),
    textReason: null,
    speechReason: null,
    language: "en",
    scenes,
    layouts,
    parts,
    library: lib,
    cleaning: [
      {
        rule: "R1",
        what: "a watermark (the same small text near an edge in most of the video) is dropped",
        count: scenes.length,
        examples: ["Garden Club"],
      },
      {
        rule: "R2",
        what: "burned-in captions that repeat the speech are dropped",
        count: 3,
        examples: ["and that is the root"],
      },
    ],
    name,
  };
};

const shortVideo = (): ImportReview => {
  const rows = ["Water the roots.", "Water the roots at dawn.", "Water the roots at dawn, not at noon.", "Water the roots at dawn, not at noon, every day."];
  const card = (word: string, sound: string, meaning: string): Spec => ({
    texts: [t("Lesson 1", "label"), t(word, "title"), t(sound, "body", true), t(meaning)],
    template: "phrase-card",
    ms: 6000,
    layout: "A",
    speech: `${word}. ${word}.`,
    uncertain: [`the phonetic line “${sound}” was read from the screen and may be wrong`],
    place: [word, sound, meaning, "", "Lesson 1"],
  });
  return build(
    "garden-words.mp4",
    FAKE_SHORT_VIDEO,
    "landscape",
    [
      {
        texts: [t("Garden Words", "title"), t("Lesson 1", "label")],
        template: "chapter",
        ms: 4000,
        speech: "Welcome to Garden Words.",
        place: ["Lesson 1", "Garden Words"],
      },
      {
        texts: [t("Growing a sentence", "title"), ...rows.map((r) => t(r))],
        template: "highlight-rows",
        ms: 14_000,
        speech: rows.join(" "),
        steps: rows.map((r, i) => ({
          startMs: 800 + i * 3200,
          endMs: 3600 + i * 3200,
          text: [r],
          speech: r,
        })),
        place: ["Growing a sentence", "", rows[0], "", "", rows[1], "", "", rows[2], "", "", rows[3]],
        extra: { shape: "step_rows" },
      },
      card("Seedling", "/ˈsiːdlɪŋ/", "A young plant."),
      card("Mulch", "/mʌltʃ/", "A cover laid over the soil."),
      card("Prune", "/pruːn/", "To cut back a plant."),
      {
        texts: [
          t("Why water at dawn?", "title"),
          t(
            "Water given at dawn reaches the roots before the sun is high, so less of it is lost to the air, and the leaves dry quickly, which keeps them healthy. Watering at noon wastes much of the water, and watering at night leaves the leaves wet for hours, which invites mould and slugs to the bed.",
          ),
        ],
        template: "text-slide",
        ms: 12_000,
        starts: "dissolve",
        speech: "Why water at dawn? Because less is lost and the leaves dry quickly.",
        extra: { shape: "slide" },
      },
      {
        texts: [t("REMEMBER", "label"), t("Little and often beats a flood.", "title")],
        template: "statement",
        ms: 5000,
        speech: null,
        place: ["REMEMBER", "Little and often beats a flood."],
      },
      {
        texts: [t("Subscribe for more", "title"), t("New lessons every week"), t("www.example.org/garden", "label")],
        template: "wrap-up",
        ms: 5000,
        starts: "fade",
        speech: "See you next time.",
        place: ["Subscribe for more", "New lessons every week"],
        extra: { leftOut: ["www.example.org/garden"], shape: "ending" },
      },
    ],
    "garden-words remake",
  );
};

const longVideo = (): ImportReview => {
  const words = ["Seedling", "Mulch", "Prune", "Compost", "Trowel", "Hedge", "Bulb", "Sprout", "Graft", "Loam", "Weed", "Rake"];
  const specs: Spec[] = [
    {
      texts: [t("Garden Words: the full course", "title")],
      template: "chapter",
      ms: 6000,
      speech: "Welcome to the full course.",
      place: ["", "Garden Words: the full course"],
    },
  ];
  for (let k = 0; k < 165; k++) {
    const word = `${words[k % words.length]} ${Math.floor(k / words.length) + 1}`;
    const lesson = `Lesson ${Math.floor(k / 40) + 1}`;
    specs.push({
      texts: [t(lesson, "label"), t(word, "title"), t(`/word ${k + 1}/`, "body", true), t(`Meaning number ${k + 1}.`)],
      template: "phrase-card",
      ms: 12_500,
      layout: "A",
      speech: k % 23 === 7 ? null : `${word}. ${word}. ${word}.`,
      uncertain: [`the phonetic line “/word ${k + 1}/” was read from the screen and may be wrong`],
      place: [word, `/word ${k + 1}/`, `Meaning number ${k + 1}.`, "", lesson],
    });
  }
  specs.push({
    texts: [t("Thanks for learning with us", "title")],
    template: "wrap-up",
    ms: 6000,
    speech: "Thanks for learning with us.",
    place: ["Thanks for learning with us", "", "Subscribe"],
  });
  return build("long-course.mp4", FAKE_LONG_VIDEO, "landscape", specs, "long-course remake");
};

/** The fake's "Import a video…" commands. */
export const createFakeVideoImport = (o: FakeImportOptions) => {
  const listeners = new Set<Handlers>();
  const analysed = new Set<string>();
  const reviews = new Map<string, ImportReview>();
  let run: { job: string; cancelled: boolean } | null = null;
  let modelRun: { cancelled: boolean } | null = null;
  let seq = 1;
  const stageMs = o.stageMs ?? 700;

  const reviewOf = (id: string) => {
    const r = reviews.get(id);
    if (!r) throw new Error("Import the video again: this review is no longer here.");
    return r;
  };
  const messageOf = (r: ImportReview, edits: ImportSceneEdit[]) => {
    const kept = r.scenes.filter((s) => !edits.find((e) => e.n === s.n)?.dropped);
    const lines = [
      `The reference: ${r.orientation}, ${Math.round(r.durationMs / 1000)} s, ${kept.length} scenes.`,
      "",
      "Library scenes you may use (id: name — fields):",
      ...r.library.slice(0, 12).map((l) => `- ${l.id}: ${l.name} — ${l.slots.map((s) => `${s.id}${s.max ? ` (≤${s.max})` : ""}`).join(", ")}`),
      "",
      "Units:",
    ];
    const seenLayouts = new Set<string>();
    for (const s of kept) {
      if (s.layout && seenLayouts.has(s.layout)) continue;
      if (s.layout) seenLayouts.add(s.layout);
      const e = edits.find((x) => x.n === s.n);
      lines.push(s.layout ? `layout ${s.layout} (${r.scenes.filter((x) => x.layout === s.layout).length} rows; first rows shown)` : `scene ${s.n}`);
      lines.push(`  length: ${(s.durationMs / 1000).toFixed(1)} s, starts with: ${s.starts}`);
      for (const x of s.texts) lines.push(`  ${x.role}: ${x.text}`);
      lines.push(`  says: ${(e ? e.speech : s.speech) ?? "(unknown)"}`);
      lines.push(`  rules' choice: ${e?.template ?? s.mapping.template}`);
    }
    return lines.join("\n");
  };

  return {
    pickReferenceVideo: async (): Promise<string | null> => FAKE_SHORT_VIDEO,
    videoImportStart: async (path: string) => {
      if (run) throw new Error("A video is already being analysed; wait for it or cancel it.");
      const long = /long/.test(path);
      const source = path.split("/").pop() ?? path;
      const cached = analysed.has(path);
      const durationMs = long ? 35 * 60_000 : 52_000;
      const job = `import-${seq++}`;
      const mine = { job, cancelled: false };
      run = mine;
      const emit = (p: Omit<ImportProgress, "job">) => listeners.forEach((l) => l.progress({ job, ...p }));
      const done = (a: Omit<ImportAnalysed, "job">) => listeners.forEach((l) => l.analysed({ job, ...a }));
      void (async () => {
        const wait = (ms: number) => new Promise((r) => globalThis.setTimeout(r, ms));
        if (!cached) {
          const frames = Math.round((durationMs / 1000) * 25);
          const steps: Omit<ImportProgress, "job">[] = [
            ...[0.2, 0.55, 0.9].map((f) => ({
              stage: "frames",
              message: `Reading the frames: ${Math.round(frames * f)} of about ${frames}`,
              done: Math.round(frames * f),
              total: frames,
            })),
            {
              stage: "shots",
              message: long ? "167 shots" : "8 shots",
              done: null,
              total: null,
            },
            ...[0.3, 0.8].map((f) => ({
              stage: "text",
              message: `Reading the text on screen: ${Math.round(80 * f)} of 80 frames`,
              done: Math.round(80 * f),
              total: 80,
            })),
            {
              stage: "speech",
              message: "Recognizing speech",
              done: null,
              total: null,
            },
            {
              stage: "music",
              message: "Listening for a beat",
              done: null,
              total: null,
            },
          ];
          for (const s of steps) {
            if (mine.cancelled) break;
            emit(s);
            await wait(stageMs);
          }
        }
        emit({
          stage: "outline",
          message: "Making the list of scenes",
          done: null,
          total: null,
        });
        await wait(cached ? 50 : stageMs / 2);
        run = null;
        if (mine.cancelled) return done({ ok: false, error: "Stopped.", cancelled: true });
        const review = {
          ...(long ? longVideo() : shortVideo()),
          id: job,
          cached,
        };
        reviews.set(job, review);
        analysed.add(path);
        done({ ok: true, review, cancelled: false });
      })();
      return {
        job,
        source,
        cached,
        durationMs,
        estimateMs: cached ? 0 : Math.round(15_000 + durationMs * 0.22),
      };
    },
    videoImportCancel: async () => {
      const was = !!run || !!modelRun;
      if (run) run.cancelled = true;
      if (modelRun) modelRun.cancelled = true;
      return was;
    },
    onVideoImport: async (h: Handlers) => {
      listeners.add(h);
      return () => void listeners.delete(h);
    },
    videoImportRemap: async (id: string, scenes: number[], template: string): Promise<ImportMapping[]> => {
      const r = reviewOf(id);
      if (!r.library.some((l) => l.id === template)) throw new Error(`The library has no \`${template}\` for ${r.orientation} videos.`);
      return scenes.map((n) => {
        const s = r.scenes.find((x) => x.n === n);
        if (!s) throw new Error(`There is no scene ${n}.`);
        return place(
          r.library,
          n,
          template,
          s.texts.filter((x) => !x.phonetic).map((x) => x.text),
          { shape: s.mapping.shape },
        );
      });
    },
    videoImportModelPreview: async (id: string, edits: ImportSceneEdit[]): Promise<ImportModelPreview> => {
      const r = reviewOf(id);
      const message = messageOf(r, edits);
      const inputTokens = 1200 + Math.round(message.length / 3.5);
      const units = new Set(r.scenes.filter((s) => !edits.find((e) => e.n === s.n)?.dropped).map((s) => s.layout ?? `s${s.n}`)).size;
      const outputTokens = 900 + 140 * units;
      const usd = Math.round(((inputTokens * 2 + outputTokens * 10) / 1e6) * 1e6) / 1e6;
      return {
        message,
        units,
        scenes: r.scenes.length - edits.filter((e) => e.dropped).length,
        inputTokens,
        outputTokens,
        usd,
        model: "claude-sonnet-5-5",
        keyPresent: !o.noApiKey,
        noKeyMessage: o.noApiKey ? "ANTHROPIC_API_KEY is not set (mocked shell: ?noApiKey)." : null,
      };
    },
    videoImportModelMap: async (id: string, edits: ImportSceneEdit[], message: string) => {
      const r = reviewOf(id);
      if (message !== messageOf(r, edits)) throw new Error("Nothing was sent: the scenes changed since you looked at the request.");
      if (o.noApiKey) throw new Error("ANTHROPIC_API_KEY is not set.");
      const mine = { cancelled: false };
      modelRun = mine;
      await new Promise((res) => globalThis.setTimeout(res, 1500));
      modelRun = null;
      const kept = edits.filter((e) => !e.dropped);
      const base = (e: ImportSceneEdit): ImportMapping => ({
        ...r.scenes.find((s) => s.n === e.n)!.mapping,
        template: e.template,
        values: e.values,
        by: "claude-sonnet-5-5",
      });
      if (mine.cancelled)
        return {
          ok: false,
          mappings: [],
          changed: [],
          refilled: [],
          rejected: [],
          missing: [],
          usd: 0,
          inputTokens: 0,
          outputTokens: 0,
          model: "claude-sonnet-5-5",
          error: "cancelled during attempt 1",
          errorKind: "cancelled",
        };
      const mappings = kept.map((e) => {
        const s = r.scenes.find((x) => x.n === e.n)!;
        if (s.mapping.template === "statement")
          return place(r.library, e.n, "quote", ["Little and often beats a flood.", "Garden Words"], { by: "claude-sonnet-5-5", shape: s.mapping.shape });
        return base(e);
      });
      const changed = kept
        .filter((e) => r.scenes.find((x) => x.n === e.n)!.mapping.template === "statement" && e.template !== "quote")
        .map((e) => ({ scene: e.n, from: e.template, to: "quote" }));
      return {
        ok: true,
        mappings,
        changed,
        refilled: [],
        rejected: ["scene 1: scene `title-card` is not one of the offered scenes"],
        missing: [],
        usd: 0.0211,
        inputTokens: 3100,
        outputTokens: 820,
        model: "claude-sonnet-5-5",
        error: null,
        errorKind: null,
      };
    },
    videoImportCreate: async (a: { review: string; edits: ImportSceneEdit[]; part: number; name: string }) => {
      const r = reviewOf(a.review);
      const p = r.parts.find((x) => x.part === a.part) ?? r.parts[0];
      const scenes = r.scenes.filter((s) => s.n >= p.first && s.n <= p.last && !a.edits.find((e) => e.n === s.n)?.dropped);
      if (!scenes.length) throw new Error(`Every scene of part ${p.part} was dropped: keep at least one.`);
      const durationMs = scenes.reduce((t, s) => t + s.durationMs, 0);
      const timeline = {
        fps: 30,
        resolution: r.orientation === "portrait" ? { width: 1080, height: 1920 } : { width: 1920, height: 1080 },
        subtitles: [],
        scenes: scenes.map((s) => {
          const e = a.edits.find((x) => x.n === s.n);
          const values = (e?.values ?? s.mapping.values) as Record<string, unknown>;
          const main = Object.values(values).find((v) => typeof v === "string" && v) as string | undefined;
          return {
            id: `${e?.template ?? s.mapping.template}-${s.n}`,
            duration_ms: s.durationMs,
            text: main ?? "",
            highlights: [],
            image: null,
            motion: "static",
            audio: null,
            ...((e ? e.speech : s.speech) ? { narration: { text: e ? e.speech : s.speech } } : {}),
          };
        }),
      };
      const project = o.makeProject(a.name.trim() || r.name, r.orientation, durationMs, timeline);
      reviews.delete(a.review);
      return {
        project,
        scenes: scenes.length,
        failed: [] as [number, string][],
      };
    },
    videoImportClose: async (id: string) => void reviews.delete(id),
  };
};
