// Animations that tell what helps: people who want to watch, a video with questions, a reward for
// those who understood, four arguments, the customer who gets it, and whose name it is.
import React from "react";
import { At, Bar, Bot, Button, CORAL, Cap, CardScreen, Confetti, Cross, Customer, Eyes, GREEN, Gift, Ground, INK, LIME, Logo, MINT, NIGHT, P, PAPER, PINK, Page, Phone, SKY, SUN, Say, Screenshot, Tap, Thumb, Tick, VideoScreen, Win, abs, cl, fill, io, mix, out, pop, rnd, useTxt, type SceneProps } from "./parts";
import { fit } from "./text";

const b = (n: number) => 1.776 * n;

export const Awake: React.FC<SceneProps> = ({ t, x, up }) => {
  const pr = Math.pow(cl(t, 42.1, 44.3), 1.15), on = io(cl(t, 40.75, 41.2)), fl = cl(t, 44.2, 44.4), px = 200 + 1520 * pr;
  return (
    <Ground c={NIGHT}>
      <div style={{ ...abs(-240, -300, 2400, 1500), background: "radial-gradient(ellipse,rgba(201,242,107,.34),rgba(201,242,107,0) 62%)", opacity: on * (0.5 + 0.7 * pr) }} />
      <div style={{ opacity: 1 - cl(t, 41.98, 42.12), transform: `translateY(${-120 * io(cl(t, 41.95, 42.15))}px)` }}>
        <Say t={t} y={up ? -200 : 100} size={up ? 240 : 168} color="#fff" text={x[0]} at={[39.93, 41.2]} mark={MINT} />
        <Say t={t} y={up ? 110 : 310} size={up ? 240 : 168} color="#fff" text={x[1]} at={[41.2, 41.7]} mark={MINT} />
      </div>
      <Say t={t} y={up ? 110 : 205} size={up ? 260 : 184} rows={up ? 2 : 1} grow="up" color="#fff" text={x[2]} at={[42.15, 43.2]} mark={MINT} />
      {[0, 1, 2, 3, 4].map((i) => {
        const w = io(cl(t, 40.35 + Math.abs(i - 2) * 0.13, 40.6 + Math.abs(i - 2) * 0.13)), cx = 960 + (i - 2) * 330;
        return <Eyes key={i} x={cx} y={690} s={118 * (0.9 + 0.1 * w) + 12 * pr} lx={Math.max(-0.95, Math.min(0.95, (px - cx) / 420)) * w} ly={0.55 * w} lid={t < 39.2 ? 1 : 0.985 * (1 - w)} />;
      })}
      <div style={{ ...abs(200, 900, 1520, 26), borderRadius: 13, background: "rgba(255,255,255,.18)", opacity: on }}><div style={{ width: `${pr * 100}%`, height: 26, borderRadius: 13, background: LIME }} /></div>
      <div style={{ ...abs(px - 34, 879, 68, 68), borderRadius: 34, background: "#fff", boxShadow: "0 0 50px rgba(201,242,107,.9)", transform: `scale(${pop(t, 41.0)})` }} />
      <div style={{ ...abs(px - 2400, 913 - 2400, 4800, 4800), borderRadius: "50%", background: LIME, transform: `scale(${fl * fl})` }} />
    </Ground>
  );
};

export const PostVideo: React.FC<SceneProps> = ({ t, x, pics, up }) => {
  const txt = useTxt();
  const T0 = b(25), push = out(cl(t, T0, T0 + 0.7)), left = io(cl(t, 46.05, 46.5));
  return (
    <Ground c={LIME}>
      <div style={{ ...fill, transform: `translateX(${up ? 0 : mix(760, 0, left)}px) translateY(${(1 - push) * (up ? 2200 : 1500)}px)` }}>
        <Phone x={up ? 960 : 620} y={(up ? 1040 : 560) + 6 * Math.sin(t * 1.6)} w={up ? 640 : 430} tilt={mix(5, -5, left)} bg="#000">{pics[0] ? <Screenshot src={pics[0]} /> : <VideoScreen pic="050" z={1.12 + 0.05 * (t - T0)} played={cl(t, T0, T0 + 6)} />}</Phone>
      </div>
      <div style={{ ...fill, transform: `translateX(${(up ? -2100 : -1500) * left}px)` }}>
        <Say t={t} x={up ? 0 : 190} align={up ? "center" : "left"} y={up ? -620 : 350} size={up ? 290 : 190} max={up ? 1600 : 820} text={x[0]} at={[44.5, 44.9]} /><Say t={t} x={up ? 0 : 190} align={up ? "center" : "left"} y={up ? -280 : 550} size={up ? 290 : 190} max={up ? 1600 : 820} text={x[1]} at={[45.0, 45.4]} />
      </div>
      {[x[2], "", ""].map((q, i) => {
        const at = 46.42 + i * 0.2, p = pop(t, at, 8, 11);
        return t < at ? null : (
          <div key={i} style={{ ...abs(960, 250 + i * 225, 800, 195), ...(up ? { left: 560, top: -712 + i * 380, scale: "1.7" } : {}), background: "#fff", borderRadius: 34, boxShadow: "0 26px 60px rgba(50,80,0,.22)", transform: `translateX(${(1 - p) * (up ? 1100 : 700)}px) rotate(${(1 - p) * 9 + [-1.2, 0.8, -0.6][i]}deg)` }}>
            <div style={{ ...abs(30, 48, 100, 100), borderRadius: 50, background: [CORAL, "#2f5bff", GREEN][i], ...txt(62, "#fff"), display: "flex", alignItems: "center", justifyContent: "center" }}>?</div>
            {q ? <div style={{ ...abs(162, 0, 610, 195), display: "flex", alignItems: "center" }}><span style={{ ...txt(Math.min(46, fit(q, 46, 1130)), INK, 700), lineHeight: 1.22, whiteSpace: "normal" }}>{q}</span></div> : <><Bar x={162} y={64} w={[420, 540, 470][i]} h={26} c="#cfd4c8" /><Bar x={162} y={110} w={[300, 360, 520][i]} h={26} c="#e3e6de" /></>}
          </div>
        );
      })}
    </Ground>
  );
};

