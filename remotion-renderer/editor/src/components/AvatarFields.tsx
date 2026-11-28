// 数字人讲解人 controls: the photo and look in the Brand tab, 「生成数字人」 with its status and
// progress, and the per-scene settings in the Scene tab. Logic in avatarUi.ts, desktop calls in
// avatar.ts; `useAvatar` (one per editor window) holds the engine state, the status and the job.
import { useCallback, useEffect, useRef, useState, type Dispatch } from "react";
import type { Avatar, LogoCorner, SceneAvatar, VideoTimeline } from "../../../src/types/timeline";
import type { Action } from "../state";
import type { CheckFinding } from "../renderOptions";
import {
  AVATAR_DEFAULTS,
  CORNERS,
  CORNER_LABELS,
  aboutTime,
  anySceneAvatar,
  defaultAvatar,
  needsGenerating,
  overTextFix,
  parseProgress,
  progressFraction,
  sceneAvatar,
  statusLines,
  type AvatarEnv,
  type AvatarProgress,
  type AvatarStatus,
} from "../avatarUi";
import { avatarEnv, avatarStatus, cancelAvatarGenerate, listenAvatar, probeFace, startAvatarGenerate, type ProbeResult } from "../avatar";
import { Field, MediaInput } from "./fields";

export type AvatarJob =
  | { status: "idle" }
  | { status: "running"; progress: AvatarProgress | null }
  | { status: "done" }
  | { status: "cancelled" }
  | { status: "failed"; error: string };

export type AvatarController = {
  env: AvatarEnv | null;
  status: AvatarStatus | null;
  job: AvatarJob;
  generate: () => void;
  cancel: () => void;
  refresh: () => void;
};

/**
 * The engine state (once), the clip status (after each edit, debounced) and the generation job.
 * `options` are the render panel's choices (the voice decides the speech). `onGenerated` runs
 * once after a successful generation (「先生成再渲染」 renders then).
 */
export const useAvatar = (timeline: VideoTimeline, text: string, options: () => unknown, onGenerated: () => void): AvatarController => {
  const [env, setEnv] = useState<AvatarEnv | null>(null);
  const [status, setStatus] = useState<AvatarStatus | null>(null);
  const [job, setJob] = useState<AvatarJob>({ status: "idle" });
  const [tick, setTick] = useState(0);
  const generatedRef = useRef(onGenerated);
  generatedRef.current = onGenerated;
  const has = anySceneAvatar(timeline);

  useEffect(() => void avatarEnv().then(setEnv), []);
  useEffect(() => {
    if (!has) {
      setStatus(null);
      return;
    }
    let live = true;
    const handle = window.setTimeout(() => void avatarStatus(text).then((s) => live && setStatus(s)), 400);
    return () => {
      live = false;
      window.clearTimeout(handle);
    };
  }, [text, has, tick]);
  useEffect(() => {
    let off: (() => void) | null = null;
    let live = true;
    void listenAvatar(
      (p) => p.kind === "stage" && setJob((j) => (j.status === "running" ? { status: "running", progress: parseProgress(j.progress, p.name) } : j)),
      (f) => {
        setJob(f.ok ? { status: "done" } : f.cancelled ? { status: "cancelled" } : { status: "failed", error: f.error ?? "unknown error" });
        setTick((t) => t + 1);
        if (f.ok) generatedRef.current();
      },
    ).then((u) => (live ? (off = u) : u()));
    return () => {
      live = false;
      off?.();
    };
  }, []);

  const generate = useCallback(() => {
    setJob({ status: "running", progress: null });
    startAvatarGenerate(text, options()).catch((e) => setJob({ status: "failed", error: String(e) }));
  }, [text, options]);
  const cancel = useCallback(() => void cancelAvatarGenerate(), []);
  const refresh = useCallback(() => setTick((t) => t + 1), []);
  return { env, status, job, generate, cancel, refresh };
};

const CornerPicker = ({ value, onChange, name, inherit }: { value: LogoCorner | undefined; onChange: (c: LogoCorner | undefined) => void; name: string; inherit?: string }) => (
  <div className="segmented" role="radiogroup" aria-label={name} data-avatar-corner={name}>
    {inherit !== undefined && (
      <button type="button" role="radio" aria-checked={value === undefined} className={`seg${value === undefined ? " active" : ""}`} onClick={() => onChange(undefined)}>
        {inherit}
      </button>
    )}
    {CORNERS.map((c) => (
      <button key={c} type="button" role="radio" aria-checked={value === c} className={`seg${value === c ? " active" : ""}`} data-corner={c} onClick={() => onChange(c)}>
        {CORNER_LABELS[c]}
      </button>
    ))}
  </div>
);

/** Face check of the chosen photo, run in the background whenever the photo changes. */
const useProbe = (photo: string): ProbeResult | "checking" | null => {
  const [result, setResult] = useState<ProbeResult | "checking" | null>(null);
  useEffect(() => {
    if (!photo) {
      setResult(null);
      return;
    }
    let live = true;
    setResult("checking");
    const handle = window.setTimeout(() => void probeFace(photo).then((r) => live && setResult(r)), 300);
    return () => {
      live = false;
      window.clearTimeout(handle);
    };
  }, [photo]);
  return result;
};

