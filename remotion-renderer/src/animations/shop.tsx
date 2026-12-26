// The animations of a shop: a thing it sells, why, how, for how much and where. Each has its own
// layout for an upright picture (`tall`: a stage of 1080 × 1920), and every one starts at 0.
import React from "react";
import { abs, cl, Confetti, CORAL, Customer, fill, GREEN, Ground, INK, io, LIME, MINT, mix, NIGHT, out, P, PAPER, pop, rnd, Say, type SceneProps, SKY, SUN, Tick, useTxt } from "./parts";
import { chunks, em, fit } from "./text";

const stage = (tall?: boolean) => (tall ? { W: 1080, H: 1920 } : { W: 1920, H: 1080 });
const shade = "0 34px 80px rgba(10,30,20,.28)";
/** A picture of the user's as a print; without one a plain ground with a mark on it. */
const Print: React.FC<{ n?: string; x: number; y: number; w: number; h: number; z?: number; r?: number; style?: React.CSSProperties; whole?: boolean }> = ({ n, x, y, w, h, z = 1, r = 44, style, whole }) => (
  <div style={{ ...abs(x, y, w, h), borderRadius: r, overflow: "hidden", background: n ? "#fff" : "rgba(255,255,255,.55)", boxShadow: shade, ...style }}>
    {n ? <P n={n} z={z} style={whole ? { objectFit: "contain" } : undefined} /> : <div style={{ ...fill, display: "flex", alignItems: "center", justifyContent: "center" }}><Tick s={Math.min(w, h) * 0.34} p={1} bg={MINT} /></div>}
  </div>
);
/** Words in as many rows as they need, no larger than the box lets them. */
const Rows: React.FC<{ text: string; x: number; y: number; w: number; h: number; most: number; color?: string; p?: number; align?: "left" | "center"; middle?: boolean }> = ({ text, x, y, w, h, most, color = INK, p = 1, align = "left", middle }) => {
  const txt = useTxt();
  const plain = text.replace(/\*/g, "");
  let size = most;
  while (size > 20 && Math.ceil((em(plain) * size * 1.08) / w) * size * 1.28 > h) size -= 2;
  return <div style={{ ...abs(x, y + (1 - p) * 40, w, h), display: "flex", alignItems: middle ? "center" : "flex-start", justifyContent: align === "center" ? "center" : "flex-start", opacity: p }}><span style={{ ...txt(size, color, 800), whiteSpace: "normal", lineHeight: 1.26, textAlign: align, wordBreak: "normal", overflowWrap: "anywhere", textWrap: "balance" }}>{plain}</span></div>;
};

export const Product: React.FC<SceneProps> = ({ t, x, pics, tall }) => {
  const { W, H } = stage(tall), p = pop(t, 0.02, 7, 9), box = tall ? { x: 110, y: 230, w: 860, h: 900 } : { x: 1010, y: 130, w: 760, h: 820 };
  return (
    <Ground c={SUN}>
      {Array.from({ length: 14 }, (_, i) => <div key={i} style={{ position: "absolute", left: box.x + box.w / 2, top: box.y + box.h / 2 - 60, width: 2600, height: 120, background: "rgba(255,255,255,.22)", transformOrigin: "0 50%", transform: `rotate(${i * (360 / 14) + t * 5}deg)`, clipPath: "polygon(0 50%, 100% 0, 100% 100%)" }} />)}
      <div style={{ ...fill, width: W, height: H, transform: `translateY(${(1 - p) * 900}px) rotate(${(1 - p) * 9 + 2 * Math.sin(t * 0.9)}deg)`, transformOrigin: `${box.x + box.w / 2}px ${box.y + box.h / 2}px` }}><Print n={pics[0]} {...box} z={1.02 + 0.02 * t} r={56} /></div>
      {tall ? <Say t={t} y={1230} size={150} max={960} text={x[0]} at={[0.4, 1.6]} mark="#fff" /> : <Say t={t} x={130} align="left" y={330} size={168} max={800} text={x[0]} at={[0.4, 1.6]} mark="#fff" />}
      <Rows text={x[1]} x={tall ? 90 : 136} y={tall ? 1440 : 560} w={tall ? 900 : 780} h={tall ? 260 : 300} most={tall ? 76 : 74} p={out(cl(t, 2.15, 2.55))} align={tall ? "center" : "left"} />
    </Ground>
  );
};