export const Audience: React.FC<SceneProps> = ({ t, x, pics, caps, up }) => {
  const T0 = b(27.25), go = io(cl(t, 51.0, 51.5)), tap = 53.05, on = 49.95, come = 1 - out(cl(t, 52.35, 52.75));
  return (
    <Ground c={SKY}>
      <div style={{ ...fill, transform: `translateY(${-go * 420}px)`, opacity: 1 - go }}>
        <Logo t={t} at={48.6} y={130} w={980} mark={pics[0]} name={x[0]} />
        <Say t={t} y={up ? 860 : 830} size={up ? 210 : 120} rows={up ? 2 : 1} text={x[1]} at={[49.95, 51.0]} />
      </div>
      <div style={{ ...fill, transform: `translateY(${(1 - go) * (up ? 2300 : 1700)}px)` }}>
        <Phone x={960} y={up ? 620 : 585} w={up ? 600 : 440}>
          {pics[1] ? <Screenshot src={pics[1]} /> : <CardScreen pic="050" z={1.1 + 0.05 * (t - 50)} played={cl(t, 51.3, 52.7)} />}
          {(x[2] || !pics[1]) && <Button y={90.8} text={x[2]} bg={t > tap ? MINT : INK} />}
        </Phone>
      </div>
      {[0, 1, 2, 3, 4].map((i) => {
        const p = pop(t, T0 + 0.1 + i * 0.08, 9, 12), c = out(cl(t, on + i * 0.09, on + 0.35 + i * 0.09)), land = pop(t, on + 0.2 + i * 0.09, 9, 16), s = 122;
        const cx = mix(960 + (i - 2) * 340, (up ? [250, 270, 960, 1650, 1670] : [250, 560, 960, 1360, 1670])[i], go), y = mix(610, (up ? [250, 760, -210, 760, 250] : [430, 760, 1700, 760, 430])[i], go), side = i === 0 || i === 4;
        return (
          <React.Fragment key={i}>
            <Eyes x={cx} y={y} s={s * p} lx={go > 0.5 ? (cx < 960 ? 0.9 : -0.9) : Math.sin(t * 2 + i) * 0.3} ly={go > 0.5 ? mix(0, 0.5, cl(t, 52.6, 52.9)) * (side ? 1 : 0.2) : mix(0, -0.6, cl(t, on, on + 0.2) * (1 - cl(t, on + 0.5, on + 0.8)))} lid={(t + i * 0.37) % 2.2 < 0.09 ? 0.9 : 0} />
            {caps && c > 0 && <Cap x={cx + 4} y={y - s * 0.46 - (1 - c) * 620 + (1 - land) * 14} s={215} swing={18 * Math.sin(t * 6 + i) * Math.exp(-Math.max(0, t - on - 0.4) * 1.2)} />}
          </React.Fragment>
        );
      })}
      <Thumb x={(up ? 1190 : 1132) + come * 320} y={(up ? 1135 : 960) + come * (up ? 1300 : 600) + (t > tap - 0.08 && t < tap + 0.12 ? 22 : 46)} s={up ? 1.25 : 0.95} tone="#8d5a3b" />
      <Tap t={t} at={tap} x={960} y={up ? 1190 : 1010} c={GREEN} />
    </Ground>
  );
};

