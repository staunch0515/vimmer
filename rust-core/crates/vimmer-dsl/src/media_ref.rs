//! Media references: the fields of a timeline that name a file, and the `asset:` scheme.
//!
//! A media field holds a string. It is either a path (relative to a project folder or to the
//! renderer's public dir, as it always was) or, for a file of a project, `asset:<id>`: the stable
//! id the project's media list (`media.json`, `vimmer_media::media_manifest`) gives the file,
//! which survives renaming the file and replacing its content (`docs/P1-接口约定.md` section 3).
//!
//! Every media field of the model is visited by ONE function per representation:
//! [`for_each_media_ref`] on the typed timeline and [`for_each_media_ref_json`] on the JSON the
//! editor holds (so a rewrite touches nothing else in the document). Tests keep the two equal on
//! every fixture, and `every_file_field_of_the_model_is_visited` fails to compile when a field is
//! added to a struct that holds files, so no field can be forgotten.
//!
//! This module is pure: it never reads `media.json`. Callers build a [`MediaIndex`] from it.

use std::collections::HashMap;
use std::fmt;

use serde_json::{Map, Value};

use crate::layer::LayerContent;
use crate::model::VideoTimeline;

/// The scheme of a reference by id.
pub const ASSET_SCHEME: &str = "asset:";
/// Longest id accepted.
pub const MAX_ID_LEN: usize = 64;

/// The id of an `asset:` reference (well formed or not), or `None` for a path.
pub fn asset_id(reference: &str) -> Option<&str> {
    reference.strip_prefix(ASSET_SCHEME)
}

/// True when `reference` is `asset:` followed by a well-formed id.
pub fn is_asset_ref(reference: &str) -> bool {
    asset_id(reference).is_some_and(|id| id_problem(id).is_none())
}

/// `asset:<id>`.
pub fn asset_ref(id: &str) -> String {
    format!("{ASSET_SCHEME}{id}")
}

/// Why `id` is not a well-formed media id: 1 to 64 ASCII letters, digits, `_` or `-` (the
/// project's media list writes `m_` and 8 hex digits).
pub fn id_problem(id: &str) -> Option<&'static str> {
    if id.is_empty()
        || id.len() > MAX_ID_LEN
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Some("`asset:` must be followed by a media id like `m_3f9a1c2e`");
    }
    None
}

/// Which field of the timeline a reference is in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MediaField {
    SceneImage,
    SceneAudio,
    SceneVideo,
    /// The `src` of an image, icon or video layer.
    Layer { layer: String, kind: &'static str },
    /// The n-th (0-based) sound effect.
    Sfx { index: usize },
    SceneAvatarPhoto,
    Music,
    Voiceover { clip: String },
    AvatarPhoto,
    /// `heading` or `body`.
    BrandFont { role: &'static str },
    BrandLogo,
    BrandAvatarPhoto,
}

/// Where a reference is: the scene (by id) for a scene's field, and the field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaSite {
    pub scene: Option<String>,
    pub field: MediaField,
}

/// Who uses a file, as the asset panel says it: the scene id, else one of these.
pub const USER_MUSIC: &str = "Music";
pub const USER_BRAND: &str = "Brand";
pub const USER_VOICEOVER: &str = "Voice-over";
pub const USER_AVATAR: &str = "Avatar";

impl MediaSite {
    fn scene(scene: &str, field: MediaField) -> Self {
        Self {
            scene: Some(scene.to_string()),
            field,
        }
    }

    fn top(field: MediaField) -> Self {
        Self { scene: None, field }
    }

    /// The scene id, else `Music`, `Voice-over`, `Avatar` or `Brand`.
    pub fn user(&self) -> &str {
        if let Some(scene) = &self.scene {
            return scene;
        }
        match self.field {
            MediaField::Music => USER_MUSIC,
            MediaField::Voiceover { .. } => USER_VOICEOVER,
            MediaField::AvatarPhoto => USER_AVATAR,
            _ => USER_BRAND,
        }
    }

    /// The layer id, for a layer's `src`.
    pub fn layer(&self) -> Option<&str> {
        match &self.field {
            MediaField::Layer { layer, .. } => Some(layer),
            _ => None,
        }
    }
}

