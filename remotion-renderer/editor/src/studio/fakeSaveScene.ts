// "Save to my library" in the mocked desktop shell (fake.ts, app-dev.tsx): a small stand-in for
// vimmer-storyboard `scene_save`, enough to click through the review and the picker in a browser:
// fields from the text, picture and number layers, a role for every colour by the same main rules
// (the full-frame background, text by contrast, the one strong colour is the accent, a
// see-through neutral is a card, text on the accent, pictures keep theirs), what each place
// becomes on the contrasting look, and a saved scene the fake library lists and fills. The shell
// is the authority; this follows it.
import { fakeMine, PALETTES, readable } from "./fakeScenes";
import { contrastRatio, rgba, seen } from "./saveScene";
import type { ColorProposal, ColorRole, ColorSite, ProposedField, SavedScene, SceneSaveChoices, SceneSaveProposal } from "./types";

type Json = any;

const COLOR_KEYS = ["fill", "stroke", "color", "subtitle_color", "accent_color", "background_color", "label_color", "track_color"];
const hex6 = (c: number[]) => "#" + c.slice(0, 3).map((v) => Math.round(v).toString(16).padStart(2, "0")).join("");
const norm = (h: string) => {
  const c = rgba(h);
  if (!c) return h;
  return c[3] === 255 ? hex6(c) : hex6(c) + c[3].toString(16).padStart(2, "0");
};
const opaque = (h: string) => norm(h).slice(0, 7);
const alphaOf = (h: string) => (norm(h).length === 9 ? norm(h).slice(7) : "");

const hsl = (c: number[]) => {
  const [r, g, b] = c.map((v) => v / 255);
  const max = Math.max(r, g, b), min = Math.min(r, g, b), l = (max + min) / 2;
  if (max === min) return { h: 0, s: 0, l, chroma: 0 };
  const d = max - min;
  const s = d / (1 - Math.abs(2 * l - 1));
  const h = (max === r ? ((g - b) / d + 6) % 6 : max === g ? (b - r) / d + 2 : (r - g) / d + 4) * 60;
  return { h, s, l, chroma: d };
};
const saturated = (c: number[]) => {
  const x = hsl(c);
  return x.s >= 0.35 && x.l >= 0.15 && x.l <= 0.88;
};
const neutral = (c: number[]) => {
  const x = hsl(c);
  return x.chroma < 0.18 || x.l < 0.07 || x.l > 0.93;
};

const humanize = (id: string): string => {
  const words = id.split(/[-_ ]+/).filter((w) => w && /^[a-z]+$/i.test(w));
  if (!words.length || words.every((w) => ["text", "t", "layer", "copy", "new"].includes(w.toLowerCase()))) return "Text";
  const s = words.join(" ");
  return s[0].toUpperCase() + s.slice(1);
};
const slug = (s: string) => s.toLowerCase().replace(/[^a-z0-9]+/g, "_").replace(/^_+|_+$/g, "").slice(0, 24) || "x";

type Found = { layer: number; place: string; color: string; kind: ColorSite["kind"]; big: boolean; area: number; behind?: string; picture: boolean };

const kindOf = (l: Json, place: string): ColorSite["kind"] => {
  const key = place.split("/").pop() ?? "";
  if (place.startsWith("/outline/") || place.startsWith("/shadow/")) return "decor";
  if (l.kind === "text" && place.startsWith("/background/")) return place.includes("/border/") ? "stroke" : "box";
  if ((l.kind === "text" || l.kind === "counter") && key === "color") return "text";
  if (l.kind === "lower_third") return key === "accent_color" ? "fill" : key === "background_color" ? "box" : "text";
  if (key === "label_color") return "text";
  if (key === "stroke" || key === "track_color") return "stroke";
  if (key === "fill" || key === "color") return "fill";
  return "decor";
};

const rectOf = (l: Json) => {
  const w = l.width ?? 0;
  const h = l.height ?? (l.font_size ?? 0.05) * 1.3;
  const x = l.anchor === "center" ? (l.x ?? 0) - w / 2 : l.x ?? 0;
  const y = l.anchor === "center" ? (l.y ?? 0) - h / 2 : l.y ?? 0;
  return { x0: x, y0: y, x1: x + w, y1: y + h };
};

