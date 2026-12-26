// Animations that tell what goes wrong: numbers nobody can read, ads that are looked past, skipped,
// blocked, clicked by robots, counted without being seen, paid for more every year.
import React from "react";
import { Bar, Bot, CORAL, Customer, Dots, Eyes, GREEN, Ground, INK, LIME, NIGHT, P, PAPER, SUN, Say, Stamp, Thumb, Cross, abs, cl, fill, io, mix, out, pop, rnd, useTxt, type SceneProps } from "./parts";
import { chunks, fit } from "./text";

/** A word that springs up. */
const Up: React.FC<{ t: number; text: string; at: number; step: number; size: number; max: number; rise: number; style?: React.CSSProperties }> = ({ t, text, at, step, size, max, rise, style }) => {
  const txt = useTxt();
  return (
    <div style={{ display: "flex", alignItems: "center", justifyContent: "center", ...txt(fit(text, size, max), "#fff"), ...style }}>
      {chunks(text).map((c, i) => <span key={i} style={{ marginLeft: c.gap ? "0.26em" : 0, transform: `translateY(${(1 - pop(t, at + i * step, 11, 14)) * rise}px)`, opacity: cl(t, at + i * step, at + 0.08 + i * step) }}>{c.text}</span>)}
    </div>
  );
};

export const Numbers: React.FC<SceneProps> = ({ t, x, up: tall }) => {
  const txt = useTxt();
  const up = io(cl(t, 4.3, 4.72)), q = io(cl(t, 7.5, 7.85)), look = t < 1.75 ? 0 : io(cl(t, 1.8, 2.0));
  const lid = t < 1.7 ? 0.45 + 0.04 * Math.sin(t * 5) : t > 7.95 && t < 8.05 ? 0.92 : t > 8.35 && t < 8.44 ? 0.92 : 0.12 * (1 - look);
  const side = t > 7.8 ? Math.sin((t - 7.8) * 5.2) * 0.95 : mix(0.1, 0, look);
  return (
    <Ground c={PAPER}>
      <div style={{ ...fill, transform: `translateY(${-up * (tall ? 1900 : 1100)}px) scale(${mix(1.14, 1, out(cl(t, 0, 1.7)))})`, opacity: up < 1 ? 1 : 0 }}>
        <div style={{ ...abs(330, 70, 1260, 610), background: "#fff", borderRadius: 32, boxShadow: "0 40px 110px rgba(16,32,26,.14)", overflow: "hidden" }}>
          {x[0] && <div style={{ position: "absolute", left: 56, top: 40, ...txt(fit(x[0], 50, 700)) }}><span style={{ position: "relative" }}><span style={{ position: "absolute", inset: "0 -14px -4px", background: SUN, borderRadius: 12, transform: `scaleX(${io(cl(t, 3.2, 3.55))})`, transformOrigin: "left" }} /><span style={{ position: "relative" }}>{x[0]}</span></span></div>}
          <div style={{ position: "absolute", right: 56, top: 50, ...txt(fit(x[1], 34, 380), "#8b958d", 700) }}>{x[1]}</div>
          {["#2f5bff", "#7a5cff", CORAL].map((c, k) => (
            <div key={c} style={{ ...abs(56 + k * 392, 134, 364, 420), background: "#f6f6f1", borderRadius: 24 }}>
              <div style={{ position: "absolute", left: 28, top: 22, ...txt(fit(x[2 + k], 34, 300), INK, 700) }}>{x[2 + k]}</div>
              {Array.from({ length: 7 }, (_, i) => {
                const h = (70 + i * 30 + 26 * rnd(i + k * 9, 2)) * out(cl(t, 0.05 + i * 0.09 + k * 0.12, 0.7 + i * 0.09 + k * 0.12));
                return <div key={i} style={{ ...abs(28 + i * 45, 392 - h, 32, h), background: c, opacity: 0.45 + i * 0.09, borderRadius: 8 }} />;
              })}
            </div>
          ))}
        </div>
      </div>
      <Say t={t} y={tall ? -20 : 120} size={tall ? 240 : 170} text={x[5]} at={[4.72, 5.7]} />
      <Say t={t} y={tall ? 270 : 325} size={tall ? 240 : 170} text={x[6]} at={[5.8, 6.5]} markAt={6.4} />
      <Customer x={960} y={850 + 10 * Math.sin(t * 2) * (1 - look) + (tall ? 90 * up : 0)} s={(tall ? 150 + 50 * up : 150) * (1 + 0.12 * q)} lx={side} ly={mix(-0.55, -0.85, look) * (t > 7.8 ? 0.3 : 1)} lid={lid} />
    </Ground>
  );
};