impl fmt::Display for MediaSite {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(scene) = &self.scene {
            write!(f, "scene `{scene}` ")?;
        }
        match &self.field {
            MediaField::SceneImage => write!(f, "image"),
            MediaField::SceneAudio => write!(f, "audio source"),
            MediaField::SceneVideo => write!(f, "video src"),
            MediaField::Layer { layer, .. } => write!(f, "layer `{layer}` src"),
            MediaField::Sfx { index } => write!(f, "sound effect {} src", index + 1),
            MediaField::SceneAvatarPhoto => write!(f, "avatar photo"),
            MediaField::Music => write!(f, "music source"),
            MediaField::Voiceover { clip } => write!(f, "voice-over clip `{clip}` source"),
            MediaField::AvatarPhoto => write!(f, "avatar photo"),
            MediaField::BrandFont { role } => write!(f, "brand {role} font src"),
            MediaField::BrandLogo => write!(f, "brand logo src"),
            MediaField::BrandAvatarPhoto => write!(f, "brand avatar photo"),
        }
    }
}

/// Calls `f` on every media field of the timeline, in this order: per scene its image, audio,
/// video, the `src` of its image / icon / video layers, its sound effects and its avatar photo;
/// then the music, the voice-over clips, the avatar photo, the brand's heading and body font
/// files, its logo and its avatar photo.
///
/// Not visited: `scene.avatar_clip.src` (written by the render, under the public dir, never by
/// a user) and `music.pick` (a mood; the render turns it into a library path).
pub fn for_each_media_ref(timeline: &mut VideoTimeline, f: &mut dyn FnMut(&MediaSite, &mut String)) {
    let kinds = file_slots(timeline.components.as_ref());
    for scene in &mut timeline.scenes {
        let id = scene.id.clone();
        if let Some(image) = &mut scene.image {
            f(&MediaSite::scene(&id, MediaField::SceneImage), image);
        }
        if let Some(audio) = &mut scene.audio {
            f(&MediaSite::scene(&id, MediaField::SceneAudio), &mut audio.source);
        }
        if let Some(video) = &mut scene.video {
            f(&MediaSite::scene(&id, MediaField::SceneVideo), &mut video.src);
        }
        for layer in &mut scene.layers {
            let kind = layer.content.kind();
            let site = MediaSite::scene(&id, MediaField::Layer { layer: layer.id.clone(), kind });
            match &mut layer.content {
                LayerContent::Image(l) => f(&site, &mut l.src),
                LayerContent::Icon(l) => f(&site, &mut l.src),
                LayerContent::Video(l) => f(&site, &mut l.src),
                LayerContent::Text(_)
                | LayerContent::Shape(_)
                | LayerContent::LowerThird(_)
                | LayerContent::Counter(_)
                | LayerContent::BarChart(_)
                | LayerContent::ProgressRing(_) => {}
            }
        }
        for (index, fx) in scene.sfx.iter_mut().enumerate() {
            f(&MediaSite::scene(&id, MediaField::Sfx { index }), &mut fx.src);
        }
        if let Some(photo) = scene.avatar.as_mut().and_then(|a| a.photo.as_mut()) {
            f(&MediaSite::scene(&id, MediaField::SceneAvatarPhoto), photo);
        }
        // An instance's picture and clip values (its layers above already show them filled in).
        if let (Some(master), Some(values)) = (scene.master.as_deref(), scene.values.as_mut()) {
            visit_instance_values(&id, master, values, &kinds, f);
        }
    }
    if let Some(source) = timeline.music.as_mut().and_then(|m| m.source.as_mut()) {
        f(&MediaSite::top(MediaField::Music), source);
    }
    for clip in &mut timeline.voiceover {
        let site = MediaSite::top(MediaField::Voiceover { clip: clip.id.clone() });
        f(&site, &mut clip.source);
    }
    if let Some(avatar) = &mut timeline.avatar {
        f(&MediaSite::top(MediaField::AvatarPhoto), &mut avatar.photo);
    }
    if let Some(brand) = &mut timeline.brand {
        for (role, font) in [("heading", &mut brand.fonts.heading), ("body", &mut brand.fonts.body)] {
            if let Some(src) = font.as_mut().and_then(|f| f.src.as_mut()) {
                f(&MediaSite::top(MediaField::BrandFont { role }), src);
            }
        }
        if let Some(logo) = &mut brand.logo {
            f(&MediaSite::top(MediaField::BrandLogo), &mut logo.src);
        }
        if let Some(avatar) = &mut brand.avatar {
            f(&MediaSite::top(MediaField::BrandAvatarPhoto), &mut avatar.photo);
        }
    }
    if let Some(components) = &mut timeline.components {
        visit_components_json(components, f);
    }
}

