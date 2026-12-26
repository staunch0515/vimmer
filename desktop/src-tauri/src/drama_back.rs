//! The other way round: what the user changed on the timeline, put on the storyboard's cards when
//! they ask for it. Only what a card has a place for: the words, the pictures, lengths, cuts,
//! and which shots there are in which order. The rest is told and stays on the timeline.
//!
//! `base` is the timeline as the storyboard last made it (`drama/built.json`), `mine` as it is now.

use serde_json::{json, Map, Value};

use crate::drama_merge::{cues, with_scenes};

fn id_of(v: &Value) -> &str {
    v["id"].as_str().unwrap_or("")
}

fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

fn find<'a>(all: &'a [Value], id: &str) -> Option<&'a Value> {
    all.iter().find(|x| id_of(x) == id)
}

/// Words as a card keeps them: on one line. A line break of the user's stays on the timeline.
fn word(v: &Value) -> String {
    v.as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What the timeline has for the storyboard.
#[derive(Debug, Clone, PartialEq)]
pub struct Back {
    /// As the AI's answer to "change this" (`changed` in drama_shots.py).
    pub reply: Value,
    /// What changes on the cards, in words.
    pub says: Vec<String>,
    /// What has no place on a card, in words.
    pub stays: Vec<String>,
    /// The base with what the cards take: the timeline is made from it as if it had always been so.
    pub base: Value,
    /// The scenes that become new cards, in their order.
    pub added: Vec<String>,
}

/// A picture or clip of the user's: not one Vimmer made for a shot.
fn own_file(src: &Value) -> Option<&str> {
    let s = src.as_str()?;
    let end = s.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    (s.starts_with("assets/") && !s.starts_with("assets/drama/") && ["png", "jpg", "jpeg", "webp", "mp4", "mov", "m4v", "webm"].contains(&end.as_str())).then_some(s)
}

fn file_name(s: &str) -> &str {
    s.rsplit('/').next().unwrap_or(s)
}

fn quoted(s: &str) -> String {
    if s.is_empty() { "nothing".into() } else { format!("“{}”", s.replace('\n', " / ")) }
}

/// Seconds as a card has them: whole ones, and how much of them is seen.
fn length(card: &mut Map<String, Value>, ms: u64) {
    let shown = (ms as f64 / 100.0).round() / 10.0;
    let whole = shown.ceil().max(1.0);
    card.insert("seconds".into(), json!(whole as u64));
    card.insert("show".into(), json!(if whole - shown < 0.05 { 0.0 } else { shown.max(0.5) }));
}

fn shown(s: &Value) -> f64 {
    s["show"].as_f64().filter(|x| *x > 0.0).or(s["seconds"].as_f64()).unwrap_or(0.0)
}

/// The words of the layers `prefix`1, `prefix`2 … that are there still.
fn words(scene: &Value, prefix: &str) -> Vec<String> {
    list(&scene["layers"]).iter().filter(|l| id_of(l).strip_prefix(prefix).is_some_and(|n| n.parse::<u32>().is_ok())).map(|l| word(&l["text"])).filter(|t| !t.is_empty()).collect()
}

/// The text layers `take` names in `base` become those of `mine`, their look aside.
fn same_words(base: &mut Value, mine: &Value, take: &dyn Fn(&str) -> bool) {
    let theirs = list(&mine["layers"]).to_vec();
    if let Some(layers) = base["layers"].as_array_mut() {
        layers.retain(|l| !take(id_of(l)) || find(&theirs, id_of(l)).is_some_and(|x| !word(&x["text"]).is_empty()));
        for l in layers.iter_mut().filter(|l| take(id_of(l))) {
            let text = word(&find(&theirs, id_of(l)).expect("kept")["text"]);
            if word(&l["text"]) != text {
                l["text"] = json!(text);
            }
        }
    }
}

/// One shot: the fields of its card that change, each told in `says`; `b` takes what they hold.
fn shot(s: &Value, b: &mut Value, m: &Value, says: &mut Vec<String>) -> Map<String, Value> {
    let mut card = Map::new();
    let see = s["see"].as_str().unwrap_or("film");
    let mut now = s.clone();
    // The voice's words. A filmed shot's own voice is not a narration.
    let recorded = !b["audio"].is_null() && m["audio"].is_null();
    if b["narration"] != m["narration"] && (!b["narration"].is_null() || word(&s["line"]).is_empty() || recorded) && m["audio"] == if recorded { Value::Null } else { b["audio"].clone() } {
        let line = word(&m["narration"]["text"]);
        if line != word(&s["line"]) {
            says.push(format!("says {} instead of {}", quoted(&line), quoted(&word(&s["line"]))));
            card.insert("line".into(), json!(line));
            if word(&s["speaker"]).is_empty() {
                card.insert("speaker".into(), json!("narrator"));
            }
        }
        if line.is_empty() || b["narration"].is_null() {
            b["narration"] = m["narration"].clone();
            b["audio"] = m["audio"].clone();
        } else {
            if word(&b["narration"]["text"]) != line {
                b["narration"]["text"] = json!(line);
            }
        }
        now["line"] = json!(line);
    }
    // The user's own picture or clip.
    let file = |x: &Value| x["video"]["src"].as_str().or(x["image"].as_str()).map(String::from);
    let screen = |x: &Value| find(list(&x["layers"]), "own-screen").map(|l| l["src"].clone()).unwrap_or(Value::Null);
    if file(b) != file(m) {
        if let Some(own) = own_file(&m["video"]["src"]).or(own_file(&m["image"])) {
            says.push(format!("shows {}", file_name(own)));
            card.insert("see".into(), json!("own"));
            card.insert("own".into(), json!(own));
            card.insert("phone".into(), json!(false));
            card.insert("from".into(), json!(m["video"]["trim_start_ms"].as_f64().unwrap_or(0.0) / 1000.0));
            now["see"] = json!("own");
            for k in ["image", "video"] {
                b[k] = m[k].clone();
            }
        }
    } else if see == "own" && screen(b) != screen(m) {
        if let Some(own) = own_file(&screen(m)) {
            says.push(format!("shows {}", file_name(own)));
            card.insert("own".into(), json!(own));
            if let Some(l) = b["layers"].as_array_mut().and_then(|a| a.iter_mut().find(|l| id_of(l) == "own-screen")) {
                l["src"] = json!(own);
            }
        }
    } else if see == "own" && b["video"]["trim_start_ms"] != m["video"]["trim_start_ms"] {
        let from = m["video"]["trim_start_ms"].as_f64().unwrap_or(0.0) / 1000.0;
        says.push(format!("starts at {} s of the clip", (from * 10.0).round() / 10.0));
        // Without the file the script's reader keeps the one the shot has, and its start.
        card.insert("own".into(), s["own"].clone());
        card.insert("from".into(), json!(from));
        b["video"]["trim_start_ms"] = m["video"]["trim_start_ms"].clone();
    }
    // The words on the picture.
    if see == "text" {
        let (big, points) = (words(m, "text-big-").join("\n"), words(m, "text-point-"));
        if big != words(b, "text-big-").join("\n") && !big.is_empty() {
            says.push(format!("large words {} instead of {}", quoted(&big), quoted(s["big"].as_str().unwrap_or(""))));
            card.insert("big".into(), json!(big));
            same_words(b, m, &|i| i.starts_with("text-big-"));
        }
        if points != words(b, "text-point-") {
            says.push(format!("lines under them: {}", quoted(&points.join(" / "))));
            card.insert("points".into(), json!(points));
            same_words(b, m, &|i| i.starts_with("text-point-") && !i.ends_with("-row"));
        }
    }
    let label = if see == "text" { "text-label" } else { "caption" };
    if let Some(had) = find(list(&b["layers"]), label).map(|l| word(&l["text"])) {
        let has = find(list(&m["layers"]), label).map_or(String::new(), |l| word(&l["text"]));
        if has != had {
            says.push(format!("caption {} instead of {}", quoted(&has), quoted(&had)));
            card.insert("caption".into(), json!(has));
            same_words(b, m, &|i| i == label);
        }
    }
    if let (Some(x), Some(y)) = (find(list(&b["layers"]), "animation").cloned(), find(list(&m["layers"]), "animation")) {
        let mut took = false;
        for (theirs, field, what) in [("texts", "texts", "words in the animation"), ("pictures", "pics", "pictures in the animation"), ("caps", "caps", "graduation caps")] {
            if x[theirs] == y[theirs] {
                continue;
            }
            took = true;
            let value = match field {
                "caps" => json!(y[theirs].as_bool().unwrap_or(false)),
                _ => json!(list(&y[theirs])),
            };
            says.push(if field == "texts" { format!("{what}: {}", quoted(&list(&value).iter().map(word).filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" / "))) } else { format!("other {what}") });
            card.insert(field.into(), value);
        }
        if took {
            if let Some(l) = b["layers"].as_array_mut().and_then(|a| a.iter_mut().find(|l| id_of(l) == "animation")).and_then(Value::as_object_mut) {
                for k in ["texts", "pictures", "caps"] {
                    match &y[k] {
                        Value::Null => drop(l.remove(k)),
                        v => drop(l.insert(k.into(), v.clone())),
                    }
                }
            }
        }
    }
    // With words the shot is as long as they are; a filmed one is never longer than its film.
    let ms = m["duration_ms"].as_u64().unwrap_or(0);
    if b["duration_ms"] != m["duration_ms"] && word(&now["line"]).is_empty() && ms > 0 {
        let mut to = Map::new();
        length(&mut to, ms);
        let new = shown(&Value::Object(to.clone()));
        let film = now["see"] == "film";
        if (new - shown(s)).abs() >= 0.05 && !(film && new >= s["seconds"].as_f64().unwrap_or(0.0)) && ms <= 60_000 {
            says.push(format!("{new} s instead of {} s", shown(s)));
            if film {
                to = Map::from_iter([("show".to_string(), json!(new.max(0.5)))]);
            }
            card.append(&mut to);
        }
        if (new - shown(s)).abs() < 0.05 || card.contains_key("show") {
            b["duration_ms"] = json!(ms);
        }
    }
    let kind = |x: &Value| x["transition_in"]["kind"].as_str().unwrap_or("").to_string();
    let (was, is) = (kind(b), kind(m));
    if (was == "fade") != (is == "fade") && (is == "fade" || is.is_empty()) {
        says.push(if is.is_empty() { "a hard cut before it".into() } else { "a fade before it".into() });
        card.insert("cut".into(), json!(if is.is_empty() { "cut" } else { "fade" }));
        b["transition_in"] = m["transition_in"].clone();
    }
    card
}

