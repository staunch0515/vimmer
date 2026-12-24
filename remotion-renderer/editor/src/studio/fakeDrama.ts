// Files are looked at by their name's end; an address with "broken" cannot be read.
// The storyboard's commands for the mocked shell (app-dev.tsx): in memory, nothing is sent.
// A character or prop called "bad" and a line with "wrong" are found wrong when checked.
// A key "poor" has an empty balance; a line with "refuse" is refused by the content check.
import { emit } from "@tauri-apps/api/event";
import { NARRATOR, asFilmed, stageOf, type DramaChange, type DramaItem, type DramaRunArgs, type DramaScript, type DramaStage, type DramaView, type DramaWriteArgs, type Format, type Looked, type Much, type OwnFile, type OwnStyle, type Tip } from "./drama";
import type { ProjectSummary } from "./types";

const RATE = { kling: 0.168, seedance: 0.473 };
const up = (n: number) => Math.ceil(Math.round(n * 1e6) / 1e4) / 100;

export const createFakeDrama = (create: (format: Format) => Promise<ProjectSummary>, save: (dir: string, timelineJson: string) => unknown, stepMs = 500) => {
  let key = "";
  let sent = 0;
  let stop = false;
  let running = false;
  let writing: string | null = null;
  const empty = new Map<string, ProjectSummary>();
  const dramas = new Map<string, { project: ProjectSummary; script: DramaScript; earlier: DramaScript[]; follow: boolean; made: Map<string, { text: string; state: DramaItem["state"]; why?: string; check?: DramaItem["check"] }>; built: boolean; timeline: boolean; material: string; from: string[]; files: OwnFile[]; tips: Tip[]; good: string; looked: boolean; advising: boolean }>();
  let styles: OwnStyle[] = [];
  const pictureOf = (source: string): OwnFile["kind"] => (/\.(mp4|mov|m4v|webm|mkv)$/i.test(source) ? "video" : "image");
  const own = (sources: { source: string; name: string }[], had = 0): OwnFile[] => sources.map((m, n) => ({ id: `file-${had + n + 1}`, file: pictureOf(m.source) === "video" ? "assets/clips/life-tone-4s.mp4" : "assets/sample.jpeg", name: m.name, kind: pictureOf(m.source), seconds: pictureOf(m.source) === "video" ? 4 : null, about: "The shop from the street", used: 0 }));
  const plain = (x?: DramaScript["shots"][number]) => x && [x.picture, x.characters, x.props];
  /** A clip is also made from what is done and said in it. */
  const acted = (x?: DramaScript["shots"][number]) => x && [x.action, x.speaker === NARRATOR ? "" : x.line, x.seconds];
  const text = (s: DramaScript, id: string) => JSON.stringify([plain(s.shots.find((x) => id.endsWith(x.id))) ?? s.characters.find((c) => id === `character-${c.id}`) ?? s.props?.find((p) => id === `prop-${p.id}`), id.startsWith("shot") && [s.model, acted(s.shots.find((x) => x.id === id))]]);

  const view = (dir: string, script?: DramaScript, inner = false): DramaView => {
    const d = dramas.get(dir);
    if (!d) throw new Error("This project has no storyboard.");
    const s = script ?? d.script;
    const item = (id: string, kind: DramaItem["kind"], of: string, usd: number): DramaItem => {
      const m = d.made.get(id);
      const state = !m ? "none" : m.state === "done" && m.text !== text(s, id) ? "old" : m.state;
      const file = state !== "done" && state !== "old" ? null : kind === "shot" ? "assets/clips/life-tone-4s.mp4" : "assets/sample.jpeg";
      return { id, kind, of, state, usd, file, why: m?.why ?? null, check: m?.check ?? null };
    };
    const items = [
      ...s.characters.filter((c) => s.shots.some((x) => ["film", "draw"].includes(x.see) && x.characters.includes(c.id))).map((c) => item(`character-${c.id}`, "character", c.id, 0.08)),
      ...(s.props ?? []).map((p) => item(`prop-${p.id}`, "prop", p.id, 0.08)),
      ...s.shots.filter((x) => x.see === "film" || x.see === "draw").map((x) => item(`picture-${x.id}`, "picture", x.id, 0.08)),
      ...s.shots.filter((x) => x.see === "film").map((x) => item(x.id, "shot", x.id, RATE[s.model] * x.seconds)),
    ];
    const price = (stage: DramaStage) => up(items.filter((i) => stageOf(i) === stage && !["done", "sent", "unclear"].includes(i.state)).reduce((n, i) => n + i.usd, 0));
    const seconds = s.shots.reduce((n, x) => n + (x.see === "film" ? x.seconds : 0), 0);
    const lengths = Object.fromEntries(s.shots.map((x) => [x.id, x.seconds]));
    const amount = (much: Much) => {
      const f = asFilmed(s, much);
      const left = inner ? 0 : (["cast", "pictures", "shots"] as const).reduce((n, k) => n + view(dir, f, true).price[k], 0);
      return { usd: up(left), filmed: f.shots.filter((x) => x.see === "film").length, on: f.shots.every((x, n) => x.see === s.shots[n].see), why: null };
    };
    return {
      from: d.from, files: d.files.map((f) => ({ ...f, used: s.shots.filter((x) => x.see === "own" && x.own === f.file).length })), advice: { good: d.good, looked: d.looked, tips: d.tips }, advising: d.advising,
      dir, drama: s, seconds, lengths, length: s.shots.reduce((n, x) => n + x.seconds, 0), amounts: { none: amount("none"), key: amount("key"), all: amount("all") }, items, price: { cast: price("cast"), pictures: price("pictures"), shots: price("shots") }, sentUsd: Math.round(sent * 100) / 100, built: d.built, timeline: d.timeline, material: d.material, running, canUndo: d.earlier.length > 0, follow: d.follow, leftOut: d.follow ? ["答对的人", "才真的记住你"] : null,
      models: (["kling", "seedance"] as const).map((id) => ({ id, label: id === "kling" ? "Kling 3.0 Pro" : "Seedance 2.5", usdPerSecond: RATE[id], usd: up(RATE[id] * seconds), speaks: id === "seedance" || s.language !== "ja" })),
    };
  };

  const judge = (s: DramaScript, i: DramaItem): DramaItem["check"] => (JSON.stringify(s.shots.find((x) => x.id === i.of) ?? "").includes("wrong") ? { ok: false, why: "The end of the line is cut off." } : { ok: true, why: "" });
  /** The timeline as the shell makes it, plainly: pictures or clips, voices and words. */
  const build = (dir: string) => {
    const d = dramas.get(dir)!;
    const v = view(dir);
    const file = (id: string) => v.items.find((i) => i.id === id)?.file ?? null;
    const [width, height] = d.script.format === "landscape" ? [1920, 1080] : [1080, 1920];
    const scenes = d.script.shots.map((s) => {
      const clip = s.see === "film" ? file(s.id) : null;
      const drawn = s.see === "film" || s.see === "draw";
      return {
        id: s.id, duration_ms: s.seconds * 1000, text: s.see === "text" ? [s.big, ...s.points].join("\n") : drawn && !file(`picture-${s.id}`) ? s.about ?? "" : "", highlights: [], audio: null, motion: clip ? "static" : "zoom_in",
        image: clip ? null : drawn ? file(`picture-${s.id}`) : s.see === "own" && s.own ? s.own : null, video: clip ? { src: clip } : null,
        ...(s.line && !(clip && s.speaker !== NARRATOR) ? { narration: { voice: s.speaker === NARRATOR ? d.script.narrator : d.script.characters.find((c) => c.id === s.speaker)?.voice, text: s.line } } : {}),
      };
    });
    save(dir, JSON.stringify({ fps: 30, resolution: { width, height }, scenes, subtitles: [], settings: { subtitles: { auto: "on" } } }));
    d.built = d.timeline = true;
  };
  const run = async (a: DramaRunArgs) => {
    const d = dramas.get(a.dir)!;
    const problems: Record<string, string> = {};
    let error: string | null = null;
    const wanted = view(a.dir).items.filter((i) => (a.again ? i.id === a.again : a.only?.length ? a.only.includes(i.id) : i.state !== "done" && stageOf(i) === a.stage));
    for (const i of wanted) {
      if (stop || error) break;
      if (key === "poor") {
        error = "Your fal.ai balance is used up. Add credit at fal.ai/dashboard/billing, then press the button again to go on. Everything made so far is kept.";
        break;
      }
      sent += i.usd;
      d.made.set(i.id, { text: text(d.script, i.id), state: "sent" });
      void emit("drama-progress", { dir: a.dir });
      await new Promise((r) => window.setTimeout(r, stepMs));
      const bad = i.kind === "shot" && d.script.shots.find((s) => s.id === i.id)?.line.includes("refuse");
      if (bad) problems[i.id] = "fal.ai's content check refused it. Change the wording and try again.";
      d.made.set(i.id, { text: text(d.script, i.id), state: bad ? "failed" : "done", why: problems[i.id], check: a.check && !bad ? judge(d.script, i) : null });
      void emit("drama-progress", { dir: a.dir });
    }
    running = false;
    const built = a.stage !== "cast" && (d.timeline || view(a.dir).items.every((i) => i.state === "done"));
    if (built) build(a.dir);
    void emit("drama-finished", { dir: a.dir, ok: !error && !stop && !Object.keys(problems).length, cancelled: stop, problems, error, view: view(a.dir), keptEdits: false, built });
  };

  type Args = Record<string, any>;
  /** A renamed project's folder: its drama goes with it. */
  const moved = (from: string, to: string) => {
    for (const map of [dramas, empty] as Map<string, any>[]) {
      if (!map.has(from) || from === to) continue;
      map.set(to, map.get(from));
      map.delete(from);
    }
  };
  const commands = {
    drama_key_state: () => !!key,
    drama_set_key: (a: Args) => !!(key = a.key.trim()),
    drama_write_estimate: (a: Args) => ((a.material.length + (a.tokens ?? 0) + 1500) * 5 + 6000 * 25) / 1e6 + 0.1,
    drama_material_look: async (a: Args): Promise<Looked> => {
      const s = a.source as string;
      await new Promise((r) => window.setTimeout(r, stepMs));
      const base = { source: s, name: s.split("/").pop()!, seconds: null, thumb: null, note: "", text: null, tokens: 350 };
      if (/^https?:/.test(s)) {
        if (s.includes("broken")) throw new Error("The page could not be read: the site did not answer.");
        return { ...base, kind: "page", name: "Red Mall: spring sale", note: "its text, 6 pictures", tokens: 3000 };
      }
      if (/\.(txt|md)$/i.test(s)) return { ...base, kind: "text", text: "满300送100，1月1日到1月7日。" };
      if (/\.(xlsx|csv)$/i.test(s)) return { ...base, kind: "table", note: "12 rows" };
      if (/\.(mp3|wav)$/i.test(s)) throw new Error(`${base.name}: music and sound are added on the Timeline, once the video is planned.`);
      return pictureOf(s) === "video" ? { ...base, kind: "video", seconds: 42, note: "0:42", tokens: 2400 } : { ...base, kind: "image", thumb: "/assets/sample.jpeg" };
    },
    drama_styles: () => styles,
    drama_style_save: (a: Args) => {
      const v = view(a.dir);
      return (styles = [{ id: `mine:${styles.length + 1}`, name: a.name, shots: v.drama.shots.map((x): OwnStyle["shots"][number] => [x.see, v.lengths[x.id]]), seconds: v.length, format: v.drama.format, text: "" }, ...styles]);
    },
    drama_style_remove: (a: Args) => (styles = styles.filter((x) => x.id !== a.id)),
    drama_files_add: (a: Args) => {
      const d = dramas.get(a.dir)!;
      d.files.push(...own((a.sources as string[]).map((source) => ({ source, name: source.split("/").pop()! })), d.files.length));
      return view(a.dir);
    },
    drama_advise: async (a: Args) => {
      const d = dramas.get(a.dir)!;
      d.advising = true;
      await new Promise((r) => window.setTimeout(r, stepMs * 3));
      d.advising = false;
      if (d.material.includes("no advice")) throw new Error("The AI broke off: the connection was lost.");
      Object.assign(d, { looked: true, good: "It opens with a trouble every shop owner knows.", tips: [
        { id: "ai-1", text: "{shot-5} is filmed, but nothing happens in it. A drawn picture does the same.", shots: ["shot-5"], usd: -0.67, words: null, ai: true },
        { id: "remember", text: "What people should remember is not on the screen near the end.", shots: ["shot-6"], usd: null, words: "Near the end, show what people must remember in large words.", ai: false },
      ] satisfies Tip[] });
      // The folder may have another name by now (`moved`).
      return view([...dramas].find(([, x]) => x === d)![0]);
    },
    drama_tip: (a: Args) => {
      const d = dramas.get(a.dir)!;
      if (!a.drop) {
        d.earlier.push(d.script);
        d.script = { ...d.script, shots: d.script.shots.map((x) => (x.id === "shot-5" ? { ...x, see: "draw", key: false } : x)) };
      }
      d.tips = d.tips.filter((t) => t.id !== a.tip);
      return view(a.dir);
    },
    drama_write: async (a: Args) => {
      const w = a.args as DramaWriteArgs;
      writing = w.dir;
      if (w.materials?.length) void emit("drama-planning", { dir: w.dir, message: "Looking at your files: 1 of 2…" });
      await new Promise((r) => window.setTimeout(r, stepMs * 4));
      writing = null;
      if (w.material.includes("fail")) throw new Error("The AI broke off: the connection was lost.");
      const shot = (n: number, part: Partial<DramaScript["shots"][number]>): DramaScript["shots"][number] => ({ id: `shot-${n}`, see: "film", key: part.see === undefined || part.see === "film", own: "", phone: false, big: "", points: [], seconds: 4, place: "shop", characters: ["owner"], picture: "owner in the shop", action: "", speaker: "", line: "", sound: "", caption: "", cut: "cut", ...part });
      const script: DramaScript = {
        schema: "vimmer-drama/1", title: "没人来的面馆", language: w.language, format: w.format, model: w.model, mood: "warm", narrator: "zf_002",
        characters: [{ id: "owner", name: "老板娘", about: "三十八岁，扎着头发，系蓝围裙，干净利落。", look: "Woman, 38, black hair tied back, blue apron over a white shirt", voice: "zf_001" }, { id: "friend", name: "老友", look: "Man, 40, short hair, grey jacket", voice: "zm_009" }],
        props: [{ id: "sign", name: "答题牌", look: "A dark green sign with a large QR code and under it the words \"扫码答题\"" }],
        places: [{ id: "shop", look: "A small noodle shop at night, warm lamps, wooden tables" }],
        shots: [
          shot(1, { about: "晚上，老板娘一个人坐在空荡荡的店里，数着账单叹气。", seconds: 6, picture: "owner alone at an empty table", action: "She counts the bills and sighs.", speaker: "owner", line: "广告费花了三万，一个客人都没来。", sound: "rain" }),
          shot(2, { see: "draw", about: "街上人来人往，没有人看店门口的海报。", seconds: 4, characters: [], picture: "a busy street, nobody looks at the poster", speaker: NARRATOR, line: "花钱买来的广告，路过的人看都不看。" }),
          shot(3, { about: "老友坐到对面，指着答题牌，笑着出主意。", seconds: 5, characters: ["friend", "owner"], props: ["sign"], picture: "friend across the table", action: "He leans in and smiles.", speaker: "friend", line: "花钱让人看，不如花钱让人答题。" }),
          shot(4, { see: "text", about: "三条优惠，大字。", characters: [], place: "", picture: "", seconds: 5, big: "周三 全场八折", points: ["满300 送100", "只限会员"], speaker: NARRATOR, line: "周三全场八折，满三百送一百。" }),
          shot(5, { about: "第二天早上，店门开了，老板娘抬起头。", seconds: 4, picture: "owner at the counter, morning", action: "The door opens; she looks up.", sound: "door bell", caption: "第二天早上", cut: "fade" }),
          shot(6, { see: "draw", about: "店里坐满了人，热气腾腾。", seconds: 4, picture: "the shop is full of guests", speaker: NARRATOR, line: "从那天起，店里坐满了人。" }),
        ],
      };
      const files = own((w.materials ?? []).filter((m) => !m.learn && (m.kind === "image" || m.kind === "video")));
      if (files.length) Object.assign(script.shots[4], { see: "own", key: false, own: files[0].file, characters: [], picture: "", action: "" });
      const project = empty.get(w.dir)!;
      empty.delete(w.dir);
      dramas.set(w.dir, { project, script, earlier: [], follow: w.follow, made: new Map(), built: false, timeline: false, material: w.material, from: (w.materials ?? []).map((m) => m.name), files, tips: [], good: "", looked: false, advising: false });
      return view(w.dir);
    },
    drama_new: async (a: Args) => {
      const p = [...empty.values()].find((x) => x.orientation === a.format) ?? (await create(a.format));
      empty.set(p.dir, p);
      return p;
    },
    drama_view: (a: Args) => (dramas.has(a.dir) ? view(a.dir) : { dir: a.dir, drama: null, writing: writing === a.dir }),
    drama_save: (a: Args) => {
      const d = dramas.get(a.dir)!;
      d.earlier.push(d.script);
      // As the shell: a text shot needs words, a line a speaker and the other way round.
      d.script = { ...a.drama, shots: (a.drama as DramaScript).shots.map((s) => ({ ...s, big: s.see === "text" ? s.big || s.caption || s.line || s.about || "" : s.big, speaker: s.line ? s.speaker : "" })) };
      d.built = false;
      return view(a.dir);
    },
    drama_undo: (a: Args) => ((dramas.get(a.dir)!.built = false), (dramas.get(a.dir)!.script = dramas.get(a.dir)!.earlier.pop()!), view(a.dir)),
    drama_ai_estimate: (a: Args) => ({ changeUsd: 0.136 + a.chars * 2e-6, checkUsd: 0.034, adviceUsd: 0.1 }),
    // Changes the second shot's line, whatever is asked; "?" gets a question back.
    drama_change: async (a: Args): Promise<DramaChange> => {
      await new Promise((r) => window.setTimeout(r, stepMs));
      const now = dramas.get(a.dir)!.script;
      if (a.change.includes("?")) return { ...view(a.dir), answer: "Which shot do you mean? I suggest shot 2.", changes: { changed: [], added: [], removed: [], moved: false }, usd: 0.1 };
      const next = { ...now, shots: now.shots.map((s, n) => (n === 1 ? { ...s, line: "别再花冤枉钱了，让人答题吧！", seconds: 4 } : s)) };
      return { ...view(a.dir, next), answer: "The line of shot 2 is shorter now; the shot goes from 5 to 4 seconds.", changes: { changed: [now.shots[1].id], added: [], removed: [], moved: false }, usd: 0.1 };
    },
    drama_check: (a: Args) => {
      running = true;
      window.setTimeout(() => {
        const d = dramas.get(a.dir)!;
        const todo = view(a.dir).items.filter((i) => i.state === "done" && !i.check);
        for (const i of todo) d.made.get(i.id)!.check = judge(d.script, i);
        running = false;
        const wrong = todo.filter((i) => d.made.get(i.id)!.check!.ok === false).length;
        void emit("drama-finished", { dir: a.dir, ok: true, cancelled: false, problems: {}, error: null, view: view(a.dir), keptEdits: false, checked: todo.length, wrong });
      }, stepMs);
    },
    drama_run: (a: Args) => {
      if (!key) throw new Error("Add your fal.ai key first.");
      if (running) throw new Error("Pictures or shots are being made. Wait for them, or stop first.");
      running = true;
      stop = false;
      void run(a.args as DramaRunArgs);
    },
    drama_cancel: () => (stop = true),
    drama_build: (a: Args) => (build(a.dir), { keptEdits: false }),
  };
  return { commands, moved };
};