const WHY = [1.7, 2.9, 4.1];
export const Reasons: React.FC<SceneProps> = ({ t, x, tall }) => {
  const { W } = stage(tall), txt = useTxt(), w = tall ? 920 : 1240, h = tall ? 250 : 186, y0 = tall ? 640 : 340;
  return (
    <Ground c={GREEN}>
      <Say t={t} y={tall ? 330 : 100} size={tall ? 132 : 150} max={W - 160} color="#fff" text={x[0]} at={[0.3, 1.2]} mark={MINT} />
      {WHY.map((at, i) => x[i + 1] && t > at - 0.1 && (
        <div key={i} style={{ ...abs((W - w) / 2, y0 + i * (h + (tall ? 44 : 34)), w, h), background: "#fff", borderRadius: 40, boxShadow: shade, transform: `translateX(${(1 - pop(t, at - 0.1, 9, 10)) * (i % 2 ? -700 : 700)}px)`, opacity: cl(t, at - 0.1, at) }}>
          <div style={{ ...abs(36, (h - 116) / 2, 116, 116), borderRadius: 58, background: [LIME, SUN, SKY][i], display: "flex", alignItems: "center", justifyContent: "center", ...txt(70) }}>{i + 1}</div>
          <Rows text={x[i + 1]} x={190} y={10} w={w - 360} h={h - 20} most={tall ? 74 : 78} middle />
          <div style={{ position: "absolute", right: 44, top: (h - 84) / 2 }}><Tick s={84} p={pop(t, at + 0.45)} /></div>
        </div>
      ))}
    </Ground>
  );
};

const LOOK = [0.35, 1.9, 3.5];
export const CloseUp: React.FC<SceneProps> = ({ t, x, pics, tall }) => {
  const { W, H } = stage(tall), txt = useTxt();
  const at = tall ? [[70, 1090], [70, 1290], [70, 1490]] : [[110, 600], [110, 742], [110, 884]];
  return (
    <Ground c={INK}>
      <div style={{ ...abs(0, 0, W, H), overflow: "hidden" }}>
        {pics[0] ? <P n={pics[0]} z={1.04 + 0.035 * t} /> : <Ground c={MINT} />}
        <div style={{ ...fill, background: tall ? "linear-gradient(180deg,transparent 45%,rgba(6,16,12,.78) 78%)" : "linear-gradient(90deg,rgba(6,16,12,.72),rgba(6,16,12,.12) 62%,transparent)" }} />
      </div>
      {LOOK.map((s, i) => x[i] && t > s - 0.05 && (
        <div key={i} style={{ position: "absolute", left: at[i][0], top: at[i][1], display: "flex", alignItems: "center", gap: 30, transform: `translateX(${(1 - out(cl(t, s - 0.05, s + 0.4))) * -500}px)`, opacity: cl(t, s - 0.05, s + 0.15) }}>
          <Tick s={82} p={pop(t, s + 0.12)} bg={LIME} fg={GREEN} /><span style={txt(fit(x[i], tall ? 92 : 94, tall ? 820 : 1200), "#fff")}>{x[i].replace(/\*/g, "")}</span>
        </div>
      ))}
    </Ground>
  );
};

const STEP = [0.3, 2.2, 4.1];
export const Steps: React.FC<SceneProps> = ({ t, x, pics, tall }) => {
  const txt = useTxt();
  const w = tall ? 900 : 540, h = tall ? 470 : 760;
  return (
    <Ground c={SKY}>
      <div style={tall ? { ...abs(536, 250, 10, 1420 * io(cl(t, 0.8, 4.4))), background: "#fff" } : { ...abs(300, 535, 1320 * io(cl(t, 0.8, 4.4)), 10), background: "#fff" }} />
      {STEP.map((s, i) => {
        const p = pop(t, s - 0.12, 8, 10), left = tall ? 90 : 90 + i * 600, top = tall ? 180 + i * 530 : 160, on = t >= s && (i === 2 || t < STEP[i + 1]);
        return t < s - 0.12 ? null : (
          <div key={i} style={{ ...abs(left, top, w, h), background: "#fff", borderRadius: 48, boxShadow: shade, transform: `scale(${p * (on ? 1.02 : 0.97)})`, overflow: "hidden" }}>
            <div style={{ ...(tall ? abs(0, 0, 420, h) : abs(0, 0, w, 480)), overflow: "hidden", background: [LIME, SUN, "#ffd3c7"][i] }}>
              {pics[i] ? <P n={pics[i]} z={1.03 + 0.02 * (t - s)} /> : <div style={{ ...fill, display: "flex", alignItems: "center", justifyContent: "center", ...txt(260) }}>{i + 1}</div>}
            </div>
            {pics[i] && <div style={{ ...abs(28, 28, 100, 100), borderRadius: 50, background: INK, display: "flex", alignItems: "center", justifyContent: "center", ...txt(60, "#fff") }}>{i + 1}</div>}
            {tall ? <Rows text={x[i]} x={460} y={30} w={400} h={h - 60} most={64} middle /> : <Rows text={x[i]} x={34} y={500} w={w - 68} h={240} most={66} middle align="center" />}
          </div>
        );
      })}
    </Ground>
  );
};