const TICKS = [54.75, 54.98, 55.2, 55.42];
/** The quiz on the phone: a question and up to four answers; those between *stars* are right. */
const Quiz: React.FC<{ t: number; question: string; answers: string[]; button: string }> = ({ t, question, answers, button }) => {
  const txt = useTxt();
  let k = 0;
  return (
    <div style={{ ...fill, background: "#fff" }}>
      <At l={5} t={6} w={9} h={4.2} r={50} style={{ background: GREEN }} /><At l={17} t={6.9} w={38} h={1.3} r={9} style={{ background: "#23352d" }} /><At l={17} t={9} w={24} h={0.9} r={9} style={{ background: "#d3d8d0" }} />
      <At l={5} t={12.6} w={90} h={0.6} r={9} style={{ background: "#e8ebe4" }}><div style={{ width: "33%", height: "100%", background: MINT }} /></At>
      <At l={5} t={15.5} w={90} h={12} style={{ display: "flex", alignItems: "center" }}><span style={{ ...txt(Math.min(29, fit(question, 29, 1050)), INK, 700), whiteSpace: "normal", lineHeight: 1.28 }}>{question}</span></At>
      {answers.map((a, i) => {
        const right = /^\*.*\*$/.test(a.trim()), at = right ? TICKS[k++] : 99, p = pop(t, at, 12, 16), text = a.replace(/\*/g, "");
        return (
          <At key={i} l={5} t={30.5 + i * 13} w={90} h={11.4} r={18} style={{ background: t >= at ? "#e5f5ec" : "#f3f5f0", boxShadow: `inset 0 0 0 ${t >= at ? 3 : 2}px ${t >= at ? MINT : "#dfe4da"}` }}>
            <div style={{ position: "absolute", left: 16, top: "50%", width: 32, height: 32, marginTop: -16, borderRadius: 9, border: `3px solid ${t >= at ? MINT : "#aab4a8"}`, boxSizing: "border-box" }} />
            {t >= at && <div style={{ position: "absolute", left: 16, top: "50%", width: 32, height: 32, marginTop: -16, borderRadius: 9, background: MINT, transform: `scale(${p})` }}><svg viewBox="0 0 100 100" width="100%" height="100%"><path d="m24 52 18 18 34-38" stroke="#fff" strokeWidth="14" fill="none" strokeLinecap="round" strokeLinejoin="round" /></svg></div>}
            <div style={{ position: "absolute", left: 64, right: 12, top: 0, bottom: 0, display: "flex", alignItems: "center" }}><span style={{ ...txt(Math.min(24, fit(text, 24, 590)), INK, 700), whiteSpace: "normal", lineHeight: 1.22 }}>{text}</span></div>
          </At>
        );
      })}
      <Button y={88.5} text={button} />
    </div>
  );
};
/** The phone when the quiz is passed. */
const Passed: React.FC<{ title: string; button: string }> = ({ title, button }) => {
  const txt = useTxt();
  return (
    <div style={{ ...fill, background: "#eef8f1" }}>
      <At l={35} t={10} w={30} h={13.9}><Tick s={136} p={1} /></At>
      <At l={5} t={26} w={90} h={6} style={{ display: "flex", alignItems: "center", justifyContent: "center" }}><span style={txt(fit(title, 46, 390))}>{title}</span></At>
      <At l={5} t={36} w={90} h={34} r={24} style={{ background: "#fff" }}><div style={{ position: "absolute", left: "26%", top: 40 }}><Gift s={196} /></div></At>
      {[0, 1].map((i) => <At key={i} l={5} t={73 + i * 7} w={90} h={5.4} r={14} style={{ background: "#fff" }}><div style={{ ...abs(18, 17, 20, 20), borderRadius: 10, background: [SUN, LIME][i] }} /><Bar x={56} y={20} w={[230, 180][i]} h={14} c="#c3cbbf" /></At>)}
      <Button y={89.5} text={button} />
    </div>
  );
};
export const QuizReward: React.FC<SceneProps> = ({ t, x, pics, up }) => {
  const T0 = b(30.5), inn = out(cl(t, T0 - 0.02, T0 + 0.45)), next = io(cl(t, 55.72, 56.05)), G = 56.18, answers = x.slice(1, 5).filter(Boolean);
  const right = answers.flatMap((a, i) => (/^\*.*\*$/.test(a.trim()) ? [i] : []));
  return (
    <Ground c={GREEN}>
      <div style={{ ...abs(-80, -560, 2200, 2200), background: "radial-gradient(circle,rgba(201,242,107,.35),rgba(201,242,107,0) 60%)", opacity: next }} />
      <div style={{ ...fill, transformOrigin: "960px 570px", transform: up ? `translateY(${630 * next}px) scale(1.7)` : undefined }}>
      <Phone x={up ? 960 : mix(960, 520, next)} y={570 + (1 - inn) * 1500} w={455} tilt={up ? 0 : mix(0, -5, next)}>
        <Page x={-100 * next}><Quiz t={t} question={x[0]} answers={answers} button={x[5]} /></Page>
        <Page x={100 - 100 * next}>{pics[0] ? <Screenshot src={pics[0]} /> : <Passed title={x[6]} button={x[7]} />}</Page>
      </Phone>
      {t < 55.8 && right.map((i, k) => <Tap key={i} t={t} at={TICKS[k]} x={788} y={570 + (((30.5 + i * 13 + 5.7) / 100) - 0.5) * 455 * (2532 / 1170)} c={GREEN} />)}
      </div>
      {t < 55.8 && <div style={{ position: "absolute", left: up ? 1490 : 1290, top: up ? -470 : 330, transform: "rotate(6deg)" }}><Tick s={up ? 330 : 260} p={pop(t, 55.18, 9, 13)} bg={LIME} fg={GREEN} /></div>}
      <div style={{ ...fill, transformOrigin: "1290px 520px", transform: up ? "translate(-330px, -950px) scale(1.55)" : undefined }}>
      <Confetti t={t} at={G} x={1290} y={620} />
      {[0, 1, 2].map((i) => {
        const at = G + i * 0.13, p = pop(t, at, 8, 12), sel = io(cl(t, 56.95, 57.2)), me = i === 1;
        return t < at ? null : <div key={i} style={{ position: "absolute", left: 1165 + (i - 1) * 300, top: 400, width: 250, transform: `translateY(${(1 - p) * 420 - (me ? 26 * sel : -20 * sel)}px) scale(${me ? 1 + 0.32 * sel : 1 - 0.14 * sel})`, opacity: me ? 1 : 1 - 0.55 * sel, zIndex: me ? 2 : 1 }}><Gift s={250} c={[SKY, SUN, PINK][i]} r={["#2f5bff", CORAL, GREEN][i]} /></div>;
      })}
      <Say t={t} x={345} y={800} size={112} max={940} color="#fff" text={x[8]} at={[56.4, 57.6]} mark={MINT} />
      </div>
    </Ground>
  );
};

