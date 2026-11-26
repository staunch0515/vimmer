//! Natural-language timeline edits: Claude writes a JSON Patch, [`crate::edit`] checks it.
//!
//! The helper (`scripts/edit_timeline.py`, embedded like the storyboard helper) makes one
//! Messages API call per run with structured output:
//!
//! ```json
//! {"status": "edited" | "clarify" | "refused", "explanation": "...",
//!  "patch": [{"op": "replace", "path": "/scenes/1/duration_ms", "from": "", "value_json": "3000"}]}
//! ```
//!
//! Each reply goes through [`apply_edit`]; a rejection (with the failing op and the reason) is
//! sent back as the next message of the same request (its retry `history`), up to
//! `max_retries` times. A chat's earlier exchanges ([`Conversation`]) are a separate, optional
//! part of the request. Claude only ever changes JSON: nothing here renders, and the input
//! timeline is never written.
//!
//! The API key stays in the environment of the helper process (see [`crate::generate`]).

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use vimmer_media::{run_limited, AudioProbe, Limits, MediaError};

use crate::edit::{apply_edit, parse_patch, patch_to_json, EditCheck, EditOutcome};
use crate::media_catalog::{fit, secs, Caps, Fitted, MediaInsight};
use crate::generate::{
    api_key_present, tail, Attempt, FailureKind, GenerateFailure, LlmHelper, Usage, ENV_API_KEY,
};

pub const DEFAULT_MODEL: &str = "claude-opus-5-5";
/// Edits are small; `low` keeps them quick. Raise it with `--effort` for tricky requests.
pub const DEFAULT_EFFORT: &str = "low";
pub const DEFAULT_MAX_RETRIES: u32 = 2;
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(300);
/// Longest instruction accepted, in characters.
pub const MAX_INSTRUCTION_CHARS: usize = 2_000;
/// Most asset files listed for Claude (project files first, then the shared library).
pub const MAX_LISTED_ASSETS: usize = 200;
/// Most earlier exchanges of a chat sent with one request.
pub const MAX_CONVERSATION_TURNS: usize = 12;
/// Most characters of earlier chat (all text fields together) sent with one request.
pub const MAX_CONVERSATION_CHARS: usize = 16_000;

/// What Claude decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EditStatus {
    /// The patch makes the change.
    Edited,
    /// The instruction is too vague; the explanation asks a question. No patch.
    Clarify,
    /// The instruction cannot or must not be done; the explanation says why. No patch.
    Refused,
}

/// What to ask for.
#[derive(Debug, Clone)]
pub struct EditOptions {
    pub instruction: String,
    /// The scene the user has selected (an id), as context.
    pub scene: Option<String>,
    pub model: String,
    pub effort: String,
    pub max_tokens: Option<u32>,
    pub max_retries: u32,
    pub timeout: Duration,
    /// Renderer public dir: the shared library's files are listed for Claude and new paths
    /// checked against it.
    pub public_dir: Option<PathBuf>,
    /// The open project's folder (where `assets/...` paths of its timeline live). A new path that
    /// exists here is not reported as missing.
    pub project_dir: Option<PathBuf>,
    /// The project's own media with what is known about each (see [`list_project_assets`]), listed
    /// before the library. Empty without a project.
    pub project_assets: Vec<AssetEntry>,
    /// When set, each raw API reply is saved here as `reply-<attempt>.json`.
    pub record_dir: Option<PathBuf>,
    /// Earlier exchanges of the editor's chat. `None` (the CLI default) sends the request
    /// exactly as before chats existed.
    pub conversation: Option<Conversation>,
}

impl EditOptions {
    pub fn new(instruction: impl Into<String>) -> Self {
        Self {
            instruction: instruction.into(),
            scene: None,
            model: DEFAULT_MODEL.into(),
            effort: DEFAULT_EFFORT.into(),
            max_tokens: None,
            max_retries: DEFAULT_MAX_RETRIES,
            timeout: DEFAULT_TIMEOUT,
            public_dir: None,
            project_dir: None,
            project_assets: Vec::new(),
            record_dir: None,
            conversation: None,
        }
    }
}

/// Where a listed asset comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetOrigin {
    /// The open project's own folder (what the user imported).
    Project,
    /// The shared library under the renderer's public dir.
    Library,
}