export const Offer: React.FC<SceneProps> = ({ t, x, pics, tall }) => {
  const { W } = stage(tall), txt = useTxt(), mid = tall || !pics[0] ? W / 2 : 1330, max = tall ? 940 : pics[0] ? 1000 : 1600;
  const old = fit(x[1], tall ? 120 : 112, max), price = fit(x[2], tall ? 330 : 320, max), y = tall ? 930 : 330, p = pop(t, 1.85, 8, 11);
  return (
    <Ground c={CORAL}>
      {pics[0] && <Print n={pics[0]} {...(tall ? { x: 240, y: 150, w: 600, h: 560 } : { x: 110, y: 170, w: 660, h: 740 })} style={{ transform: `rotate(-3deg) scale(${pop(t, 0.02)})` }} />}
      <div style={{ ...abs(mid - max / 2, 0, max, 10) }}><div style={{ position: "absolute", left: 0, right: 0, top: tall ? 780 : 150, display: "flex", justifyContent: "center", ...txt(fit(x[0], tall ? 96 : 100, max), "#fff"), opacity: cl(t, 0.25, 0.45), transform: `translateY(${(1 - out(cl(t, 0.25, 0.65))) * 50}px)` }}>{x[0].replace(/\*/g, "")}</div></div>
      {x[1] && <div style={{ position: "absolute", left: mid - max / 2, width: max, top: y, display: "flex", justifyContent: "center", opacity: cl(t, 0.9, 1.1) }}><span style={{ position: "relative", ...txt(old, "rgba(255,255,255,.82)") }}>{x[1]}<span style={{ position: "absolute", left: -14, right: -14, top: "52%", height: 14, borderRadius: 7, background: INK, transform: `rotate(-4deg) scaleX(${io(cl(t, 1.5, 1.8))})`, transformOrigin: "left" }} /></span></div>}
      {t > 1.85 && <div style={{ position: "absolute", left: mid - max / 2, width: max, top: y + 150, display: "flex", justifyContent: "center" }}><span style={{ ...txt(price, INK), background: SUN, borderRadius: 56, padding: "10px 60px 26px", transform: `scale(${p * Math.min(1, max / (em(x[2]) * price + 120))}) rotate(${-2.5 + 1.2 * Math.sin(t * 3)}deg)`, boxShadow: shade }}>{x[2]}</span></div>}
      {x[3] && <div style={{ position: "absolute", left: mid - max / 2, width: max, top: y + (tall ? 660 : 600), display: "flex", justifyContent: "center", transform: `scale(${pop(t, 3.4)})` }}><span style={{ ...txt(fit(x[3], 60, max - 120), "#fff", 700), background: INK, borderRadius: 60, padding: "22px 54px 26px" }}>{x[3]}</span></div>}
      <Confetti t={t} at={1.95} x={mid} y={y + 330} n={60} />
    </Ground>
  );
};