export const NoSkipping: React.FC<SceneProps> = ({ t, x, pics, caps, up }) => {
  const txt = useTxt();
  const T0 = b(33), go = io(cl(t, 60.45, 60.85)), hits = [59.0, 59.45, 59.9], inn = out(cl(t, T0, T0 + 0.4));
  let sh = 0;
  for (const h of hits) if (t > h) sh = 24 * Math.sin((t - h) * 60) * Math.exp(-(t - h) * 11);
  const last = hits.some((h) => t >= h - 0.09 && t < h + 0.1);
  return (
    <Ground c={PINK}>
      <div style={{ ...fill, transform: `translateX(${-go * (up ? 2500 : 1920)}px)${up ? " scale(1.5)" : ""}` }}>
        <div style={{ ...abs(410 + sh, 190 + (1 - inn) * 900, 1100, 619), borderRadius: 40, overflow: "hidden", boxShadow: "0 50px 110px rgba(120,40,20,.3)" }}>
          <P n={pics[0] || "050"} z={1.08} />
          <div style={{ position: "absolute", left: 50, right: 50, bottom: 40, height: 14, borderRadius: 7, background: "rgba(255,255,255,.45)" }}><div style={{ width: "34%", height: 14, borderRadius: 7, background: SUN }} /></div>
          <div style={{ position: "absolute", right: 0, bottom: 100, width: 330, height: 118, borderRadius: "59px 0 0 59px", background: last ? CORAL : "rgba(12,18,16,.86)", ...txt(fit(x[0], 62, 250), "#fff", 700), display: "flex", alignItems: "center", justifyContent: "center" }}><span style={{ position: "relative" }}>{x[0]}<span style={{ position: "absolute", left: -8, right: -8, top: "50%", height: 9, borderRadius: 5, background: "#fff", transform: `scaleX(${io(cl(t, hits[0], hits[0] + 0.25))})`, transformOrigin: "left" }} /></span></div>
        </div>
        <Thumb x={1450 + (1 - inn) * 200} y={670 + (1 - inn) * 500 + (last ? 0 : 44)} s={1.15} tone="#f0b48e" />
        {hits.map((h) => <Tap key={h} t={t} at={h} x={1370} y={650} c="#fff" />)}
      </div>
      <div style={{ ...fill, transform: `translateX(${(1 - go) * 1920}px)`, opacity: go > 0 ? 1 : 0 }}>
        <div style={{ ...abs(0, -3240, 3840, 7560), background: PAPER }} />
        {[0, 1, 2, 3, 4].map((i) => {
          const cx = 960 + (i - 2) * 350, got = i === 1 || i === 2 || i === 4, at = 61.35 + [0, 0, 0.3, 0, 0.6][i], k = cl(t, at, at + 0.42), rest = Math.max(0, t - at - 0.42), y = 770 - (1 - k * k) * 900, bounce = Math.abs(Math.sin(rest * 9)) * 40 * Math.exp(-rest * 6);
          return (
            <React.Fragment key={i}>
              {got && <><div style={{ position: "absolute", left: cx - 62, top: caps ? 178 : 262, transform: `scale(${pop(t, 62.55 + i * 0.07, 9, 13)})` }}><Tick s={124} p={1} /></div>{caps && <Cap x={cx + 4} y={410} s={225} />}</>}
              <Eyes x={cx} y={470} s={132} lx={got ? 0 : i === 0 ? -0.9 : 0.9} ly={got ? mix(-0.8, 0.8, k) : 0.4} lid={got ? 0 : 0.5} />
              {got && t > at && <div style={{ position: "absolute", left: cx - 105, top: y - 105 - bounce }}><Gift s={210} /></div>}
            </React.Fragment>
          );
        })}
        <Say t={t} y={up ? 960 : 890} size={up ? 220 : 104} rows={up ? 2 : 1} text={x[1]} at={[61.98, 63.4]} markAt={62.75} />
      </div>
    </Ground>
  );
};

