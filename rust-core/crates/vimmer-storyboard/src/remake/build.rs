//! Step 3 of a remake: the mapped scenes become a timeline and a project folder.
//!
//! - A scene that stands alone is the library scene filled ([`SceneTemplate::fill`]), fitted to
//!   the reference's look (its background decides dark or light, its accent is the accent).
//! - Scenes that share a layout become **instances of one scene master** made from the library
//!   scene ([`SceneTemplate::fill_master`]): the design is the master's, so changing it once
//!   changes every card; each instance has its own values, length and transition.
//! - A scene with steps keeps them inside: the library scene's `step-<n>-*` layers that have an
//!   `end_ms` (the row's highlight) are timed to step n, and rows it has no step for are taken out.
//! - Every scene lasts as long as in the reference and starts the way it did there (a cut has
//!   no transition, a dissolve or fade becomes a fade of the same length, a wipe a wipe). Its
//!   narration is the cleaned speech; nothing of the reference's sound or pictures is copied.
//! - A reference longer than a Vimmer video (10 minutes) is built in **parts** ([`parts`]): each
//!   part is the next run of scenes that fits, ending where a label changes (a new lesson) when one
//!   is near the end. The full table of rows goes beside the project.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use super::map::Mapping;
use super::outline::{OScene, Outline};
use crate::scene_template::{self, free_id, Fit, Format, SceneTemplate};

/// A part ends at most this long by default: under the 10-minute cap, with room for narration
/// that runs longer than the reference's speech.
pub const DEFAULT_PART_MS: u64 = 570_000;
/// The shortest scene built (a reference shot can be a few frames).
pub const MIN_SCENE_MS: u64 = 1_000;

/// The scenes of each part, as index ranges into the outline's scenes.
pub fn parts(o: &Outline, budget_ms: u64) -> Vec<std::ops::Range<usize>> {
    let mut out = Vec::new();
    let mut start = 0;
    while start < o.scenes.len() {
        let mut total = 0u64;
        let mut end = start;
        while end < o.scenes.len() {
            let d = o.scenes[end].duration_ms.max(MIN_SCENE_MS);
            if total + d > budget_ms && end > start {
                break;
            }
            total += d;
            end += 1;
        }
        if end < o.scenes.len() {
            // Prefer to end where a label slot changes (a new lesson), in the last quarter.
            let label = |i: usize| o.scenes[i].slots.get("label").cloned();
            let mut t = total;
            let mut best = None;
            for cut in (start + 1..end).rev() {
                t -= o.scenes[cut].duration_ms.max(MIN_SCENE_MS);
                if t * 4 < budget_ms * 3 {
                    break;
                }
                if label(cut).is_some() && label(cut) != label(cut - 1) {
                    best = Some(cut);
                    break;
                }
            }
            if let Some(b) = best {
                end = b;
            }
        }
        out.push(start..end);
        start = end;
    }
    out
}

/// How a remade scene starts, from how the reference's shot started.
fn transition(s: &OScene, first: bool) -> Value {
    if first {
        return Value::Null;
    }
    let ms = s.transition_ms.clamp(200, 1500).min(s.duration_ms.max(MIN_SCENE_MS) / 2);
    match s.starts.as_str() {
        "dissolve" | "fade" | "transition" => json!({"kind": "fade", "duration_ms": ms}),
        "wipe" => json!({"kind": "wipe_left", "duration_ms": ms}),
        _ => Value::Null,
    }
}

/// A scene shorter than its library default: every layer time (start, end, keyframes) scaled by
/// `to / from` so the animation ends inside it.
pub fn squeeze(scene: &mut Value, from_ms: u64, to_ms: u64) {
    if to_ms >= from_ms || from_ms == 0 {
        return;
    }
    let f = to_ms as f64 / from_ms as f64;
    let scale = |v: &mut Value| {
        if let Some(n) = v.as_f64() {
            *v = json!(((n * f).round() as u64).min(to_ms));
        }
    };
    for l in scene.get_mut("layers").and_then(Value::as_array_mut).into_iter().flatten() {
        for k in ["start_ms", "end_ms"] {
            if let Some(v) = l.get_mut(k) {
                scale(v);
            }
        }
        for kf in l.get_mut("keyframes").and_then(Value::as_array_mut).into_iter().flatten() {
            if let Some(v) = kf.get_mut("at_ms") {
                scale(v);
            }
        }
    }
    for kf in scene.get_mut("keyframes").and_then(Value::as_array_mut).into_iter().flatten() {
        if let Some(v) = kf.get_mut("at_ms") {
            scale(v);
        }
    }
    scene["duration_ms"] = json!(to_ms);
}

