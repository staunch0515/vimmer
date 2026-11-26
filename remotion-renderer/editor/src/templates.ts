import type { Brand, Scene, SceneTemplate, VideoTimeline } from "../../src/types/timeline";
// Written by the Rust tests from `vimmer_dsl::template::CATALOG` (one source of truth): the
// templates, their params and limits. Regenerate: VIMMER_UPDATE_CATALOG=1 cargo test -p vimmer-dsl catalog
import catalogJson from "./template-catalog.json";

export type ParamSpec = {
  name: string;
  label: string;
  required: boolean;
  help: string;
} & (
  | { type: "text"; max_chars: number }
  | { type: "lines"; min_items: number; max_items: number; max_chars: number }
  | { type: "bool"; default: boolean }
);

export type TemplateInfo = {
  name: string;
  label: string;
  description: string;
  default_ms: number;
  params: ParamSpec[];
};

export const CATALOG = catalogJson as TemplateInfo[];

export const templateInfo = (name: string): TemplateInfo | undefined => CATALOG.find((t) => t.name === name);

/** Example params so an inserted template shows something right away. */
const SAMPLE: Record<string, SceneTemplate["params"]> = {
  intro: { title: "Your title here", subtitle: "A short subtitle" },
  outro: { cta: "Thanks for watching", lines: ["@yourhandle"] },
  title_card: { number: "01", title: "Section title" },
  quote: { quote: "A short, memorable quote.", author: "Someone" },
  list: { title: "Three things", items: ["First point", "Second point", "Third point"] },
};

/** A new scene made from template `name` (an unused id, the template's default length). */
export const templateScene = (name: string, timeline: VideoTimeline, params?: SceneTemplate["params"]): Scene => {
  const info = templateInfo(name);
  const ids = new Set(timeline.scenes.map((s) => s.id));
  let n = 1;
  while (ids.has(`${name.replace("_", "-")}-${n}`)) n += 1;
  return {
    id: `${name.replace("_", "-")}-${n}`,
    duration_ms: info?.default_ms ?? 4000,
    text: null,
    highlights: [],
    image: null,
    motion: "static",
    audio: null,
    template: { name, params: params ?? SAMPLE[name] ?? {} },
  };
};

/** Problems of a template's params, as the Rust expansion reports them (lengths, required). */
export const templateProblems = (tpl: SceneTemplate): string[] => {
  const info = templateInfo(tpl.name);
  if (!info) return [`Unknown template “${tpl.name}”.`];
  const out: string[] = [];
  const params = tpl.params ?? {};
  for (const key of Object.keys(params)) {
    if (!info.params.some((p) => p.name === key)) out.push(`Unknown param “${key}”.`);
  }
  for (const p of info.params) {
    const v = params[p.name];
    if (p.type === "text") {
      const s = v == null ? "" : String(v).trim();
      if (p.required && !s) out.push(`${p.label} is required.`);
      if ([...s].length > p.max_chars) out.push(`${p.label} is ${[...s].length} characters; the limit is ${p.max_chars}.`);
    } else if (p.type === "lines") {
      const list = Array.isArray(v) ? v : [];
      if (p.required && list.length === 0) out.push(`${p.label}: at least ${p.min_items} needed.`);
      if (list.length > p.max_items) out.push(`${p.label}: at most ${p.max_items}.`);
      list.forEach((l, i) => {
        if ([...l].length > p.max_chars) out.push(`${p.label} ${i + 1} is longer than ${p.max_chars} characters.`);
        if (!l.trim()) out.push(`${p.label} ${i + 1} is empty.`);
      });
    }
  }
  return out;
};

// Template scenes are previewed expanded through the resolved timeline (resolve.ts): the
// resolution expands them with the Rust code the renderer uses.

/** Parses a brand file (the `brand` object on its own). */
export const parseBrand = (text: string): Brand => {
  const v: unknown = JSON.parse(text);
  if (!v || typeof v !== "object" || Array.isArray(v)) throw new Error("A brand file is a JSON object.");
  const b = v as Record<string, unknown>;
  if ("fps" in b || "scenes" in b) throw new Error("This is a timeline, not a brand file.");
  for (const key of Object.keys(b)) {
    if (!["colors", "fonts", "logo", "text_style"].includes(key)) throw new Error(`Unknown brand field “${key}”.`);
  }
  return b as Brand;
};