const ProbeLine = ({ photo }: { photo: string }) => {
  const r = useProbe(photo);
  if (!r) return null;
  if (r === "checking") return <div className="dim" data-avatar-probe="checking">Checking for a face in the photo…</div>;
  if (!r.ok) return <div className="field-error" data-avatar-probe="error">Face check did not finish: {r.error}</div>;
  const cls = r.state === "found" ? "ok" : r.state === "no_face" || r.state === "missing" ? "bad" : "dim";
  return <div className={cls} data-avatar-probe={r.state}>{r.state === "no_face" ? "✗ No clear front-facing face found: try another photo" : r.zh}</div>;
};

/** 「生成数字人」: status per run, the button (or why it is off), progress and 取消. */
export const AvatarGenerate = ({ av, timeline }: { av: AvatarController; timeline: VideoTimeline }) => {
  if (!anySceneAvatar(timeline)) return null;
  const lines = statusLines(av.status);
  const ready = av.env?.state === "ready";
  const running = av.job.status === "running";
  const p = av.job.status === "running" ? av.job.progress : null;
  const pct = Math.round(progressFraction(p) * 100);
  const left = p?.text.match(/about \d+ (?:min|s)\b|约 [^)）]+/)?.[0];
  const total = av.status?.ok ? av.status.missing_estimate_s : 0;
  return (
    <div className="subform" data-avatar-generate>
      {av.status && !av.status.ok && <div className="field-error">Cannot read the narrator avatar status: {av.status.error}</div>}
      {lines.length > 0 && (
        <ul className="avatar-status" data-avatar-status>
          {lines.map((l, i) => (
            <li key={i} className={l.ready ? "ok" : "warn"}>
              {l.label}
              {l.scenes.length > 0 && <span className="dim mono"> {l.scenes.join(", ")}</span>}
            </li>
          ))}
        </ul>
      )}
      {running ? (
        <div data-avatar-progress>
          <div className="render-stage dim">{p ? `Part ${Math.max(p.run, 1)}/${Math.max(p.runs, 1)} · ${p.total ? `${p.done}/${p.total} frames` : p.text}` : "Preparing…"}</div>
          <div className="render-bar" aria-label={`${pct} percent`}>
            <span style={{ width: `${pct}%` }} />
          </div>
          <div className="row">
            <span className="mono dim">{pct}% · {left ? `${left} left` : total ? `${aboutTime(total)} in all` : ""}</span>
            <span className="spacer" />
            <button className="btn small danger" onClick={av.cancel} data-avatar-cancel>Cancel</button>
          </div>
        </div>
      ) : (
        <>
          <button
            className="btn small primary"
            disabled={!ready || !needsGenerating(av.status)}
            title={ready ? undefined : av.env?.zh}
            onClick={av.generate}
            data-avatar-start
          >
            Generate narrator avatar{needsGenerating(av.status) ? ` (${aboutTime(total)})` : ""}
          </button>
          {!ready && av.env && <div className="hint dim" data-avatar-env={av.env.state}>{av.env.zh}</div>}
          {ready && !needsGenerating(av.status) && av.status?.ok && <div className="hint dim">All generated: the render will use them directly.</div>}
        </>
      )}
      {av.job.status === "cancelled" && <div className="dim">Cancelled; nothing half-finished was left behind.</div>}
      {av.job.status === "failed" && <div className="field-error">Generation failed: {av.job.error}</div>}
      {av.job.status === "done" && <div className="ok">✓ Narrator avatar generated</div>}
    </div>
  );
};