const EYE_PATH: [number, number, number][] = [[1.15, 60, 175], [1.5, 150, 235], [1.72, 1050, 240], [1.8, 1050, 260], [1.98, 180, 300], [2.2, 960, 310], [2.5, 1190, 560], [2.8, 200, 790], [3.1, 1120, 800], [3.2, 220, 850], [3.55, 1060, 860]];
export const LookedPast: React.FC<SceneProps> = ({ t, x, pics }) => {
  const txt = useTxt();
  const z = io(cl(t, 0.95, 1.55)), zoom = mix(1.78, 1, z) * (1 + 0.035 * cl(t, 0, 1.1) * (1 - z)) * (1 + 0.03 * cl(t, 1.5, 3.5));
  const W = 1300, X = (1920 - W) / 2;
  const rows: [number, number, number][] = [[80, 230, 980], [80, 288, 1080], [80, 346, 760], [80, 772, 1100], [80, 830, 1040], [80, 888, 1130], [80, 946, 700]];
  let ex = 60, ey = 175;
  for (let i = 0; i < EYE_PATH.length - 1; i++) {
    const [a, x0, y0] = EYE_PATH[i], [b, x1, y1] = EYE_PATH[i + 1];
    if (t >= a) [ex, ey] = [mix(x0, x1, io(cl(t, a, b))), mix(y0, y1, io(cl(t, a, b)))];
  }
  const arc = Math.sin(Math.PI * cl(t, 2.2, 2.8)), dead = io(cl(t, 2.28, 2.66)), banner = abs(80, 420, 1140, 300);
  return (
    <Ground c="#e4e6dc">
      <div style={{ ...fill, transform: `scale(${zoom})`, transformOrigin: `960px ${mix(560, 545, z)}px` }}>
        <div style={{ ...abs(X, 60, W, 1100), background: "#fff", borderRadius: 26, boxShadow: "0 40px 110px rgba(16,32,26,.16)" }}>
          <Dots />
          <div style={{ ...abs(170, 22, 760, 34), borderRadius: 17, background: "#eff0ea" }} /><div style={{ ...abs(0, 78, W, 2), background: "#eceee6" }} />
          <Bar x={80} y={124} w={560} h={48} c="#23352d" />
          {rows.map(([bx, y, w], i) => {
            const on = Math.abs(ey - y) < 75 ? cl(ex, bx, bx + w) : y < ey - 40 ? 1 : 0;
            return <React.Fragment key={i}><Bar x={bx} y={y} w={w} /><Bar x={bx} y={y} w={Math.max(22, w * on)} c={on > 0 ? "#8b958d" : "#d9dad3"} /></React.Fragment>;
          })}
          <div style={{ ...banner, borderRadius: 20, overflow: "hidden", filter: `grayscale(${dead})`, background: "#eff0ea" }}>
            <div style={{ width: "100%", height: "100%", opacity: 1 - dead * 0.86 }}><P n={pics[0] || "179"} z={1.05 + 0.05 * t} /><div style={{ ...fill, background: "linear-gradient(90deg,rgba(6,50,60,.55),rgba(6,50,60,.15))" }} /></div>
          </div>
          <Up t={t} text={x[0]} at={0.02} step={0.36} size={158} max={1000} rise={60} style={{ ...banner, opacity: 1 - dead }} />
          {x[1] && <div style={{ position: "absolute", right: 96, top: 436, height: 34, padding: "0 12px", borderRadius: 8, background: "rgba(255,255,255,.9)", ...txt(22, INK, 700), lineHeight: "34px", opacity: 1 - dead * 0.7 }}>{x[1]}</div>}
          <div style={banner}><Stamp t={t} at={2.664} text={x[2]} color={INK} y={150} size={132} max={860} /></div>
        </div>
        {t > 1.1 && <Eyes x={X + ex + arc * 40} y={ey + 68} s={62 * pop(t, 1.12)} lx={arc > 0.3 ? 0.9 : 0.55} ly={arc > 0.1 ? 0.5 : 0} lid={t > 1.84 && t < 1.94 ? 0.9 : 0} shadow />}
      </div>
    </Ground>
  );
};

