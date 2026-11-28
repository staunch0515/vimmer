//! Components: shared layers and scene masters (docs/组件设计-共用图层与场景母版.md).
//!
//! A **shared layer** (`components.layers`) is one layer defined once and shown in several scenes:
//! `show_in` says where (`"all"`, the default; `{"except": [...]}`; `{"only": [...]}`), so a new
//! scene gets it at once, and `per_scene` holds what is different in one scene (any field, the
//! keyframes as a whole). A **scene master** (`components.scenes`) is a whole scene with places to
//! fill (`slots`, written `[[slot_id]]` in its strings; the video templates' `{{…}}` stay theirs):
//! a scene that says `"master": "<id>"` is an instance, with its `values` and its `overrides`
//! (`overrides.layers.<layer id>`: a patch, or `null` to leave that layer out; other keys: the
//! scene's own fields).
//!
//! The document keeps every scene **materialized**: an instance's layers and fields, and the
//! shared layers in each scene they show in, are written out like any others, so the renderer and
//! every tool read an ordinary timeline, and the editor edits ordinary layers. [`materialize`]
//! derives them again from the definitions (the editor does the same after each edit,
//! `editor/src/components.ts`, checked against the same fixtures), so a stale or hand-edited copy
//! never reaches a render: [`expand`] runs it before the built-in scene templates
//! ([`crate::template`]), and everything that expanded those now calls [`expand`].
//!
//! Rules: a shared layer's id is reserved (a layer with that id in a scene is that shared layer);
//! extra layers of an instance follow the master's layers; a shared layer is drawn above the
//! scene's layers of the same `z`; times and keyframes of a shared layer past a scene's end are
//! cut there. Values are checked against their slots.
//!
//! Nesting: a master may be based on another ([`flattened`]: its `scene` is then like an
//! instance), and a shared layer's `show_in` / `per_scene` may name a master as `@<master>` (every
//! scene of that master or of one based on it).
//!
//! Positions: in a master, `[[@n]]` / `[[@count]]` number the instances and `$each` repeats a
//! layer once per instance (`$step` picks a copy's values); `components.bound` puts a master's
//! count in an ordinary scene; and in a master or a shared layer `{"$along": …}` is a number by
//! the scene's place in the whole video (a progress bar across every scene).

use std::collections::BTreeSet;

use serde_json::{Map, Value};

use crate::model::VideoTimeline;
use crate::template::{expand_templates, TemplateError};

/// `[[slot_id]]`: where a master's slot value goes.
pub const SLOT_OPEN: &str = "[[";
pub const SLOT_CLOSE: &str = "]]";
/// Text slots without a `max` hold at most this many characters (as in video templates).
pub const DEFAULT_TEXT_MAX: usize = 200;

fn err(scene: &str, message: impl Into<String>) -> TemplateError {
    TemplateError { scene: scene.to_string(), message: message.into() }
}

/// Every `[[id]]` in `text`, in order.
pub fn slot_refs(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find(SLOT_OPEN) {
        let after = &rest[start + 2..];
        let Some(end) = after.find(SLOT_CLOSE) else { break };
        out.push(after[..end].trim());
        rest = &after[end + 2..];
    }
    out
}

/// `v` with every `[[id]]` replaced: a string that is exactly one placeholder takes the value
/// itself (a number stays a number), inside a longer string it is written as text. A placeholder
/// without a value is left as it is.
pub fn fill(v: &Value, values: &Map<String, Value>) -> Value {
    match v {
        Value::String(s) => {
            let t = s.trim();
            if let Some(id) = t.strip_prefix(SLOT_OPEN).and_then(|r| r.strip_suffix(SLOT_CLOSE)) {
                if !id.contains(SLOT_OPEN) && !id.contains(SLOT_CLOSE) {
                    if let Some(value) = lookup(values, id) {
                        return value;
                    }
                }
            }
            let mut out = String::with_capacity(s.len());
            let mut rest = s.as_str();
            while let Some(start) = rest.find(SLOT_OPEN) {
                let after = &rest[start + 2..];
                let Some(end) = after.find(SLOT_CLOSE) else { break };
                out.push_str(&rest[..start]);
                match lookup(values, &after[..end]).as_ref() {
                    Some(Value::String(text)) => out.push_str(text),
                    Some(Value::Null) | None => out.push_str(&rest[start..start + 2 + end + 2]),
                    Some(other) => out.push_str(&other.to_string()),
                }
                rest = &after[end + 2..];
            }
            out.push_str(rest);
            Value::String(out)
        }
        Value::Array(a) => Value::Array(a.iter().map(|i| fill(i, values)).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, i)| (k.clone(), fill(i, values))).collect()),
        other => other.clone(),
    }
}

/// The value of placeholder `key`: a slot or a position (`@n`, `@count`, `@i`, `@count.<master>`),
/// with an optional zero padding written `|00` (`[[@n|00]]` is "03" for the third).
fn lookup(values: &Map<String, Value>, key: &str) -> Option<Value> {
    let (name, pad) = match key.split_once('|') {
        Some((n, p)) => (n.trim(), p.trim().len()),
        None => (key.trim(), 0),
    };
    let v = values.get(name)?.clone();
    if pad == 0 {
        return Some(v);
    }
    match v.as_f64() {
        Some(n) => Some(Value::String(format!("{:0pad$}", n.round() as i64))),
        None => Some(v),
    }
}

/// Whether `r` (a placeholder, padding included) is a position: `@n`, `@count`, `@i` (in a
/// repeated layer) or `@count.<master>`, the master being one of `masters`.
fn is_position(r: &str, masters: &BTreeSet<String>) -> bool {
    let name = r.split_once('|').map_or(r, |(n, _)| n).trim();
    matches!(name, "@n" | "@count" | "@i") || name.strip_prefix("@count.").is_some_and(|m| masters.contains(m))
}

