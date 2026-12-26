//! A storyboard's timeline made anew after the user edited the old one: what the storyboard
//! changed since the last time comes in, what the user changed in the timeline stays.
//!
//! Three versions decide it: `base` (as it was last made), `mine` (as it is now, with the user's
//! edits) and `fresh` (as the storyboard makes it now). Scenes and layers are matched by id, all
//! else key by key: a value the user did not touch takes the fresh one.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Map, Value};

fn id_of(v: &Value) -> Option<&str> {
    v["id"].as_str()
}

fn find<'a>(list: &'a Value, id: &str) -> Option<&'a Value> {
    list.as_array()?.iter().find(|x| id_of(x) == Some(id))
}

fn has_ids(v: &Value) -> bool {
    v.as_array().is_some_and(|a| a.iter().all(|x| id_of(x).is_some()))
}

fn value(base: &Value, mine: &Value, fresh: &Value) -> Value {
    if mine == base || mine == fresh {
        return fresh.clone();
    }
    if fresh == base {
        return mine.clone();
    }
    let empty = Value::Null;
    if let (Some(m), Some(f)) = (mine.as_object(), fresh.as_object()) {
        let mut out = Map::new();
        for k in m.keys().chain(f.keys().filter(|k| !m.contains_key(*k))) {
            let v = value(base.get(k).unwrap_or(&empty), m.get(k).unwrap_or(&empty), f.get(k).unwrap_or(&empty));
            if !v.is_null() || m.contains_key(k) && f.contains_key(k) {
                out.insert(k.clone(), v);
            }
        }
        return Value::Object(out);
    }
    let list = |v: &Value| if v.is_null() { json!([]) } else { v.clone() };
    let (b, m, f) = (list(base), list(mine), list(fresh));
    if m.is_array() && f.is_array() && has_ids(&b) && has_ids(&m) && has_ids(&f) {
        return json!(items(&b, &m, &f, &value));
    }
    mine.clone()
}

/// Lists of things with ids. The storyboard's order, unless only the user changed it; what the
/// user added follows what it follows now; what the user took out stays out.
fn items(base: &Value, mine: &Value, fresh: &Value, one: &dyn Fn(&Value, &Value, &Value) -> Value) -> Vec<Value> {
    let ids = |v: &Value| -> Vec<String> { v.as_array().into_iter().flatten().filter_map(|x| id_of(x).map(String::from)).collect() };
    let (b, m, f) = (ids(base), ids(mine), ids(fresh));
    let kept: Vec<&String> = f.iter().filter(|i| m.contains(i) || !b.contains(i)).collect();
    let common = |of: &[String]| -> Vec<String> { of.iter().filter(|i| b.contains(i) && f.contains(i) && m.contains(i)).cloned().collect() };
    let mut order: Vec<String> = if common(&b) == common(&f) {
        // The user's order, with what is new in the storyboard after what it follows there.
        let mut o: Vec<String> = m.iter().filter(|i| f.contains(i) || !b.contains(i)).cloned().collect();
        for (n, i) in kept.iter().enumerate().filter(|(_, i)| !m.contains(i)) {
            let at = kept[..n].iter().rev().find_map(|p| o.iter().position(|x| x == *p)).map_or(0, |k| k + 1);
            o.insert(at, (*i).clone());
        }
        o
    } else {
        let mut o: Vec<String> = kept.into_iter().cloned().collect();
        for (n, i) in m.iter().enumerate().filter(|(_, i)| !b.contains(i) && !f.contains(i)) {
            let at = m[..n].iter().rev().find_map(|p| o.iter().position(|x| x == p)).map_or(0, |k| k + 1);
            o.insert(at, i.clone());
        }
        o
    };
    order.dedup();
    order
        .iter()
        .filter_map(|i| match (find(mine, i), find(fresh, i)) {
            (Some(x), Some(y)) => Some(one(find(base, i).unwrap_or(&Value::Null), x, y)),
            (Some(x), None) | (None, Some(x)) => Some(x.clone()),
            (None, None) => None,
        })
        .collect()
}