export const WatchToWin: React.FC<SceneProps> = ({ t, x, caps, up }) => {
  const T0 = b(37), pr = Math.pow(cl(t, 67.4, 69.5), 0.9), px = 260 + 1400 * pr, won = 69.55;
  return (
    <Ground c={GREEN}>
      <Win t={t} at={T0 + 0.06} text={x[0]} color="#fff" bg={LIME} fg={GREEN} up={up} />
      {[0, 1, 2, 3, 4, 5].map((i) => {
        const cx = 960 + (i - 2.5) * 290, j = t > won ? Math.abs(Math.sin((t - won) * 8 + i)) * 40 * Math.exp(-(t - won) * 1.5) : 0;
        return (
          <React.Fragment key={i}>
            <Eyes x={cx} y={520 - j} s={118 * pop(t, T0 + 0.45 + i * 0.06)} lx={Math.max(-0.95, Math.min(0.95, (px - cx) / 380))} ly={0.7} lid={(t + i * 0.4) % 2.6 < 0.08 ? 0.9 : 0} />
            {caps && t > T0 + 0.6 && <Cap x={cx + 4} y={466 - j - (1 - out(cl(t, T0 + 0.6 + i * 0.05, T0 + 0.95 + i * 0.05))) * 500} s={205} c="#fff" d="#b9cfc0" />}
          </React.Fragment>
        );
      })}
      <div style={{ ...abs(260, 830, 1400, 30), borderRadius: 15, background: "rgba(255,255,255,.2)", transform: `scaleX(${out(cl(t, 66.6, 67.1))})` }}><div style={{ width: `${pr * 100}%`, height: 30, borderRadius: 15, background: LIME }} /></div>
      <div style={{ ...abs(px - 38, 807, 76, 76), borderRadius: 38, background: "#fff", transform: `scale(${pop(t, 67.0)})` }} />
      <div style={{ position: "absolute", left: 1560, top: 720 - (t > won ? 60 * Math.exp(-(t - won) * 3) * Math.abs(Math.sin((t - won) * 9)) : 0), transform: `scale(${pop(t, 67.1) * (t > won ? 1.25 : 1)})` }}><Gift s={200} /></div>
      <Confetti t={t} at={won} x={1660} y={760} />
    </Ground>
  );
};