const ADS = ["143", "138", "157", "131", "152", "179", "047", "137", "151", "177", "135", "174"];
const TONES = ["#f0b48e", "#8d5a3b", "#d99a6c", "#f6c9a8", "#6b4029"];
export const Skipped: React.FC<SceneProps> = ({ t, x, pics, up }) => {
  const txt = useTxt();
  const a = io(cl(t, 4.35, 4.95)), b = io(cl(t, 5.25, 6.3)), main = pics[0] || "143";
  const scale = mix(mix(5.3, 1.2, a), 0.52, b), cy = mix(mix(560, 570, a), 540, b);
  const PW = 400, PH = 820, cells: [number, number][] = [];
  for (let r = up ? -2 : -1; r <= (up ? 2 : 1); r++) for (let c = -4; c <= 4; c++) cells.push([c, r]);
  return (
    <Ground c={GREEN}>
      <div style={{ position: "absolute", left: 960, top: cy, transform: `scale(${scale * (1 + 0.02 * cl(t, 6.3, 7.1))}) rotate(${mix(0, -7, b)}deg)`, width: 0, height: 0 }}>
        {cells.map(([c, r], i) => {
          if (b === 0 && (c || r)) return null;
          const me = !c && !r, hit = 6.3 + Math.hypot(c, r * 1.4) * 0.035, gone = cl(t, hit + 0.02, hit + 0.12);
          const press = t < hit ? cl(t, hit - 0.07, hit) : 1 - cl(t, hit + 0.06, hit + 0.22), hover = Math.sin(t * 17 + i) * 5 * (1 - cl(t, hit - 0.1, hit));
          const left = Math.max(1, 5 - Math.floor(cl(t, 4.4, 6.5) * 5)), come = 1 - out(cl(t, 4.62, 5.0));
          return (
            <div key={i} style={abs(c * 520 - PW / 2, r * 960 - PH / 2 + (c % 2 ? 130 : 0), PW, PH)}>
              <div style={{ width: PW, height: PH, borderRadius: 58, background: "#050807", boxShadow: "0 50px 90px rgba(0,0,0,.35)", overflow: "hidden", position: "relative" }}>
                <div style={{ ...abs(12, 12, PW - 24, PH - 24), borderRadius: 46, overflow: "hidden", background: "#1b2a24" }}>
                  <div style={{ width: "100%", height: "100%", transform: `translateY(${-gone * 100}%)` }}><P n={me ? main : ADS[(i * 5 + 3) % ADS.length]} small={!me} z={1.08 + 0.05 * (t - 3.5)} /></div>
                  {me && <div style={{ ...fill, background: "rgba(20,8,0,.34)", opacity: 1 - a, transform: `translateY(${-gone * 100}%)` }} />}
                  <div style={{ ...abs(20, PH - 60, PW - 64, 8), borderRadius: 4, background: "rgba(255,255,255,.35)", opacity: a }}><div style={{ width: `${cl(t, 3.6, 8.5) * 60}%`, height: 8, borderRadius: 4, background: SUN }} /></div>
                  <div style={{ ...abs(PW - 24 - 262, PH - 214, 262, 88), background: press > 0.4 ? "#fff" : "rgba(12,18,16,.86)", borderRadius: "39px 0 0 39px", ...txt(fit(x[1], 46, 150), press > 0.4 ? INK : "#fff", 700), paddingRight: 62, boxSizing: "border-box", display: "flex", alignItems: "center", justifyContent: "center", gap: 10, transform: `translateX(${(1 - out(cl(t, 4.5, 4.85))) * 200}px) scale(${1 - press * 0.08})` }}>{x[1]} <span style={{ fontWeight: 600, opacity: 0.65, width: 28 }}>{left}</span></div>
                </div>
                <div style={{ ...abs(PW / 2 - 52, 26, 104, 28), borderRadius: 14, background: "#050807", opacity: a }} />
              </div>
              <Thumb x={PW - 48 + come * 260} y={PH - 168 + hover * (1 - press) + 44 * (1 - press) + come * 420} s={0.92 - press * 0.06} tone={TONES[i % 5]} />
            </div>
          );
        })}
      </div>
      <Up t={t} text={x[0]} at={3.54} step={0.36} size={280} max={up ? 1130 : 1500} rise={90} style={{ ...fill, opacity: 1 - cl(t, 4.35, 4.55), transform: `scale(${mix(1 + 0.04 * cl(t, 3.5, 4.4), 0.35, a)})` }} />
      <Ground c={GREEN} style={{ opacity: 0.86 * cl(t, 6.38, 6.54) }} />
      <Stamp t={t} at={6.4} text={x[2]} color="#fff" size={230} />
    </Ground>
  );
};

