// What the animations are drawn from: timing curves, words that come up as they are said, and the
// little world they share (eyes, phones, coins, presents…). Everything is drawn on a stage of
// 1920 × 1080 and depends on the time alone, so a frame always looks the same.
import React, { createContext, useContext } from "react";
import { Img } from "remotion";
import { AssetUrlContext, resolveAsset } from "../assets";
import { em, fit, chunks, rowsOf, type Chunk } from "./text";

export const INK = "#10201a", PAPER = "#f4f3ee", GREEN = "#0f5a41", LIME = "#c9f26b", CORAL = "#ff5b41", SUN = "#ffcf3f", NIGHT = "#0b1613", SKY = "#bfe0ff", PINK = "#ffd3c7", MINT = "#1f8a5f";
export const FontContext = createContext("'Avenir Next', sans-serif");
/** How wide words may be: less than the stage where an upright picture shows only its middle. */
export const RoomContext = createContext(1720);

/** What a scene is given: its own time in seconds, the words and pictures of its slots ("": none),
 *  whether its audience wears graduation caps, and whether its stage is upright (1080 × 1920; only
 *  for the ones marked `tall` in the catalogue). `up`: the others in an upright picture. Their stage
 *  stays 1920 wide, and there is room above and below it: at a zoom of 1 from -1166 to 2246. */
export type SceneProps = { t: number; x: string[]; pics: string[]; caps: boolean; tall?: boolean; up?: boolean };

export const cl = (t: number, a: number, b: number) => Math.min(1, Math.max(0, (t - a) / (b - a)));
export const out = (p: number) => 1 - Math.pow(1 - p, 4);
export const io = (p: number) => (p < 0.5 ? 8 * p ** 4 : 1 - Math.pow(-2 * p + 2, 4) / 2);
export const mix = (a: number, b: number, p: number) => a + (b - a) * p;
/** Springy arrival: 0 → 1 with a small overshoot. */
export const pop = (t: number, a: number, k = 9, w = 13) => (t < a ? 0 : 1 - Math.exp(-k * (t - a)) * Math.cos(w * (t - a)));
export const rnd = (i: number, s = 1) => {
  const v = Math.sin(i * 127.1 + s * 311.7) * 43758.5453;
  return v - Math.floor(v);
};
export const abs = (x: number, y: number, w: number, h: number): React.CSSProperties => ({ position: "absolute", left: x, top: y, width: w, height: h });
export const fill: React.CSSProperties = { position: "absolute", inset: 0 };
/** A ground that also fills a frame taller or wider than the stage. */
export const Ground: React.FC<{ c: string; children?: React.ReactNode; style?: React.CSSProperties }> = ({ c, children, style }) => (
  <div style={{ ...fill, ...style }}>
    <div style={{ position: "absolute", left: -1920, top: -3240, width: 5760, height: 7560, background: c }} />
    {children}
  </div>
);
export const useTxt = () => {
  const font = useContext(FontContext);
  return (size: number, color = INK, weight = 800): React.CSSProperties => ({ fontFamily: font, fontWeight: weight, fontSize: size, letterSpacing: "-0.01em", lineHeight: 1.12, color, whiteSpace: "nowrap" });
};
/** A picture: one of the project's files, or by its number one of those that come with Vimmer. */
export const P: React.FC<{ n: string; small?: boolean; z?: number; style?: React.CSSProperties }> = ({ n, small, z = 1, style }) => {
  const url = useContext(AssetUrlContext);
  const file = /^\d+$/.test(n) ? `assets/animation/${small ? "s" : ""}${n}.jpg` : n;
  return <Img src={resolveAsset(file, url)} style={{ width: "100%", height: "100%", objectFit: "cover", transform: `scale(${z})`, display: "block", ...style }} />;
};