/// One media file offered to Claude: its path, its kind (`image`, `video`, `audio`, `icon` for
/// SVG, `font`) and what is cheaply known about it. A project file also has its id in the
/// project's media list: the timeline names it `asset:<id>` (library files are named by path).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssetEntry {
    pub path: String,
    /// The project file's id (`m_3f9a1c2e`); `None` for a library file, or a project without a
    /// media list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// File size in bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    pub kind: String,
    pub origin: AssetOrigin,
    /// Video and audio length in milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    /// Pixels (as displayed), for images and videos.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// What is known about the content (P3: description, transcript), from the project's media
    /// list. Not sent as such: [`describe_assets`] turns it into [`AssetEntry::about`].
    #[serde(skip)]
    pub insight: Option<MediaInsight>,
    /// Description lines shown under the file's line of the asset list (summary, tags, shots,
    /// quality, speech), written by [`describe_assets`] under the request's budget.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub about: Vec<String>,
}

impl AssetEntry {
    pub fn new(path: impl Into<String>, kind: impl Into<String>, origin: AssetOrigin) -> Self {
        Self {
            path: path.into(),
            id: None,
            bytes: None,
            kind: kind.into(),
            origin,
            duration_ms: None,
            width: None,
            height: None,
            insight: None,
            about: Vec::new(),
        }
    }

    /// The file's name (the last part of its path).
    pub fn name(&self) -> &str {
        self.path.rsplit(['/', '\\']).next().unwrap_or(&self.path)
    }
}

/// Fills the `about` lines of the project files that have an insight (videos, pictures, sound
/// files), every file at full detail and terser ones while the lines pass `caps.budget` (see
/// [`crate::media_catalog`]). Returns what was done (its note is sent with the list).
pub fn describe_assets(assets: &mut [AssetEntry], caps: Caps) -> Fitted {
    let described = |a: &AssetEntry| {
        a.origin == AssetOrigin::Project && matches!(a.kind.as_str(), "video" | "image" | "audio")
    };
    let items: Vec<(&str, Option<&MediaInsight>)> = assets
        .iter()
        .map(|a| (a.kind.as_str(), a.insight.as_ref().filter(|_| described(a))))
        .collect();
    let fitted = fit(&items, caps);
    for (a, lines) in assets.iter_mut().zip(&fitted.lines) {
        a.about = lines.clone();
    }
    fitted
}

/// The kind of a media file by its extension; `None` for anything a timeline cannot use.
pub fn asset_kind(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "gif" => "image",
        "svg" => "icon",
        "mp4" | "mov" | "m4v" | "webm" => "video",
        "mp3" | "wav" | "m4a" | "aac" | "ogg" => "audio",
        "ttf" | "otf" | "woff" | "woff2" => "font",
        _ => return None,
    })
}

/// The files to list: project files first (in the order given), then library files whose path
/// the project does not already have, at most [`MAX_LISTED_ASSETS`] in all (the project wins).
pub fn combine_assets(project: &[AssetEntry], library: Vec<AssetEntry>) -> Vec<AssetEntry> {
    let mut out: Vec<AssetEntry> = project.iter().take(MAX_LISTED_ASSETS).cloned().collect();
    let have: HashSet<String> = out.iter().map(|a| a.path.clone()).collect();
    out.extend(library.into_iter().filter(|a| !have.contains(&a.path)));
    out.truncate(MAX_LISTED_ASSETS);
    out
}

/// A project folder's media (what `vimmer edit` lists when a `project.json` sits beside the
/// timeline; the desktop app has its own, cached listing with the same fields). Skips renders,
/// generation sources, the thumbnail, the project's own two files and hidden files. Probes video
/// and audio with `ffmpeg`; a file that cannot be probed is listed without those numbers.
pub fn list_project_assets(project_dir: &Path, ffmpeg: &Path) -> Vec<AssetEntry> {
    fn walk(dir: &Path, rel: &Path, out: &mut Vec<String>) {
        let Ok(entries) = fs::read_dir(dir.join(rel)) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            if rel.as_os_str().is_empty()
                && matches!(
                    name.as_str(),
                    "renders" | "source" | "thumb.jpg" | "project.json" | "timeline.json"
                )
            {
                continue;
            }
            let child = rel.join(&name);
            match entry.file_type() {
                Ok(ft) if ft.is_dir() => walk(dir, &child, out),
                Ok(ft) if ft.is_file() && asset_kind(&child).is_some() => {
                    out.push(child.to_string_lossy().replace('\\', "/"))
                }
                _ => {}
            }
        }
    }
    let mut files = Vec::new();
    walk(project_dir, Path::new(""), &mut files);
    files.sort();
    files.truncate(MAX_LISTED_ASSETS);
    // The ids of the project's media list (read, not changed: `vimmer assets scan` or the app
    // registers new files).
    let manifest = match vimmer_media::read_manifest(project_dir) {
        vimmer_media::ManifestRead::Read(m) => Some(m),
        _ => None,
    };
    let index = manifest.as_ref().map(|m| m.index(Some(project_dir)));
    files
        .into_iter()
        .filter_map(|rel| {
            let file = project_dir.join(&rel);
            let kind = asset_kind(&file)?;
            let id = index.as_ref().and_then(|i| i.id_of(&rel)).map(String::from);
            let mut e = AssetEntry::new(rel, kind, AssetOrigin::Project);
            // What the media list knows about the content (P3), for the description lines.
            e.insight = id
                .as_deref()
                .and_then(|id| manifest.as_ref()?.entry(id))
                .map(MediaInsight::of);
            e.id = id;
            e.bytes = std::fs::metadata(&file).ok().map(|m| m.len());
            match kind {
                "image" => {
                    if let Ok((w, h)) = image::image_dimensions(&file) {
                        e.width = Some(w);
                        e.height = Some(h);
                    }
                }
                "video" => {
                    if let Ok(info) = vimmer_media::probe_video(ffmpeg, &file) {
                        e.width = Some(info.width);
                        e.height = Some(info.height);
                        e.duration_ms = Some(info.duration_ms);
                    }
                }
                "audio" => {
                    let probe = vimmer_media::FfmpegProbe {
                        binary: ffmpeg.to_path_buf(),
                    };
                    e.duration_ms = probe.duration_ms(&file).ok();
                }
                _ => {}
            }
            Some(e)
        })
        .collect()
}