export const Blocked: React.FC<SceneProps> = ({ t, x, pics }) => {
  const txt = useTxt();
  const T0 = 7.104, inn = out(cl(t, T0, T0 + 0.5)), R = 660;
  const ads = Array.from({ length: 14 }, (_, i) => {
    const hit = T0 + 0.42 + i * 0.135, side = i % 2 ? 1 : -1, ang = (rnd(i, 3) - 0.5) * 0.95;
    const dx = side * Math.cos(ang), dy = Math.sin(ang), hx = 960 + dx * R, hy = 500 + dy * 420, q = t - hit;
    return q < 0 ? { i, x: hx + dx * -q * 2300, y: hy + dy * -q * 1500, r: side * 48 * q, q, hx, hy } : { i, x: hx + dx * 520 * q, y: hy - 330 * q + 2300 * q * q, r: side * 190 * q, q, hx, hy };
  });
  const last = ads.reduce((m, a) => (a.q >= 0 && a.q < m ? a.q : m), 9);
  return (
    <Ground c={SUN}>
      {ads.map((a) => a.q >= 0 && a.q < 0.5 && <div key={a.i} style={{ ...abs(a.hx - 170, a.hy - 170, 340, 340), borderRadius: "50%", border: `${14 * (1 - a.q * 2)}px solid #fff`, transform: `scale(${0.3 + 1.2 * out(a.q * 2)})`, opacity: 1 - a.q * 2 }} />)}
      <div style={{ ...abs(460, 190, 1000, 640), background: "#fff", borderRadius: 28, boxShadow: "0 50px 120px rgba(110,80,0,.30)", transform: `translateY(${(1 - inn) * 900}px) scale(${1 + 0.02 * Math.exp(-last * 14) + 0.03 * cl(t, T0, 10.2)})`, overflow: "hidden" }}>
        <Dots />
        <div style={{ ...abs(170, 22, 640, 34), borderRadius: 17, background: "#eff0ea" }} />
        <svg width="50" height="56" viewBox="0 0 50 56" style={{ position: "absolute", right: 34, top: 11, transform: `scale(${1 + 0.35 * Math.exp(-last * 10)})` }}><path d="M25 2 46 10v16c0 14-9 23-21 28C13 49 4 40 4 26V10Z" fill={GREEN} /><path d="m15 27 7 8 14-16" stroke="#fff" strokeWidth="5" fill="none" strokeLinecap="round" strokeLinejoin="round" /></svg>
        <div style={{ ...abs(0, 78, 1000, 2), background: "#eceee6" }} />
        <Bar x={60} y={120} w={520} h={44} c="#23352d" />
        {[880, 820, 860, 500].map((w, i) => <Bar key={i} x={60} y={205 + i * 50} w={w} />)}
        {[60, 520].map((l) => <div key={l} style={{ ...abs(l, 430, 420, 170), borderRadius: 18, background: "#eff0ea" }} />)}
      </div>
      {ads.map((a) => a.y < 2400 && a.y > -900 && (
        <div key={a.i} style={{ ...abs(a.x - 150, a.y - 105, 300, 210), borderRadius: 20, overflow: "hidden", transform: `rotate(${a.r}deg) scale(${a.q > 0 ? 1 - 0.18 * Math.exp(-a.q * 16) : 1})`, boxShadow: "0 24px 50px rgba(90,60,0,.35)", border: "7px solid #fff", boxSizing: "border-box" }}>
          <P n={(a.i % 3 === 0 && pics[0]) || ADS[(a.i * 5) % 12]} small />
          {x[0] && <div style={{ position: "absolute", right: 10, top: 10, padding: "3px 12px", background: "#fff", borderRadius: 8, ...txt(22, INK, 700) }}>{x[0]}</div>}
        </div>
      ))}
      <Ground c={SUN} style={{ opacity: 0.9 * cl(t, 9.24, 9.42) }} />
      <Stamp t={t} at={9.284} text={x[1]} color={INK} size={230} />
    </Ground>
  );
};