/// The prefix of a repeated layer's copies (`seg` → `seg-1`, `seg-2`…).
fn copy_of(id: &str, base: &str) -> bool {
    id.strip_prefix(base).and_then(|r| r.strip_prefix('-')).is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// `v` with each `{"$step": {"before": …, "at": …, "after": …}}` replaced by the entry for copy
/// `i` of a repeated layer in instance `n`: before it, at it, after it (a missing entry: none).
fn stepped(v: &Value, i: usize, n: usize) -> Option<Value> {
    match v {
        Value::Object(o) if o.contains_key("$step") => {
            let key = match i.cmp(&n) {
                std::cmp::Ordering::Less => "before",
                std::cmp::Ordering::Equal => "at",
                std::cmp::Ordering::Greater => "after",
            };
            o["$step"].get(key).and_then(|x| stepped(x, i, n))
        }
        Value::Object(o) => Some(Value::Object(o.iter().filter_map(|(k, x)| stepped(x, i, n).map(|y| (k.clone(), y))).collect())),
        Value::Array(a) => Some(Value::Array(a.iter().filter_map(|x| stepped(x, i, n)).collect())),
        other => Some(other.clone()),
    }
}

/// `v` with each `{"$along": {"from": a, "to": b, "at": "start" | "end"}}` replaced by the number
/// that far along the video for scene `k` of `n` (1-based; each scene an equal share): at its
/// start `(k-1)/n` of the way from `a` to `b`, at its end `k/n`. A bar across the whole video.
fn along(v: &Value, k: usize, n: usize) -> Value {
    match v {
        Value::Object(o) if o.contains_key("$along") => {
            let a = &o["$along"];
            let (from, to) = (a["from"].as_f64().unwrap_or(0.0), a["to"].as_f64().unwrap_or(1.0));
            let done = if a["at"] == "end" { k } else { k.saturating_sub(1) };
            let share = if n == 0 { 0.0 } else { done as f64 / n as f64 };
            round6(from + (to - from) * share)
        }
        Value::Object(o) => Value::Object(o.iter().map(|(key, x)| (key.clone(), along(x, k, n))).collect()),
        Value::Array(a) => Value::Array(a.iter().map(|x| along(x, k, n)).collect()),
        other => other.clone(),
    }
}

fn round6(x: f64) -> Value {
    serde_json::Number::from_f64((x * 1e6).round() / 1e6).map_or(Value::Null, Value::Number)
}

/// A master layer with `"$each": {"x": [left, right], "gap": g}`: `count` copies side by side from
/// `left` to `right` (ids `<id>-1`…, equal widths, `gap` between them), each with `[[@i]]` its
/// number and its `$step` values for instance `n`. Any other layer: itself.
fn repeated(layer: &Value, count: usize, n: usize) -> Result<Vec<Value>, String> {
    let Some(each) = layer.get("$each") else { return Ok(vec![layer.clone()]) };
    let id = layer["id"].as_str().unwrap_or("");
    let (Some(left), Some(right)) = (each["x"][0].as_f64(), each["x"][1].as_f64()) else {
        return Err(format!("layer `{id}`: `$each` needs `x`: [left, right]"));
    };
    let gap = each["gap"].as_f64().unwrap_or(0.0);
    let width = if count == 0 { 0.0 } else { (right - left - gap * (count as f64 - 1.0)) / count as f64 };
    if count > 0 && width <= 0.0 {
        return Err(format!("layer `{id}`: {count} copies do not fit between {left} and {right}"));
    }
    let mut out = Vec::new();
    for i in 1..=count {
        let mut copy = stepped(layer, i, n).unwrap_or(Value::Null);
        let Some(o) = copy.as_object_mut() else { continue };
        o.remove("$each");
        o.insert("id".into(), Value::String(format!("{id}-{i}")));
        o.insert("x".into(), round6(left + (i as f64 - 1.0) * (width + gap)));
        o.insert("width".into(), round6(width));
        let mut at = Map::new();
        at.insert("@i".into(), Value::from(i));
        out.push(fill(&copy, &at));
    }
    Ok(out)
}

fn is_color(s: &str) -> bool {
    let Some(hex) = s.strip_prefix('#') else { return false };
    matches!(hex.len(), 3 | 6 | 8) && hex.chars().all(|c| c.is_ascii_hexdigit())
}

fn is_safe_path(s: &str) -> bool {
    !s.is_empty() && !s.starts_with('/') && !s.starts_with('~') && !s.contains("..") && !s.contains('\\') && !s.contains("://")
}

/// Why `value` does not fit `slot` (a slot object of a master), or None. `null` and a blank text
/// mean "the example".
pub fn slot_value_problem(slot: &Value, value: &Value) -> Option<String> {
    let label = slot["label"].as_str().or(slot["id"].as_str()).unwrap_or("value");
    match (slot["kind"].as_str().unwrap_or("text"), value) {
        (_, Value::Null) => None,
        ("text", Value::String(s)) => {
            let max = slot["max"].as_f64().map_or(DEFAULT_TEXT_MAX, |m| m as usize);
            let n = s.trim().chars().count();
            if n > max {
                Some(format!("{label}: is {n} characters; at most {max} fit"))
            } else if s.contains(SLOT_OPEN) {
                Some(format!("{label}: must not contain `{SLOT_OPEN}`"))
            } else {
                None
            }
        }
        ("text", Value::Number(_)) => None,
        ("number", v) => {
            let n = match v {
                Value::Number(n) => n.as_f64(),
                Value::String(s) => s.trim().replace(',', "").parse::<f64>().ok(),
                _ => None,
            };
            match n.filter(|n| n.is_finite()) {
                None => Some(format!("{label}: must be a number")),
                Some(n) if slot["min"].as_f64().is_some_and(|m| n < m) => Some(format!("{label}: is {n}; the smallest allowed is {}", slot["min"])),
                Some(n) if slot["max"].as_f64().is_some_and(|m| n > m) => Some(format!("{label}: is {n}; the largest allowed is {}", slot["max"])),
                _ => None,
            }
        }
        ("color", Value::String(s)) if is_color(s.trim()) => None,
        ("color", _) => Some(format!("{label}: must be a color like #6366f1")),
        ("image" | "video", Value::String(s)) if is_safe_path(s.trim()) => None,
        ("image" | "video", _) => Some(format!("{label}: must be a file of the project")),
        (_, _) => Some(format!("{label}: must be text")),
    }
}

/// The value each slot gets: the instance's, else the example. A blank text takes the example
/// unless the slot is optional (`required: false`), which may be emptied.
fn slot_values(master: &Value, given: Option<&Map<String, Value>>) -> Map<String, Value> {
    let mut out = Map::new();
    for slot in master["slots"].as_array().into_iter().flatten() {
        let Some(id) = slot["id"].as_str() else { continue };
        let example = slot["example"].clone();
        let required = slot["required"].as_bool().unwrap_or(true);
        let v = match given.and_then(|g| g.get(id)) {
            None | Some(Value::Null) => example,
            Some(Value::String(s)) if s.trim().is_empty() => {
                if required {
                    example
                } else {
                    Value::String(String::new())
                }
            }
            Some(Value::String(s)) if slot["kind"] == "number" => s.trim().replace(',', "").parse::<f64>().ok().and_then(serde_json::Number::from_f64).map(Value::Number).unwrap_or(example),
            Some(v) => v.clone(),
        };
        out.insert(id.to_string(), v);
    }
    out
}

/// `base` with the keys of `patch` set (a `null` removes the key). Shallow: a nested object in
/// the patch replaces the whole field.
fn merged(base: &Value, patch: &Value) -> Value {
    let mut out = base.as_object().cloned().unwrap_or_default();
    if let Some(p) = patch.as_object() {
        for (k, v) in p {
            if v.is_null() {
                out.remove(k);
            } else {
                out.insert(k.clone(), v.clone());
            }
        }
    }
    Value::Object(out)
}

/// A shared layer's own fields (its definition less `show_in` and `per_scene`).
fn layer_of(shared: &Value) -> Value {
    let mut out = shared.as_object().cloned().unwrap_or_default();
    out.remove("show_in");
    out.remove("per_scene");
    Value::Object(out)
}

/// Whether shared layer `shared` shows in scene `scene_id`.
pub fn shows_in(shared: &Value, scene_id: &str) -> bool {
    shows_in_line(shared, scene_id, &[])
}

/// The layer fitted to a scene `scene_ms` long: a start past its end moves in, an end past it is
/// dropped, keyframes after it are left out.
fn fitted(mut layer: Value, scene_ms: u64) -> Value {
    if let Some(o) = layer.as_object_mut() {
        if o.get("start_ms").and_then(Value::as_u64).is_some_and(|s| s >= scene_ms) {
            o.insert("start_ms".into(), Value::from(scene_ms.saturating_sub(500)));
        }
        if o.get("end_ms").and_then(Value::as_u64).is_some_and(|e| e > scene_ms) {
            o.remove("end_ms");
        }
        if let Some(Value::Array(kfs)) = o.get_mut("keyframes") {
            kfs.retain(|k| k["at_ms"].as_u64().is_none_or(|at| at <= scene_ms));
            if kfs.is_empty() {
                o.remove("keyframes");
            }
        }
    }
    layer
}

/// The scene fields an instance keeps from itself (never from its master).
const INSTANCE_KEYS: [&str; 4] = ["id", "master", "values", "overrides"];

/// What a scene made from a master (`def`, with its slots' `values`) shows: its `overrides` put on
/// the master first (they may keep a `[[slot]]`, as when only a narration's voice differs), then
/// everything filled; the master's layers patched or left out, then `extras` (the scene's own
/// layers: those that are not the master's, nor copies of its repeated layers, nor `skip`).
/// `rows`: the repeated layers' `(count, n)`, else they are kept as they are; `place`: `(k, of)`
/// for `$along`, else kept. A text left empty takes its layer with it, an empty spoken line the
/// narration.
#[allow(clippy::too_many_arguments)]
fn derive(
    def: &Value,
    values: &Map<String, Value>,
    overrides: &Value,
    extras: &[Value],
    skip: &BTreeSet<String>,
    rows: Option<(usize, usize)>,
    place: Option<(usize, usize)>,
    scene_id: &str,
    errors: &mut Vec<TemplateError>,
) -> Map<String, Value> {
    let mut own = def.clone();
    if let Some(o) = overrides.as_object() {
        let mut fields = o.clone();
        fields.remove("layers");
        own = merged(&own, &Value::Object(fields));
    }
    let master_layers: Vec<Value> = own["layers"].as_array().cloned().unwrap_or_default();
    let layer_ids: BTreeSet<String> = master_layers.iter().filter_map(|l| l["id"].as_str().map(str::to_string)).collect();
    // Repeated layers: their copies are the master's too (and stale ones go).
    let each_ids: Vec<String> = master_layers.iter().filter(|l| l.get("$each").is_some()).filter_map(|l| l["id"].as_str().map(str::to_string)).collect();
    let mut patched = Vec::new();
    for l in master_layers {
        let lid = l["id"].as_str().unwrap_or("").to_string();
        let l = match overrides["layers"].get(&lid) {
            Some(Value::Null) => continue,
            Some(patch) => merged(&l, patch),
            None => l,
        };
        match rows.map(|(count, n)| repeated(&l, count, n)) {
            None => patched.push(l),
            Some(Ok(copies)) => patched.extend(copies),
            Some(Err(e)) => {
                errors.push(err(scene_id, e));
                patched.push(l);
            }
        }
    }
    own["layers"] = Value::Array(patched);
    let mut filled = fill(&own, values);
    if let Some((k, of)) = place {
        filled = along(&filled, k, of);
    }
    let mut layers: Vec<Value> = filled["layers"].as_array().cloned().unwrap_or_default();
    // A text left empty (an optional slot) takes its text layer with it, as when a video
    // template is filled: an empty caption would still draw its box.
    layers.retain(|l| !(l["kind"] == "text" && l["text"].as_str().is_some_and(|t| t.trim().is_empty())));
    for l in extras {
        let lid = l["id"].as_str().unwrap_or("");
        if !layer_ids.contains(lid) && !skip.contains(lid) && !each_ids.iter().any(|b| copy_of(lid, b)) {
            layers.push(l.clone());
        }
    }
    let mut out = filled.as_object().cloned().unwrap_or_default();
    out.insert("layers".into(), Value::Array(layers));
    // A spoken line left empty (an optional slot): the scene says nothing.
    if out.get("narration").is_some_and(|n| n["text"].as_str().is_some_and(|t| t.trim().is_empty())) {
        out.remove("narration");
    }
    out
}

/// A master as it is used, and its line: the masters it is based on, from the first, then itself.
#[derive(Debug, Clone)]
pub struct Flat {
    pub master: Value,
    pub line: Vec<String>,
}

/// Every master as it is used. A master may be **based on another** (its `scene` is then like an
/// instance: `{"master": base, "values", "overrides", "layers"}`): it shows the base with those
/// values (one may be `[[a slot of its own]]`), overrides and extra layers; its slots are the
/// base's that it leaves open, then its own (one with the id of a base slot replaces it).
/// Unknown or circular bases are errors (that master is left out).
pub fn flattened(masters: &[Value], errors: &mut Vec<TemplateError>) -> std::collections::BTreeMap<String, Flat> {
    fn one(
        id: &str,
        masters: &[Value],
        memo: &mut std::collections::BTreeMap<String, Option<Flat>>,
        visiting: &mut Vec<String>,
        errors: &mut Vec<TemplateError>,
    ) -> Option<Flat> {
        if let Some(done) = memo.get(id) {
            return done.clone();
        }
        let m = masters.iter().find(|m| m["id"].as_str() == Some(id))?;
        let Some(base_id) = m["scene"].get("master").and_then(Value::as_str) else {
            let flat = Flat { master: m.clone(), line: vec![id.to_string()] };
            memo.insert(id.to_string(), Some(flat.clone()));
            return Some(flat);
        };
        if visiting.iter().any(|v| v == id) {
            errors.push(err(id, format!("scene master `{id}` is based on itself (through `{}`)", visiting.join("` → `"))));
            return None;
        }
        visiting.push(id.to_string());
        let base = if masters.iter().any(|b| b["id"].as_str() == Some(base_id)) {
            one(base_id, masters, memo, visiting, errors)
        } else {
            errors.push(err(id, format!("scene master `{id}` is based on `{base_id}`, which this video does not have")));
            None
        };
        visiting.pop();
        let Some(base) = base else {
            memo.insert(id.to_string(), None);
            return None;
        };
        let base_slots: Vec<Value> = base.master["slots"].as_array().cloned().unwrap_or_default();
        let given = m["scene"]["values"].as_object().cloned().unwrap_or_default();
        let mut values = Map::new();
        for (k, v) in &given {
            match base_slots.iter().find(|s| s["id"].as_str() == Some(k.as_str())) {
                None => errors.push(err(id, format!("`{k}` is not a slot of the scene master `{base_id}`"))),
                Some(slot) => {
                    // A value passed on to a slot of its own is checked when that is filled.
                    let passed = v.as_str().is_some_and(|t| t.contains(SLOT_OPEN));
                    if let Some(p) = slot_value_problem(slot, v).filter(|_| !passed) {
                        errors.push(err(id, p));
                    }
                }
            }
        }
        let mut open = Vec::new();
        for s in &base_slots {
            let sid = s["id"].as_str().unwrap_or("");
            match given.get(sid) {
                Some(v) if !v.is_null() => {
                    values.insert(sid.to_string(), v.clone());
                }
                _ => {
                    values.insert(sid.to_string(), Value::String(format!("{SLOT_OPEN}{sid}{SLOT_CLOSE}")));
                    open.push(s.clone());
                }
            }
        }
        for s in m["slots"].as_array().into_iter().flatten() {
            match open.iter_mut().find(|o| o["id"] == s["id"]) {
                Some(o) => *o = s.clone(),
                None => open.push(s.clone()),
            }
        }
        let extras: Vec<Value> = m["scene"]["layers"].as_array().cloned().unwrap_or_default();
        let scene = derive(&base.master["scene"], &values, &m["scene"]["overrides"], &extras, &BTreeSet::new(), None, None, id, errors);
        let mut master = m.clone();
        master["slots"] = Value::Array(open);
        master["scene"] = Value::Object(scene);
        let mut line = base.line.clone();
        line.push(id.to_string());
        let flat = Flat { master, line };
        memo.insert(id.to_string(), Some(flat.clone()));
        Some(flat)
    }
    let mut memo = std::collections::BTreeMap::new();
    let mut out = std::collections::BTreeMap::new();
    for m in masters {
        let Some(id) = m["id"].as_str() else { continue };
        if let Some(f) = one(id, masters, &mut memo, &mut Vec::new(), errors) {
            out.insert(id.to_string(), f);
        }
    }
    out
}

/// Whether shared layer `shared` shows in scene `scene_id`, made from the masters of `line` (its
/// master's line; empty for an ordinary scene): `show_in` names scenes, and `@<master>` every
/// scene of that master or of one based on it.
pub fn shows_in_line(shared: &Value, scene_id: &str, line: &[String]) -> bool {
    let names = |v: &Value| v.as_str().is_some_and(|n| n == scene_id || n.strip_prefix('@').is_some_and(|m| line.iter().any(|l| l == m)));
    let has = |key: &str| shared["show_in"][key].as_array().is_some_and(|a| a.iter().any(names));
    match &shared["show_in"] {
        Value::Object(o) if o.contains_key("only") => has("only"),
        Value::Object(o) if o.contains_key("except") => !has("except"),
        _ => true,
    }
}

/// Derives every instance scene from its master and puts every shared layer in the scenes it
/// shows in (see the module docs). Works on the timeline as JSON; the problems found are
/// returned (the timeline is still derived as far as it can be).
pub fn materialize(timeline: &mut Value) -> Result<(), Vec<TemplateError>> {
    let mut errors = Vec::new();
    let masters: Vec<Value> = timeline["components"]["scenes"].as_array().cloned().unwrap_or_default();
    let master_ids: BTreeSet<String> = masters.iter().filter_map(|m| m["id"].as_str().map(str::to_string)).collect();
    let bound: Vec<Value> = timeline["components"]["bound"].as_array().cloned().unwrap_or_default();
    let shared: Vec<Value> = timeline["components"]["layers"].as_array().cloned().unwrap_or_default();
    let shared_ids: BTreeSet<String> = shared.iter().filter_map(|l| l["id"].as_str().map(str::to_string)).collect();

    // The definitions themselves.
    let mut seen = BTreeSet::new();
    for m in &masters {
        let id = m["id"].as_str().unwrap_or("");
        if id.is_empty() || !seen.insert(id.to_string()) {
            errors.push(err(id, format!("scene master `{id}`: its id is empty or used twice")));
        }
    }
    let flat = flattened(&masters, &mut errors);
    for (id, f) in &flat {
        let slot_ids: BTreeSet<&str> = f.master["slots"].as_array().into_iter().flatten().filter_map(|s| s["id"].as_str()).collect();
        let mut strings = Vec::new();
        collect_strings(&f.master["scene"], &mut strings);
        for s in strings {
            for r in slot_refs(&s) {
                if !slot_ids.contains(r.split_once('|').map_or(r, |(n, _)| n).trim()) && !is_position(r, &master_ids) {
                    errors.push(err(id, format!("scene master `{id}` uses `[[{r}]]`, which is not one of its slots")));
                }
            }
        }
    }
    let mut seen = BTreeSet::new();
    for l in &shared {
        let id = l["id"].as_str().unwrap_or("");
        if id.is_empty() || !seen.insert(id.to_string()) {
            errors.push(err(id, format!("shared layer `{id}`: its id is empty or used twice")));
        }
    }

    for b in &bound {
        let mut strings = Vec::new();
        collect_strings(&b["value"], &mut strings);
        let scene = b["scene"].as_str().unwrap_or("");
        if b["layer"].as_str().is_none() || b["field"].as_str().is_none() {
            errors.push(err(scene, "a bound field needs `scene`, `layer`, `field` and `value`"));
        }
        for r in strings.iter().flat_map(|x| slot_refs(x)) {
            let name = r.split_once('|').map_or(r, |(n, _)| n).trim();
            if !name.strip_prefix("@count.").is_some_and(|m| master_ids.contains(m)) {
                errors.push(err(scene, format!("a bound field uses `[[{r}]]`: only `[[@count.<master>]]` can be bound outside a master")));
            }
        }
    }
    let Some(scenes) = timeline.get_mut("scenes").and_then(Value::as_array_mut) else {
        return if errors.is_empty() { Ok(()) } else { Err(errors) };
    };
    // Positions: how many instances each master has (its own, and those of the masters based on
    // it), and which one each instance is among its first master's (in scene order).
    let total = scenes.len();
    let mut counts = Map::new();
    let mut place = Vec::with_capacity(scenes.len());
    for scene in scenes.iter() {
        place.push(scene.get("master").and_then(Value::as_str).and_then(|m| flat.get(m)).map(|f| {
            for m in &f.line {
                let n = counts.get(&format!("@count.{m}")).and_then(Value::as_u64).unwrap_or(0) + 1;
                counts.insert(format!("@count.{m}"), Value::from(n));
            }
            counts[&format!("@count.{}", f.line[0])].as_u64().unwrap_or(1) as usize
        }));
    }
    for (index, scene) in scenes.iter_mut().enumerate() {
        let scene_id = scene["id"].as_str().unwrap_or("").to_string();
        let mut line: Vec<String> = Vec::new();
        // 1. An instance: its master, filled, with its overrides and its extra layers.
        if let Some(master_id) = scene.get("master").and_then(Value::as_str).map(str::to_string) {
            let Some(f) = flat.get(&master_id) else {
                if !master_ids.contains(&master_id) {
                    errors.push(err(&scene_id, format!("uses the scene master `{master_id}`, which this video does not have")));
                }
                continue;
            };
            let master = &f.master;
            line = f.line.clone();
            let given = scene.get("values").and_then(Value::as_object).cloned();
            for (k, v) in given.iter().flatten() {
                match master["slots"].as_array().into_iter().flatten().find(|s| s["id"].as_str() == Some(k.as_str())) {
                    None => errors.push(err(&scene_id, format!("`{k}` is not a slot of the scene master `{master_id}`"))),
                    Some(slot) => {
                        if let Some(p) = slot_value_problem(slot, v) {
                            errors.push(err(&scene_id, p));
                        }
                    }
                }
            }
            let mut values = slot_values(master, given.as_ref());
            let n = place[index].unwrap_or(1);
            let count = counts.get(&format!("@count.{}", line[0])).and_then(Value::as_u64).unwrap_or(1) as usize;
            values.extend(counts.clone());
            values.insert("@n".into(), Value::from(n));
            values.insert("@count".into(), Value::from(count));
            let overrides = scene.get("overrides").cloned().unwrap_or(Value::Null);
            let extras: Vec<Value> = scene["layers"].as_array().cloned().unwrap_or_default();
            let mut out = derive(&master["scene"], &values, &overrides, &extras, &shared_ids, Some((count, n)), Some((index + 1, total)), &scene_id, &mut errors);
            for key in INSTANCE_KEYS {
                match scene.get(key) {
                    Some(v) => out.insert(key.into(), v.clone()),
                    None => out.remove(key),
                };
            }
            *scene = Value::Object(out);
        }
        // 2. The shared layers it shows (and none it should not): differences for its masters
        //    (`per_scene["@<master>"]`, the first master's first), then for the scene itself.
        let scene_ms = scene["duration_ms"].as_u64().unwrap_or(0);
        let mut layers: Vec<Value> = scene["layers"].as_array().cloned().unwrap_or_default();
        // A layer with a shared layer's id is that shared layer (the ids are reserved): dropped and put back.
        layers.retain(|l| !l["id"].as_str().is_some_and(|id| shared_ids.contains(id)));
        for s in &shared {
            if !shows_in_line(s, &scene_id, &line) {
                continue;
            }
            let mut layer = layer_of(s);
            for key in line.iter().map(|m| format!("@{m}")).chain(std::iter::once(scene_id.clone())) {
                if let Some(patch) = s["per_scene"].get(&key) {
                    layer = merged(&layer, patch);
                }
            }
            layers.push(fitted(along(&layer, index + 1, total), scene_ms));
        }
        // 3. Bound fields: a field of one of its layers that says how many instances a master has
        //    (`components.bound`; one whose scene or layer is gone does nothing).
        for b in bound.iter().filter(|b| b["scene"].as_str() == Some(scene_id.as_str())) {
            let (Some(lid), Some(field)) = (b["layer"].as_str(), b["field"].as_str()) else { continue };
            if let Some(layer) = layers.iter_mut().find(|l| l["id"].as_str() == Some(lid)).and_then(Value::as_object_mut) {
                layer.insert(field.to_string(), fill(&b["value"], &counts));
            }
        }
        if let Some(o) = scene.as_object_mut() {
            o.insert("layers".into(), Value::Array(layers));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

fn collect_strings(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) => out.push(s.clone()),
        Value::Array(a) => a.iter().for_each(|i| collect_strings(i, out)),
        Value::Object(o) => o.values().for_each(|i| collect_strings(i, out)),
        _ => {}
    }
}

/// Expands everything a saved timeline may hold before it is used: components first
/// ([`materialize`]), then the built-in scene templates. Every tool that reads a timeline for
/// rendering, checking or resolving time calls this.
pub fn expand(timeline: &mut VideoTimeline) -> Result<(), Vec<TemplateError>> {
    let has_components = timeline.components.is_some() || timeline.scenes.iter().any(|s| s.master.is_some());
    let mut errors = Vec::new();
    if has_components {
        match serde_json::to_value(&*timeline) {
            Ok(mut v) => {
                if let Err(e) = materialize(&mut v) {
                    errors.extend(e);
                }
                match serde_json::from_value::<VideoTimeline>(v) {
                    Ok(t) => *timeline = t,
                    Err(e) => errors.push(err("", format!("the timeline with its components is not valid: {e}"))),
                }
            }
            Err(e) => errors.push(err("", format!("cannot read the components: {e}"))),
        }
    }
    if let Err(e) = expand_templates(timeline) {
        errors.extend(e);
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tl(extra: Value) -> Value {
        let mut v = json!({
            "fps": 30, "resolution": {"width": 1920, "height": 1080}, "subtitles": [],
            "components": {
                "layers": [
                    {"id": "brand", "kind": "text", "x": 0.1, "y": 0.9, "width": 0.5, "text": "Corner Cup", "font_size": 0.03,
                     "show_in": {"except": ["outro"]}, "per_scene": {"intro": {"y": 0.3, "font_size": 0.06}}}
                ],
                "scenes": [
                    {"id": "customer", "name": "Customer",
                     "slots": [
                        {"id": "quote", "label": "Quote", "kind": "text", "max": 20, "example": "Great coffee"},
                        {"id": "rating", "label": "Rating", "kind": "number", "min": 0, "max": 5, "example": 5}
                     ],
                     "scene": {"duration_ms": 4000, "text": null, "highlights": [], "image": null, "motion": "static", "audio": null,
                               "layers": [
                                   {"id": "quote", "kind": "text", "x": 0.1, "y": 0.4, "width": 0.8, "text": "“[[quote]]”", "font_size": 0.05},
                                   {"id": "rating", "kind": "counter", "x": 0.1, "y": 0.6, "width": 0.3, "from": 0, "to": "[[rating]]", "font_size": 0.05}
                               ]}}
                ]
            },
            "scenes": [
                {"id": "intro", "duration_ms": 3000, "text": "Hi", "highlights": [], "image": null, "motion": "static", "audio": null, "layers": []},
                {"id": "c1", "master": "customer", "values": {"quote": "Worth the walk", "rating": 4.5}, "duration_ms": 1, "layers": []},
                {"id": "c2", "master": "customer", "values": {}, "overrides": {"duration_ms": 5000, "layers": {"rating": null, "quote": {"y": 0.5}}},
                 "layers": [{"id": "sticker", "kind": "shape", "x": 0, "y": 0, "width": 0.1, "height": 0.1, "fill": "#ff0000"}]},
                {"id": "outro", "duration_ms": 3000, "text": "Bye", "highlights": [], "image": null, "motion": "static", "audio": null, "layers": []}
            ]
        });
        if let (Some(o), Some(e)) = (v.as_object_mut(), extra.as_object()) {
            for (k, x) in e {
                o.insert(k.clone(), x.clone());
            }
        }
        v
    }

    fn ids(scene: &Value) -> Vec<&str> {
        scene["layers"].as_array().unwrap().iter().map(|l| l["id"].as_str().unwrap()).collect()
    }

    #[test]
    fn instances_come_from_their_master_and_shared_layers_go_where_they_show() {
        let mut v = tl(json!({}));
        materialize(&mut v).unwrap();
        let s = &v["scenes"];
        // Intro: the shared brand line, with its intro differences.
        assert_eq!(ids(&s[0]), ["brand"]);
        assert_eq!((s[0]["layers"][0]["y"].as_f64(), s[0]["layers"][0]["font_size"].as_f64()), (Some(0.3), Some(0.06)));
        assert!(s[0]["layers"][0].get("show_in").is_none() && s[0]["layers"][0].get("per_scene").is_none());
        // c1: the master filled with its values (a number slot gives a number); its own id and links kept.
        assert_eq!(ids(&s[1]), ["quote", "rating", "brand"]);
        assert_eq!(s[1]["layers"][0]["text"], "“Worth the walk”");
        assert_eq!(s[1]["layers"][1]["to"], json!(4.5));
        assert_eq!((s[1]["id"].as_str(), s[1]["master"].as_str(), s[1]["duration_ms"].as_u64()), (Some("c1"), Some("customer"), Some(4000)));
        // c2: examples, its overrides (a field, a removed layer, a patched layer) and its extra layer after the master's.
        assert_eq!(ids(&s[2]), ["quote", "sticker", "brand"]);
        assert_eq!((s[2]["layers"][0]["text"].as_str(), s[2]["layers"][0]["y"].as_f64()), (Some("“Great coffee”"), Some(0.5)));
        assert_eq!(s[2]["duration_ms"], 5000);
        // Outro: excluded.
        assert_eq!(ids(&s[3]), Vec::<&str>::new());
        // Materializing again changes nothing.
        let once = v.clone();
        materialize(&mut v).unwrap();
        assert_eq!(v, once);
    }

    #[test]
    fn bad_values_and_missing_definitions_are_named() {
        let mut v = tl(json!({}));
        v["scenes"][1]["values"] = json!({"quote": "far too long a quote for the slot", "rating": 9, "mood": "x"});
        v["scenes"][2]["master"] = json!("nope");
        let errs: Vec<String> = materialize(&mut v).unwrap_err().iter().map(|e| format!("{}: {}", e.scene, e.message)).collect();
        assert_eq!(
            errs,
            [
                "c1: `mood` is not a slot of the scene master `customer`",
                "c1: Quote: is 33 characters; at most 20 fit",
                "c1: Rating: is 9; the largest allowed is 5",
                "c2: uses the scene master `nope`, which this video does not have",
            ]
        );
        let mut bad = tl(json!({}));
        bad["components"]["scenes"][0]["scene"]["layers"][0]["text"] = json!("[[qoute]]");
        let e = materialize(&mut bad).unwrap_err();
        assert!(e[0].message.contains("uses `[[qoute]]`, which is not one of its slots"), "{:?}", e[0]);
    }

    #[test]
    fn a_shared_layer_is_fitted_to_each_scene_and_a_copy_never_stays_behind() {
        let mut v = tl(json!({}));
        v["components"]["layers"][0]["show_in"] = json!({"only": ["c1"]});
        v["components"]["layers"][0]["start_ms"] = json!(3500);
        v["components"]["layers"][0]["end_ms"] = json!(9000);
        v["components"]["layers"][0]["keyframes"] = json!([{"at_ms": 0}, {"at_ms": 4500}]);
        // A stale copy in the intro (it showed there before the rule changed).
        v["scenes"][0]["layers"] = json!([{"id": "brand", "kind": "text", "x": 0, "y": 0, "width": 1, "text": "old", "font_size": 0.03}]);
        materialize(&mut v).unwrap();
        assert_eq!(ids(&v["scenes"][0]), Vec::<&str>::new());
        let b = &v["scenes"][1]["layers"][2];
        assert_eq!((b["start_ms"].as_u64(), b.get("end_ms").is_none()), (Some(3500), true));
        assert_eq!(b["keyframes"], json!([{"at_ms": 0}]), "past the 4 s scene");
    }

    #[test]
    fn expand_gives_an_ordinary_timeline_and_leaves_plain_ones_alone() {
        let mut t: VideoTimeline = serde_json::from_value(tl(json!({}))).unwrap();
        expand(&mut t).unwrap();
        assert_eq!(t.scenes[1].layers.len(), 3);
        crate::validate(&t).unwrap();
        // The instance keeps saying what it is, so it can be saved and derived again.
        let back = serde_json::to_value(&t).unwrap();
        assert_eq!(back["scenes"][1]["master"], "customer");
        assert_eq!(back["components"]["scenes"][0]["id"], "customer");
        // A timeline without components is untouched by this step.
        let plain: VideoTimeline = serde_json::from_str(include_str!("../../../../fixtures/sample-timeline.json")).unwrap();
        let mut copy = plain.clone();
        expand(&mut copy).unwrap();
        let mut by_templates = plain.clone();
        expand_templates(&mut by_templates).unwrap();
        assert_eq!(copy, by_templates);
    }

    /// The fixture the editor's `components.ts` is checked against too.
    #[test]
    fn components_fixture() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../fixtures/components");
        let mut got_all = Vec::new();
        for name in ["basic.json", "positions.json", "nested.json"] {
            let path = dir.join(name);
            let mut fixture: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            let mut got = fixture["input"].clone();
            materialize(&mut got).unwrap();
            if std::env::var_os("VIMMER_UPDATE_FIXTURES").is_some() {
                fixture["expected"] = got.clone();
                std::fs::write(&path, serde_json::to_string_pretty(&fixture).unwrap() + "\n").unwrap();
            } else {
                assert_eq!(got, fixture["expected"], "{name}: run with VIMMER_UPDATE_FIXTURES=1 after a deliberate change");
            }
            let t: VideoTimeline = serde_json::from_value(got.clone()).unwrap();
            crate::validate(&t).unwrap();
            got_all.push(got);
        }
        let got = got_all.swap_remove(0);
        // It renders as an ordinary timeline.
        let t: VideoTimeline = serde_json::from_value(got.clone()).unwrap();
        crate::validate(&t).unwrap();
        // An override that keeps a placeholder stays bound to the slot: the voice changed, the line did not.
        assert_eq!(got["scenes"][2]["narration"], json!({"voice": "af_heart", "text": "Tom keeps coming back."}));
        // An optional spoken line left empty: no narration; an optional text left empty: no layer.
        assert!(got["scenes"][1].get("narration").is_none());
        let has = |i: usize, id: &str| got["scenes"][i]["layers"].as_array().unwrap().iter().any(|l| l["id"] == id);
        assert!(has(1, "detail") && !has(2, "detail"));
    }

    #[test]
    fn positions_number_the_instances_and_repeat_a_row() {
        let seg = json!({"id": "seg", "kind": "shape", "x": 0, "y": 0.05, "width": 0, "height": 0.005,
            "fill": {"$step": {"before": "#111111", "at": "#ff0000", "after": "#cccccc"}},
            "keyframes": {"$step": {"at": [{"at_ms": 0, "scale": 0.4}, {"at_ms": 500, "scale": 1.0}]}},
            "$each": {"x": [0.1, 0.92], "gap": 0.02}});
        let num = json!({"id": "num", "kind": "text", "x": 0, "y": 0, "width": 0.5, "text": "[[@n|00]] / [[@count|00]]", "font_size": 0.03});
        let mut v = json!({"fps": 30, "resolution": {"width": 1080, "height": 1920}, "subtitles": [],
            "components": {
                "scenes": [{"id": "point", "name": "Point", "slots": [], "scene": {"duration_ms": 3000, "layers": [seg, num]}}],
                "bound": [{"scene": "intro", "layer": "count", "field": "to", "value": "[[@count.point]]"},
                          {"scene": "intro", "layer": "kicker", "field": "text", "value": "[[@count.point]] things"},
                          {"scene": "gone", "layer": "x", "field": "text", "value": "[[@count.point]]"}]},
            "scenes": [
                {"id": "intro", "duration_ms": 3000, "layers": [
                    {"id": "count", "kind": "counter", "x": 0, "y": 0, "width": 0.3, "from": 0, "to": 9},
                    {"id": "kicker", "kind": "text", "x": 0, "y": 0.2, "width": 0.5, "text": "9 things", "font_size": 0.03}]},
                {"id": "p1", "master": "point", "values": {}},
                {"id": "p2", "master": "point", "values": {}, "layers": [{"id": "seg-7", "kind": "shape", "x": 0, "y": 0, "width": 0.1, "height": 0.1}]},
                {"id": "p3", "master": "point", "values": {}}]});
        materialize(&mut v).unwrap();
        let s = &v["scenes"];
        assert_eq!(s[0]["layers"][0]["to"], 3, "a bound number");
        assert_eq!(s[0]["layers"][1]["text"], "3 things");
        assert_eq!(ids(&s[2]), ["seg-1", "seg-2", "seg-3", "num"], "a stale copy goes");
        assert_eq!(s[2]["layers"][3]["text"], "02 / 03");
        let fills: Vec<&str> = (0..3).map(|i| s[2]["layers"][i]["fill"].as_str().unwrap()).collect();
        assert_eq!(fills, ["#111111", "#ff0000", "#cccccc"]);
        assert!(s[2]["layers"][0].get("keyframes").is_none() && s[2]["layers"][1]["keyframes"].is_array());
        let xs: Vec<f64> = (0..3).map(|i| s[2]["layers"][i]["x"].as_f64().unwrap()).collect();
        assert_eq!((xs, s[2]["layers"][0]["width"].as_f64().unwrap()), (vec![0.1, 0.38, 0.66], 0.26));
        assert!(s[2]["layers"][0].get("$each").is_none());
        let t: VideoTimeline = serde_json::from_value(v.clone()).unwrap();
        crate::validate(&t).unwrap();
        // A bar across the whole video: each scene's share, by its place among all four.
        let mut w = v.clone();
        w["components"]["layers"] = json!([{"id": "bar", "kind": "shape", "x": 0, "y": 0.99, "width": 1, "height": 0.01,
            "keyframes": [{"at_ms": 0, "x": {"$along": {"from": -100, "to": 0, "at": "start"}}},
                          {"at_ms": 3000, "x": {"$along": {"from": -100, "to": 0, "at": "end"}}}]}]);
        w["components"]["scenes"][0]["scene"]["layers"][1]["opacity"] = json!({"$along": {"from": 0.5, "to": 1, "at": "end"}});
        materialize(&mut w).unwrap();
        let bar = |i: usize| w["scenes"][i]["layers"].as_array().unwrap().iter().find(|l| l["id"] == "bar").unwrap()["keyframes"].clone();
        assert_eq!((bar(0)[0]["x"].as_f64(), bar(0)[1]["x"].as_f64()), (Some(-100.0), Some(-75.0)));
        assert_eq!((bar(3)[0]["x"].as_f64(), bar(3)[1]["x"].as_f64()), (Some(-25.0), Some(0.0)));
        let num = |i: usize| w["scenes"][i]["layers"].as_array().unwrap().iter().find(|l| l["id"] == "num").unwrap()["opacity"].as_f64();
        assert_eq!((num(1), num(3)), (Some(0.75), Some(1.0)));
        // Only counts can be bound outside a master.
        let mut bad = v.clone();
        bad["components"]["bound"][0]["value"] = json!("[[@n]]");
        assert!(materialize(&mut bad).unwrap_err()[0].message.contains("only `[[@count.<master>]]`"));
    }

    #[test]
    fn a_master_based_on_another_is_checked() {
        let fixture: Value = serde_json::from_str(include_str!("../../../../fixtures/components/nested.json")).unwrap();
        let base = fixture["input"].clone();
        let with = |f: &dyn Fn(&mut Value)| {
            let mut v = base.clone();
            f(&mut v);
            materialize(&mut v).unwrap_err().into_iter().map(|e| e.message).collect::<Vec<_>>().join("; ")
        };
        assert!(with(&|v| v["components"]["scenes"][0]["scene"] = json!({"master": "card-photo-dark"})).contains("is based on itself"));
        assert!(with(&|v| v["components"]["scenes"][2]["scene"]["master"] = json!("nope")).contains("is based on `nope`, which this video does not have"));
        assert!(with(&|v| v["components"]["scenes"][2]["scene"]["values"] = json!({"colour": "x"})).contains("`colour` is not a slot of the scene master `card`"));
        assert!(with(&|v| v["components"]["scenes"][2]["scene"]["values"] = json!({"title": "x".repeat(50)})).contains("Title: is 50 characters"));
        // A slot passed on to one the variant does not have.
        assert!(with(&|v| v["components"]["scenes"][1]["scene"]["values"] = json!({"title": "[[nothing]]"})).contains("uses `[[nothing]]`"));
        // The variant's own slot is checked by its own limit ("Big headline", at most 20).
        assert!(with(&|v| v["scenes"][4]["values"]["headline"] = json!("x".repeat(25))).contains("Big headline: is 25 characters"));
    }

    #[test]
    fn slot_values_follow_the_template_rules() {
        let slot = json!({"id": "n", "label": "N", "kind": "number", "min": 0, "max": 10});
        assert_eq!(slot_value_problem(&slot, &json!("7")), None);
        assert_eq!(slot_value_problem(&slot, &json!("x")), Some("N: must be a number".into()));
        assert_eq!(slot_value_problem(&json!({"label": "C", "kind": "color"}), &json!("red")), Some("C: must be a color like #6366f1".into()));
        assert_eq!(slot_value_problem(&json!({"label": "P", "kind": "image"}), &json!("../x.png")), Some("P: must be a file of the project".into()));
        assert_eq!(fill(&json!({"a": "[[n]] of [[m]]", "b": "[[n]]"}), json!({"n": 3}).as_object().unwrap()), json!({"a": "3 of [[m]]", "b": 3}));
    }
}