/// One scene, kept valid: one background, and layers and keyframes within its length.
fn scene(base: &Value, mine: &Value, fresh: &Value) -> Value {
    let mut out = value(base, mine, fresh);
    if !out["image"].is_null() && !out["video"].is_null() {
        let gone = if mine["image"] != base["image"] && !mine["image"].is_null() { "video" } else { "image" };
        out[gone] = Value::Null;
    }
    let length = out["duration_ms"].as_u64().unwrap_or(0);
    if let Some(layers) = out.get_mut("layers").and_then(Value::as_array_mut) {
        layers.retain(|l| l["start_ms"].as_u64().unwrap_or(0) < length);
        for l in layers {
            if l["end_ms"].as_u64().is_some_and(|e| e > length) {
                l["end_ms"] = json!(length);
            }
            if let Some(k) = l.get_mut("keyframes").and_then(Value::as_array_mut) {
                k.retain(|k| k["at_ms"].as_u64().unwrap_or(0) <= length);
            }
        }
    }
    if let Some(k) = out.get_mut("keyframes").and_then(Value::as_array_mut) {
        k.retain(|k| k["at_ms"].as_u64().unwrap_or(0) <= length);
    }
    out
}

/// Each scene's subtitles, timed from its start. Those made from speech are left out: they are
/// made again.
pub(crate) fn cues(t: &Value) -> BTreeMap<String, Vec<Value>> {
    let mut out: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    let mut spans = Vec::new();
    let mut at = 0;
    for s in t["scenes"].as_array().into_iter().flatten() {
        let length = s["duration_ms"].as_u64().unwrap_or(0);
        spans.push((at, at + length, id_of(s).unwrap_or("").to_string()));
        at += length;
    }
    for c in t["subtitles"].as_array().into_iter().flatten().filter(|c| c["auto"].is_null()) {
        let start = c["start_ms"].as_u64().unwrap_or(0);
        if let Some((from, _, id)) = spans.iter().find(|(a, b, _)| (*a..*b).contains(&start)) {
            out.entry(id.clone()).or_default().push(moved(c, -(*from as i64)));
        }
    }
    out
}

fn moved(cue: &Value, by: i64) -> Value {
    let mut c = cue.clone();
    let shift = |v: &mut Value| {
        for k in ["start_ms", "end_ms"] {
            if let Some(n) = v[k].as_i64() {
                v[k] = json!((n + by).max(0));
            }
        }
    };
    shift(&mut c);
    if let Some(words) = c.get_mut("words").and_then(Value::as_array_mut) {
        words.iter_mut().for_each(shift);
    }
    c
}

/// `base` with these scenes, each with the subtitles it had.
pub(crate) fn with_scenes(base: &Value, scenes: Vec<Value>) -> Value {
    let had = cues(base);
    let (mut subtitles, mut at) = (Vec::new(), 0);
    for s in &scenes {
        subtitles.extend(id_of(s).and_then(|i| had.get(i)).into_iter().flatten().map(|c| moved(c, at)));
        at += s["duration_ms"].as_i64().unwrap_or(0);
    }
    let mut out = base.clone();
    out["scenes"] = json!(scenes);
    out["subtitles"] = json!(subtitles);
    out
}