export const RealPeople: React.FC<SceneProps> = ({ t, x, pics, up }) => {
  const txt = useTxt();
  const T0 = b(40), bots = io(cl(t, 74.45, 74.85)), tap = 73.0, give = io(cl(t, 73.15, 73.7)), thumb = 1 - out(cl(t, 72.4, 72.85)) + io(cl(t, 73.15, 73.5));
  return (
    <Ground c={SUN}>
      <Win t={t} at={T0 + 0.06} text={x[0]} bg={GREEN} up={up} />
      <div style={{ ...fill, transform: `translateX(${-bots * 2400}px)`, opacity: bots < 1 ? 1 : 0 }}>
        <Phone x={650} y={890 + (1 - out(cl(t, T0 + 0.25, T0 + 0.7))) * 900} w={480} tilt={-5}>
          {pics[0] ? <Screenshot src={pics[0]} /> : <div style={{ ...fill, background: "#fff" }}><At l={5} t={7} w={90} h={18} r={24} style={{ background: "#eef8f1" }}><div style={abs(24, 24, 140, 140)}><Gift s={140} /></div><Bar x={190} y={62} w={200} h={24} c="#23352d" /><Bar x={190} y={106} w={140} h={18} c="#c3cbbf" /></At>{[0, 1, 2].map((i) => <At key={i} l={5} t={38 + i * 9} w={90} h={7.4} r={16} style={{ background: "#f2f4ef" }}><Bar x={24} y={30} w={[260, 200, 230][i]} h={16} c="#c3cbbf" /></At>)}</div>}
          {(x[1] || !pics[0]) && <Button y={27.9} text={t >= tap ? x[2] || x[1] : x[1]} bg={t >= tap ? MINT : INK} size={30} />}
        </Phone>
        <Thumb x={740 + thumb * 400} y={700 + thumb * 900 + (Math.abs(t - tap) < 0.1 ? 0 : 24)} s={1.05} tone="#d99a6c" />
        <Tap t={t} at={tap} x={625} y={690} c={GREEN} />
        <div style={{ ...abs(mix(2000, 1130, give), 560, 900, 400) }}>
          <div style={{ position: "absolute", left: 50, top: -40 - 14 * Math.abs(Math.sin(t * 5)) }}><Gift s={300} c="#fff" /></div>
          <svg width="900" height="260" viewBox="0 0 900 260" style={{ position: "absolute", left: -20, top: 225, overflow: "visible" }}><path d="M20 70C10 30 60 20 110 34l130 20c70-14 150-26 210-6l450 20v190H470c-150 10-270-12-330-70C90 146 34 118 20 70Z" fill="#8d5a3b" /><path d="M620 40h400v240H620Z" fill={GREEN} /></svg>
        </div>
        <Eyes x={1500} y={430} s={100 * pop(t, 73.3)} lx={-0.6} ly={0.8} />
      </div>
      <div style={{ ...fill, transform: `translateX(${(1 - bots) * 2400}px)`, opacity: bots > 0 ? 1 : 0 }}>
        {[0, 1, 2].map((i) => {
          const d = cl(t, 75.7 + i * 0.12, 76.15 + i * 0.12);
          return <div key={i} style={{ position: "absolute", left: 320 + i * 480, top: 470 + 14 * Math.sin(t * 6 + i) * (1 - d) + 90 * d * d, transform: `rotate(${(i % 2 ? 1 : -1) * 24 * io(d)}deg)`, transformOrigin: "50% 100%", filter: `grayscale(${d}) brightness(${1 - 0.25 * d})` }}><Bot s={320} blink={d > 0.4} /></div>;
        })}
        {[0, 1, 2].map((i) => <div key={i} style={{ position: "absolute", left: 402 + i * 480, top: 860, ...txt(120, CORAL), transform: `scale(${pop(t, 75.55 + i * 0.1)})` }}>+0</div>)}
      </div>
    </Ground>
  );
};

const FACES: [string, string, string, number][] = [["100", "50% 20%", "50% 6%", 2.1], ["020", "50% 20%", "50% 20%", 2.3], ["021", "50% 20%", "50% 13%", 2.2], ["058", "55% 40%", "50% 30%", 1.5], ["022", "50% 20%", "50% 13%", 2.2], ["023", "50% 20%", "50% 13%", 2.3]];
const CHOSEN = [11, 13, 15, 20, 22, 24];
export const RightPeople: React.FC<SceneProps> = ({ t, x, up }) => {
  const T0 = b(43.5), foc = io(cl(t, 78.7, 79.15));
  return (
    <Ground c={SKY}>
      <Win t={t} at={T0 + 0.06} text={x[0]} bg={GREEN} up={up} />
      {Array.from({ length: 36 }, (_, i) => {
        const cx = up ? 210 + (i % 6) * 300 : 152 + (i % 9) * 202, y = up ? 400 + Math.floor(i / 6) * 290 : 372 + Math.floor(i / 9) * 196, k = CHOSEN.indexOf(i), on = k >= 0 ? pop(t, 78.75 + k * 0.13, 8, 12) : 0, p = pop(t, T0 + 0.35 + rnd(i, 3) * 0.4, 9, 12);
        return (
          <div key={i} style={{ ...abs(cx - 78, y - 78, 156, 156), opacity: k >= 0 ? 1 : 1 - 0.68 * foc, zIndex: k >= 0 ? 2 : 1, transform: `scale(${p * (1 + 0.2 * on) * (up ? 1.45 : 1)})` }}>
            <div style={{ ...fill, borderRadius: 78, background: ["#8fb9e6", "#9cc7a8", "#e7b99d", "#c9b2e6", "#e6d08f"][i % 5] }} />
            <Eyes x={78} y={80} s={46} lx={(rnd(i, 6) - 0.5) * 1.6} ly={(rnd(i, 7) - 0.5) * 1.2} />
            {k >= 0 && on > 0.02 && <><div style={{ position: "absolute", inset: -7, borderRadius: 90, overflow: "hidden", border: `9px solid ${GREEN}`, transform: `scale(${Math.min(1.05, on)})`, background: "#fff" }}><P n={FACES[k][0]} small style={{ objectPosition: FACES[k][1], transformOrigin: FACES[k][2] }} z={FACES[k][3]} /></div><div style={{ position: "absolute", right: -22, bottom: -14 }}><Tick s={62} p={on} /></div></>}
          </div>
        );
      })}
    </Ground>
  );
};