/// The recent part of a chat with the assistant, oldest first, as the editor built it. Not the
/// same thing as the retry `history` of one request: this is what the user and the assistant
/// said before, with whether each proposed edit was accepted. Old timelines are never sent;
/// the request always carries the current one.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Conversation {
    pub turns: Vec<ConversationTurn>,
    /// How many older exchanges were left out to keep the request small.
    #[serde(default)]
    pub dropped: u32,
}

/// One earlier exchange: what the user asked and what the assistant answered.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConversationTurn {
    pub user: String,
    pub status: EditStatus,
    /// The assistant's explanation (or its question, or why not).
    pub reply: String,
    /// The change summary lines of an `edited` proposal.
    #[serde(default)]
    pub changes: Vec<String>,
    /// For an `edited` proposal: `accepted`, `rejected` or `ignored` (the user moved on).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision: Option<Decision>,
}

/// What the user did with a proposed edit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Accepted,
    Rejected,
    /// Not accepted before the next message: never applied.
    Ignored,
}

impl Conversation {
    /// True when there is nothing to send.
    pub fn is_empty(&self) -> bool {
        self.turns.is_empty()
    }

    /// Checks the size limits; returns the problem in words.
    pub fn check(&self) -> Result<(), String> {
        if self.turns.len() > MAX_CONVERSATION_TURNS {
            return Err(format!(
                "the conversation has more than {MAX_CONVERSATION_TURNS} earlier turns"
            ));
        }
        let chars: usize = self
            .turns
            .iter()
            .map(|t| {
                t.user.chars().count()
                    + t.reply.chars().count()
                    + t.changes.iter().map(|c| c.chars().count()).sum::<usize>()
            })
            .sum();
        if chars > MAX_CONVERSATION_CHARS {
            return Err(format!(
                "the conversation is longer than {MAX_CONVERSATION_CHARS} characters"
            ));
        }
        Ok(())
    }
}

/// A proposal that passed every check. Nothing has been written.
#[derive(Debug, Clone, Serialize)]
pub struct Proposal {
    pub status: EditStatus,
    pub explanation: String,
    /// The patch in RFC 6902 form (`value`, not `value_json`). Empty unless `status` is edited.
    pub patch: Value,
    /// The patched timeline, the change summary and warnings.
    pub outcome: EditOutcome,
    /// The scenes whose picture changes, with the file each now shows and the reason given.
    pub media: Vec<MediaChoice>,
    pub attempts: Vec<Attempt>,
    pub usage: Usage,
}

impl Proposal {
    pub fn retries(&self) -> u32 {
        self.attempts.len().saturating_sub(1) as u32
    }
}

#[derive(Serialize)]
struct HelperRequest<'a> {
    timeline: &'a Value,
    instruction: &'a str,
    scene_id: Option<&'a str>,
    assets: &'a [AssetEntry],
    model: &'a str,
    effort: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_tokens: Option<u32>,
    timeout_secs: u64,
    history: &'a [Turn],
    /// The music library's tracks (`id`, `moods`, `energy`), for `music.pick`.
    #[serde(skip_serializing_if = "<[Value]>::is_empty")]
    music_tracks: &'a [Value],
    /// The library track the timeline's `music.pick` plays now.
    #[serde(skip_serializing_if = "Option::is_none")]
    music_now: Option<&'a str>,
    /// Earlier chat turns; absent (not `null`) without one, so such requests stay as before.
    #[serde(skip_serializing_if = "Option::is_none")]
    conversation: Option<&'a Conversation>,
    /// A note under the project files: descriptions shortened, files not analyzed.
    #[serde(skip_serializing_if = "Option::is_none")]
    media_note: Option<&'a str>,
}