/** Two eyes; look = where the pupils point (-1..1), lid = 0 open … 1 shut. */
export const Eyes: React.FC<{ x: number; y: number; s: number; lx: number; ly: number; lid?: number; shadow?: boolean }> = ({ x, y, s, lx, ly, lid = 0, shadow }) => (
  <div style={{ position: "absolute", left: x - s * 1.08, top: y - s * 0.62, width: s * 2.16, height: s * 1.24, filter: shadow ? `drop-shadow(0 ${s * 0.1}px ${s * 0.16}px rgba(0,0,0,.28))` : undefined }}>
    {[0, 1].map((i) => (
      <div key={i} style={{ ...abs(i * s * 1.1, s * 0.62 * lid, s * 1.06, s * 1.24 * (1 - lid) + s * 0.07 * lid), background: "#fff", borderRadius: "50%", overflow: "hidden", boxShadow: `inset 0 0 0 ${s * 0.045}px ${INK}` }}>
        <div style={{ ...abs(s * 0.53 - s * 0.29 + lx * s * 0.23, s * 0.62 * (1 - lid) - s * 0.29 + ly * s * 0.3, s * 0.58, s * 0.58), background: INK, borderRadius: "50%" }}>
          <div style={{ ...abs(s * 0.3, s * 0.09, s * 0.17, s * 0.17), background: "#fff", borderRadius: "50%" }} />
        </div>
      </div>
    ))}
  </div>
);
/** The customer: the eyes with the red glasses. */
export const Customer: React.FC<{ x: number; y: number; s: number; lx: number; ly: number; lid?: number; tilt?: number }> = ({ x, y, s, lx, ly, lid = 0, tilt = 0 }) => (
  <div style={{ position: "absolute", left: x, top: y, width: 0, height: 0, transform: `rotate(${tilt}deg)` }}>
    <Eyes x={0} y={0} s={s} lx={lx} ly={ly} lid={lid} />
    <svg width={s * 3} height={s * 2} viewBox="-150 -100 300 200" style={{ position: "absolute", left: -s * 1.5, top: -s, overflow: "visible" }}>
      <g fill="none" stroke="#c8202f" strokeWidth="13" strokeLinecap="round"><circle cx="-55" cy="0" r="69" /><circle cx="55" cy="0" r="69" /><path d="M-122-14-146-30M122-14 146-30" /></g>
    </svg>
  </div>
);
export const Cross: React.FC<{ s: number; p: number; bg?: string; fg?: string }> = ({ s, p, bg = CORAL, fg = "#fff" }) => (
  <svg width={s} height={s} viewBox="0 0 100 100" style={{ transform: `scale(${p}) rotate(${(1 - p) * -90}deg)`, flex: "none", display: "block" }}>
    <circle cx="50" cy="50" r="50" fill={bg} /><path d="M31 31 69 69M69 31 31 69" stroke={fg} strokeWidth="12" strokeLinecap="round" />
  </svg>
);
export const Tick: React.FC<{ s: number; p: number; bg?: string; fg?: string }> = ({ s, p, bg = MINT, fg = "#fff" }) => (
  <svg width={s} height={s} viewBox="0 0 100 100" style={{ transform: `scale(${p}) rotate(${(1 - p) * -60}deg)`, flex: "none", display: "block" }}>
    <circle cx="50" cy="50" r="50" fill={bg} /><path d="m28 52 16 16 29-34" stroke={fg} strokeWidth="12" fill="none" strokeLinecap="round" strokeLinejoin="round" />
  </svg>
);

const Rise: React.FC<{ p: number; children: React.ReactNode }> = ({ p, children }) => (
  <span style={{ position: "relative", display: "inline-block", overflow: "hidden", padding: "0 .05em .2em", margin: "0 -.05em -.2em" }}>
    <span style={{ display: "inline-block", transform: `translateY(${(1 - p) * 125}%)` }}>{children}</span>
  </span>
);
/** When each chunk of a line comes up: `at` is the time of the first, or from the first word to
 *  the last one's end, shared by how long the chunks are. */
const times = (list: Chunk[], at: [number, number]): number[] => {
  const all = list.reduce((n, c) => n + em(c.text), 0) || 1;
  let n = 0;
  return list.map((c) => {
    const t = at[0] + ((at[1] - at[0]) * n) / all;
    n += em(c.text);
    return t;
  });
};
type SayProps = { t: number; text: string; at: [number, number]; size: number; color?: string; x?: number; y: number; align?: "center" | "left"; max?: number; mark?: string; markAt?: number; how?: "mark" | "strike"; rows?: number; grow?: "up" | "down" };
/** Words that come up one by one as they are said. What stands between *stars* gets a marker
 *  stroke, or is struck out. With `rows` they may stand in two, the second one below or, with
 *  `grow` "up", the first one above. */