/// Who a component's file belongs to, as the asset panel says it.
pub fn shared_layer_user(id: &str) -> String {
    format!("Shared layer “{id}”")
}
pub fn master_user(id: &str) -> String {
    format!("Scene master “{id}”")
}

/// The picture and clip slots of each scene master: (master id, slot id, `image` or `video`). A
/// master based on another has the slots of the masters it is based on too (those it fixes are
/// simply never given by its instances).
fn file_slots(components: Option<&Value>) -> Vec<(String, String, &'static str)> {
    let masters: Vec<&Value> = components.and_then(|c| c["scenes"].as_array()).into_iter().flatten().collect();
    let mut out = Vec::new();
    for m in &masters {
        let mid = m["id"].as_str().unwrap_or("").to_string();
        let mut at = Some(*m);
        let mut seen = Vec::new();
        while let Some(def) = at {
            let did = def["id"].as_str().unwrap_or("");
            if seen.contains(&did) {
                break;
            }
            seen.push(did);
            for slot in def["slots"].as_array().into_iter().flatten() {
                let kind = match slot["kind"].as_str() {
                    Some("image") => "image",
                    Some("video") => "video",
                    _ => continue,
                };
                let sid = slot["id"].as_str().unwrap_or("").to_string();
                if !out.iter().any(|(m, s, _)| *m == mid && *s == sid) {
                    out.push((mid.clone(), sid, kind));
                }
            }
            at = def["scene"]["master"].as_str().and_then(|b| masters.iter().copied().find(|x| x["id"].as_str() == Some(b)));
        }
    }
    out
}