/// What of a scene differs still, in words.
fn left(b: &Value, m: &Value) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    let keys: std::collections::BTreeSet<&String> = [b, m].into_iter().filter_map(Value::as_object).flat_map(|o| o.keys()).collect();
    for k in keys.into_iter().filter(|k| b[k.as_str()] != m[k.as_str()]) {
        let what = match k.as_str() {
            "layers" => "the look and place of texts and pictures",
            "duration_ms" | "duration_mode" => "its length",
            "motion" | "keyframes" => "its movement",
            "transition_in" => "how it comes in",
            "narration" | "audio" | "sfx" => "its sound",
            "image" | "video" => "its picture",
            "auto_subtitles" => "its subtitles",
            _ => "its look",
        };
        if !out.contains(&what) {
            out.push(what);
        }
    }
    out
}

/// A scene the user added, as a card with their own picture or clip.
fn new_card(m: &Value) -> Option<Map<String, Value>> {
    let own = own_file(&m["video"]["src"]).or(own_file(&m["image"]))?;
    let line = word(&m["narration"]["text"]);
    let mut card = Map::from_iter([
        ("see".to_string(), json!("own")),
        ("own".to_string(), json!(own)),
        ("from".to_string(), json!(m["video"]["trim_start_ms"].as_f64().unwrap_or(0.0) / 1000.0)),
        ("line".to_string(), json!(line)),
        ("speaker".to_string(), json!(if line.is_empty() { "" } else { "narrator" })),
        ("cut".to_string(), json!(if m["transition_in"]["kind"] == "fade" { "fade" } else { "cut" })),
    ]);
    length(&mut card, m["duration_ms"].as_u64().unwrap_or(3000).min(60_000));
    Some(card)
}