export const Bots: React.FC<SceneProps> = ({ t, x }) => {
  const txt = useTxt();
  const T0 = 10.212, FLIP = 12.402, f = t - FLIP, G = (137.508 * Math.PI) / 180;
  const cursors = Array.from({ length: 52 }, (_, i) => ({ i, x: 960 + Math.cos(i * G) * (290 + 58 * Math.sqrt(i * 4.6)) * 1.32, y: 540 + Math.sin(i * G) * (290 + 58 * Math.sqrt(i * 4.6)) * 0.78 }));
  let beat = 0;
  for (const { i } of cursors) if (t >= T0 + 0.45 + i * 0.024 && t < T0 + 2.35 + i * 0.024) beat = Math.max(beat, Math.exp(-((t - T0 - 0.45 - i * 0.024) % 0.444) * 13));
  const n = Math.floor(Math.pow(cl(t, T0 + 0.3, FLIP), 1.7) * 9640).toLocaleString("en-US");
  const label = x[0].includes("#") ? x[0].replace("#", n) : `${n} ${x[0]}`, size = fit(x[0].includes("#") ? x[0].replace("#", "9,640") : `9,640 ${x[0]}`, 76, 460);
  return (
    <Ground c={f > 0 ? NIGHT : "#dfe9ff"}>
      {f > 0 && <div style={{ ...abs(-240, -660, 2400, 2400), borderRadius: "50%", background: "radial-gradient(circle,#1d4a3a 0,#0b1613 62%)" }} />}
      <div style={{ ...fill, transform: `scale(${mix(1.16, 1, out(cl(t, T0, T0 + 1.6))) + 0.05 * cl(t, FLIP, 13.8) + 0.05 * (f > 0 ? Math.exp(-f * 9) : 0)})` }}>
        {f <= 0 ? (
          <div style={{ ...abs(690, 458, 540, 164), borderRadius: 82, background: "#2f5bff", ...txt(size, "#fff"), display: "flex", alignItems: "center", justifyContent: "center", boxShadow: "0 36px 80px rgba(47,91,255,.4)", transform: `scale(${pop(t, T0 - 0.05) * (1 - 0.07 * beat)})`, fontVariantNumeric: "tabular-nums" }}>{label}</div>
        ) : <div style={{ position: "absolute", left: 750, top: 320, transform: `scale(${pop(t, FLIP, 10, 15)})` }}><Bot s={420} blink={f > 0.62 && f < 0.7} /></div>}
        {cursors.map(({ i, x: cx, y }) => {
          const arr = out(cl(t, T0 + 0.02 + i * 0.022, T0 + 0.5 + i * 0.022)), a = Math.atan2(y - 540, cx - 960), d = 700 * (1 - arr), ph = Math.exp(-((t + rnd(i) * 0.444) % 0.444) * 14) * arr;
          const fl = cl(f, rnd(i, 5) * 0.12, 0.16 + rnd(i, 5) * 0.12), side = Math.cos(fl * Math.PI), s = 112 + 26 * rnd(i, 8);
          return (
            <div key={i} style={{ ...abs(cx + Math.cos(a) * d - s / 2, y + Math.sin(a) * d - s / 2, s, s), transform: `scaleX(${Math.abs(side)}) scale(${1 - 0.16 * ph * (1 - fl)})`, opacity: arr }}>
              {side > 0 ? <svg width={s} height={s} viewBox="0 0 100 100" style={{ filter: "drop-shadow(0 10px 12px rgba(20,40,110,.28))", overflow: "visible" }}><path d="M22 8v72l19-17 12 28 15-7-12-27 26-2Z" fill={INK} stroke="#fff" strokeWidth="6" strokeLinejoin="round" /></svg> : <Bot s={s} blink={(f + rnd(i)) % 1.1 < 0.08} tilt={(rnd(i, 2) - 0.5) * 22} />}
            </div>
          );
        })}
      </div>
      {f > 0 && <Ground c="#fff" style={{ opacity: 0.75 * Math.exp(-f * 22) }} />}
    </Ground>
  );
};