export const Say: React.FC<SayProps> = ({ t, text, at, size: most, color = INK, x = 0, y, align = "center", max, mark = SUN, markAt, how = "mark", rows: most2 = 1, grow = "down" }) => {
  const txt = useTxt(), room = useContext(RoomContext);
  const list = chunks(text), when = times(list, at);
  if (!list.length) return null;
  const { size, rows } = rowsOf(text, most, max ?? (align === "center" ? room : 1920 - x - 100), most2), lift = grow === "up" ? (rows.length - 1) * most * 1.2 : 0;
  return (
    <div style={{ position: "absolute", left: x, right: align === "center" ? -x : undefined, top: y + (most - size) * 0.56 - lift, ...txt(size, color) }}>
      {rows.map((row, r) => <div key={r} style={{ display: "flex", justifyContent: align === "center" ? "center" : "flex-start", marginTop: r ? size * 0.08 : 0 }}>{row.map((c, n) => {
        const i = (r ? rows[0].length : 0) + n;
        const p = out(cl(t, when[i] - 0.06, when[i] + 0.3)), on = markAt ?? when[i] + 0.3;
        return (
          <span key={i} style={{ position: "relative", display: "inline-block", marginLeft: c.gap && n ? "0.26em" : 0 }}>
            {c.mark && how === "mark" && <span style={{ position: "absolute", left: -size * 0.08, right: -size * 0.08, top: -size * 0.05, bottom: size * 0.14, background: mark, borderRadius: size * 0.14, transform: `scaleX(${io(cl(t, on, on + 0.35))})`, transformOrigin: "left" }} />}
            <Rise p={p}>{c.text}</Rise>
            {c.mark && how === "strike" && <span style={{ position: "absolute", left: -size * 0.08, right: -size * 0.08, top: size * 0.6, height: size * 0.13, background: CORAL, borderRadius: size, transform: `scaleX(${io(cl(t, on, on + 0.3))})`, transformOrigin: "left" }} />}
          </span>
        );
      })}</div>)}
    </div>
  );
};
/** The verdict over a scene, with its cross. */
export const Stamp: React.FC<{ t: number; at: number; text: string; color: string; y?: number; size?: number; max?: number; cross?: [string, string] }> = ({ t, at, text, color, y = 540, size: most = 168, max = 1500, cross }) => {
  const txt = useTxt(), room = useContext(RoomContext);
  if (t < at - 0.02 || !text) return null;
  // With its cross it stays inside what an upright picture shows.
  const size = room < 1720 ? Math.min(fit(text, most, max), (room * 0.96) / (em(text) + 0.86)) : fit(text, most, max);
  return (
    <div style={{ position: "absolute", left: 0, right: 0, top: y - size * 0.62, display: "flex", justifyContent: "center", alignItems: "center", ...txt(size, color) }}>
      {chunks(text).map((c, i) => <span key={i} style={{ marginLeft: c.gap ? "0.26em" : 0 }}><Rise p={out(cl(t, at + i * 0.05, at + 0.4 + i * 0.05))}>{c.text}</Rise></span>)}
      <div style={{ marginLeft: size * 0.24 }}><Cross s={size * 0.62} p={pop(t, at + 0.2)} bg={cross?.[0]} fg={cross?.[1]} /></div>
    </div>
  );
};
/** The headline of an argument, with its tick. */
export const Win: React.FC<{ t: number; at: number; text: string; color?: string; y?: number; bg?: string; fg?: string; up?: boolean }> = ({ t, at, text, color = INK, y = 66, bg, fg, up }) => {
  const txt = useTxt();
  if (!text) return null;
  // Upright: larger, in two rows when that helps, and the rows grow into the room above.
  const { size, rows } = rowsOf(text, up ? 250 : 178, 1500, up ? 2 : 1);
  if (up) {
    return (
      <div style={{ position: "absolute", left: 0, right: 0, bottom: 1080 - y - 150, display: "flex", flexDirection: "column", alignItems: "center", gap: size * 0.08, ...txt(size, color) }}>
        {rows.map((row, r) => (
          <div key={r} style={{ display: "flex", alignItems: "center" }}>
            {row.map((c, n) => {
              const i = (r ? rows[0].length : 0) + n;
              return <span key={i} style={{ marginLeft: c.gap && n ? "0.26em" : 0 }}><Rise p={out(cl(t, at + i * 0.16, at + 0.4 + i * 0.16))}>{c.text}</Rise></span>;
            })}
            {r === rows.length - 1 && <div style={{ marginLeft: 40 }}><Tick s={size * 0.72} p={pop(t, at + 0.5)} bg={bg} fg={fg} /></div>}
          </div>
        ))}
      </div>
    );
  }
  return (
    <div style={{ position: "absolute", left: 0, right: 0, top: y + (178 - size) * 0.56, display: "flex", justifyContent: "center", alignItems: "center", ...txt(size, color) }}>
      {chunks(text).map((c, i) => <span key={i} style={{ marginLeft: c.gap ? "0.26em" : 0 }}><Rise p={out(cl(t, at + i * 0.16, at + 0.4 + i * 0.16))}>{c.text}</Rise></span>)}
      <div style={{ marginLeft: 40 }}><Tick s={size * 0.72} p={pop(t, at + 0.5)} bg={bg} fg={fg} /></div>
    </div>
  );
};
export const Bar: React.FC<{ x: number; y: number; w: number; h?: number; c?: string }> = ({ x, y, w, h = 22, c = "#d9dad3" }) => <div style={{ ...abs(x, y, w, h), background: c, borderRadius: h / 2 }} />;
export const Dots: React.FC = () => <>{[0, 1, 2].map((i) => <div key={i} style={{ ...abs(34 + i * 32, 30, 18, 18), borderRadius: 9, background: ["#ff6a5a", "#ffc53d", "#46c46a"][i] }} />)}</>;
export const Thumb: React.FC<{ x: number; y: number; s: number; tone: string }> = ({ x, y, s, tone }) => (
  <svg width={190 * s} height={420 * s} viewBox="0 0 190 420" style={{ position: "absolute", left: x - 80 * s, top: y - 50 * s, transform: "rotate(-24deg)", transformOrigin: `${80 * s}px ${50 * s}px`, filter: `drop-shadow(0 ${16 * s}px ${18 * s}px rgba(0,0,0,.35))`, overflow: "visible" }}>
    <path d="M28 78C28 28 54 4 84 4s56 26 58 76c1 34-6 52 2 92 10 52 34 90 40 248H22c-6-120 10-190 8-242-1-36-2-62-2-100Z" fill={tone} />
    <path d="M52 62c0-30 14-44 33-44s33 15 34 44c0 22-8 36-34 36S52 84 52 62Z" fill="#fff" opacity=".5" />
    <path d="M52 176q32 14 70 0M56 192q30 11 62 0" stroke="#000" opacity=".13" strokeWidth="5" fill="none" strokeLinecap="round" />
  </svg>
);
export const Bot: React.FC<{ s: number; blink?: boolean; tilt?: number }> = ({ s, blink, tilt = 0 }) => (
  <svg width={s} height={s} viewBox="0 0 200 200" style={{ overflow: "visible", transform: `rotate(${tilt}deg)`, display: "block" }}>
    <path d="M100 42V14" stroke="#dfe8e2" strokeWidth="9" strokeLinecap="round" /><circle cx="100" cy="12" r="12" fill={CORAL} />
    <rect x="6" y="88" width="22" height="48" rx="9" fill="#9fb2a7" /><rect x="172" y="88" width="22" height="48" rx="9" fill="#9fb2a7" />
    <rect x="22" y="42" width="156" height="138" rx="40" fill="#eef4ef" /><rect x="40" y="70" width="120" height="66" rx="30" fill={NIGHT} />
    {[72, 128].map((x) => <rect key={x} x={x - 11} y={blink ? 100 : 89} width="22" height={blink ? 6 : 28} rx={blink ? 3 : 11} fill={LIME} />)}
    <path d="M78 156h44" stroke="#9fb2a7" strokeWidth="8" strokeLinecap="round" />
  </svg>
);
export const Cap: React.FC<{ x: number; y: number; s: number; swing?: number; c?: string; d?: string }> = ({ x, y, s, swing = 0, c = GREEN, d = "#0c3d2c" }) => (
  <svg width={s} height={s * 0.7} viewBox="0 0 200 140" style={{ position: "absolute", left: x - s / 2, top: y - s * 0.62, overflow: "visible" }}>
    <path d="M52 62v36c0 14 96 14 96 0V62Z" fill={d} /><path d="M100 10 196 52 100 94 4 52Z" fill={c} stroke={d} strokeWidth="4" strokeLinejoin="round" />
    <g transform={`rotate(${swing} 100 52)`}><path d="M100 52 168 66v40" stroke={SUN} strokeWidth="6" fill="none" strokeLinecap="round" strokeLinejoin="round" /><path d="M160 104h16l4 26h-24Z" fill={SUN} /></g>
  </svg>
);
export const Gift: React.FC<{ s: number; c?: string; r?: string }> = ({ s, c = SUN, r = CORAL }) => (
  <svg width={s} height={s} viewBox="0 0 200 200" style={{ display: "block", overflow: "visible" }}>
    <path d="M100 62C60 62 40 40 52 22s44 0 48 40c4-40 36-58 48-40s-8 40-48 40Z" fill="none" stroke={r} strokeWidth="13" strokeLinejoin="round" />
    <rect x="22" y="92" width="156" height="98" rx="12" fill={c} /><rect x="10" y="60" width="180" height="42" rx="12" fill={c} /><path d="M10 96h180v6a12 12 0 0 1-12 12H22a12 12 0 0 1-12-12Z" fill="#000" opacity=".10" /><rect x="84" y="60" width="32" height="130" fill={r} />
  </svg>
);
export const Confetti: React.FC<{ t: number; at: number; x: number; y: number; n?: number }> = ({ t, at, x, y, n = 70 }) => {
  const q = t - at;
  if (q < 0 || q > 2.6) return null;
  return (
    <>
      {Array.from({ length: n }, (_, i) => {
        const a = -Math.PI / 2 + (rnd(i, 21) - 0.5) * 2.5, v = 900 + 900 * rnd(i, 22), k = 1 - Math.exp(-2.2 * q);
        return <div key={i} style={{ position: "absolute", left: x + ((Math.cos(a) * v * k) / 2.2) * 1.5, top: y + ((Math.sin(a) * v * k) / 2.2) * 1.5 + 420 * q * q, width: 16 + 14 * rnd(i, 23), height: 12 + 10 * rnd(i, 24), borderRadius: i % 3 ? 4 : 20, background: [SUN, CORAL, LIME, "#fff", "#7db8ff"][i % 5], transform: `rotate(${q * 500 * (rnd(i, 25) - 0.5) + i * 40}deg) scaleY(${Math.cos(q * 9 + i)})` }} />;
      })}
    </>
  );
};
export const Tap: React.FC<{ t: number; at: number; x: number; y: number; c?: string }> = ({ t, at, x, y, c = "rgba(16,32,26,.5)" }) => {
  const q = t - at;
  return q < 0 || q > 0.5 ? null : <div style={{ position: "absolute", left: x - 90, top: y - 90, width: 180, height: 180, borderRadius: "50%", border: `${12 * (1 - q * 2)}px solid ${c}`, transform: `scale(${0.2 + 1.1 * out(q * 2)})` }} />;
};
/** The mark and the name of whoever speaks. */
export const Logo: React.FC<{ t: number; at: number; y: number; w: number; mark: string; name: string }> = ({ t, at, y, w, mark, name }) => {
  const txt = useTxt();
  if (t < at) return null;
  return (
    <div style={{ position: "absolute", left: 0, right: 0, top: y, height: w * 0.2, display: "flex", justifyContent: "center", alignItems: "center", gap: w * 0.045, transform: `scale(${pop(t, at)})` }}>
      {mark && <div style={{ width: w * 0.2, height: w * 0.2 }}><P n={mark} style={{ objectFit: "contain" }} /></div>}
      {name && <span style={txt(fit(name, w * 0.142, w * (mark ? 0.95 : 1.2)), "#111729")}>{name}</span>}
    </div>
  );
};