/// Times the `step-<n>-*` highlight layers of `scene` to the steps and drops rows beyond them.
pub fn time_steps(scene: &mut Value, steps: &[(u64, u64)], duration_ms: u64) {
    let Some(layers) = scene["layers"].as_array_mut() else { return };
    // `step-<n>-...` (with the dash: the Three steps scene's `step-1` is not a row of this kind).
    let row = |id: &str| -> Option<usize> {
        let rest = id.strip_prefix("step-")?;
        let (n, _) = rest.split_once('-')?;
        n.parse().ok()
    };
    layers.retain(|l| row(l["id"].as_str().unwrap_or("")).is_none_or(|n| n >= 1 && n <= steps.len()));
    for l in layers.iter_mut() {
        let Some(n) = row(l["id"].as_str().unwrap_or("")) else { continue };
        if l.get("end_ms").is_none() {
            continue;
        }
        let (on, off) = steps[n - 1];
        let on = on.min(duration_ms.saturating_sub(300));
        let off = off.clamp(on + 300, duration_ms);
        l["start_ms"] = json!(on);
        l["end_ms"] = json!(off);
    }
}

/// Each row's highlight (a `step-<n>-*` layer with an end) starts on its row's words of the
/// narration once the narration is synthesized (`cue`, `vimmer_dsl::cue_timing`); until then, or
/// when the words are not found, it keeps the reference's clock that [`time_steps`] gave it.
/// A row with nothing said gets no cue.
pub fn cue_steps(scene: &mut Value, cues: &[String]) {
    let Some(layers) = scene["layers"].as_array_mut() else { return };
    for l in layers.iter_mut() {
        let id = l["id"].as_str().unwrap_or("");
        let Some(n) = id.strip_prefix("step-").and_then(|r| r.split_once('-')).and_then(|(n, _)| n.parse::<usize>().ok()) else { continue };
        if l.get("end_ms").is_none() {
            continue;
        }
        if let Some(cue) = cues.get(n.wrapping_sub(1)).filter(|c| !c.is_empty()) {
            l["cue"] = json!(cue);
        }
    }
}

/// One built scene, for the summary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Built {
    pub scene: usize,
    pub id: String,
    pub template: String,
    /// The scene master it is an instance of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub master: Option<String>,
    pub duration_ms: u64,
    /// Text layers made smaller to fit (id), and those that may still overflow.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub smaller: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overflow: Vec<String>,
}

/// A timeline made from (part of) an outline.
#[derive(Debug, Clone)]
pub struct Made {
    pub timeline: Value,
    pub built: Vec<Built>,
    /// Scenes that could not be made (scene number, why).
    pub failed: Vec<(usize, String)>,
}

fn speech_of(s: &OScene) -> String {
    s.speech.clone().unwrap_or_default()
}

/// The values a mapping gives, with the narration.
fn values_with_speech(t: &SceneTemplate, m: &Mapping, s: &OScene) -> Map<String, Value> {
    let mut v = m.values.clone();
    if let Some(slot) = t.meta.slots.iter().find(|x| x.spoken) {
        let max = slot.max.map_or(crate::template::DEFAULT_TEXT_MAX, |x| x as usize);
        let _ = max;
        v.insert(slot.id.clone(), Value::String(speech_of(s)));
    }
    v
}

/// The spoken slot of a template, its limit raised so a long narration fits (a library scene's
/// limit is for typing a line, a remade scene says what the reference said).
fn roomy(t: &SceneTemplate) -> SceneTemplate {
    let mut t = t.clone();
    for s in t.meta.slots.iter_mut().filter(|s| s.spoken) {
        s.max = Some(5_000.0);
    }
    t
}