/** The Brand tab's 讲解人 section: photo, look, generation. */
export const AvatarSection = ({ timeline, dispatch, av }: { timeline: VideoTimeline; dispatch: Dispatch<Action>; av: AvatarController }) => {
  const a = defaultAvatar(timeline);
  const set = (patch: Partial<Avatar> | null) => dispatch({ type: "setAvatar", patch });
  const fromBrand = !timeline.avatar && !!timeline.brand?.avatar;
  return (
    <div className="subform" data-avatar-section>
      <div className="section-title">Narrator avatar</div>
      <div className="dim">A talking portrait in the corner; its mouth follows the narration.{fromBrand ? " Using the brand settings for now; changes are saved to this video." : ""}</div>
      <Field label="Narrator photo or video" hint="PNG / JPEG / MP4 / MOV">
        <MediaInput kind="avatar" value={a?.photo ?? ""} placeholder="assets/me.mp4" onChange={(v) => set(v ? { photo: v } : null)} />
      </Field>
      <div className="hint dim">
        Best: a ~30 s video of you talking calmly to the camera (fixed camera, even light, mouth not covered); only the mouth is
        redrawn, so the head, eyes and body stay real. A photo also works: one clear front-facing face, head and shoulders.
      </div>
      {a?.photo && <ProbeLine photo={a.photo} />}
      {a?.photo && (
        <>
          <Field label="Corner">
            <CornerPicker name="default" value={a.corner ?? AVATAR_DEFAULTS.corner} onChange={(c) => set({ corner: c })} />
          </Field>
          <Field label="Size" hint={`${Math.round((a.size ?? AVATAR_DEFAULTS.size) * 100)}% of frame height`}>
            <input type="range" data-avatar-size min={0.1} max={0.6} step={0.01} value={a.size ?? AVATAR_DEFAULTS.size} onChange={(e) => set({ size: Number(e.target.value) })} />
          </Field>
          <Field label="Shape">
            <div className="segmented" role="radiogroup" aria-label="Shape">
              {(["circle", "rounded"] as const).map((s) => (
                <button key={s} type="button" role="radio" aria-checked={(a.shape ?? "circle") === s} className={`seg${(a.shape ?? "circle") === s ? " active" : ""}`} data-avatar-shape={s} onClick={() => set({ shape: s })}>
                  {s === "circle" ? "Circle" : "Rounded square"}
                </button>
              ))}
            </div>
          </Field>
          <label className="check">
            <input type="checkbox" data-avatar-border checked={!!a.border} onChange={(e) => set({ border: e.target.checked ? { color: AVATAR_DEFAULTS.borderColor, width: AVATAR_DEFAULTS.borderWidth } : undefined })} />
            Border
            {a.border && (
              <input type="color" aria-label="Border color" value={(a.border.color ?? AVATAR_DEFAULTS.borderColor).slice(0, 7).toLowerCase()} onChange={(e) => set({ border: { ...a.border, color: e.target.value.toUpperCase() } })} />
            )}
          </label>
          <details className="render-advanced">
            <summary>Advanced</summary>
            <Field label="Margin" hint="0.04 = default">
              <input type="number" data-avatar-margin min={0} max={0.3} step={0.01} value={a.margin ?? AVATAR_DEFAULTS.margin} onChange={(e) => set({ margin: Number(e.target.value) })} />
            </Field>
          </details>
          <div className="hint ok" data-avatar-look-note>Changing the corner, size, shape or border does not need regenerating.</div>
          <AvatarGenerate av={av} timeline={timeline} />
          <button className="btn ghost small" onClick={() => set(null)} data-avatar-remove>Remove narrator</button>
        </>
      )}
    </div>
  );
};

/** The Scene tab: 「本场景显示讲解人」, its corner, another photo, and fixes for covered text. */
export const SceneAvatarFields = ({
  timeline,
  index,
  dispatch,
  findings,
  onCheck,
}: {
  timeline: VideoTimeline;
  index: number;
  dispatch: Dispatch<Action>;
  /** The latest check's findings (the over-text fixes of this scene are offered here). */
  findings: CheckFinding[];
  onCheck?: () => void;
}) => {
  const scene = timeline.scenes[index];
  const def = defaultAvatar(timeline);
  if (!scene || (!def && !scene.avatar)) return null;
  const own = scene.avatar ?? {};
  const shown = sceneAvatar(timeline, index);
  const set = (patch: Partial<SceneAvatar> | null) => dispatch({ type: "setSceneAvatar", index, patch });
  const fixes = findings.map(overTextFix).filter((f): f is NonNullable<typeof f> => !!f && f.index === index);
  return (
    <div className="subform" data-scene-avatar>
      <div className="section-title">Narrator avatar</div>
      <label className="check">
        <input type="checkbox" data-scene-avatar-toggle checked={shown !== null} onChange={(e) => set({ enabled: e.target.checked })} />
        Show the narrator in this scene
      </label>
      {shown && (
        <>
          <Field label="Corner">
            <CornerPicker name="scene" value={own.corner} inherit={`Default (${CORNER_LABELS[def?.corner ?? AVATAR_DEFAULTS.corner]})`} onChange={(c) => set({ corner: c })} />
          </Field>
          <Field label="Use a different photo" hint="Leave empty to use the default photo (needs regenerating)">
            <MediaInput kind="image" value={own.photo ?? ""} placeholder={def?.photo ?? "assets/other.png"} onChange={(v) => set({ photo: v || undefined })} />
          </Field>
          {fixes.map((f) => (
            <div key={f.corner} className="row warn" data-avatar-fix={f.corner}>
              <span>The narrator covers the text</span>
              <span className="spacer" />
              <button className="btn small" onClick={() => set({ corner: f.corner })}>Move to {CORNER_LABELS[f.corner].toLowerCase()}</button>
            </div>
          ))}
          {onCheck && fixes.length === 0 && (
            <button className="btn ghost small" onClick={onCheck} data-avatar-check>Check whether it covers the text</button>
          )}
        </>
      )}
      {(scene.avatar && Object.keys(scene.avatar).length > 0) && (
        <button className="btn ghost small" onClick={() => set(null)}>Restore default</button>
      )}
    </div>
  );
};