const places = (v: Json, at: string, out: [string, string][]) => {
  if (Array.isArray(v)) v.forEach((x, i) => places(x, `${at}/${i}`, out));
  else if (v && typeof v === "object")
    for (const [k, x] of Object.entries(v)) {
      if (typeof x === "string" && COLOR_KEYS.includes(k) && rgba(x)) out.push([`${at}/${k}`, x]);
      else if (x && typeof x === "object") places(x, `${at}/${k}`, out);
    }
};

/** The proposal for scene `sceneId` of a timeline (the editor's, every scene derived). */
export const fakeProposeScene = (timelineJson: string, sceneId: string, projectName: string): SceneSaveProposal => {
  const t = JSON.parse(timelineJson);
  const original = (t.scenes ?? []).find((s: Json) => s.id === sceneId);
  if (!original) throw new Error(`There is no scene \`${sceneId}\` in this video.`);
  const scene: Json = structuredClone(original);
  const master = scene.master ? (t.components?.scenes ?? []).find((m: Json) => m.id === scene.master)?.name ?? scene.master : undefined;
  for (const k of ["master", "values", "overrides", "audio", "avatar", "text_pages"]) delete scene[k];
  const narration = (scene.narration?.text ?? "").trim() || undefined;
  scene.narration = { voice: null, text: "" };
  scene.duration_ms = Math.max(2000, scene.duration_ms || 4000);
  if (scene.duration_ms > 15000) throw new Error(`This scene lasts ${(scene.duration_ms / 1000).toFixed(1)} s; a library scene lasts at most 15 s. Shorten it, then save it.`);
  const brandText = t.brand?.colors?.text ?? "#fafafa";
  scene.layers = (scene.layers ?? []).map((l: Json) => (l.kind === "text" && !l.color ? { ...l, color: brandText } : l));
  const picture = Boolean(scene.image || scene.video || scene.layers.some((l: Json) => (l.kind === "image" || l.kind === "video") && l.width >= 0.99 && l.height >= 0.99));
  const isBg = (l: Json) => l.kind === "shape" && (!l.shape || l.shape === "rect") && (l.x ?? 0) <= 0.01 && (l.y ?? 0) <= 0.01 && l.width >= 0.99 && l.height >= 0.99 && (rgba(l.fill)?.[3] ?? 0) >= 242;
  let addedBackground: string | undefined;
  if (!picture && !scene.layers.some(isBg)) {
    addedBackground = "background";
    scene.layers = [{ id: "background", kind: "shape", x: 0, y: 0, width: 1, height: 1, fill: t.brand?.colors?.background ?? "#09090b", z: -11 }, ...scene.layers];
  }
  const bg = norm(scene.layers.find(isBg)?.fill ?? "#09090b");
  const bgRgb = rgba(bg)!.slice(0, 3);
  const ownLook = contrastRatio([255, 255, 255], bgRgb) >= contrastRatio([0, 0, 0], bgRgb) ? "dark" : "light";

  // Places.
  const found: Found[] = [];
  const order = (i: number) => [scene.layers[i].z ?? 0, i];
  const below = (i: number, j: number) => order(j)[0] < order(i)[0] || (order(j)[0] === order(i)[0] && j < i);
  scene.layers.forEach((l: Json, i: number) => {
    if (l.kind === "image" || l.kind === "video") return;
    const ps: [string, string][] = [];
    places(l, "", ps);
    for (const [p, c] of ps) {
      if (p.startsWith("/keyframes")) continue;
      const kind = kindOf(l, p);
      const r = rectOf(l);
      const area = kind === "fill" || kind === "box" ? Math.max(0, (r.x1 - r.x0) * (r.y1 - r.y0)) * (l.opacity ?? 1) : kind === "text" ? String(l.text ?? l.to ?? "").length * 0.0015 : 0.002;
      let behind: string | undefined;
      let overPic = picture;
      if (kind === "text") {
        if (l.kind === "text" && (rgba(l.background?.color ?? "")?.[3] ?? 0) >= 153) behind = `/layers/${i}/background/color`;
        else {
          const [cx, cy] = [(r.x0 + r.x1) / 2, (r.y0 + r.y1) / 2];
          for (let j = scene.layers.length - 1; j >= 0; j--) {
            const m = scene.layers[j];
            if (j === i || !below(i, j) || (m.opacity ?? 1) < 0.6) continue;
            const q = rectOf(m);
            if (cx < q.x0 || cx > q.x1 || cy < q.y0 || cy > q.y1) continue;
            if (m.kind === "image" || m.kind === "video") {
              overPic = true;
              break;
            }
            if (m.kind === "shape" && m.shape !== "line" && (rgba(m.fill ?? "")?.[3] ?? 0) >= 153 && !isBg(m)) {
              behind = `/layers/${j}/fill`;
              break;
            }
          }
        }
      }
      found.push({ layer: i, place: `/layers/${i}${p}`, color: norm(c), kind, big: (l.font_size ?? 0.05) >= 0.045 || l.kind === "counter", area, behind, picture: overPic });
    }
  });
  const colors = [...new Set(found.map((f) => f.color))];
  const by = (c: string) => found.filter((f) => f.color === c);
  const brandPrimary = t.brand?.colors?.primary ? opaque(t.brand.colors.primary) : null;
  const strong = [...new Set(colors.filter((c) => saturated(rgba(c)!) && opaque(c) !== opaque(bg) && by(c).reduce((a, f) => a + f.area, 0) < 0.25).map(opaque))];
  const weight = (o: string) => found.filter((f) => opaque(f.color) === o).reduce((a, f) => a + f.area + 0.01, 0);
  const accent = strong.find((s) => s === brandPrimary) ?? [...strong].sort((a, b) => weight(b) - weight(a))[0] ?? null;
  const accentSure = Boolean(accent && (accent === brandPrimary || strong.length === 1));
  const roles = new Map<string, [ColorRole, boolean, string]>();
  for (const c of colors.filter((x) => !by(x).some((f) => f.kind === "text"))) {
    const o = rgba(c)!;
    const area = by(c).reduce((a, f) => a + f.area, 0);
    const k = contrastRatio(seen(c, bgRgb), bgRgb);
    roles.set(
      c,
      picture
        ? ["keep", true, "Drawn over a picture, whose colours never change"]
        : by(c).every((f) => f.kind === "decor")
          ? ["keep", true, "An outline or shadow"]
          : opaque(c) === opaque(bg) && o[3] >= 242
            ? ["background", true, "The full-frame background"]
            : opaque(c) === accent
              ? ["accent", accentSure, accentSure ? "The only strong colour in the scene" : "The scene's main strong colour (it has others)"]
              : o[3] >= 153 && area >= 0.02 && k < 1.6
                ? ["panel", neutral(o), neutral(o) ? "A card close to the background" : "A tinted card close to the background"]
                : saturated(o)
                  ? ["keep", false, "A second strong colour"]
                  : neutral(o)
                    ? o[3] < 153
                      ? ["panel", true, "A see-through card or line"]
                      : k >= 4.5
                        ? ["text", true, "In the tone of the text"]
                        : ["secondary", area < 0.02, "A quiet mark"]
                    : ["keep", area < 0.02, "A tinted colour"],
    );
  }
  const textColors = colors.filter((x) => by(x).some((f) => f.kind === "text"));
  const onBackground = (x: Found) => !x.picture && (!x.behind || ["panel", "background"].includes(roles.get(norm(String(getAt(scene, x.behind))))?.[0] ?? ""));
  const mainText = textColors
    .filter((c) => neutral(rgba(c)!) && by(c).some((x) => x.kind === "text" && onBackground(x)))
    .map((c) => [c, contrastRatio(seen(c, bgRgb), bgRgb)] as const)
    .filter(([, k]) => k >= 4.5)
    .sort((a, b) => b[1] - a[1])[0]?.[0];
  for (const c of textColors) {
    const f = by(c).find((x) => x.kind === "text")!;
    const behindRole = f.behind ? roles.get(norm(String(getAt(scene, f.behind)))) : undefined;
    const o = rgba(c)!;
    let r: [ColorRole, boolean, string];
    if (picture || f.picture) r = ["keep", true, "On a picture, whose colours never change"];
    else if (behindRole?.[0] === "accent") r = ["on_accent", true, "Text on the accent"];
    else if (behindRole && behindRole[0] !== "panel" && behindRole[0] !== "background") r = ["keep", true, "Text on a colour that is kept, so it stays with it"];
    else if (opaque(c) === accent) r = ["accent", accentSure, "Text in the accent colour"];
    else if (!neutral(o)) r = ["keep", false, "Text in a colour of its own"];
    else if (c === mainText) r = ["text", true, "The scene's main text colour"];
    else if (contrastRatio(seen(c, bgRgb), bgRgb) < 3) r = ["secondary", false, "Faint text"];
    else r = ["secondary", true, "Quieter than the main text"];
    roles.set(c, r);
  }

  // The contrasting look and what each place becomes there.
  const look = ownLook === "dark" ? "light" : "dark";
  const pal: Record<string, string> = { ...PALETTES[look] };
  const cAccent = accent && Math.abs(hsl(rgba(accent)!).h - 25) < 60 ? "#2563eb" : "#e8590c";
  const a = rgba(cAccent)!;
  const under = rgba(pal.bg)!;
  const card = seen(pal.surface, under.slice(0, 3));
  const toward = look === "dark" ? [255, 255, 255] : [0, 0, 0];
  pal.on_accent = contrastRatio([255, 255, 255], a) >= 3 ? "#ffffff" : "#161412";
  pal.accent_text = readable(a, [under.slice(0, 3), card], toward, 4.5);
  pal.accent_big = readable(a, [under.slice(0, 3), card], toward, 3);
  const valueFor = (role: ColorRole, f: Found, c: string): string => {
    const sfx = alphaOf(c);
    switch (role) {
      case "keep":
        return c;
      case "background":
        return pal.bg + sfx;
      case "text":
        return pal.ink + sfx;
      case "secondary":
        return (f.kind === "text" ? pal.soft : pal.faint) + sfx;
      case "accent":
        return (f.kind === "text" ? (f.big ? pal.accent_big : pal.accent_text) : cAccent) + sfx;
      case "on_accent":
        return contrastRatio(rgba(c)!, a) >= 3 ? c : pal.on_accent + sfx;
      case "panel":
        return f.kind === "stroke" ? pal.edge : pal.surface;
    }
  };
  const ALL: ColorRole[] = ["background", "text", "secondary", "accent", "on_accent", "panel", "keep"];
  const proposals: ColorProposal[] = colors.map((c) => {
    const [role, sure, why] = f(roles.get(c));
    const sites: ColorSite[] = by(c).map((x) => ({
      place: x.place,
      kind: x.kind,
      layer: String(scene.layers[x.layer].id),
      big: x.big,
      ...(x.behind ? { behind: x.behind } : {}),
      overPicture: x.picture,
      contrast: Object.fromEntries(ALL.map((r) => [r, x.kind === "decor" ? c : valueFor(r, x, c)])) as Record<ColorRole, string>,
    }));
    const text = sites.some((s) => s.kind === "text");
    const offered: ColorRole[] = ["background", "text", "secondary", "accent", ...(text && (role === "on_accent" || sites.some((s) => s.behind)) ? (["on_accent"] as ColorRole[]) : []), ...(!text || role === "panel" ? (["panel"] as ColorRole[]) : []), "keep"];
    return { color: c, role, sure, why, area: Math.round(Math.min(1, by(c).reduce((s, x) => s + x.area, 0)) * 1000) / 1000, text, roles: offered, sites };
  });

  // Fields: the texts, pictures and numbers of the layers.
  const fields: ProposedField[] = [];
  scene.layers.forEach((l: Json, i: number) => {
    const base = { spoken: false, alsoSpoken: false, required: true, keep: true, scenes: [], why: "" };
    const id = `${slug(sceneId)}_${slug(String(l.id))}`;
    if (l.kind === "text" && typeof l.text === "string" && l.text.trim()) {
      const v = l.text.trim();
      const label = /^[A-Z0-9 &]+$/.test(v) && v.length <= 14;
      const len = [...v].length;
      fields.push({ ...base, id, label: humanize(String(l.id)), kind: "text", example: v, max: Math.max(len, Math.ceil(Math.max(len * 1.5, len + 10) / 5) * 5), keep: !label && /\p{L}/u.test(v), why: label ? "A heading of the design" : "", places: [`/layers/${i}/text`] });
    }
    if (l.kind === "image" && typeof l.src === "string") fields.push({ ...base, id, label: humanize(String(l.id)) === "Text" ? "Picture" : humanize(String(l.id)), kind: "image", example: l.src, places: [`/layers/${i}/src`] });
    if (l.kind === "counter" && typeof l.to === "number") fields.push({ ...base, id, label: humanize(String(l.id)) === "Text" ? "Number" : humanize(String(l.id)), kind: "number", example: l.to, max: Math.max(99, 10 ** String(Math.trunc(Math.abs(l.to))).length - 1), min: 0, places: [`/layers/${i}/to`] });
  });
  if (typeof scene.image === "string" && scene.image) fields.push({ id: `${slug(sceneId)}_picture`, label: "Picture", kind: "image", example: scene.image, spoken: false, alsoSpoken: false, required: true, keep: true, scenes: [], places: ["/image"] });

  const unsure = proposals.filter((c) => !c.sure && (c.text || c.area >= 0.02));
  const reasons = picture ? ["The scene is drawn over a picture or a clip, whose colours never change."] : unsure.map((c) => `Vimmer is not sure what ${c.color} is for (${c.why.toLowerCase()}).`);
  const texts = fields.filter((x) => x.kind === "text" && x.keep).map((x) => String(x.example));
  const firstText = texts.find((x) => x.trim().split(/\s+/).length >= 2) ?? texts[0];
  const stem = sceneId.replace(/[-_]?\d+$/, "").replace(/[-_]/g, " ");
  const name = (master ?? (stem && !stem.startsWith("scene") ? stem[0].toUpperCase() + stem.slice(1) : String(firstText ?? "My scene"))).slice(0, 40);
  const summary = (firstText ? `From “${projectName}”: ${firstText}` : `A scene from “${projectName}”.`).slice(0, 90);
  return {
    name,
    summary,
    sceneId,
    format: (t.resolution?.height ?? 0) > (t.resolution?.width ?? 1) ? "portrait" : "landscape",
    durationMs: scene.duration_ms,
    scene,
    fields,
    colors: proposals,
    adapt: reasons.length === 0,
    reasons,
    own: { look: ownLook, bg: opaque(bg), ...(accent ? { accent } : {}) },
    contrast: { look, bg: pal.bg, accent: cAccent, font: "Georgia" },
    ...(master ? { master: String(master) } : {}),
    ...(narration ? { narration } : {}),
    ...(addedBackground ? { addedBackground } : {}),
    picture,
    notes: master ? ["This scene is one of a scene master's scenes: the master's design is saved, with this scene's content as the example."] : [],
  };
};