export const LookAway: React.FC<SceneProps> = ({ t, x, pics }) => {
  const txt = useTxt();
  const T0 = 13.764, AWAY = 15.52, away = io(cl(t, AWAY, AWAY + 0.3)), wipe = io(cl(t, 16.55, 16.95)), cells: [number, number, number][] = [];
  let n = 0;
  for (let r = -4; r < 10; r++) for (let c = 0; c < 9; c++) {
    const cx = 100 + c * 215, y = 92 + r * 179;
    if (Math.abs(cx - 960) >= 430 || Math.abs(y - 540) >= 270) cells.push([cx, y, n++]);
  }
  return (
    <Ground c={LIME}>
      <div style={{ ...fill, transform: `scale(${1.07 - 0.07 * out(cl(t, T0, T0 + 1.2)) + 0.02 * cl(t, T0, 16.9)})` }}>
        {cells.map(([cx, y, i]) => {
          const d = Math.hypot(cx - 960, y - 540), at = T0 + 0.05 + d / 2600 + 0.12 * rnd(i, 4), k = io(cl(t, AWAY + rnd(i, 9) * 0.12, AWAY + 0.2 + rnd(i, 9) * 0.12));
          return <Eyes key={i} x={cx} y={y} s={76 * pop(t, at, 10, 14)} lx={mix((960 - cx) / d, (rnd(i, 6) < 0.5 ? -1 : 1) * 0.95, k)} ly={mix((540 - y) / d, -0.5 + rnd(i, 7) * 0.7, k)} lid={rnd(i, 12) < 0.42 ? k * 0.97 : (t + rnd(i) * 3) % 1.9 < 0.09 ? 0.9 : 0} />;
        })}
        <div style={{ ...abs(620, 325, 680, 430), borderRadius: 34, overflow: "hidden", border: "12px solid #fff", boxSizing: "border-box", boxShadow: "0 40px 90px rgba(40,70,0,.32)", transform: `scale(${pop(t, T0 - 0.05, 10, 12) * (1 - 0.05 * away)})` }}>
          <P n={pics[0] || "138"} z={1.05 + 0.04 * (t - T0)} style={{ filter: `grayscale(${away})` }} />
          <div style={{ position: "absolute", left: 0, right: 0, bottom: 0, height: 118, background: "#fff", display: "flex", alignItems: "center", justifyContent: "center", overflow: "hidden" }}>
            <span style={{ position: "absolute", ...txt(fit(x[0], 66, 600)), transform: `translateY(${-away * 200}%)` }}>{x[0]}</span>
            <span style={{ position: "absolute", ...txt(fit(x[1], 66, 600), CORAL), transform: `translateY(${(1 - away) * 200}%)` }}>{x[1]}</span>
          </div>
        </div>
      </div>
      <div style={{ position: "absolute", left: -1920, width: 5760, bottom: -3240, height: 3240 + wipe * (1080 + 3240), background: NIGHT, opacity: wipe > 0 ? 1 : 0 }} />
    </Ground>
  );
};