/// Builds the scenes `range` of `o` with their mappings.
pub fn timeline(o: &Outline, maps: &[Mapping], library: &[SceneTemplate], range: std::ops::Range<usize>) -> Made {
    let format = if o.orientation == "portrait" { Format::Portrait } else { Format::Landscape };
    let (w, h) = format.resolution();
    let mut colors = json!({"background": o.background});
    if let Some(a) = &o.accent {
        colors["primary"] = json!(a);
    }
    let mut tl = json!({"fps": 30, "resolution": {"width": w, "height": h}, "subtitles": [], "brand": {"colors": colors}, "scenes": []});
    let mut built = Vec::new();
    let mut failed = Vec::new();
    // Layout id → (master id, template id), made on first use.
    let mut masters: BTreeMap<String, (String, String)> = BTreeMap::new();
    let layout_size = |l: &str| o.scenes[range.clone()].iter().filter(|s| s.layout.as_deref() == Some(l)).count();
    for i in range.clone() {
        let s = &o.scenes[i];
        let m = &maps[i];
        let Some(t) = library.iter().find(|t| t.meta.id == m.template && t.supports(format)) else {
            failed.push((s.n, format!("no library scene `{}`", m.template)));
            continue;
        };
        let t = roomy(t);
        let values = values_with_speech(&t, m, s);
        let first = tl["scenes"].as_array().is_some_and(Vec::is_empty);
        let dur = s.duration_ms.max(MIN_SCENE_MS);
        let after = tl["scenes"].as_array().map(|a| a.len()).and_then(|n| n.checked_sub(1));
        let shared = s.layout.as_deref().filter(|l| layout_size(l) >= 2 && s.steps.len() < 2);
        if let Some(layout) = shared {
            // An instance of the layout's master.
            let entry = masters.get(layout).cloned();
            let master_id = match entry {
                Some((id, tid)) if tid == t.meta.id => Some(id),
                Some(_) => None,
                None => match t.fill_master(&tl, after, &values) {
                    Ok(fm) => {
                        let id = fm.master["id"].as_str().unwrap_or("").to_string();
                        let mut master = fm.master;
                        // As long as its shortest row at most.
                        let shortest = o.scenes[range.clone()].iter().filter(|x| x.layout.as_deref() == Some(layout)).map(|x| x.duration_ms.max(MIN_SCENE_MS)).min().unwrap_or(dur);
                        let default = master["scene"]["duration_ms"].as_u64().unwrap_or(0);
                        squeeze(&mut master["scene"], default, shortest);
                        master["name"] = json!(format!("{} (layout {layout})", t.meta.name));
                        let comps = tl.as_object_mut().expect("object").entry("components").or_insert_with(|| json!({"scenes": []}));
                        comps["scenes"].as_array_mut().expect("array").push(master);
                        masters.insert(layout.to_string(), (id.clone(), t.meta.id.clone()));
                        Some(id)
                    }
                    Err(e) => {
                        failed.push((s.n, e.to_string()));
                        continue;
                    }
                },
            };
            if let Some(mid) = master_id {
                // The values must fit as a plain fill does.
                if let Err(e) = t.fill(format, &values, &Fit::none()) {
                    failed.push((s.n, e.to_string()));
                    continue;
                }
                let given: Map<String, Value> = values.into_iter().filter(|(k, _)| k != scene_template::ACCENT_SLOT).collect();
                let id = free_id(&tl, &format!("{mid}-{}", s.n));
                let mut overrides = json!({"duration_ms": dur});
                overrides["transition_in"] = transition(s, first);
                let inst = json!({"id": id, "master": mid, "values": given, "overrides": overrides});
                tl["scenes"].as_array_mut().expect("array").push(inst);
                built.push(Built { scene: s.n, id, template: t.meta.id.clone(), master: Some(mid), duration_ms: dur, smaller: Vec::new(), overflow: Vec::new() });
                continue;
            }
        }
        let fit = scene_template::fit(&tl, after);
        match t.fill(format, &values, &fit) {
            Ok(f) => {
                let mut scene = f.scene;
                let id = free_id(&tl, &format!("{}-{}", t.meta.id, s.n));
                scene["id"] = json!(id);
                let default = scene["duration_ms"].as_u64().unwrap_or(0);
                squeeze(&mut scene, default, dur);
                scene["duration_ms"] = json!(dur);
                let tr = transition(s, first);
                if tr.is_null() {
                    scene.as_object_mut().expect("scene").remove("transition_in");
                } else {
                    scene["transition_in"] = tr;
                }
                if s.steps.len() >= 2 {
                    let steps: Vec<(u64, u64)> = s.steps.iter().take(5).map(|st| (st.start_ms, st.end_ms)).collect();
                    time_steps(&mut scene, &steps, dur);
                    let cues: Vec<String> = s.steps.iter().take(5).map(|st| st.speech.trim().to_string()).collect();
                    cue_steps(&mut scene, &cues);
                }
                let smaller: Vec<String> = super::fit::shrink(&scene, (w, h)).into_iter().map(|c| c.0).collect();
                let overflow = super::fit::fit_scene(&mut scene, (w, h));
                tl["scenes"].as_array_mut().expect("array").push(scene);
                built.push(Built { scene: s.n, id, template: t.meta.id.clone(), master: None, duration_ms: dur, smaller, overflow });
            }
            Err(e) => failed.push((s.n, e.to_string())),
        }
    }
    fit_instances(&mut tl, &mut built, (w, h));
    Made { timeline: tl, built, failed }
}