fn visit_instance_values(
    scene: &str,
    master: &str,
    values: &mut Map<String, Value>,
    kinds: &[(String, String, &'static str)],
    f: &mut dyn FnMut(&MediaSite, &mut String),
) {
    for (mid, slot, kind) in kinds {
        if mid != master {
            continue;
        }
        if let Some(Value::String(v)) = values.get_mut(slot) {
            f(&MediaSite::scene(scene, MediaField::Layer { layer: slot.clone(), kind }), v);
        }
    }
}

/// The files of the components: every shared layer, every master's scene (its fields, layers and
/// sound effects) and its picture and clip slots' examples.
fn visit_components_json(components: &mut Value, f: &mut dyn FnMut(&MediaSite, &mut String)) {
    if let Some(layers) = components.get_mut("layers").and_then(Value::as_array_mut) {
        for layer in layers {
            let lid = layer.get("id").and_then(Value::as_str).unwrap_or("").to_string();
            let user = shared_layer_user(&lid);
            visit_layer_json(layer, &user, f);
        }
    }
    let kinds = file_slots(Some(components));
    if let Some(masters) = components.get_mut("scenes").and_then(Value::as_array_mut) {
        for m in masters {
            let mid = m.get("id").and_then(Value::as_str).unwrap_or("").to_string();
            let user = master_user(&mid);
            if let Some(scene) = m.get_mut("scene") {
                visit_scene_json(scene, &user, f);
                // Based on another master: the pictures and clips it gives that master's slots.
                let base = scene.get("master").and_then(Value::as_str).map(String::from);
                if let (Some(base), Some(values)) = (base, scene.get_mut("values").and_then(Value::as_object_mut)) {
                    visit_instance_values(&user, &base, values, &kinds, f);
                }
            }
            if let Some(slots) = m.get_mut("slots").and_then(Value::as_array_mut) {
                for slot in slots {
                    let kind = match slot.get("kind").and_then(Value::as_str) {
                        Some("image") => "image",
                        Some("video") => "video",
                        _ => continue,
                    };
                    let sid = slot.get("id").and_then(Value::as_str).unwrap_or("").to_string();
                    if let Some(Value::String(ex)) = slot.get_mut("example") {
                        f(&MediaSite::scene(&user, MediaField::Layer { layer: sid, kind }), ex);
                    }
                }
            }
        }
    }
}

fn visit_layer_json(layer: &mut Value, scene: &str, f: &mut dyn FnMut(&MediaSite, &mut String)) {
    let kind = match layer.get("kind").and_then(Value::as_str) {
        Some("image") => "image",
        Some("icon") => "icon",
        Some("video") => "video",
        _ => return,
    };
    let lid = layer.get("id").and_then(Value::as_str).unwrap_or("").to_string();
    if let Some(Value::String(s)) = layer.get_mut("src") {
        f(&MediaSite::scene(scene, MediaField::Layer { layer: lid, kind }), s);
    }
}

fn visit_scene_json(scene: &mut Value, id: &str, f: &mut dyn FnMut(&MediaSite, &mut String)) {
    fn visit(value: Option<&mut Value>, site: MediaSite, f: &mut dyn FnMut(&MediaSite, &mut String)) {
        if let Some(Value::String(s)) = value {
            f(&site, s);
        }
    }
    let at = |field| MediaSite::scene(id, field);
    visit(scene.get_mut("image"), at(MediaField::SceneImage), f);
    visit(scene.get_mut("audio").and_then(|a| a.get_mut("source")), at(MediaField::SceneAudio), f);
    visit(scene.get_mut("video").and_then(|v| v.get_mut("src")), at(MediaField::SceneVideo), f);
    if let Some(layers) = scene.get_mut("layers").and_then(Value::as_array_mut) {
        for layer in layers {
            visit_layer_json(layer, id, f);
        }
    }
    if let Some(sfx) = scene.get_mut("sfx").and_then(Value::as_array_mut) {
        for (index, fx) in sfx.iter_mut().enumerate() {
            visit(fx.get_mut("src"), at(MediaField::Sfx { index }), f);
        }
    }
    visit(scene.get_mut("avatar").and_then(|a| a.get_mut("photo")), at(MediaField::SceneAvatarPhoto), f);
}

/// Every media reference of the timeline with where it is, in [`for_each_media_ref`]'s order.
pub fn media_refs(timeline: &VideoTimeline) -> Vec<(MediaSite, String)> {
    let mut copy = timeline.clone();
    let mut out = Vec::new();
    for_each_media_ref(&mut copy, &mut |site, r| out.push((site.clone(), r.clone())));
    out
}

/// [`for_each_media_ref`] on the JSON of a timeline: the same fields in the same order, and
/// nothing else in the document is touched. A field that is not a string is skipped; a scene
/// without an id is named `scene N` (1-based).
pub fn for_each_media_ref_json(timeline: &mut Value, f: &mut dyn FnMut(&MediaSite, &mut String)) {
    fn visit(value: Option<&mut Value>, site: MediaSite, f: &mut dyn FnMut(&MediaSite, &mut String)) {
        if let Some(Value::String(s)) = value {
            f(&site, s);
        }
    }
    let kinds = file_slots(timeline.get("components"));
    if let Some(scenes) = timeline.get_mut("scenes").and_then(Value::as_array_mut) {
        for (index, scene) in scenes.iter_mut().enumerate() {
            let id = scene
                .get("id")
                .and_then(Value::as_str)
                .map(String::from)
                .unwrap_or_else(|| format!("scene {}", index + 1));
            visit_scene_json(scene, &id, f);
            let master = scene.get("master").and_then(Value::as_str).map(String::from);
            if let (Some(master), Some(values)) = (master, scene.get_mut("values").and_then(Value::as_object_mut)) {
                visit_instance_values(&id, &master, values, &kinds, f);
            }
        }
    }
    visit(timeline.get_mut("music").and_then(|m| m.get_mut("source")), MediaSite::top(MediaField::Music), f);
    if let Some(clips) = timeline.get_mut("voiceover").and_then(Value::as_array_mut) {
        for clip in clips {
            let id = clip.get("id").and_then(Value::as_str).unwrap_or("").to_string();
            visit(clip.get_mut("source"), MediaSite::top(MediaField::Voiceover { clip: id }), f);
        }
    }
    visit(timeline.get_mut("avatar").and_then(|a| a.get_mut("photo")), MediaSite::top(MediaField::AvatarPhoto), f);
    if let Some(brand) = timeline.get_mut("brand") {
        if let Some(fonts) = brand.get_mut("fonts") {
            for role in ["heading", "body"] {
                visit(
                    fonts.get_mut(role).and_then(|font| font.get_mut("src")),
                    MediaSite::top(MediaField::BrandFont { role }),
                    f,
                );
            }
        }
        visit(brand.get_mut("logo").and_then(|l| l.get_mut("src")), MediaSite::top(MediaField::BrandLogo), f);
        visit(brand.get_mut("avatar").and_then(|a| a.get_mut("photo")), MediaSite::top(MediaField::BrandAvatarPhoto), f);
    }
    if let Some(components) = timeline.get_mut("components") {
        visit_components_json(components, f);
    }
}

// ---------------------------------------------------------------------------------------------
// Ids and paths
// ---------------------------------------------------------------------------------------------

/// One file of a project's media list, as references need it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexEntry {
    /// Its current path, relative to the project folder.
    pub path: String,
    /// The file is not there (the list says so, or it was not found).
    pub missing: bool,
}

/// A project's media list reduced to what references need: id → path, and path → id for the
/// files that are there.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MediaIndex {
    by_id: HashMap<String, IndexEntry>,
    by_path: HashMap<String, String>,
}