export const Answers: React.FC<SceneProps> = ({ t, x, up }) => {
  const txt = useTxt();
  const T0 = b(45.5), rows = x.slice(1, 5).filter(Boolean);
  return (
    <Ground c={LIME}>
      <Win t={t} at={T0 + 0.06} text={x[0]} bg={GREEN} up={up} />
      {rows.map((name, i) => {
        const ok = i < rows.length - 1 || rows.length < 2, at = ok ? 82.2 + i * 0.22 : 83.3, p = io(cl(t, at, at + 0.45)), inn = out(cl(t, T0 + 0.4 + i * 0.08, T0 + 0.8 + i * 0.08)), low = ok ? 0 : io(cl(t, 83.75, 84.0)), v = ok ? [0.92, 0.84, 0.78][i % 3] : 0.24;
        return (
          <div key={i} style={{ ...abs(250, 330 + i * 176, 1420, 150), ...(up ? { top: 380 + i * 250, scale: "1.25" } : {}), background: "#fff", borderRadius: 36, boxShadow: "0 20px 50px rgba(50,80,0,.16)", transform: `translateY(${(1 - inn) * 900}px) scale(${1 + 0.035 * low})` }}>
            <div style={{ ...abs(50, 0, 460, 150), display: "flex", alignItems: "center" }}><span style={txt(fit(name, 58, 450))}>{name}</span></div>
            <Bar x={540} y={55} w={680} h={42} c="#eceee6" /><Bar x={540} y={55} w={Math.max(42, 680 * v * p)} h={42} c={ok ? MINT : CORAL} />
            <div style={{ position: "absolute", right: 46, top: 28 }}>{ok ? <Tick s={94} p={pop(t, at + 0.35)} /> : <Cross s={94} p={pop(t, 83.85)} />}</div>
          </div>
        );
      })}
    </Ground>
  );
};

/** The customer gets it; from 91.75 on a friend is there too. */
const Gets: React.FC<SceneProps> = ({ t, x, caps, up }) => {
  const swap = io(cl(t, 89.72, 90.02)), hap = t > 92.0 ? Math.abs(Math.sin((t - 92.0) * 7)) * 46 * Math.exp(-(t - 92.0) * 1.6) : 0, pal = out(cl(t, 91.75, 92.1));
  return (
    <Ground c={PAPER}>
      {swap < 1 && <div style={{ ...fill, transform: `translateY(${-swap * 420}px)`, opacity: 1 - swap }}><Say t={t} y={up ? 260 : 170} size={up ? 200 : 132} rows={up ? 2 : 1} grow="up" text={x[0] ?? ""} at={[87.6, 89.28]} how="strike" markAt={89.25} /></div>}
      {t > 89.72 && <Say t={t} y={up ? 260 : 190} size={up ? 220 : 160} rows={up ? 2 : 1} grow="up" text={x[1] ?? ""} at={[89.95, 91.75]} markAt={90.9} />}
      <Customer x={960 - 260 * pal} y={770 - hap} s={176} lx={mix(mix(-0.4, 0.4, io(cl(t, 88.0, 89.0))), pal ? 0.7 : 0, cl(t, 89.4, 89.7))} ly={mix(0.55, -0.55, io(cl(t, 88.9, 89.5)))} lid={t > 89.78 && t < 89.88 ? 0.9 : 0.16 * (1 - cl(t, 89.88, 90.1))} tilt={t < 89.4 ? -4 : 3 * Math.sin((t - 89.4) * 5) * Math.exp(-(t - 89.4))} />
      {pal > 0 && <div style={{ transform: `translateX(${(1 - pal) * 1200}px)` }}><Eyes x={1240} y={770 - hap * 0.8} s={176} lx={-0.8} ly={0} lid={t > 92.75 && t < 92.85 ? 0.9 : 0} />{caps && <Cap x={1246} y={690 - hap * 0.8} s={300} swing={12 * Math.sin(t * 7)} />}</div>}
      <Confetti t={t} at={92.05} x={960} y={760} n={50} />
    </Ground>
  );
};
export const GetsIt: React.FC<SceneProps> = (p) => <Gets {...p} t={Math.min(p.t, 91.74)} />;
/** Goes on where "gets-it" ends, with its words. */
export const Cheers: React.FC<SceneProps> = (p) => <Gets {...p} x={["", p.x[0]]} />;

