// Files are looked at by their name's end; an address with "broken" cannot be read.
// The storyboard's commands for the mocked shell (app-dev.tsx): in memory, nothing is sent.
// A character or prop called "bad" and a line with "wrong" are found wrong when checked.
// A key "poor" has an empty balance; a line with "refuse" is refused by the content check.
import { emit } from "@tauri-apps/api/event";
import { NARRATOR, asFilmed, kindOf, stageOf, type DramaChange, type DramaItem, type DramaRunArgs, type DramaScript, type DramaStage, type DramaView, type DramaWriteArgs, type Format, type Looked, type Much, type OwnFile, type OwnStyle, type RowsPlan, type Series, type Tip, type Version, type VersionWish } from "./drama";
import type { ProjectSummary } from "./types";

const RATE = { kling: 0.168, seedance: 0.473 };
const up = (n: number) => Math.ceil(Math.round(n * 1e6) / 1e4) / 100;

export const createFakeDrama = (create: (format: Format, name?: string) => Promise<ProjectSummary>, save: (dir: string, timelineJson: string) => unknown, stepMs = 500) => {
  let key = "";
  let sent = 0;
  let stop = false;
  let running = false;
  let writing: string | null = null;
  const empty = new Map<string, ProjectSummary>();
  const dramas = new Map<string, { project: ProjectSummary; script: DramaScript; earlier: DramaScript[]; follow: boolean; made: Map<string, { text: string; state: DramaItem["state"]; why?: string; check?: DramaItem["check"] }>; built: boolean; timeline: boolean; material: string; from: string[]; files: OwnFile[]; tips: Tip[]; good: string; looked: boolean; advising: boolean; series?: string; versionOf?: string; what?: string }>();
  let series: Series[] = [];
  const kept = new Map<string, { script: DramaScript; made: [string, { text: string; state: DramaItem["state"] }][] }>();
  let styles: OwnStyle[] = [];
  const pictureOf = (source: string): OwnFile["kind"] => (/\.(mp4|mov|m4v|webm|mkv)$/i.test(source) ? "video" : "image");
  const own = (sources: { source: string; name: string }[], had = 0): OwnFile[] => sources.map((m, n) => ({ id: `file-${had + n + 1}`, file: pictureOf(m.source) === "video" ? "assets/clips/life-tone-4s.mp4" : "assets/sample.jpeg", name: m.name, kind: pictureOf(m.source), seconds: pictureOf(m.source) === "video" ? 4 : null, about: "The shop from the street", used: 0 }));
  /** Filmed with a voice made for its person. */
  const speaks = (s: DramaScript, id: string) => {
    const x = s.shots.find((y) => y.id === id);
    return !!s.same_voice && s.model === "kling" && x?.see === "film" && !x.presenter && !!x.line && x.speaker !== NARRATOR;
  };
  const plain = (x?: DramaScript["shots"][number]) => x && [x.picture, x.characters, x.props, x.presenter];
  /** A clip is also made from what is done and said in it. */
  const acted = (x?: DramaScript["shots"][number]) => x && [x.action, x.speaker === NARRATOR ? "" : x.line, x.seconds];
  const text = (s: DramaScript, id: string) => JSON.stringify([plain(s.shots.find((x) => id.endsWith(x.id))) ?? s.characters.find((c) => id === `character-${c.id}`) ?? s.props?.find((p) => id === `prop-${p.id}`), id.startsWith("picture") && s.format, id.startsWith("say") && [s.narrator, s.shots.map((x) => x.speaker === NARRATOR && x.line)], id.startsWith("voice") && s.characters.find((c) => id === `voice-${c.id}`)?.voice, id.startsWith("shot") && [s.model, speaks(s, id), acted(s.shots.find((x) => x.id === id))]]);

  const view = (dir: string, script?: DramaScript, inner = false): DramaView => {
    const d = dramas.get(dir);
    if (!d) throw new Error("This project has no storyboard.");
    const s = script ?? d.script;
    const item = (id: string, kind: DramaItem["kind"], of: string, usd: number): DramaItem => {
      const m = d.made.get(id);
      const state = !m ? "none" : m.state === "done" && m.text !== text(s, id) ? "old" : m.state;
      const file = (state !== "done" && state !== "old") || kind === "voice" ? null : kind === "shot" ? "assets/clips/life-tone-4s.mp4" : "assets/sample.jpeg";
      const voices = kind === "shot" && speaks(s, of) ? [`voice-${s.shots.find((x) => x.id === of)!.speaker}`] : [];
      return { id, kind, of, state, usd, voices, file, why: m?.why ?? null, check: m?.check ?? null };
    };
    /** The user's own picture: there, and free. */
    const given = (id: string, kind: DramaItem["kind"], of: string, image: string): DramaItem => ({ id, kind, of, state: "done", usd: 0, voices: [], file: image, why: null, check: null, own: true });
    const items = [
      ...s.characters.filter((c) => s.shots.some((x) => ["film", "draw"].includes(x.see) && x.characters.includes(c.id))).map((c) => (c.image ? given(`character-${c.id}`, "character", c.id, c.image) : item(`character-${c.id}`, "character", c.id, 0.08))),
      ...(s.props ?? []).map((p) => (p.image ? given(`prop-${p.id}`, "prop", p.id, p.image) : item(`prop-${p.id}`, "prop", p.id, 0.08))),
      ...s.shots.filter((x) => x.see === "film" || x.see === "draw").map((x) => item(`picture-${x.id}`, "picture", x.id, 0.08)),
      ...(/^s[fm]_/.test(s.narrator) ? [{ ...item("say-shot-1", "say", "shot-1", 0.004), shots: s.shots.filter((x) => x.speaker === NARRATOR).map((x) => x.id) }].filter((i) => i.shots.length) : []),
      ...s.characters.filter((c) => s.shots.some((x) => x.speaker === c.id && speaks(s, x.id))).map((c) => item(`voice-${c.id}`, "voice", c.id, 0.007)),
      ...s.shots.filter((x) => x.see === "film").map((x) => item(x.id, "shot", x.id, (x.presenter ? (s.avatar === "standard" ? 0.0562 : 0.115) : speaks(s, x.id) ? 0.196 : RATE[s.model]) * x.seconds)),
    ];
    const price = (stage: DramaStage) => up(items.filter((i) => stageOf(i) === stage && !["done", "sent", "unclear"].includes(i.state)).reduce((n, i) => n + i.usd, 0));
    const seconds = s.shots.reduce((n, x) => n + (x.see === "film" ? x.seconds : 0), 0);
    const lengths = Object.fromEntries(s.shots.map((x) => [x.id, x.seconds]));
    const amount = (much: Much) => {
      const f = asFilmed(s, much);
      const left = inner ? 0 : (["cast", "pictures", "voices", "shots"] as const).reduce((n, k) => n + view(dir, f, true).price[k], 0);
      return { usd: up(left), filmed: f.shots.filter((x) => x.see === "film").length, on: f.shots.every((x, n) => x.see === s.shots[n].see), why: null };
    };
    return {
      series: d.series ?? null, from: d.from, files: d.files.map((f) => ({ ...f, used: s.shots.filter((x) => x.see === "own" && x.own === f.file).length + [...s.characters, ...(s.props ?? [])].filter((x) => x.image === f.file).length })), advice: { good: d.good, looked: d.looked, tips: d.tips }, advising: d.advising,
      dir, drama: s, seconds, lengths, length: s.shots.reduce((n, x) => n + x.seconds, 0), amounts: { none: amount("none"), key: amount("key"), all: amount("all") }, items, price: { cast: price("cast"), pictures: price("pictures"), voices: price("voices"), shots: price("shots") }, sentUsd: Math.round(sent * 100) / 100, built: d.built, timeline: d.timeline, material: d.material, running, canUndo: d.earlier.length > 0, follow: d.follow, leftOut: d.follow ? ["答对的人", "才真的记住你"] : null,
      avatars: [{ id: "pro", label: "Kling Avatar Pro", usdPerSecond: 0.115 }, { id: "standard", label: "Kling Avatar Standard", usdPerSecond: 0.0562 }],
      models: (["kling", "seedance"] as const).map((id) => ({ id, label: id === "kling" ? "Kling 3.0 Pro" : "Seedance 2.5", usdPerSecond: RATE[id], voiceUsdPerSecond: id === "kling" ? 0.196 : null, usd: up(RATE[id] * seconds), speaks: id === "seedance" || s.language !== "ja" })),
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
    const all = view(a.dir).items;
    const named = a.again ? [a.again] : a.only ?? [];
    const voices = all.filter((i) => named.includes(i.id)).flatMap((i) => i.voices ?? []);
    const wanted = all.filter((i) => (named.length ? named.includes(i.id) || (voices.includes(i.id) && i.state !== "done") : i.state !== "done" && stageOf(i) === a.stage));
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

  const TABLE = [["周三", "全场八折", "一店"], ["周五", "买一送一", "二店"], ["周日", "", "三店"], ["周六", "满300 送100", "四店"]];
  /** Another version: a project of its own with what is made. */
  const copy = async (dir: string, what: string, change: (s: DramaScript) => DramaScript): Promise<ProjectSummary> => {
    const d = dramas.get(dir)!;
    const project = await create(d.script.format, `${d.script.title} – ${what}`);
    dramas.set(project.dir, { ...d, project, script: change(structuredClone(d.script)), earlier: [], made: new Map(d.made), built: false, tips: [], good: "", looked: false, versionOf: d.versionOf ?? dir, what });
    return project;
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
    drama_series: () => (series = series.map((x) => ({ ...x, episodes: [...dramas.values()].filter((d) => d.series === x.id && !d.versionOf).length }))),
    drama_series_keep: (a: Args) => {
      const d = dramas.get(a.dir)!;
      const id = a.id ?? `s${series.length + 1}`;
      const v = view(a.dir);
      kept.set(id, { script: d.script, made: [...d.made].filter(([i]) => /^(character|prop|voice)-/.test(i)) });
      d.series = id;
      const one: Series = { id, name: series.find((x) => x.id === id)?.name ?? a.name, people: d.script.characters.map((c) => ({ id: c.id, name: c.name, face: v.items.find((i) => i.id === `character-${c.id}`)?.file ? "/assets/sample.jpeg" : null })), episodes: 1, language: d.script.language, format: d.script.format, model: d.script.model };
      series = [one, ...series.filter((x) => x.id !== id)];
      return commands.drama_series();
    },
    drama_series_remove: (a: Args) => (series = series.filter((x) => x.id !== a.id)),
    drama_versions: (a: Args): Version[] => {
      const first = dramas.get(a.dir)!.versionOf ?? a.dir;
      return [...dramas].filter(([dir, d]) => dir === first || d.versionOf === first).map(([dir, d]) => ({ dir, name: d.project.name === "New video" ? d.script.title : d.project.name, what: d.what ?? "", orientation: d.script.format, durationMs: view(dir).length * 1000 }));
    },
    drama_version: async (a: Args) => {
      const w = a.args as VersionWish;
      if (w.language || w.change) await new Promise((r) => window.setTimeout(r, stepMs * 3));
      if (w.change?.includes("fail")) throw new Error("The AI broke off: the connection was lost.");
      return copy(w.dir, w.what, (s) => ({ ...s, format: w.format ?? s.format, language: w.language ?? s.language, model: w.language === "ja" ? "seedance" : s.model, shots: w.language ? s.shots.map((x) => (x.line ? { ...x, line: `(${w.language}) ${x.line}` } : x)) : w.change ? s.shots.slice(0, 4) : s.shots }));
    },
    // A table of three offers; the storyboard is about the first.
    drama_rows: (a: Args): RowsPlan => {
      const s = dramas.get(a.dir)!.script;
      const find: string[] = a.find ?? TABLE[0].map((w) => (JSON.stringify(s).includes(w) ? w : ""));
      return {
        base: 0, columns: ["Day", "Offer", "Shop"].map((name, n) => ({ name, find: find[n], uses: find[n] ? s.shots.filter((x) => JSON.stringify([x.line, x.big, x.points]).includes(find[n])).map((x) => x.id) : [] })),
        rows: TABLE.map((r) => ({ title: r[0], usd: r[1] ? 0.08 : 0, why: r[1] ? null : "Nothing in the column Offer.", same: find.every((f, n) => !f || f === r[n]) })),
      };
    },
    drama_rows_make: async (a: Args) => {
      const out = [];
      for (const row of a.rows as number[]) {
        const swap = (t: string) => (a.find as string[]).reduce((x, f, n) => (f ? x.split(f).join(TABLE[row][n]) : x), t);
        const p = await copy(a.dir, TABLE[row][0], (s) => ({ ...s, shots: s.shots.map((x) => ({ ...x, line: swap(x.line), big: swap(x.big), points: x.points.map(swap) })) }));
        out.push({ row, dir: p.dir, name: p.name });
      }
      return out;
    },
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
      if (w.style === "animated") {
        const move = (n: number, animation: string, texts: string[], line: string) => shot(n, { see: "animate", animation, texts, pics: [], characters: [], place: "", picture: "", speaker: NARRATOR, line });
        script.shots = [move(1, "look-away", ["曝光", "关注？"], "你花钱买的是曝光，不是关注。"), move(2, "awake", ["如果大家", "自己就*想看*", "一直看到最后？"], "如果大家自己就想看你的视频，一直看到最后呢？"), move(3, "watch-to-win", ["想赢， *就得看*"], "想赢奖励，就得看视频。"), move(4, "name-card", ["好好学习吧", "看懂的人", "才有奖", "发起挑战"], "")];
        script.narrator = "sm_xiao_tian_zh";
      }
      const files = own((w.materials ?? []).filter((m) => !m.learn && (m.kind === "image" || m.kind === "video")));
      if (files.length && script.shots[4]) Object.assign(script.shots[4], { see: "own", key: false, own: files[0].file, characters: [], picture: "", action: "" });
      const from = kept.get(w.series ?? "");
      if (from) Object.assign(script, { title: "第二集", characters: from.script.characters, props: from.script.props, places: from.script.places, same_voice: from.script.same_voice });
      const project = empty.get(w.dir)!;
      empty.delete(w.dir);
      dramas.set(w.dir, { project, script, earlier: [], follow: w.follow, series: w.series || undefined, made: new Map(from?.made ?? []), built: false, timeline: false, material: w.material, from: (w.materials ?? []).map((m) => m.name), files, tips: [], good: "", looked: false, advising: false });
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
      const mute = (a.drama as DramaScript).shots.findIndex((s) => kindOf(s) === "present" && !s.line);
      if (mute >= 0) throw new Error(`Shot ${mute + 1} is a presenter's: choose who speaks and write what they say.`);
      d.earlier.push(d.script);
      // As the shell: a text shot needs words, a line a speaker and the other way round.
      d.script = { ...a.drama, shots: (a.drama as DramaScript).shots.map((s) => ({ ...s, big: s.see === "text" ? s.big || s.caption || s.line || s.about || "" : s.big, speaker: s.line ? s.speaker : "" })), characters: (a.drama as DramaScript).characters.map((x) => (x.image && !x.look ? { ...x, look: "As in the picture" } : x)), props: a.drama.props?.map((x: any) => (x.image && !x.look ? { ...x, look: "As in the picture" } : x)) };
      d.built = false;
      return view(a.dir);
    },
    drama_undo: (a: Args) => ((dramas.get(a.dir)!.built = false), (dramas.get(a.dir)!.script = dramas.get(a.dir)!.earlier.pop()!), view(a.dir)),
    // As if the second shot's caption had been changed on the timeline.
    drama_back: (a: Args): DramaChange => {
      const now = dramas.get(a.dir)!.script;
      const id = now.shots[1].id;
      const done = now.shots[1].caption === "From the timeline";
      const next = { ...now, shots: now.shots.map((s) => (s.id === id ? { ...s, caption: "From the timeline" } : s)) };
      return { ...view(a.dir, next), answer: "", changes: { changed: done ? [] : [id], added: [], removed: [], moved: false }, usd: null, says: done ? [] : ["Shot 2: caption “From the timeline” instead of nothing"], stays: ["Shot 3: its movement"] };
    },
    drama_back_take: (a: Args) => commands.drama_save(a),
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