impl MediaIndex {
    /// From `(id, path, missing)` triples. A path named twice keeps its first id (the media list
    /// never does that).
    pub fn new<'a>(entries: impl IntoIterator<Item = (&'a str, &'a str, bool)>) -> Self {
        let mut index = Self::default();
        for (id, path, missing) in entries {
            if !missing {
                index
                    .by_path
                    .entry(path.to_string())
                    .or_insert_with(|| id.to_string());
            }
            index.by_id.insert(
                id.to_string(),
                IndexEntry {
                    path: path.to_string(),
                    missing,
                },
            );
        }
        index
    }

    pub fn get(&self, id: &str) -> Option<&IndexEntry> {
        self.by_id.get(id)
    }

    /// The id of the file at `path`, when it is there.
    pub fn id_of(&self, path: &str) -> Option<&str> {
        self.by_path.get(path).map(String::as_str)
    }

    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }
}

/// Why an `asset:` reference cannot be turned into a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefProblem {
    /// The timeline is not in a project, or its project has no media list.
    NoManifest,
    /// The media list has no such id.
    Unknown,
    /// The media list knows the id but its file is gone; `last_path` is where it was.
    Missing { last_path: String },
}

/// An `asset:` reference that cannot be turned into a file, with where it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefError {
    pub site: MediaSite,
    pub id: String,
    pub problem: RefProblem,
}

impl fmt::Display for RefError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (site, id) = (&self.site, &self.id);
        match &self.problem {
            RefProblem::NoManifest => write!(
                f,
                "{site}: `asset:{id}` names a file of a project, but this timeline has no project media list (media.json); open it in its project or name the file by its path"
            ),
            RefProblem::Unknown => write!(
                f,
                "{site}: `asset:{id}` is not in the project's media list (media.json)"
            ),
            RefProblem::Missing { last_path } => write!(
                f,
                "{site}: `asset:{id}` is missing from the project (last known as `{last_path}`)"
            ),
        }
    }
}

impl std::error::Error for RefError {}

/// The current path `reference` stands for: a path is itself; `asset:<id>` is its entry's path.
pub fn path_of(reference: &str, index: Option<&MediaIndex>) -> Result<String, RefProblem> {
    let Some(id) = asset_id(reference) else {
        return Ok(reference.to_string());
    };
    let Some(index) = index else {
        return Err(RefProblem::NoManifest);
    };
    match index.get(id) {
        None => Err(RefProblem::Unknown),
        Some(e) if e.missing => Err(RefProblem::Missing {
            last_path: e.path.clone(),
        }),
        Some(e) => Ok(e.path.clone()),
    }
}

/// Turns every `asset:` reference into its file's current path (the prepare stage of a render or
/// a resolve). `index` is `None` when the timeline has no project media list. Returns each
/// `(reference, path)` resolved (once per reference), or every reference that cannot be resolved.
/// A timeline without `asset:` references is not changed and never needs an index.
pub fn resolve_ids(
    timeline: &mut VideoTimeline,
    index: Option<&MediaIndex>,
) -> Result<Vec<(String, String)>, Vec<RefError>> {
    let mut done: Vec<(String, String)> = Vec::new();
    let mut errors = Vec::new();
    for_each_media_ref(timeline, &mut |site, r| {
        let Some(id) = asset_id(r) else { return };
        match path_of(r, index) {
            Ok(path) => {
                if !done.iter().any(|(from, _)| from == r) {
                    done.push((r.clone(), path.clone()));
                }
                *r = path;
            }
            Err(problem) => errors.push(RefError {
                site: site.clone(),
                id: id.to_string(),
                problem,
            }),
        }
    });
    if errors.is_empty() {
        Ok(done)
    } else {
        Err(errors)
    }
}