#[derive(Serialize)]
struct Turn {
    assistant: String,
    feedback: String,
}

#[derive(Deserialize)]
struct HelperReply {
    ok: bool,
    #[serde(default)]
    reply_json: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    stop_reason: Option<String>,
    #[serde(default)]
    usage: Option<Usage>,
    #[serde(default)]
    warnings: Vec<String>,
    #[serde(default)]
    error: Option<HelperError>,
}

#[derive(Deserialize)]
struct HelperError {
    kind: String,
    message: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClaudeEdit {
    status: EditStatus,
    explanation: String,
    patch: Vec<Value>,
    /// The files chosen for scenes, with the reason (absent in replies of older helpers).
    #[serde(default)]
    media: Vec<ReplyMedia>,
}

/// One entry of the reply's `media`: which file the patch puts in a scene, and why.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReplyMedia {
    scene_id: String,
    asset: String,
    #[serde(default)]
    reason: String,
}

/// A scene whose picture the proposal changes: the file it now shows and why (for the panel).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MediaChoice {
    pub scene_id: String,
    /// The reference as the timeline writes it (`asset:m_…` or a path).
    pub asset: String,
    /// `image`, `video` (the scene's background) or `layer <id>`.
    pub field: String,
    /// The file's name, path and kind when it is a listed project file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// A clip: its trim (ms of the file).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trim_start_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trim_end_ms: Option<u64>,
    /// The assistant's reason; `None` when it gave none.
    pub reason: Option<String>,
}

/// A clip may end this much past the file's length (the list shows lengths to 0.1 s; the render
/// stops at the file's end anyway).
pub const TRIM_SLACK_MS: u64 = 100;

/// What is known about the listed project files, by how a timeline names them (`asset:<id>` and
/// the path), for checking a reply's choices.
#[derive(Debug, Clone, Default)]
pub struct MediaFacts {
    files: Vec<FileFacts>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FileFacts {
    pub id: Option<String>,
    pub path: String,
    pub name: String,
    pub kind: String,
    pub duration_ms: Option<u64>,
}

impl MediaFacts {
    /// The project files of an asset list.
    pub fn from_assets(assets: &[AssetEntry]) -> Self {
        let files = assets
            .iter()
            .filter(|a| a.origin == AssetOrigin::Project)
            .map(|a| FileFacts {
                id: a.id.clone(),
                path: a.path.clone(),
                name: a.name().to_string(),
                kind: a.kind.clone(),
                duration_ms: a.duration_ms,
            })
            .collect();
        Self { files }
    }

    /// The file a reference names (`asset:<id>` or its path).
    pub fn get(&self, reference: &str) -> Option<&FileFacts> {
        match vimmer_dsl::media_ref::asset_id(reference) {
            Some(id) => self.files.iter().find(|f| f.id.as_deref() == Some(id)),
            None => self.files.iter().find(|f| f.path == reference),
        }
    }