const RATIO = 2532 / 1170;
/** A phone. What it shows is placed in % of its screen. */
export const Phone: React.FC<{ x: number; y: number; w: number; tilt?: number; children: React.ReactNode; bg?: string }> = ({ x, y, w, tilt = 0, children, bg = "#fff" }) => (
  <div style={{ position: "absolute", left: x - w / 2 - w * 0.035, top: y - (w * RATIO) / 2 - w * 0.035, width: w * 1.07, height: w * RATIO + w * 0.07, borderRadius: w * 0.16, background: "#0a0f0d", transform: `rotate(${tilt}deg)`, boxShadow: `0 ${w * 0.12}px ${w * 0.26}px rgba(10,30,20,.34)` }}>
    <div style={{ position: "absolute", inset: w * 0.035, borderRadius: w * 0.125, overflow: "hidden", background: bg }}>{children}</div>
  </div>
);
export const At: React.FC<{ l: number; t: number; w: number; h: number; r?: number; children?: React.ReactNode; style?: React.CSSProperties }> = ({ l, t, w, h, r = 0, children, style }) => (
  <div style={{ position: "absolute", left: `${l}%`, top: `${t}%`, width: `${w}%`, height: `${h}%`, borderRadius: r, overflow: "hidden", ...style }}>{children}</div>
);
/** A page of a phone, moved sideways by `x` %. */
export const Page: React.FC<{ x?: number; children: React.ReactNode }> = ({ x = 0, children }) => <div style={{ ...fill, transform: `translateX(${x}%)` }}>{children}</div>;
/** The user's own screenshot, from its top. */
export const Screenshot: React.FC<{ src: string }> = ({ src }) => <P n={src} style={{ objectFit: "cover", objectPosition: "50% 0" }} />;
/** A button of a drawn phone. */
export const Button: React.FC<{ y: number; text: string; bg?: string; size?: number }> = ({ y, text, bg = MINT, size = 27 }) => {
  const txt = useTxt();
  return <At l={4} t={y} w={92} h={6.3} r={50} style={{ background: bg, display: "flex", alignItems: "center", justifyContent: "center" }}><span style={txt(fit(text, size, 360), "#fff", 700)}>{text}</span></At>;
};
/** A short video as a phone shows it: `pic` fills the screen. */
export const VideoScreen: React.FC<{ pic: string; z: number; played: number }> = ({ pic, z, played }) => (
  <div style={{ ...fill, background: "#000" }}>
    <P n={pic} z={z} />
    <div style={{ ...fill, background: "linear-gradient(180deg,rgba(0,0,0,.35),transparent 18%,transparent 70%,rgba(0,0,0,.6))" }} />
    <At l={6} t={86} w={58} h={1.6} r={9} style={{ background: "#fff" }} /><At l={6} t={89.4} w={42} h={1.3} r={9} style={{ background: "rgba(255,255,255,.6)" }} />
    {[62, 69, 76].map((y, i) => <At key={y} l={85} t={y} w={9.5} h={4.4} r={50} style={{ background: i ? "rgba(255,255,255,.85)" : CORAL }} />)}
    <At l={6} t={94.6} w={88} h={0.7} r={9} style={{ background: "rgba(255,255,255,.35)" }}><div style={{ width: `${played * 100}%`, height: "100%", background: "#fff" }} /></At>
  </div>
);
/** The page a video stands on, with a button at its foot. */
export const CardScreen: React.FC<{ pic: string; z: number; played: number }> = ({ pic, z, played }) => (
  <div style={{ ...fill, background: "#fff" }}>
    <At l={5} t={6.5} w={10} h={4.6} r={50} style={{ background: GREEN }} /><At l={18} t={7.2} w={40} h={1.4} r={9} style={{ background: "#23352d" }} /><At l={18} t={9.5} w={26} h={1} r={9} style={{ background: "#d3d8d0" }} />
    <At l={3.7} t={15} w={92.6} h={34} r={16}><P n={pic} z={z} /><div style={{ position: "absolute", left: "4%", right: "4%", bottom: 16, height: 7, borderRadius: 4, background: "rgba(255,255,255,.4)" }}><div style={{ width: `${100 * played}%`, height: 7, borderRadius: 4, background: "#fff" }} /></div></At>
    <At l={5} t={53} w={78} h={2.2} r={9} style={{ background: "#23352d" }} /><At l={5} t={57} w={56} h={1.3} r={9} style={{ background: "#cfd4c8" }} />
    {[0, 1].map((i) => <React.Fragment key={i}><At l={5} t={64 + i * 11} w={90} h={9} r={14} style={{ background: "#f2f4ef" }} /><At l={9} t={67.6 + i * 11} w={9} h={2} r={9} style={{ background: [SUN, LIME][i] }} /><At l={22} t={67.7 + i * 11} w={[50, 42][i]} h={1.6} r={9} style={{ background: "#c3cbbf" }} /></React.Fragment>)}
  </div>
);