export const OneSecond: React.FC<SceneProps> = ({ t, x, pics, up: tall }) => {
  const txt = useTxt();
  const ON = 17.76, OFF = 18.748, lit = t >= ON && t < OFF, sec = cl(t, ON, OFF), after = t - OFF, C = 2 * Math.PI * 92, END = 19.98;
  const late = io(cl(t, OFF + 0.12, OFF + 0.38)), up = io(cl(t, END - 0.35, END - 0.02)), inn = out(cl(t, 16.85, 17.3));
  const big = chunks(x[1]), size = fit(x[1], 250, tall ? 1050 : 1400), far = tall ? 1960 : 1080;
  return (
    <Ground c={NIGHT}>
      <div style={{ ...fill, transform: `translateY(${-up * far}px)` }}>
        <div style={{ ...abs(360, 90, 1200, 675), borderRadius: 34, background: "#14241e", boxShadow: lit ? "0 0 260px rgba(255,190,120,.55)" : "inset 0 0 0 3px #274237", overflow: "hidden", transform: `translateY(${(1 - inn) * 120}px) scale(${lit ? 1.02 - 0.02 * out(cl(t, ON, ON + 0.25)) : 1})`, opacity: inn }}>
          {lit && <P n={pics[0] || "152"} z={1.1 - 0.06 * sec} />}
          {lit && <div style={{ ...fill, background: "#fff", opacity: Math.exp(-(t - ON) * 16) }} />}
          {after >= 0 && <div style={{ position: "absolute", left: 0, right: 0, top: 337 - 4 * Math.exp(-after * 12), height: 8 * Math.exp(-after * 9), background: "#fff", transform: `scaleX(${Math.exp(-after * 7)})` }} />}
          {after >= 0 && x[0] && <div style={{ ...fill, display: "flex", alignItems: "center", justifyContent: "center", transform: `scale(${pop(t, OFF + 0.06, 10, 14)})` }}><div style={{ background: LIME, borderRadius: 90, padding: "26px 66px 30px", ...txt(fit(x[0], 104, 900)) }}>{x[0]}</div></div>}
        </div>
        <svg width="220" height="220" viewBox="0 0 220 220" style={{ position: "absolute", left: 1450, top: 640, opacity: inn, transform: `scale(${pop(t, 17.1, 9, 12)})` }}>
          <circle cx="110" cy="110" r="106" fill={PAPER} /><circle cx="110" cy="110" r="92" fill="none" stroke="#d5dace" strokeWidth="14" />
          <circle cx="110" cy="110" r="92" fill="none" stroke={CORAL} strokeWidth="14" strokeDasharray={`${C * sec} ${C}`} transform="rotate(-90 110 110)" />
          <text x="110" y="130" textAnchor="middle" style={txt(58)} fill={INK}>{`0:0${Math.floor(sec)}`}</text>
        </svg>
        {[570, 930, 1290].map((cx, i) => <Eyes key={i} x={cx + 30} y={930 + (1 - inn) * 300} s={128} lx={mix([-0.9, 0.2, 0.9][i], (960 - cx) / 700, late)} ly={mix([0.35, 0.8, 0.3][i], -0.85, late)} lid={(t + i * 0.7) % 2.3 < 0.09 ? 0.9 : 0} />)}
      </div>
      {up > 0 && (
        <div style={{ ...fill, transform: `translateY(${(1 - up) * far}px)` }}>
          <div style={{ ...abs(-1920, 0, 5760, 4320), background: CORAL }} /><div style={{ ...abs(-1920, -3240, 5760, 3241), background: CORAL, opacity: up < 1 ? 0 : 1 }} />
          <div style={{ ...fill, transform: `scale(${1 + 0.03 * cl(t, 20, 21.3)})`, display: "flex", alignItems: "center", justifyContent: "center", ...txt(size, "#fff") }}>
            {big.map((c, i) => <span key={i} style={{ marginLeft: c.gap ? "0.26em" : 0, display: "inline-block", overflow: "hidden", padding: "0 .05em .2em", margin: "0 -.05em -.2em" }}><span style={{ display: "inline-block", transform: `translateY(${(1 - out(cl(t, END - 0.1 + i * 0.07, END + 0.3 + i * 0.07))) * 125}%)` }}>{c.text}</span></span>)}
            <div style={{ marginLeft: 56 }}><Cross s={size * 0.53} p={pop(t, END + 0.3)} bg="#fff" fg={CORAL} /></div>
          </div>
        </div>
      )}
    </Ground>
  );
};