const f = (r: [ColorRole, boolean, string] | undefined): [ColorRole, boolean, string] => r ?? ["keep", false, ""];

const getAt = (v: Json, pointer: string): unknown => {
  let at = v;
  for (const k of pointer.split("/").slice(1)) at = at?.[k];
  return at;
};

const TOKEN: Record<ColorRole, (kind: ColorSite["kind"], big: boolean) => string | null> = {
  background: () => "look.bg",
  text: () => "look.ink",
  secondary: (k) => (k === "text" ? "look.soft" : "look.faint"),
  accent: (k, big) => (k === "text" ? (big ? "look.accent_big" : "look.accent_text") : "accent_color"),
  on_accent: () => "look.on_accent",
  panel: (k) => (k === "stroke" ? "look.edge" : "look.surface"),
  keep: () => null,
};

/** Saves the proposal with the choices into the fake "My scenes" (as `scene_save::save`). */
export const fakeSaveScene = (p: SceneSaveProposal, c: SceneSaveChoices): SavedScene => {
  const name = (c.name?.trim() || p.name).slice(0, 40);
  const base = `my-${name.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "") || "scene"}`;
  let id = base;
  for (let n = 2; fakeMine.ids().includes(id); n++) id = `${base}-${n}`;
  const adapt = c.adapt ?? p.adapt;
  const scene: Json = structuredClone(p.scene);
  const setAt = (pointer: string, value: unknown) => {
    const keys = pointer.split("/").slice(1);
    let at = scene;
    for (const k of keys.slice(0, -1)) at = at?.[k];
    if (at) at[keys[keys.length - 1]] = value;
  };
  const slots: Json[] = [];
  for (const field of p.fields) {
    const keep = c.fields?.[field.id]?.keep ?? field.keep;
    if (!keep) continue;
    for (const place of field.places ?? []) setAt(place, `{{${field.id}}}`);
    slots.push({ id: field.id, label: c.fields?.[field.id]?.label ?? field.label, kind: field.kind, example: field.example, ...(field.max ? { max: field.max } : {}), ...(field.min !== undefined ? { min: field.min } : {}) });
  }
  const own: Record<string, string> = { bg: p.own.bg };
  let accent: string | null = null;
  if (adapt) {
    // As the shell: each role's most visible colour is the role, every other one a variant (`ink.2`).
    const nameOf = (tk: string) => (tk === "accent_color" ? "accent" : tk.slice(5));
    const mineOf = (tk: string, c: string) => (tk === "look.surface" || tk === "look.edge" ? c : opaque(c));
    const uses = new Map<string, Map<string, number>>();
    for (const col of p.colors) {
      const role = c.colors?.[col.color] ?? col.role;
      for (const s of col.sites) {
        const tk = s.kind === "decor" ? null : TOKEN[role](s.kind, s.big);
        if (!tk) continue;
        const m = uses.get(nameOf(tk)) ?? new Map<string, number>();
        m.set(mineOf(tk, col.color), (m.get(mineOf(tk, col.color)) ?? 0) + col.area + 0.0001);
        uses.set(nameOf(tk), m);
      }
    }
    const holder = new Map<string, string>();
    for (const [name, m] of uses)
      [...m].sort((a, b) => b[1] - a[1] || (a[0] < b[0] ? -1 : 1)).forEach(([mine], k) => {
        const key = k === 0 ? name : `${name}.${k + 1}`;
        if (k === 0 && name === "accent") accent = mine;
        else own[key] = mine;
        holder.set(`${name} ${mine}`, k === 0 && name === "accent" ? "accent_color" : `look.${key}`);
      });
    for (const col of p.colors) {
      const role = c.colors?.[col.color] ?? col.role;
      for (const s of col.sites) {
        const tk = s.kind === "decor" ? null : TOKEN[role](s.kind, s.big);
        if (!tk) continue;
        const ph = holder.get(`${nameOf(tk)} ${mineOf(tk, col.color)}`)!;
        const panel = tk === "look.surface" || tk === "look.edge";
        setAt(s.place, panel ? `{{${ph}}}` : `{{${ph}}}${alphaOf(col.color)}`);
      }
    }
    if (accent) {
      own.accent = accent;
      slots.push({ id: "accent_color", label: "Accent color", kind: "color", example: accent, hint: "Left empty: the video's own accent." });
    }
  }
  slots.push({ id: "narration", label: "Spoken line", kind: "text", example: "", max: 120, required: false, spoken: true, hint: "Optional. Left empty, the scene has no narration." });
  scene.narration = { voice: null, text: "{{narration}}" };
  scene.id = id;
  const meta = {
    id,
    name,
    summary: c.summary?.trim() || p.summary,
    description: `Saved from one of your videos. ${adapt ? "Its colours follow the video it joins." : "It keeps its own colours wherever it goes."}`,
    category: "My scenes",
    formats: [p.format],
    look: p.own.look,
    slots,
    ...(adapt ? { own_colors: own } : { fixed_colors: true }),
  };
  const still = structuredClone(p.scene);
  fakeMine.add({ meta, [p.format]: { scene, thumb: null, preview: null, still } });
  return {
    scene: {
      id: `my:${id}`,
      name,
      summary: meta.summary,
      description: meta.description,
      category: "My scenes",
      look: p.own.look,
      slots,
      formats: { [p.format]: { durationMs: p.durationMs, thumb: null, preview: null, still } },
      mine: true,
      ...(adapt ? {} : { fixedColors: true }),
      dir: "/",
    },
    fields: slots.filter((s) => !s.spoken && s.kind !== "color").length,
    adapt,
    notes: ["The picker draws this scene's picture from the scene itself. Render the video before saving a scene to give it a moving preview too."],
  };
};