/// Instances whose text would overflow get a smaller font in their own overrides.
fn fit_instances(tl: &mut Value, built: &mut [Built], frame: (u32, u32)) {
    let mut derived = tl.clone();
    if vimmer_dsl::components::materialize(&mut derived).is_err() {
        return;
    }
    let Some(scenes) = tl["scenes"].as_array_mut() else { return };
    for (k, scene) in scenes.iter_mut().enumerate() {
        if scene.get("master").is_none() {
            continue;
        }
        let changes = super::fit::shrink(&derived["scenes"][k], frame);
        let Some(b) = built.iter_mut().find(|b| scene["id"] == b.id.as_str()) else { continue };
        for (id, size, fits) in changes {
            scene["overrides"]["layers"][id.as_str()]["font_size"] = json!(size);
            b.smaller.push(id.clone());
            if !fits {
                b.overflow.push(id);
            }
        }
    }
}

/// Problems of a built timeline: it derives (masters) and is a valid timeline.
pub fn check(timeline: &Value) -> Result<(), Vec<String>> {
    let mut t = timeline.clone();
    vimmer_dsl::components::materialize(&mut t).map_err(|e| e.iter().map(|x| x.message.clone()).collect::<Vec<_>>())?;
    let parsed: vimmer_dsl::VideoTimeline = serde_json::from_value(t).map_err(|e| vec![e.to_string()])?;
    vimmer_dsl::validate(&parsed).map_err(|e| e.iter().map(ToString::to_string).collect())
}

/// Rows of the table written beside the project: one per outline scene, in every part.
pub fn rows_csv(o: &Outline, maps: &[Mapping], parts: &[std::ops::Range<usize>]) -> String {
    let mut slot_ids: Vec<String> = Vec::new();
    for m in maps {
        for k in m.values.keys() {
            if !slot_ids.contains(k) {
                slot_ids.push(k.clone());
            }
        }
    }
    let esc = |s: &str| {
        if s.contains([',', '"', '\n']) {
            format!("\"{}\"", s.replace('"', "\"\""))
        } else {
            s.to_string()
        }
    };
    let mut out = String::new();
    let mut head = vec!["scene".to_string(), "part".into(), "start_s".into(), "length_s".into(), "layout".into(), "library_scene".into()];
    head.extend(slot_ids.iter().cloned());
    head.push("narration".into());
    out.push_str(&head.iter().map(|h| esc(h)).collect::<Vec<_>>().join(","));
    out.push('\n');
    for (i, s) in o.scenes.iter().enumerate() {
        let part = parts.iter().position(|r| r.contains(&i)).map_or(0, |p| p + 1);
        let m = &maps[i];
        let mut row = vec![
            s.n.to_string(),
            part.to_string(),
            format!("{:.1}", s.start_ms as f64 / 1000.0),
            format!("{:.1}", s.duration_ms as f64 / 1000.0),
            s.layout.clone().unwrap_or_default(),
            m.template.clone(),
        ];
        for k in &slot_ids {
            row.push(match m.values.get(k) {
                Some(Value::String(t)) => t.clone(),
                Some(v) => v.to_string(),
                None => String::new(),
            });
        }
        row.push(s.speech.clone().unwrap_or_else(|| "(unknown)".into()));
        out.push_str(&row.iter().map(|c| esc(c)).collect::<Vec<_>>().join(","));
        out.push('\n');
    }
    out
}