    /// `asset:m_a (beach.mp4), asset:m_b (pic.png), …`: the ids a reply may use.
    pub fn ids_hint(&self) -> String {
        let named: Vec<String> = self
            .files
            .iter()
            .filter_map(|f| f.id.as_ref().map(|id| format!("asset:{id} ({})", f.name)))
            .collect();
        let mut out: Vec<String> = named.iter().take(12).cloned().collect();
        if named.len() > 12 {
            out.push(format!("… {} more in the asset list", named.len() - 12));
        }
        out.join(", ")
    }
}

/// One media reference of a scene (its background image or clip, an image or video layer).
#[derive(Debug, Clone, PartialEq)]
struct SceneMedia {
    field: String,
    src: String,
    trim: Option<(u64, Option<u64>)>,
}

fn scene_media(s: &vimmer_dsl::Scene) -> Vec<SceneMedia> {
    let mut out = Vec::new();
    if let Some(src) = &s.image {
        out.push(SceneMedia { field: "image".into(), src: src.clone(), trim: None });
    }
    if let Some(v) = &s.video {
        out.push(SceneMedia { field: "video".into(), src: v.src.clone(), trim: Some((v.trim_start_ms, v.trim_end_ms)) });
    }
    for l in &s.layers {
        match &l.content {
            vimmer_dsl::LayerContent::Image(i) => {
                out.push(SceneMedia { field: format!("layer {}", l.id), src: i.src.clone(), trim: None })
            }
            vimmer_dsl::LayerContent::Video(v) => out.push(SceneMedia {
                field: format!("layer {}", l.id),
                src: v.src.clone(),
                trim: Some((v.trim_start_ms, v.trim_end_ms)),
            }),
            _ => {}
        }
    }
    out
}

/// The scene media of `after` that `before` does not have in the same scene and place.
fn media_changes(before: &vimmer_dsl::VideoTimeline, after: &vimmer_dsl::VideoTimeline) -> Vec<(String, SceneMedia)> {
    let mut out = Vec::new();
    for s in &after.scenes {
        let old = before.scenes.iter().find(|b| b.id == s.id).map(scene_media).unwrap_or_default();
        for m in scene_media(s) {
            if !old.contains(&m) {
                out.push((s.id.clone(), m));
            }
        }
    }
    out
}

/// Problems with the clips a patch sets: a trim outside the file's length (the length the asset
/// list gave). Messages say what the file's length is, so the model can fix the numbers.
fn trim_problems(changes: &[(String, SceneMedia)], facts: &MediaFacts) -> Vec<String> {
    let mut out = Vec::new();
    for (scene, m) in changes {
        let (Some((start, end)), Some(f)) = (m.trim, facts.get(&m.src)) else { continue };
        let Some(len) = f.duration_ms else { continue };
        let place = format!("scene `{scene}` {}", m.field);
        if start >= len {
            out.push(format!(
                "{place}: trim_start_ms {start} is at or past the end of `{}` ({}, {len} ms = {} s long); start the clip before {len}",
                m.src, f.name, secs(len)
            ));
        }
        if let Some(e) = end {
            if e > len + TRIM_SLACK_MS {
                out.push(format!(
                    "{place}: trim_end_ms {e} is past the end of `{}` ({}, {len} ms = {} s long); use at most {len}, or leave trim_end_ms out to play to the end",
                    m.src, f.name, secs(len)
                ));
            }
            if e <= start {
                out.push(format!("{place}: trim_end_ms {e} must be after trim_start_ms {start}"));
            }
        }
    }
    out
}

/// An accepted reply.
#[derive(Debug, Clone)]
pub struct Checked {
    pub status: EditStatus,
    pub explanation: String,
    pub patch: Value,
    pub outcome: EditOutcome,
    pub media: Vec<MediaChoice>,
}

/// Checks one reply from Claude against the timeline. The error is the feedback for a retry.
pub fn check_reply(
    raw: &str,
    timeline: &Value,
    check: &EditCheck,
) -> Result<(EditStatus, String, Value, EditOutcome), String> {
    check_reply_with(raw, timeline, check, &MediaFacts::default())
        .map(|c| (c.status, c.explanation, c.patch, c.outcome))
}

/// [`check_reply`] knowing the listed project files: clips must stay inside their file's
/// length, an unknown id is answered with the ids there are, and the reply's `media` must name
/// listed files the patch really puts in those scenes.
pub fn check_reply_with(raw: &str, timeline: &Value, check: &EditCheck, facts: &MediaFacts) -> Result<Checked, String> {
    let reply: ClaudeEdit = serde_json::from_str(raw)
        .map_err(|e| format!("the reply is not valid JSON in the required shape: {e}"))?;
    let explanation = reply.explanation.trim().to_string();
    if explanation.is_empty() {
        return Err("`explanation` is empty; say what you changed (or why not)".into());
    }
    match reply.status {
        EditStatus::Edited => {
            if reply.patch.is_empty() {
                return Err(
                    "status is `edited` but the patch is empty; give the operations, or use `clarify` / `refused`"
                        .into(),
                );
            }
        }
        EditStatus::Clarify | EditStatus::Refused => {
            if !reply.patch.is_empty() {
                return Err(format!(
                    "status is `{}`, so the patch must be empty; either make no change or use `edited`",
                    if reply.status == EditStatus::Clarify { "clarify" } else { "refused" }
                ));
            }
        }
    }
    let unknown_id = |text: String| {
        if text.contains("is not a file of this project") && !facts.files.is_empty() {
            format!("{text}\nNever invent an id. The project's files are: {}", facts.ids_hint())
        } else {
            text
        }
    };
    let ops = parse_patch(&Value::Array(reply.patch)).map_err(|e| unknown_id(e.to_string()))?;
    let outcome = apply_edit(timeline, &patch_to_json(&ops), check).map_err(|e| unknown_id(e.to_string()))?;
    if reply.status == EditStatus::Edited && !outcome.changed {
        return Err(
            "the patch changes nothing (the values are already like that); if nothing needs to change, use `clarify` and say so"
                .into(),
        );
    }
    let before: Option<vimmer_dsl::VideoTimeline> = serde_json::from_value(timeline.clone()).ok();
    let after: Option<vimmer_dsl::VideoTimeline> = serde_json::from_value(outcome.timeline.clone()).ok();
    let changes = match (&before, &after) {
        (Some(b), Some(a)) => media_changes(b, a),
        _ => Vec::new(),
    };
    let mut problems = trim_problems(&changes, facts);
    for (i, m) in reply.media.iter().enumerate() {
        if reply.status != EditStatus::Edited {
            problems.push(format!("`media` must be empty unless status is `edited` (entry {i})"));
            break;
        }
        if facts.get(&m.asset).is_none() && !changes.iter().any(|(_, c)| c.src == m.asset) {
            problems.push(format!(
                "`media[{i}].asset` `{}` is not a file in the asset list; write it exactly as listed{}",
                m.asset,
                if facts.files.is_empty() { String::new() } else { format!(" ({})", facts.ids_hint()) }
            ));
        } else if !changes.iter().any(|(s, c)| *s == m.scene_id && c.src == m.asset) {
            problems.push(format!(
                "`media[{i}]` says scene `{}` gets `{}`, but the patch does not put that file in that scene; list only the scenes whose picture you change, with the file you put there",
                m.scene_id, m.asset
            ));
        }
    }
    if !problems.is_empty() {
        return Err(problems.join("\n"));
    }
    let media = changes
        .iter()
        .map(|(scene, c)| {
            let f = facts.get(&c.src);
            let reason = reply
                .media
                .iter()
                .find(|m| m.scene_id == *scene && m.asset == c.src)
                .map(|m| m.reason.trim().to_string())
                .filter(|r| !r.is_empty());
            MediaChoice {
                scene_id: scene.clone(),
                asset: c.src.clone(),
                field: c.field.clone(),
                name: f.map(|f| f.name.clone()),
                path: f.map(|f| f.path.clone()),
                kind: f.map(|f| f.kind.clone()),
                trim_start_ms: c.trim.map(|t| t.0),
                trim_end_ms: c.trim.and_then(|t| t.1),
                reason,
            }
        })
        .collect();
    let patch = outcome.patch.clone();
    Ok(Checked { status: reply.status, explanation, patch, outcome, media })
}

/// Media files under the public dir, relative and sorted, for Claude to choose from.
pub fn list_assets(public_dir: &Path) -> Vec<String> {
    list_library_assets(public_dir, MAX_LISTED_ASSETS)
        .into_iter()
        .map(|a| a.path)
        .collect()
}

/// The library's files as entries (kind only: nothing is probed), at most `limit`.
pub fn list_library_assets(public_dir: &Path, limit: usize) -> Vec<AssetEntry> {
    // Normalized clips and their sound, written by the renderer: not assets to choose.
    let skip = public_dir.join("generated").join("videos");
    let mut out: Vec<String> = Vec::new();
    let mut stack = vec![(public_dir.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let path = entry.path();
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_dir() && depth < 4 && path != skip {
                stack.push((path, depth + 1));
            } else if ft.is_file() && asset_kind(&path).is_some() {
                if let Ok(rel) = path.strip_prefix(public_dir) {
                    out.push(rel.to_string_lossy().replace('\\', "/"));
                }
            }
        }
    }
    out.sort();
    out.truncate(limit);
    out.into_iter()
        .filter_map(|p| {
            let kind = asset_kind(Path::new(&p))?;
            Some(AssetEntry::new(p, kind, AssetOrigin::Library))
        })
        .collect()
}

/// Asks Claude for an edit, checking `ANTHROPIC_API_KEY` first.
pub fn propose_edit(
    helper: &LlmHelper,
    timeline: &Value,
    opts: &EditOptions,
    work_dir: &Path,
    limits: &Limits,
) -> Result<Proposal, GenerateFailure> {
    propose_edit_with_key_check(helper, timeline, opts, work_dir, limits, api_key_present())
}

/// [`propose_edit`] with the key check's outcome passed in (for tests).
pub fn propose_edit_with_key_check(
    helper: &LlmHelper,
    timeline: &Value,
    opts: &EditOptions,
    work_dir: &Path,
    limits: &Limits,
    key_present: bool,
) -> Result<Proposal, GenerateFailure> {
    let mut attempts: Vec<Attempt> = Vec::new();
    let mut usage = Usage::default();
    let fail =
        |kind: FailureKind, message: String, attempts: &[Attempt], usage: Usage| GenerateFailure {
            kind,
            message,
            attempts: attempts.to_vec(),
            usage,
        };
    let check = EditCheck {
        public_dir: opts.public_dir.clone(),
        project_dir: opts.project_dir.clone(),
    };
    // Problems with the input are reported before any call is made.
    let input_problem = if opts.instruction.trim().is_empty() {
        Some("the instruction is empty".to_string())
    } else if opts.instruction.chars().count() > MAX_INSTRUCTION_CHARS {
        Some(format!(
            "the instruction is longer than {MAX_INSTRUCTION_CHARS} characters"
        ))
    } else if let Some(Err(e)) = opts.conversation.as_ref().map(Conversation::check) {
        Some(e)
    } else if let Err(e) = apply_edit(timeline, &Value::Array(vec![]), &EditCheck::default()) {
        e.problems
            .iter()
            .find(|p| p.message.contains("not a valid timeline"))
            .map(|p| p.message.clone())
    } else {
        None
    };
    if let Some(message) = input_problem {
        return Err(fail(FailureKind::Helper, message, &attempts, usage));
    }
    if let Some(id) = &opts.scene {
        let known = timeline["scenes"]
            .as_array()
            .is_some_and(|s| s.iter().any(|s| s["id"].as_str() == Some(id.as_str())));
        if !known {
            return Err(fail(
                FailureKind::Helper,
                format!("scene `{id}` is not in the timeline"),
                &attempts,
                usage,
            ));
        }
    }
    if !key_present {
        return Err(fail(
            FailureKind::NoApiKey,
            format!(
                "{ENV_API_KEY} is not set; export it in ~/.zshrc and open a new shell (see README)"
            ),
            &attempts,
            usage,
        ));
    }
    let setup = |e: std::io::Error| {
        fail(
            FailureKind::Helper,
            format!("cannot prepare the Claude helper: {e}"),
            &[],
            Usage::default(),
        )
    };
    helper.install_files().map_err(setup)?;
    fs::create_dir_all(work_dir).map_err(setup)?;
    if let Some(dir) = &opts.record_dir {
        fs::create_dir_all(dir).map_err(setup)?;
    }
    let mut assets = combine_assets(
        &opts.project_assets,
        opts.public_dir
            .as_deref()
            .map(|d| list_library_assets(d, MAX_LISTED_ASSETS))
            .unwrap_or_default(),
    );
    // What is known about each project file's content, under the request's budget (P3-2).
    let fitted = describe_assets(&mut assets, Caps::EDIT);
    let media_note = fitted.note();
    let facts = MediaFacts::from_assets(&assets);
    let library = opts
        .public_dir
        .as_deref()
        .and_then(|dir| vimmer_dsl::MusicLibrary::load(dir).ok())
        .map(|(lib, _)| lib);
    let music_now: Option<String> = library.as_ref().and_then(|lib| {
        let mut t: vimmer_dsl::VideoTimeline = serde_json::from_value(timeline.clone()).ok()?;
        vimmer_dsl::resolve_music_pick(&mut t, lib)
            .ok()
            .flatten()
            .map(|c| c.track.id)
    });
    let music_tracks: Vec<Value> = library
        .as_ref()
        .map(|lib| {
            lib.tracks
                .iter()
                .map(|t| {
                    let mut v = serde_json::json!({
                        "id": t.id,
                        "title": t.title,
                        "moods": t.moods,
                        "energy": (f64::from(t.energy) * 100.0).round() / 100.0,
                    });
                    if t.placeholder {
                        v["placeholder"] = true.into();
                    }
                    v
                })
                .collect()
        })
        .unwrap_or_default();

    let mut history: Vec<Turn> = Vec::new();
    let call_limits = limits.with_timeout(opts.timeout);
    for number in 1..=opts.max_retries + 1 {
        let request = HelperRequest {
            timeline,
            instruction: opts.instruction.trim(),
            scene_id: opts.scene.as_deref(),
            assets: &assets,
            model: &opts.model,
            effort: &opts.effort,
            max_tokens: opts.max_tokens,
            timeout_secs: opts.timeout.as_secs().max(1),
            history: &history,
            music_tracks: &music_tracks,
            music_now: music_now.as_deref(),
            conversation: opts.conversation.as_ref().filter(|c| !c.is_empty()),
            media_note: media_note.as_deref(),
        };
        let request_file =
            work_dir.join(format!("edit-request-{}-{number}.json", std::process::id()));
        let body = serde_json::to_string(&request).expect("request serializes");
        fs::write(&request_file, body).map_err(|e| {
            fail(
                FailureKind::Helper,
                format!("cannot write {}: {e}", request_file.display()),
                &attempts,
                usage,
            )
        })?;
        let record = opts
            .record_dir
            .as_ref()
            .map(|d| d.join(format!("reply-{number}.json")));
        let output = run_limited(
            helper.edit_command(&request_file, record.as_deref()),
            &call_limits,
        );
        let _ = fs::remove_file(&request_file);
        let output = match output {
            Ok(o) => o,
            Err(MediaError::Cancelled) => {
                return Err(fail(
                    FailureKind::Cancelled,
                    format!(
                        "cancelled during attempt {number}; tokens of that call are not counted"
                    ),
                    &attempts,
                    usage,
                ))
            }
            Err(MediaError::TimedOut { secs }) => {
                return Err(fail(
                    FailureKind::TimedOut,
                    format!("Claude did not answer within {secs} s (attempt {number})"),
                    &attempts,
                    usage,
                ))
            }
            Err(e) => {
                return Err(fail(
                    FailureKind::Helper,
                    format!("cannot run {}: {e}", helper.python.display()),
                    &attempts,
                    usage,
                ))
            }
        };
        let stdout = String::from_utf8_lossy(&output.stdout);
        let reply: Option<HelperReply> = stdout
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .and_then(|l| serde_json::from_str(l).ok());
        let Some(reply) = reply else {
            return Err(fail(
                FailureKind::Helper,
                format!(
                    "the Claude helper exited with {} and printed no result: {}",
                    output.status,
                    tail(&String::from_utf8_lossy(&output.stderr), 3)
                ),
                &attempts,
                usage,
            ));
        };
        let call_usage = reply.usage.unwrap_or_default();
        usage.add(&call_usage);
        let mut attempt = Attempt {
            attempt: number,
            model: reply.model,
            stop_reason: reply.stop_reason,
            usage: call_usage,
            error: None,
            warnings: reply.warnings,
        };
        if !reply.ok {
            let (kind, message) = reply.error.map_or_else(
                || {
                    (
                        "unknown".to_string(),
                        "the Claude helper reported a failure".to_string(),
                    )
                },
                |e| (e.kind, e.message),
            );
            attempt.error = Some(message.clone());
            attempts.push(attempt);
            let kind = match kind.as_str() {
                "no_api_key" => FailureKind::NoApiKey,
                "sdk_missing" | "usage" | "input" => FailureKind::Helper,
                _ => FailureKind::Api(kind),
            };
            return Err(fail(kind, message, &attempts, usage));
        }
        let raw = reply.reply_json.unwrap_or_default();
        match check_reply_with(&raw, timeline, &check, &facts) {
            Ok(c) => {
                attempts.push(attempt);
                return Ok(Proposal {
                    status: c.status,
                    explanation: c.explanation,
                    patch: c.patch,
                    outcome: c.outcome,
                    media: c.media,
                    attempts,
                    usage,
                });
            }
            Err(problem) => {
                attempt.error = Some(problem.clone());
                attempts.push(attempt);
                history.push(Turn {
                    assistant: raw,
                    feedback: problem,
                });
            }
        }
    }
    let last = attempts
        .last()
        .and_then(|a| a.error.clone())
        .unwrap_or_default();
    Err(fail(
        FailureKind::Invalid,
        format!(
            "Claude's edit still failed the checks after {} attempt(s): {last}",
            attempts.len()
        ),
        &attempts,
        usage,
    ))
}

/// The failure kind as `vimmer edit --json` names it: `no_api_key`, `helper`, `invalid`,
/// `timed_out`, `cancelled`, or the helper's API error kind (`auth`, `rate_limit`, ...).
pub fn failure_kind_name(kind: &FailureKind) -> String {
    match kind {
        FailureKind::NoApiKey => "no_api_key".into(),
        FailureKind::Helper => "helper".into(),
        FailureKind::Api(k) => k.clone(),
        FailureKind::Invalid => "invalid".into(),
        FailureKind::TimedOut => "timed_out".into(),
        FailureKind::Cancelled => "cancelled".into(),
    }
}

/// A proposal as `vimmer edit --json` prints it: the [`Proposal`] fields plus `ok: true`,
/// `retries` and `written` (where the edited timeline was saved; `None` for a dry run). The
/// desktop app's assistant returns the same object.
pub fn proposal_json(p: &Proposal, written: Option<&Path>) -> Value {
    let mut v = serde_json::to_value(p).expect("a proposal serializes");
    v["ok"] = Value::Bool(true);
    v["retries"] = p.retries().into();
    v["written"] = written.map(|p| p.display().to_string()).into();
    v
}

/// A failure as `vimmer edit --json` prints it: `ok: false`, `error` (`kind`, `message`),
/// `attempts` and `usage` (what the calls made so far cost).
pub fn failure_json(f: &GenerateFailure) -> Value {
    serde_json::json!({
        "ok": false,
        "error": {"kind": failure_kind_name(&f.kind), "message": f.message},
        "attempts": f.attempts,
        "usage": f.usage,
    })
}

/// The `--json` answer when the helper's Python cannot be found (no call was made).
pub fn helper_missing_json(message: &str) -> Value {
    serde_json::json!({"ok": false, "error": {"kind": "helper", "message": message}})
}