/** The first number of a text, counted up to; the marks in it stay. */
export const counted = (text: string, p: number): string => text.replace(/\d[\d,]*(\.\d+)?/, (n) => {
  const dec = n.split(".")[1]?.length ?? 0, v = Number(n.replace(/,/g, "")) * p;
  const s = v.toFixed(dec);
  return n.includes(",") ? s.replace(/\B(?=(\d{3})+(?!\d))/g, ",") : s;
});
export const Count: React.FC<SceneProps> = ({ t, x, tall }) => {
  const { W, H } = stage(tall), txt = useTxt(), size = fit(x[0], tall ? 330 : 360, W - (tall ? 240 : 420)), p = out(cl(t, 0.25, 1.9)), mid = H / 2 + (tall ? -60 : 60), bar = tall ? 780 : 1100;
  return (
    <Ground c={NIGHT}>
      <div style={{ position: "absolute", left: 0, width: W, top: mid - size * 1.16, display: "flex", justifyContent: "center", ...txt(size, "#fff"), fontVariantNumeric: "tabular-nums", transform: `scale(${1 + 0.06 * Math.exp(-(t - 1.9) * 6) * (t > 1.9 ? 1 : 0)})` }}>{counted(x[0], p)}</div>
      <div style={{ ...abs((W - bar) / 2, mid + 40, bar, 26), borderRadius: 13, background: "rgba(201,242,107,.16)" }}><div style={{ width: `${p * 100}%`, height: 26, borderRadius: 13, background: LIME }} /></div>
      <Rows text={x[1]} x={tall ? 90 : 310} y={mid + 118} w={tall ? 900 : 1300} h={tall ? 300 : 220} most={tall ? 86 : 88} color={LIME} p={out(cl(t, 1.55, 1.95))} align="center" />
    </Ground>
  );
};

export const BeforeAfter: React.FC<SceneProps> = ({ t, x, pics, tall }) => {
  const { W, H } = stage(tall), txt = useTxt(), p = io(cl(t, 2.45, 3.35));
  const Tag: React.FC<{ text: string; at: number; bg: string; fg: string; right?: boolean }> = ({ text, at, bg, fg, right }) => !text ? null : <div style={{ position: "absolute", [right ? "right" : "left"]: tall ? 60 : 90, bottom: tall ? 300 : 90, ...txt(fit(text, tall ? 84 : 92, tall ? 820 : 900), fg), background: bg, borderRadius: 40, padding: "20px 48px 28px", transform: `scale(${pop(t, at)})`, transformOrigin: right ? "right bottom" : "left bottom" }}>{text}</div>;
  return (
    <Ground c={INK}>
      <div style={{ ...abs(0, 0, W, H), overflow: "hidden" }}>
        <div style={{ ...fill, filter: "saturate(.55) brightness(.86)" }}>{pics[0] ? <P n={pics[0]} z={1.03 + 0.015 * t} /> : <Ground c="#8f978f" />}</div>
        <Tag text={x[0]} at={0.35} bg="rgba(255,255,255,.92)" fg={INK} />
        <div style={{ ...fill, clipPath: tall ? `inset(0 0 ${100 - p * 100}% 0)` : `inset(0 ${100 - p * 100}% 0 0)` }}>{pics[1] ? <P n={pics[1]} z={1.08 - 0.012 * t} /> : <Ground c={LIME} />}<Tag text={x[1]} at={3.0} bg={SUN} fg={INK} right /></div>
        {p > 0 && p < 1 && <div style={tall ? abs(0, p * H - 8, W, 16) : abs(p * W - 8, 0, 16, H)}><div style={{ ...fill, background: "#fff", boxShadow: "0 0 40px rgba(0,0,0,.5)" }} /></div>}
      </div>
    </Ground>
  );
};

export const CustomerSays: React.FC<SceneProps> = ({ t, x, tall }) => {
  const { W } = stage(tall), txt = useTxt(), w = tall ? 940 : 1180, h = tall ? 760 : 560, left = tall ? 70 : 640, top = tall ? 330 : 190, list = chunks(x[0]).length;
  const mouth = t > 0.3 && t < 4.6 ? Math.abs(Math.sin(t * 9)) * 7 : 0;
  return (
    <Ground c="#ffd3c7">
      <div style={{ ...abs(left, top, w, h), background: "#fff", borderRadius: 60, boxShadow: shade, transform: `scale(${pop(t, 0.05, 8, 9)})`, transformOrigin: tall ? "30% 100%" : "0% 80%" }}>
        <div style={{ position: "absolute", ...(tall ? { left: 220, bottom: -60 } : { left: -54, bottom: 110 }), width: 0, height: 0, border: "60px solid transparent", ...(tall ? { borderTopColor: "#fff", borderBottomWidth: 0 } : { borderRightColor: "#fff", borderLeftWidth: 0 }) }} />
        <div style={{ position: "absolute", left: 56, top: 6, ...txt(240, CORAL) }}>“</div>
        {list > 0 && <Rows text={x[0]} x={70} y={180} w={w - 140} h={h - 300} most={tall ? 88 : 84} p={out(cl(t, 0.4, 0.8))} middle />}
        <div style={{ position: "absolute", left: 74, bottom: 44, ...txt(fit(x[1], 50, w - 160), MINT, 700), opacity: cl(t, 1.4, 1.8) }}>{x[1]}</div>
      </div>
      <Customer x={tall ? 300 : 320} y={(tall ? 1370 : 640) - mouth} s={tall ? 190 : 176} lx={tall ? 0.3 : 0.7} ly={tall ? -0.6 : -0.2} lid={t % 2.7 < 0.1 ? 0.9 : 0} tilt={3 * Math.sin(t * 2)} />
      <div style={{ width: W }} />
    </Ground>
  );
};