pub fn merge(base: &Value, mine: &Value, fresh: &Value) -> Value {
    let mut out = mine.clone();
    // Also what the storyboard no longer sets, such as captions made from the free voices.
    let keys: BTreeSet<&String> = [base, fresh].into_iter().filter_map(Value::as_object).flat_map(|o| o.keys()).collect();
    for k in keys.into_iter().filter(|k| *k != "scenes" && *k != "subtitles") {
        match value(&base[k], &mine[k], &fresh[k]) {
            Value::Null => drop(out.as_object_mut().map(|o| o.remove(k))),
            v => out[k] = v,
        }
    }
    let mut scenes = items(&base["scenes"], &mine["scenes"], &fresh["scenes"], &scene);
    if let Some(first) = scenes.first_mut().and_then(Value::as_object_mut) {
        first.remove("transition_in");
    }
    let (b, m, f) = (cues(base), cues(mine), cues(fresh));
    let mut subtitles = Vec::new();
    let mut at = 0;
    for s in &scenes {
        let (id, length) = (id_of(s).unwrap_or(""), s["duration_ms"].as_i64().unwrap_or(0));
        let theirs = if m.get(id) == b.get(id) { f.get(id) } else { m.get(id) };
        for c in theirs.into_iter().flatten().filter(|c| c["start_ms"].as_i64().is_some_and(|n| n < length)) {
            let mut c = c.clone();
            // Longer than the scene is now: it ends with it.
            if c["end_ms"].as_i64().is_some_and(|e| e > length) {
                c["end_ms"] = json!(length);
                if let Some(o) = c.as_object_mut() {
                    o.remove("words");
                }
            }
            subtitles.push(moved(&c, at));
        }
        at += length;
    }
    out["scenes"] = json!(scenes);
    out["subtitles"] = json!(subtitles);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(scenes: Value, subtitles: Value) -> Value {
        json!({"fps": 30, "scenes": scenes, "subtitles": subtitles, "music": {"volume": 0.25, "pick": {"mood": "warm"}}})
    }
    fn ids(v: &Value) -> Vec<&str> {
        v["scenes"].as_array().unwrap().iter().filter_map(id_of).collect()
    }
    fn still(id: &str, ms: u64) -> Value {
        json!({"id": id, "duration_ms": ms, "image": format!("assets/drama/picture-{id}-1.png"), "video": null, "motion": "zoom_in", "narration": {"voice": "zf_001", "text": "说"}})
    }

    #[test]
    fn a_filmed_shot_takes_its_place_and_the_users_edits_stay() {
        let base = t(json!([still("shot-1", 2000), still("shot-2", 2000)]), json!([]));
        let base = { let mut b = base; b["settings"] = json!({"subtitles": {"auto": "on"}}); b };
        let mut mine = base.clone();
        mine["music"]["volume"] = json!(0.1);
        mine["scenes"][0]["layers"] = json!([{"id": "mine", "start_ms": 0, "end_ms": 1900}, {"id": "late", "start_ms": 1700, "end_ms": 2000}]);
        mine["subtitles"] = json!([{"start_ms": 2100, "end_ms": 2500, "text": "speech", "auto": {"from": "narration"}}]);
        let film = |id: &str, ms: u64| json!({"id": id, "duration_ms": ms, "image": null, "video": {"src": format!("assets/drama/{id}-1.mp4"), "volume": 1}, "motion": "static"});
        let fresh = t(json!([film("shot-1", 1600), film("shot-2", 3000)]), json!([{"start_ms": 100, "end_ms": 900, "text": "一"}, {"start_ms": 1700, "end_ms": 2600, "text": "二"}]));
        let got = merge(&base, &mine, &fresh);
        assert_eq!((&got["music"]["volume"], got.get("settings")), (&json!(0.1), None));
        assert_eq!(got["scenes"][1], fresh["scenes"][1]);
        let one = &got["scenes"][0];
        assert_eq!((&one["video"], &one["image"], one.get("narration")), (&fresh["scenes"][0]["video"], &Value::Null, None));
        assert_eq!(one["layers"], json!([{"id": "mine", "start_ms": 0, "end_ms": 1600}]));
        assert_eq!(got["subtitles"], fresh["subtitles"]);
    }

    #[test]
    fn a_new_take_keeps_the_volume_the_user_set() {
        let film = |n: u64, volume: f64| json!({"id": "shot-1", "duration_ms": 3000, "video": {"src": format!("assets/drama/shot-1-{n}.mp4"), "volume": volume}});
        let got = merge(&t(json!([film(1, 1.0)]), json!([])), &t(json!([film(1, 0.5)]), json!([])), &t(json!([film(2, 1.0)]), json!([])));
        assert_eq!(got["scenes"][0], film(2, 0.5));
    }

    #[test]
    fn scenes_come_go_and_move() {
        let list = |ids: &[&str]| t(json!(ids.iter().map(|i| still(i, 1000)).collect::<Vec<_>>()), json!([]));
        let base = list(&["a", "b", "c"]);
        // The storyboard adds d after a and drops c; the user took b out and put x after a.
        assert_eq!(ids(&merge(&base, &list(&["a", "x"]), &list(&["a", "d", "b"]))), ["a", "d", "x"]);
        // Only the user moved scenes; then only the storyboard did.
        assert_eq!(ids(&merge(&base, &list(&["c", "a", "b"]), &list(&["a", "b", "c", "d"]))), ["c", "d", "a", "b"]);
        assert_eq!(ids(&merge(&base, &list(&["a", "x", "b", "c"]), &list(&["c", "a", "b"]))), ["c", "a", "x", "b"]);
    }

    #[test]
    fn the_users_picture_and_subtitle_win() {
        let base = t(json!([still("a", 2000), still("b", 2000)]), json!([{"start_ms": 2100, "end_ms": 2900, "text": "旧"}]));
        let mut mine = base.clone();
        mine["scenes"][0]["image"] = json!("assets/mine.png");
        mine["subtitles"][0]["text"] = json!("我的");
        let mut fresh = base.clone();
        fresh["scenes"][0] = json!({"id": "a", "duration_ms": 3000, "image": null, "video": {"src": "v.mp4"}});
        fresh["subtitles"] = json!([{"start_ms": 3100, "end_ms": 3900, "text": "新"}]);
        let got = merge(&base, &mine, &fresh);
        assert_eq!((&got["scenes"][0]["image"], &got["scenes"][0]["video"]), (&json!("assets/mine.png"), &Value::Null));
        assert_eq!(got["subtitles"], json!([{"start_ms": 3100, "end_ms": 3900, "text": "我的"}]));
    }
}