pub fn back(drama: &Value, base: &Value, mine: &Value) -> Back {
    let shots = list(&drama["shots"]);
    let (was, is) = (list(&base["scenes"]), list(&mine["scenes"]));
    let number = |id: &str| shots.iter().position(|s| id_of(s) == id).map_or(0, |n| n + 1);
    let (mut says, mut stays) = (Vec::new(), Vec::new());
    let (mut cards, mut added, mut scenes) = (Vec::new(), Vec::new(), Vec::new());
    let mut remove = Vec::new();
    for b in was {
        if find(is, id_of(b)).is_none() && number(id_of(b)) > 0 {
            remove.push(json!(id_of(b)));
            says.push(format!("Shot {} is taken out", number(id_of(b))));
        }
    }
    // The card a new one follows.
    let mut last = "start".to_string();
    let mut order = Vec::new();
    for m in is {
        let id = id_of(m);
        if let (Some(s), Some(b)) = (find(shots, id), find(was, id)) {
            let mut b = b.clone();
            let mut told = Vec::new();
            let mut card = shot(s, &mut b, m, &mut told);
            says.extend(told.iter().map(|t| format!("Shot {}: {t}", number(id))));
            let more = left(&b, m);
            if !more.is_empty() {
                stays.push(format!("Shot {}: {}", number(id), more.join(", ")));
            }
            if !card.is_empty() {
                card.insert("id".into(), json!(id));
                cards.push(Value::Object(card));
            }
            scenes.push(b);
            order.push(id.to_string());
            last = id.to_string();
        } else if find(was, id).is_none() && find(shots, id).is_none() {
            match new_card(m) {
                Some(mut card) => {
                    let name = format!("new-{}", added.len() + 1);
                    let src = card["own"].as_str().unwrap_or("").to_string();
                    says.push(match number(&last) {
                        0 if last == "start" => format!("A new shot at the start: {}", file_name(&src)),
                        0 => format!("Another new shot after it: {}", file_name(&src)),
                        n => format!("A new shot after shot {n}: {}", file_name(&src)),
                    });
                    card.insert("id".into(), json!(name));
                    card.insert("after".into(), json!(last));
                    cards.push(Value::Object(card));
                    // What the card holds; what the user laid over it is theirs.
                    let mut b = json!({});
                    for k in ["id", "duration_ms", "image", "video", "narration", "transition_in", "motion"] {
                        b[k] = m[k].clone();
                    }
                    scenes.push(b);
                    added.push(id.to_string());
                    last = name;
                }
                None => stays.push("A scene without a picture or clip of yours".into()),
            }
        }
    }
    // The order, when the shots that were there have another.
    let before: Vec<&str> = shots.iter().map(id_of).filter(|i| order.iter().any(|o| o == i)).collect();
    let mut moves = Vec::new();
    if before != order.iter().map(String::as_str).collect::<Vec<_>>() {
        says.push("The shots are in the timeline's order".into());
        // Every card, so also the new ones stand where they do on the timeline.
        let mut after = "start".to_string();
        let mut n = 0;
        for m in is {
            let id = if added.iter().any(|a| a == id_of(m)) {
                n += 1;
                format!("new-{n}")
            } else if order.iter().any(|o| o == id_of(m)) {
                id_of(m).to_string()
            } else {
                continue;
            };
            moves.push(json!({"id": id, "after": after}));
            after = id;
        }
    }
    let (theirs, ours) = (cues(mine), cues(base));
    for id in order.iter().filter(|i| theirs.get(*i) != ours.get(*i)) {
        stays.push(format!("Shot {}: its subtitles", number(id)));
    }
    Back { reply: json!({"answer": "", "shots": cards, "remove": remove, "move": moves}), says, stays, base: with_scenes(base, scenes), added }
}

#[cfg(test)]
#[path = "drama_back_tests.rs"]
mod tests;