export const Visit: React.FC<SceneProps> = ({ t, x, pics, tall }) => {
  const txt = useTxt(), drop = pop(t, 0.35, 7, 12), map = tall ? { x: 90, y: 170, w: 900, h: 860 } : { x: 110, y: 130, w: 820, h: 820 }, cx = map.w * 0.56, cy = map.h * 0.56;
  const tx = tall ? 90 : 1030, w = tall ? 900 : 780;
  return (
    <Ground c={PAPER}>
      <div style={{ ...abs(map.x, map.y, map.w, map.h), borderRadius: 60, overflow: "hidden", background: "#dfe9d8", boxShadow: shade, transform: `scale(${mix(0.94, 1, out(cl(t, 0, 0.5)))})` }}>
        {[0, 1, 2, 3].map((i) => <div key={i} style={{ ...abs(-200, map.h * (0.12 + i * 0.27), map.w + 400, i === 2 ? 74 : 40), background: "#fff", transform: `rotate(${-9 + i * 1.5}deg)` }} />)}
        {[0, 1, 2].map((i) => <div key={i} style={{ ...abs(map.w * (0.18 + i * 0.34), -200, i === 1 ? 66 : 38, map.h + 400), background: "#fff", transform: `rotate(${7 - i * 4}deg)` }} />)}
        {Array.from({ length: 9 }, (_, i) => <div key={i} style={{ ...abs(map.w * rnd(i, 4) * 0.9, map.h * rnd(i, 6) * 0.9, 90, 70), borderRadius: 18, background: i % 3 ? "#c9d8c0" : "#b9dcf2" }} />)}
        <div style={{ ...abs(cx - 70, cy - 22, 140, 44), borderRadius: "50%", background: "rgba(16,32,26,.25)", transform: `scale(${drop})` }} />
        <svg width="260" height="340" viewBox="0 0 130 170" style={{ position: "absolute", left: cx - 130, top: cy - 336 - (1 - Math.min(1, drop)) * 700, overflow: "visible" }}><path d="M65 168C30 118 6 92 6 62a59 59 0 0 1 118 0c0 30-24 56-59 106Z" fill={CORAL} /><circle cx="65" cy="62" r="30" fill="#fff" /></svg>
      </div>
      {pics[0] && <Print n={pics[0]} {...(tall ? { x: 560, y: 900, w: 420, h: 300 } : { x: 540, y: 716, w: 400, h: 286 })} style={{ border: "12px solid #fff", transform: `rotate(4deg) scale(${pop(t, 1.0)})` }} />}
      <Rows text={x[0]} x={tx} y={tall ? 1230 : 210} w={w} h={tall ? 170 : 240} most={tall ? 112 : 120} p={out(cl(t, 0.35, 0.75))} />
      <Rows text={x[1]} x={tx} y={tall ? 1420 : 480} w={w} h={tall ? 150 : 200} most={62} color="#3b5147" p={out(cl(t, 1.85, 2.25))} />
      {x[2] && <div style={{ position: "absolute", left: tx, top: tall ? 1610 : 740, transform: `scale(${pop(t, 3.55)})`, transformOrigin: "left center" }}><span style={{ ...txt(fit(x[2], 56, w - 110), "#fff", 700), background: MINT, borderRadius: 60, padding: "24px 52px 28px", display: "inline-block" }}>{x[2]}</span></div>}
    </Ground>
  );
};