export const RisingCost: React.FC<SceneProps> = ({ t, x, up }) => {
  const txt = useTxt();
  const T0 = 30.192;
  return (
    <Ground c="#e4e6dc">
      {[0, 1, 2, 3].map((k) => (
        <div key={k} style={{ position: "absolute", left: 250 + k * 375, top: 0 }}>
          {Array.from({ length: Math.round((150 + k * 165) / 33) }, (_, i) => {
            const a = T0 + 0.25 + k * 0.42 + i * 0.028, p = out(cl(t, a, a + 0.28));
            return t < a ? null : <div key={i} style={{ ...abs(0, 850 - i * 33 - (1 - p) * 500, 285, 60), borderRadius: "50%", background: "#ffdf7a", boxShadow: "0 14px 0 #d99a12, inset 0 0 0 9px #ffc72e", opacity: cl(p, 0, 0.2) }} />;
          })}
        </div>
      ))}
      <div style={{ ...abs(170, 948, 1580, 8), borderRadius: 4, background: INK }} />
      <Say t={t} x={190} align="left" y={up ? -330 : 80} size={up ? 200 : 124} max={up ? 1500 : 1100} text={x[0]} at={[31.07, 31.6]} />
      <Say t={t} x={190} align="left" y={up ? -90 : 226} size={up ? 200 : 124} max={up ? 1500 : 1000} text={x[1]} at={[31.63, 32.7]} />
      {x[2] && t > 33.1 && (
        <div style={{ position: "absolute", left: 190, top: up ? 200 : 410, transform: `scale(${pop(t, 33.2, 10, 13)}) rotate(-3deg)`, transformOrigin: "left center", background: "#fff", borderRadius: 26, padding: "24px 40px 30px", boxShadow: "0 30px 70px rgba(16,32,26,.2)", ...txt(fit(x[2], up ? 92 : 56, up ? 880 : 640)) }}>
          {x[2]} <span style={{ color: CORAL, display: "inline-block", transform: `rotate(${14 * Math.sin((t - 33.2) * 7) * Math.exp(-(t - 33.2) * 0.9)}deg) scale(1.35)`, marginLeft: 16 }}>?</span>
        </div>
      )}
    </Ground>
  );
};

export const Doubt: React.FC<SceneProps> = ({ t, x, up }) => (
  <Ground c="#dcdcd2">
    <Customer x={960} y={(up ? 330 : 500) + 26 * io(cl(t, 36.3, 37))} s={up ? 330 : 210} lx={mix(0.15, 0, cl(t, 36.6, 37.2))} ly={mix(0.05, 0.9, io(cl(t, 36.3, 36.8))) - 0.9 * io(cl(t, 37.35, 37.65))} lid={t > 36.35 && t < 37.35 ? 0.42 * io(cl(t, 36.35, 36.7)) : t >= 37.35 ? 0.42 - 0.22 * cl(t, 37.35, 37.6) : 0.1} tilt={-3 * cl(t, 36.4, 37)} />
    <Say t={t} y={up ? 800 : 760} size={up ? 230 : 124} rows={up ? 2 : 1} text={x[0]} at={[36.9, 38.8]} />
    <Ground c={NIGHT} style={{ opacity: cl(t, 39.0, 39.4) }} />
  </Ground>
);