export const TryOne: React.FC<SceneProps> = ({ t, x, pics, up }) => {
  const txt = useTxt();
  const T0 = b(53), n = Math.floor(cl(t, 96.0, 98.3) * 14);
  return (
    <Ground c={GREEN}>
      <Say t={t} x={up ? 0 : 150} align={up ? "center" : "left"} y={up ? -780 : 300} size={up ? 270 : 150} max={up ? 1600 : 840} color="#fff" text={x[0]} at={[94.2, 95.15]} mark={MINT} />
      <Say t={t} x={up ? 0 : 150} align={up ? "center" : "left"} y={up ? -460 : 480} size={up ? 270 : 150} max={up ? 1600 : 840} color={LIME} text={x[1]} at={[95.19, 95.6]} mark={MINT} />
      <div style={{ ...fill, transformOrigin: "1390px 560px", transform: up ? "translate(-430px, 540px) scale(1.55)" : undefined }}>
      <Phone x={1390} y={560 + (1 - out(cl(t, T0 - 0.05, T0 + 0.5))) * 1500} w={440} tilt={5} bg="#000">{pics[0] ? <Screenshot src={pics[0]} /> : <VideoScreen pic="050" z={1.12 + 0.03 * (t - T0)} played={cl(t, T0, T0 + 6)} />}</Phone>
      {Array.from({ length: n }, (_, i) => {
        const at = 96 + (i / 14) * 2.3, a = i * 2.4 + 0.5;
        return <div key={i} style={{ position: "absolute", left: 1342 + Math.cos(a) * (355 + 60 * rnd(i, 3)), top: 497 + Math.sin(a) * (400 + 40 * rnd(i, 4)), transform: `scale(${pop(t, at, 9, 12)}) rotate(${(rnd(i, 5) - 0.5) * 20}deg)`, filter: "drop-shadow(0 12px 18px rgba(0,0,0,.3))" }}><Tick s={96} p={1} bg={i % 3 ? LIME : SUN} fg={GREEN} /></div>;
      })}
      </div>
      <div style={{ position: "absolute", left: up ? 160 : 156, top: up ? -100 : 720, textAlign: up ? "center" : undefined, textWrap: up ? "balance" : undefined, ...txt(up ? fit(x[2], 104, 2900) : fit(x[2], 56, 1500), "rgba(255,255,255,.86)", 700), whiteSpace: "normal", lineHeight: 1.3, width: up ? 1600 : 800, opacity: cl(t, 95.8, 96.1), transform: `translateY(${(1 - out(cl(t, 95.8, 96.2))) * 40}px)` }}>{x[2]}</div>
    </Ground>
  );
};

export const NameCard: React.FC<SceneProps> = ({ t, x, pics, caps, up }) => {
  const txt = useTxt();
  const T0 = b(56);
  return (
    <Ground c={PAPER}>
      <div style={{ ...fill, transform: `scale(${1 + 0.025 * cl(t, T0, b(60.5))})` }}>
        <Logo t={t} at={T0 + 0.05} y={up ? -160 : 170} w={up ? 1400 : 1240} mark={pics[0]} name={x[0]} />
        <Say t={t} y={up ? 300 : 505} size={up ? 150 : 92} text={x[1]} at={[T0 + 0.9, T0 + 1.6]} />
        <Say t={t} y={up ? 500 : 632} size={up ? 150 : 92} text={x[2]} at={[T0 + 1.75, T0 + 2.6]} markAt={T0 + 2.3} />
        {[0, 1, 2, 3, 4, 5, 6].map((i) => {
          const at = T0 + 4.2 + Math.abs(i - 3) * 0.09, cx = up ? 960 + (i - 3) * 225 : 240 + i * 240, y = (up ? 1370 : 1214) - 170 * pop(t, at, 7, 11), eyes = { x: cx, y, s: 84, lx: (3 - i) * 0.25, ly: -0.8, lid: (t + i * 0.43) % 2.1 < 0.09 ? 0.9 : 0 };
          return t < at ? null : i === 3 ? <Customer key={i} {...eyes} /> : <React.Fragment key={i}><Eyes {...eyes} />{caps && <Cap x={cx + 3} y={y - 38} s={146} />}</React.Fragment>;
        })}
        {x[3] && <div style={{ position: "absolute", left: 0, right: 0, top: 790, display: "flex", justifyContent: "center" }}><div style={{ background: INK, borderRadius: up ? 100 : 70, padding: up ? "42px 90px 48px" : "28px 64px 32px", ...txt(fit(x[3], up ? 92 : 52, 1200), "#fff", 700), transform: `scale(${pop(t, T0 + 3.5)})` }}>{x[3]}</div></div>}
      </div>
      <Ground c="#000" style={{ opacity: cl(t, b(60.5) - 0.45, b(60.5) - 0.03) }} />
    </Ground>
  );
};