/// True when the timeline names any file by id.
pub fn has_asset_refs(timeline: &VideoTimeline) -> bool {
    media_refs(timeline).iter().any(|(_, r)| asset_id(r).is_some())
}

/// True when the timeline JSON names any file by id.
pub fn json_has_asset_refs(timeline: &Value) -> bool {
    let mut copy = timeline.clone();
    let mut found = false;
    for_each_media_ref_json(&mut copy, &mut |_, r| found |= asset_id(r).is_some());
    found
}

/// Paths → ids, on the JSON of a timeline (saving a project, importing a timeline into one):
/// every path that names a file of the media list that is there becomes `asset:<id>`. Anything
/// else (library paths, URLs, a file the list does not know, references already by id) stays.
/// Returns how many fields changed.
pub fn json_paths_to_ids(timeline: &mut Value, index: &MediaIndex) -> usize {
    let mut changed = 0;
    for_each_media_ref_json(timeline, &mut |_, r| {
        if asset_id(r).is_some() {
            return;
        }
        if let Some(id) = index.id_of(r) {
            *r = asset_ref(id);
            changed += 1;
        }
    });
    changed
}

/// Ids → paths, on the JSON of a timeline (`Save as`, an export, anything handed to a reader
/// without the media list): every `asset:` reference the list knows becomes its current path —
/// the last known path for a file that is missing, which names the same file. Returns how many
/// fields changed, and the references the list does not know (they stay as they are).
pub fn json_ids_to_paths(timeline: &mut Value, index: Option<&MediaIndex>) -> (usize, Vec<RefError>) {
    let mut changed = 0;
    let mut unknown = Vec::new();
    for_each_media_ref_json(timeline, &mut |site, r| {
        let Some(id) = asset_id(r) else { return };
        match index.and_then(|i| i.get(id)) {
            Some(entry) => {
                *r = entry.path.clone();
                changed += 1;
            }
            None => unknown.push(RefError {
                site: site.clone(),
                id: id.to_string(),
                problem: if index.is_some() {
                    RefProblem::Unknown
                } else {
                    RefProblem::NoManifest
                },
            }),
        }
    });
    (changed, unknown)
}

/// Applies a conversion ([`json_paths_to_ids`]-like `convert`) to the TEXT of a timeline,
/// keeping its formatting and key order: each changed value is replaced where it is written as a
/// JSON string, when every place the text writes that string is a media field (else the
/// document is written again by `serde_json`, keys sorted). Returns the text and how many fields
/// changed; the text is returned as it was when nothing changed.
pub fn rewrite_json_text(
    text: &str,
    convert: &dyn Fn(&mut Value) -> usize,
) -> Result<(String, usize), serde_json::Error> {
    let before: Value = serde_json::from_str(text)?;
    let mut after = before.clone();
    let changed = convert(&mut after);
    if changed == 0 {
        return Ok((text.to_string(), 0));
    }
    let mut old_values = Vec::new();
    for_each_media_ref_json(&mut before.clone(), &mut |_, r| old_values.push(r.clone()));
    let mut new_values = Vec::new();
    for_each_media_ref_json(&mut after.clone(), &mut |_, r| new_values.push(r.clone()));
    let mut out = text.to_string();
    let mut done: Vec<&str> = Vec::new();
    let mut textual = old_values.len() == new_values.len();
    for (old, new) in old_values.iter().zip(&new_values) {
        if !textual || old == new || done.contains(&old.as_str()) {
            continue;
        }
        done.push(old);
        let fields = old_values.iter().filter(|v| *v == old).count();
        let all_changed = old_values
            .iter()
            .zip(&new_values)
            .filter(|(o, _)| *o == old)
            .all(|(_, n)| n == new);
        let token = serde_json::to_string(old)?;
        if !all_changed || out.matches(&token).count() != fields {
            textual = false;
            continue;
        }
        out = out.replace(&token, &serde_json::to_string(new)?);
    }
    if textual && serde_json::from_str::<Value>(&out).ok().as_ref() == Some(&after) {
        return Ok((out, changed));
    }
    let mut pretty = serde_json::to_string_pretty(&after)?;
    pretty.push('\n');
    Ok((pretty, changed))
}

#[cfg(test)]
#[path = "media_ref_tests.rs"]
mod tests;
