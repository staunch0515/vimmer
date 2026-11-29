// "Save as template" in the mocked desktop shell (fake.ts, app-dev.tsx): a small stand-in for the
// shell's proposal (vimmer-storyboard `template_save`), enough to drive the review screen and the
// gallery with made-up projects. The real rules (dedup, labels, limits from the box, colours,
// scenes laid out alike, numbering) are the Rust ones; this mock only knows texts, narration,
// pictures, clips and the instances of a scene master.
import type { ProposedField, ProposedGroup, ProposedScene, TemplateChoices, TemplateGroup, TemplateInfo, TemplateProposal, TemplateSlot } from "./types";

type Json = Record<string, unknown>;

const limit = (n: number) => Math.max(n, Math.ceil(Math.max(n * 1.5, n + 10) / 5) * 5);
const words = (id: string) => id.replace(/[-_]+/g, " ").replace(/\d+$/, "").trim();
const cap = (s: string) => s.charAt(0).toUpperCase() + s.slice(1);
const slug = (s: string) => s.toLowerCase().replace(/[^a-z0-9]+/g, "_").replace(/^_+|_+$/g, "") || "x";

/** The mock's proposal for a timeline. */
export const fakePropose = (timelineJson: string, projectName: string): TemplateProposal => {
  const tl = JSON.parse(timelineJson) as Json;
  const scenes = (tl.scenes as Json[]) ?? [];
  const masters = (((tl.components as Json | undefined)?.scenes as Json[]) ?? []);
  const res = tl.resolution as { width: number; height: number };
  const fields: ProposedField[] = [];
  const groups: ProposedGroup[] = [];
  const counts = new Map<string, number>();
  const sceneProps: ProposedScene[] = scenes.map((s, i) => {
    const m = s.master as string | undefined;
    if (m) counts.set(m, (counts.get(m) ?? 0) + 1);
    const masterName = (masters.find((x) => x.id === m)?.name as string | undefined) ?? cap(words(m ?? ""));
    const own = words(String(s.id));
    return {
      index: i,
      id: String(s.id),
      label: m ? `${masterName} ${counts.get(m)}` : own && !/^scene$/i.test(own) ? cap(own) : `Scene ${i + 1}`,
      durationMs: Number(s.duration_ms ?? 5000),
      canBeOptional: false,
      optional: false,
    };
  });
  const byText = new Map<string, ProposedField>();
  const add = (f: Omit<ProposedField, "required" | "scenes" | "alsoSpoken"> & { alsoSpoken?: boolean }) => {
    const key = `${f.kind}:${f.example}`;
    const same = !f.group ? byText.get(key) ?? (f.kind === "text" ? byText.get(`text:${f.example}`) : undefined) : undefined;
    if (same && f.scene !== undefined) {
      same.places = [...(same.places ?? []), ...(f.places ?? [])];
      if (!same.scenes.includes(f.scene)) same.scenes.push(f.scene);
      if (f.spoken && !same.spoken) same.alsoSpoken = true;
      same.why = same.scenes.length > 1 ? `Shown in ${same.scenes.length} scenes` : "Shown and spoken";
      return;
    }
    const field: ProposedField = { required: true, alsoSpoken: false, ...f, scenes: f.scene === undefined ? [] : [f.scene] };
    fields.push(field);
    if (!f.group) byText.set(key, field);
  };
  const instances = new Map<string, number[]>();
  scenes.forEach((s, i) => {
    if (typeof s.master === "string") instances.set(s.master, [...(instances.get(s.master) ?? []), i]);
  });
  for (const [m, list] of instances) {
    if (list.length < 2) continue;
    const id = slug(m);
    const p = sceneProps[list[0]];
    const item = p.label.replace(/\s+\d+$/, "").toLowerCase();
    groups.push({ id, label: `${cap(item)}s`, item, scenes: list.map((i) => [i]), count: list.length, min: 2, max: Math.min(list.length * 2, list.length + 3), source: "master", keep: true });
    list.forEach((i, k) => {
      sceneProps[i].group = id;
      sceneProps[i].item = k + 1;
    });
  }
  scenes.forEach((s, i) => {
    const label = sceneProps[i].label;
    const g = sceneProps[i].group;
    const item = sceneProps[i].item;
    if (typeof s.master === "string") {
      const master = masters.find((x) => x.id === s.master);
      const values = (s.values as Json | undefined) ?? {};
      for (const slot of ((master?.slots as Json[]) ?? [])) {
        const sid = String(slot.id);
        const v = values[sid] ?? slot.example;
        if (v === undefined || v === "" || (typeof v === "string" && /\{\{|\[\[/.test(v))) continue;
        const kind = slot.kind as ProposedField["kind"];
        const spoken = !!slot.spoken;
        add({
          id: g ? `${g}_${item}_${slug(sid)}` : `${slug(String(s.id))}_${slug(sid)}`,
          label: spoken ? `Voice: ${label.toLowerCase()}` : `${label}: ${String(slot.label ?? sid)}`,
          kind,
          example: v as string | number,
          max: kind === "text" ? Number(slot.max ?? limit([...String(v)].length)) : (slot.max as number | undefined),
          spoken,
          keep: true,
          scene: i,
          group: g,
          item,
          position: g ? `slot:${sid}` : undefined,
          places: [`/scenes/${i}/values/${sid}`],
        });
      }
      return;
    }
    const text = s.text as string | undefined;
    if (text?.trim()) add({ id: `${slug(String(s.id))}_text`, label: `${label}: Text`, kind: "text", example: text.trim(), max: limit([...text.trim()].length), spoken: false, keep: true, scene: i, places: [`/scenes/${i}/text`] });
    const said = (s.narration as Json | undefined)?.text as string | undefined;
    if (said?.trim()) add({ id: `voice_${slug(String(s.id))}`, label: `Voice: ${label.toLowerCase()}`, kind: "text", example: said.trim(), max: limit([...said].length), spoken: true, keep: true, scene: i, places: [`/scenes/${i}/narration/text`] });
    if (typeof s.image === "string" && s.image) add({ id: `${slug(String(s.id))}_picture`, label: `${label}: Picture`, kind: "image", example: s.image, spoken: false, keep: true, scene: i, places: [`/scenes/${i}/image`] });
    ((s.layers as Json[]) ?? []).forEach((l, k) => {
      if (l.kind === "text" && typeof l.text === "string" && l.text.trim() && !/\{\{|\[\[/.test(l.text)) {
        const name = cap(words(String(l.id))) || "Text";
        const caps = l.text === l.text.toUpperCase() && /[A-Z]/.test(l.text) && l.text.length <= 14;
        add({ id: `${slug(String(s.id))}_${slug(String(l.id))}`, label: `${label}: ${name}`, kind: "text", example: l.text.trim(), max: limit([...l.text].length), spoken: false, keep: !caps, why: caps ? "A heading of the design" : undefined, scene: i, places: [`/scenes/${i}/layers/${k}/text`] });
      }
      if ((l.kind === "image" || l.kind === "video") && typeof l.src === "string") {
        add({ id: `${slug(String(s.id))}_${slug(String(l.id))}`, label: `${label}: ${l.kind === "video" ? "Clip" : "Picture"}`, kind: l.kind as "image" | "video", example: l.src, spoken: false, keep: true, scene: i, places: [`/scenes/${i}/layers/${k}/src`] });
      }
    });
  });
  // The middle scenes with fields of their own may be left out.
  for (const s of sceneProps) {
    if (s.group || s.index === 0 || s.index === scenes.length - 1) continue;
    s.canBeOptional = fields.some((f) => f.keep && !f.group && f.scenes.length === 1 && f.scene === s.index);
  }
  const total = sceneProps.reduce((n, s) => n + s.durationMs, 0);
  return {
    name: projectName,
    description: `A ${res.height > res.width ? "vertical" : "landscape"} video of ${scenes.length} scenes (about ${Math.round(total / 1000)} s).`,
    summary: `Your own ${scenes.length} scenes${groups[0] ? `, with ${groups[0].min} to ${groups[0].max} ${groups[0].label.toLowerCase()}` : ""}.`,
    goodFor: ["My videos"],
    guidance: "Write in the language and tone of the examples.",
    orientation: res.height > res.width ? "portrait" : "landscape",
    durationS: Math.max(1, Math.round(total / 1000)),
    limits: "",
    posterMs: Math.round((sceneProps[0]?.durationMs ?? 4000) * 0.6),
    scenes: sceneProps,
    fields,
    groups,
    notes: [],
  };
};

const setAt = (root: unknown, pointer: string, value: unknown) => {
  const parts = pointer.split("/").slice(1);
  let at = root as Json;
  for (const p of parts.slice(0, -1)) {
    if (at[p] === undefined || at[p] === null) at[p] = {};
    at = at[p] as Json;
  }
  at[parts[parts.length - 1]] = value;
};

/** The mock's template from a proposal and the user's choices: kept fields become slots with a
 *  placeholder where they are; a repeated part gets copies of its items up to its most. */
export const fakeBuild = (timelineJson: string, p: TemplateProposal, c: TemplateChoices, id: string): { info: TemplateInfo; timeline: unknown } => {
  const tl = JSON.parse(timelineJson) as Json;
  const kept = p.fields.filter((f) => c.fields?.[f.id]?.keep ?? f.keep);
  const label = (f: ProposedField) => c.fields?.[f.id]?.label ?? f.label;
  const max = (f: ProposedField) => c.fields?.[f.id]?.max ?? f.max;
  const slotOf = (f: ProposedField, sid = f.id, lab = label(f), example = f.example): TemplateSlot =>
    ({ id: sid, label: lab, kind: f.kind, example, ...(f.kind === "text" || f.kind === "number" ? { max: max(f) } : {}), ...(f.spoken ? { spoken: true } : {}) }) as TemplateSlot;
  for (const f of kept) for (const place of f.places ?? []) setAt(tl, place, `{{${f.id}}}`);
  const groupSlots = new Map<string, TemplateSlot[]>();
  const groups: TemplateGroup[] = [];
  const scenes = tl.scenes as Json[];
  const extra: { after: number; scenes: Json[] }[] = [];
  for (const g of p.groups) {
    const choice = c.groups?.[g.id];
    const own = kept.filter((f) => f.group === g.id);
    if (!(choice?.keep ?? g.keep) || own.length === 0) continue;
    const slots: TemplateSlot[] = [];
    groupSlots.set(g.id, slots);
    const most = choice?.max ?? g.max;
    const items: string[][] = [];
    for (let k = 1; k <= most; k++) {
      const from = ((k - 1) % g.count) + 1;
      const fs = own.filter((f) => f.item === from);
      const ids = fs.map((f) => (k === from ? f.id : f.id.replace(`${g.id}_${from}_`, `${g.id}_${k}_`)));
      fs.forEach((f, j) => slots.push(slotOf(f, ids[j], label(f).replace(String(from), String(k)))));
      items.push(ids);
      if (k <= g.count) {
        for (const s of g.scenes[k - 1]) scenes[s]["$item"] = `${g.id}.${k}`;
      } else {
        const src = JSON.stringify(scenes[g.scenes[from - 1][0]]);
        const copy = JSON.parse(fs.reduce((t, f, j) => t.split(`{{${f.id}}}`).join(`{{${ids[j]}}}`), src)) as Json;
        copy.id = `${String(copy.id).replace(/-?\d+$/, "")}-${k}`;
        copy["$item"] = `${g.id}.${k}`;
        extra.push({ after: g.scenes[g.scenes.length - 1][0], scenes: [copy] });
      }
    }
    groups.push({ id: g.id, label: g.label, item: g.item, min: choice?.min ?? g.min, items, ...(most > g.count ? { sample: g.count } : {}) });
  }
  for (const e of [...extra].reverse()) scenes.splice(e.after + 1, 0, ...e.scenes);
  // The form's order: the video's, a repeated part where its first item is.
  const slots: TemplateSlot[] = [];
  for (const f of kept) {
    const items = f.group ? groupSlots.get(f.group) : undefined;
    if (items) {
      if (f.item === 1 && !slots.includes(items[0])) slots.push(...items);
      continue;
    }
    slots.push(slotOf(f));
  }
  for (const s of p.scenes) {
    if ((c.optional ?? []).includes(s.id) && s.canBeOptional) {
      const own = kept.filter((f) => !f.group && f.scenes.length === 1 && f.scene === s.index).map((f) => f.id);
      if (own.length === 0) continue;
      const gid = `opt_${slug(s.id)}`;
      scenes[s.index]["$item"] = `${gid}.1`;
      groups.push({ id: gid, label: s.label, item: "scene", min: 0, items: [own] });
    }
  }
  const name = c.name?.trim() || p.name;
  const info: TemplateInfo = {
    id: `my:${id}`,
    name,
    description: c.description ?? p.description,
    orientation: p.orientation,
    durationS: c.durationS ?? p.durationS,
    slots,
    summary: c.summary ?? p.summary,
    goodFor: p.goodFor,
    scenes: scenes.length,
    groups,
    minScenes: scenes.length - groups.reduce((n, g) => n + (g.items.length - (g.min ?? 1)), 0),
    thumb: null,
    preview: null,
    mine: true,
  };
  return { info, timeline: tl };
};
