//! Rendered chunks, kept so an unchanged part of a timeline is never rendered twice (P4).
//!
//! A chunk's MP4 depends only on what Remotion is given and what it reads, so its cache key is
//! made of exactly that ([`Manifest`]):
//!
//! * the chunk's props (the JSON Remotion reads: scenes, subtitles, brand, look,
//!   `chunk.start_frame`, ...) without the fields only the sound reads ([`pixel_view`]: sound
//!   effects, scene audio, clip volumes; chunks render muted). The scheduler already makes chunk
//!   props self-contained (`plan::chunk_props`): only the chunk's own scenes and the cues that
//!   overlap it, plus what is the same for every chunk (brand, look, subtitle box, avatar
//!   settings);
//! * the frame range, fps and resolution (also in the props; kept explicit) and the Remotion
//!   command line without its paths ([`REMOTION_ARGS`], [`REMOTION_FLAGS`]: composition, `--muted`,
//!   the default codec of the installed Remotion);
//! * the content of every file the chunk can read: every string in the props that names a file
//!   under the public dir ([`referenced_files`]), fingerprinted by its whole content
//!   (`vimmer_media::fingerprint`, 128-bit FNV-1a of every byte, never the path or mtime); a
//!   chunk whose props name a URL is never cached (its content is not ours to fingerprint);
//! * the Remotion project ([`project_digest`]: every file under `src/`, the package and lock
//!   files, the installed `remotion`, `@remotion/*`, `react` and `react-dom` versions);
//! * the browser ([`browser_identity`]: `quick_fingerprint` of the Chrome executable Remotion is
//!   told to use; without a known browser nothing is cached);
//! * the system ([`system_identity`]: the OS build and the list of installed font files, since
//!   text falls back to system fonts);
//! * [`CACHE_SCHEMA`].
//!
//! The key is the fingerprint of the manifest text; the manifest itself is stored next to the MP4
//! and compared in full on every lookup, so even a fingerprint collision cannot give a wrong hit.
//! A hit is copied into the render's work dir and the copy is checked with ffprobe (frame count,
//! size, rate) before it is used; a file that fails is discarded and the chunk rendered again.
//!
//! Layout of the cache dir (default `<public>/generated/render-cache/`, [`CACHE_DIR`]):
//! `<key>.mp4`, `<key>.json` (the manifest), `index.json` (sizes and last-use times, in the file's
//! contents, never mtime) and `index.lock` while the index is being changed. Files are written
//! under `.part-<ms>-<pid>-<n>-...` names and renamed into place. The index is bounded by
//! [`ChunkCacheConfig::max_bytes`] with least-recently-used eviction; `0` turns the cache off.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The cache folder, relative to the renderer's public folder.
pub const CACHE_DIR: &str = "generated/render-cache";
/// Bumped when anything about how a cached chunk is made or keyed changes: older entries miss.
pub const CACHE_SCHEMA: u32 = 1;
/// The default size bound (4 GiB).
pub const DEFAULT_MAX_BYTES: u64 = 4 << 30;
/// The Remotion command before the output path (also part of every key).
pub const REMOTION_ARGS: &[&str] = &["remotion", "render", "src/index.ts", "Timeline"];
/// The Remotion flags after the props path (also part of every key).
pub const REMOTION_FLAGS: &[&str] = &["--muted", "--log=error"];
/// Mixed into the project digest when set: a way to make every key new without touching the
/// Remotion project (used by the real verification; harmless otherwise).
pub const ENV_SALT: &str = "VIMMER_RENDER_CACHE_SALT";

const INDEX_FILE: &str = "index.json";
const LOCK_FILE: &str = "index.lock";
const PART_PREFIX: &str = ".part-";
/// A part file older than this (by the time in its name) is a leftover of a killed run.
const STALE_PART_MS: u64 = 3_600_000;
/// A lock older than this (by the time in its contents) is a leftover of a killed run.
const STALE_LOCK_MS: u64 = 30_000;

/// Where chunks are cached and how much they may take.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChunkCacheConfig {
    /// Most bytes the cache keeps (MP4s and manifests); `0`: no cache, every chunk is rendered
    /// and nothing is stored.
    pub max_bytes: u64,
    /// The cache folder; `None`: `<public_dir>/generated/render-cache`.
    pub dir: Option<PathBuf>,
}

impl Default for ChunkCacheConfig {
    fn default() -> Self {
        Self {
            max_bytes: DEFAULT_MAX_BYTES,
            dir: None,
        }
    }
}

impl ChunkCacheConfig {
    pub fn disabled() -> Self {
        Self {
            max_bytes: 0,
            dir: None,
        }
    }

    pub fn enabled(&self) -> bool {
        self.max_bytes > 0
    }

    pub fn dir_for(&self, public_dir: &Path) -> PathBuf {
        self.dir.clone().unwrap_or_else(|| public_dir.join(CACHE_DIR))
    }
}

/// A size such as `4G`, `500M`, `1.5GB`, `800MiB`, `1048576` or `0` (binary units).
pub fn parse_size(text: &str) -> Result<u64, String> {
    let t = text.trim();
    let split = t
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(t.len());
    let (num, unit) = t.split_at(split);
    let n: f64 = num
        .parse()
        .map_err(|_| format!("`{text}` is not a size (like 4G, 500M or 0)"))?;
    let mult: u64 = match unit.trim().to_ascii_lowercase().as_str() {
        "" | "b" => 1,
        "k" | "kb" | "kib" => 1 << 10,
        "m" | "mb" | "mib" => 1 << 20,
        "g" | "gb" | "gib" => 1 << 30,
        "t" | "tb" | "tib" => 1 << 40,
        other => return Err(format!("unknown size unit `{other}` in `{text}` (K, M, G or T)")),
    };
    if !n.is_finite() || n < 0.0 {
        return Err(format!("`{text}` is not a size"));
    }
    Ok((n * mult as f64).round() as u64)
}

/// Shown size, e.g. `1.2 GB`, `350 MB`.
pub fn format_size(bytes: u64) -> String {
    const MB: f64 = (1u64 << 20) as f64;
    let mb = bytes as f64 / MB;
    if mb >= 1024.0 {
        format!("{:.1} GB", mb / 1024.0)
    } else if mb >= 10.0 {
        format!("{mb:.0} MB")
    } else {
        format!("{mb:.1} MB")
    }
}

// ---------------------------------------------------------------------------------------------
// The key

/// Everything that is the same for every chunk of one render.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RenderEnv {
    /// [`project_digest`].
    pub project: String,
    /// [`browser_identity`], or the id of a [`crate::run::ChunkRenderer`].
    pub renderer: String,
    /// [`system_identity`].
    pub system: String,
}

/// Where a chunk sits and how big its frames are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Frames {
    pub start: u32,
    pub count: u32,
    pub fps: u32,
    pub width: u32,
    pub height: u32,
}

/// The full key of a chunk: what decides its pixels. Stored next to the MP4 and compared in full.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Manifest<'a> {
    pub schema: u32,
    pub args: &'a [&'a str],
    pub flags: &'a [&'a str],
    pub env: &'a RenderEnv,
    pub frames: Frames,
    /// Public-relative path (as the props write it) and content fingerprint, sorted by path.
    pub files: &'a [(String, String)],
    /// The props file as the pictures see it ([`pixel_view`] of what Remotion reads).
    pub props: &'a str,
}

impl Manifest<'_> {
    pub fn text(&self) -> String {
        serde_json::to_string(self).expect("serializable")
    }
}

/// The props as the pictures see them: the props file without what only the sound uses. Chunks
/// render `--muted` and the soundtrack is mixed after joining (audio.rs), and the composition
/// reads these fields only for `<Audio>` elements (remotion-renderer/src/compositions/Timeline.tsx;
/// `ClipVideo`, video layers and the avatar are always muted):
///
/// * `scenes[].sfx`, `scenes[].audio` (narration or a recording), `scenes[].narration`;
/// * `scenes[].video.volume` and `volume` of a `video` layer;
/// * `music` and `voiceover` (never in chunk props; dropped in case).
///
/// So a sound-only edit (a sound effect, a clip's volume, another voice of the same length) keeps
/// every chunk. Anything else stays, unknown keys included; `tests/chunk_cache.rs`
/// (`stills_show_the_sound_fields_draw_nothing`) renders stills to show these fields draw nothing.
pub fn pixel_view(props: &Value) -> Value {
    let mut v = props.clone();
    if let Some(root) = v.as_object_mut() {
        root.remove("music");
        root.remove("voiceover");
        for scene in root
            .get_mut("scenes")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            let Some(scene) = scene.as_object_mut() else { continue };
            for key in ["sfx", "audio", "narration"] {
                scene.remove(key);
            }
            if let Some(video) = scene.get_mut("video").and_then(Value::as_object_mut) {
                video.remove("volume");
            }
            for layer in scene
                .get_mut("layers")
                .and_then(Value::as_array_mut)
                .into_iter()
                .flatten()
            {
                if let Some(layer) = layer.as_object_mut() {
                    if layer.get("kind").and_then(Value::as_str) == Some("video") {
                        layer.remove("volume");
                    }
                }
            }
        }
    }
    v
}

/// A chunk's key: the fingerprint of its manifest text (32 hex digits).
pub fn key_of(manifest_text: &str) -> String {
    vimmer_media::fingerprint_str(manifest_text)
}

/// Every string in `props` that names a file under `public_dir`, sorted and unique: the files the
/// renderer can read (every asset it loads is a props string passed to `resolveAsset`, see
/// remotion-renderer/src/assets.ts). `None` when a string is a URL: its content is not ours to
/// fingerprint, so the chunk is not cached.
pub fn referenced_files(props: &Value, public_dir: &Path) -> Option<Vec<String>> {
    fn walk(v: &Value, out: &mut BTreeSet<String>) -> bool {
        match v {
            Value::String(s) => {
                let lower = s.trim_start().to_ascii_lowercase();
                if lower.starts_with("http://") || lower.starts_with("https://") {
                    return false;
                }
                if !s.is_empty() {
                    out.insert(s.clone());
                }
                true
            }
            Value::Array(items) => items.iter().all(|i| walk(i, out)),
            Value::Object(map) => map.iter().all(|(k, i)| {
                // Keys are names, never files; values are walked.
                let _ = k;
                walk(i, out)
            }),
            _ => true,
        }
    }
    let mut strings = BTreeSet::new();
    if !walk(props, &mut strings) {
        return None;
    }
    Some(
        strings
            .into_iter()
            .filter(|s| s.len() < 4096 && !s.contains('\n'))
            .filter(|s| public_dir.join(s).is_file())
            .collect(),
    )
}

/// Content fingerprints of files, each read once per render.
#[derive(Default)]
pub struct FingerprintMemo {
    seen: Mutex<HashMap<PathBuf, String>>,
}

impl FingerprintMemo {
    pub fn get(&self, path: &Path) -> io::Result<String> {
        if let Some(fp) = self.lock().get(path) {
            return Ok(fp.clone());
        }
        let fp = vimmer_media::fingerprint(path)?;
        self.lock().insert(path.to_path_buf(), fp.clone());
        Ok(fp)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<PathBuf, String>> {
        self.seen.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// `(path, fingerprint)` of every referenced file; `None` when the chunk cannot be cached.
pub fn file_fingerprints(
    props: &Value,
    public_dir: &Path,
    memo: &FingerprintMemo,
) -> io::Result<Option<Vec<(String, String)>>> {
    let Some(files) = referenced_files(props, public_dir) else {
        return Ok(None);
    };
    let mut out = Vec::with_capacity(files.len());
    for rel in files {
        let fp = memo.get(&public_dir.join(&rel))?;
        out.push((rel, fp));
    }
    Ok(Some(out))
}

/// A digest of the Remotion project: every file under `src/` (path and content), the package
/// files, and the installed versions of Remotion, its packages and React. Editing a component or
/// upgrading Remotion changes every key. A few hundred small files: read once per render.
pub fn project_digest(remotion_dir: &Path) -> io::Result<String> {
    let mut parts: Vec<(String, String)> = Vec::new();
    let src = remotion_dir.join("src");
    if !src.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("no Remotion sources at {}", src.display()),
        ));
    }
    let mut files = Vec::new();
    walk_files(&src, &mut files)?;
    for file in files {
        let rel = file.strip_prefix(remotion_dir).unwrap_or(&file);
        parts.push((
            rel.to_string_lossy().replace('\\', "/"),
            vimmer_media::fingerprint(&file)?,
        ));
    }
    for name in [
        "package.json",
        "package-lock.json",
        "tsconfig.json",
        "remotion.config.ts",
        "remotion.config.js",
    ] {
        let path = remotion_dir.join(name);
        if !path.is_file() {
            continue;
        }
        let fp = if name == "package.json" {
            package_fingerprint(&fs::read(&path)?)
        } else {
            vimmer_media::fingerprint(&path)?
        };
        parts.push((name.into(), fp));
    }
    let modules = remotion_dir.join("node_modules");
    let mut packages: Vec<PathBuf> = ["remotion", "react", "react-dom"]
        .iter()
        .map(|p| modules.join(p))
        .collect();
    if let Ok(entries) = fs::read_dir(modules.join("@remotion")) {
        let mut scoped: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        scoped.sort();
        packages.extend(scoped);
    }
    for dir in packages {
        let manifest = dir.join("package.json");
        if let Ok(bytes) = fs::read(&manifest) {
            let rel = manifest.strip_prefix(remotion_dir).unwrap_or(&manifest);
            if is_junk(rel) {
                continue;
            }
            parts.push((
                rel.to_string_lossy().into_owned(),
                vimmer_media::fingerprint_bytes(&bytes),
            ));
        }
    }
    if let Some(salt) = std::env::var_os(ENV_SALT).filter(|s| !s.is_empty()) {
        parts.push((ENV_SALT.into(), salt.to_string_lossy().into_owned()));
    }
    let text: String = parts.iter().map(|(p, f)| format!("{p}\0{f}\n")).collect();
    Ok(vimmer_media::fingerprint_str(&text))
}

/// `package.json` without its `scripts` (the editor's test and build commands, which `remotion
/// render` never runs): adding a test to `test:motion` must not re-render every chunk. Anything
/// else (dependencies, `type`, ...) counts; a file that is not JSON counts byte for byte.
fn package_fingerprint(bytes: &[u8]) -> String {
    match serde_json::from_slice::<Value>(bytes) {
        Ok(Value::Object(mut map)) => {
            map.remove("scripts");
            vimmer_media::fingerprint_str(&Value::Object(map).to_string())
        }
        _ => vimmer_media::fingerprint_bytes(bytes),
    }
}

/// The browser Remotion renders with: the length and ends of its executable (a new Chrome build is
/// a new binary). `None` without one: Remotion would pick a browser itself, which is not known
/// here, so nothing is cached.
pub fn browser_identity(chrome: Option<&Path>) -> Option<String> {
    let chrome = chrome?;
    let fp = vimmer_media::quick_fingerprint(chrome).ok()?;
    let name = chrome.file_name()?.to_string_lossy().into_owned();
    Some(format!("{name}:{fp}"))
}

/// The system the browser draws with: OS, architecture, the Mac model and CPU, the OS build, and
/// every installed font file (path and length). An OS update, a new font or another Mac misses.
pub fn system_identity() -> String {
    let mut text = format!("{}|{}|", std::env::consts::OS, std::env::consts::ARCH);
    // The machine (the same disk on another Mac model draws with another GPU).
    if let Ok(out) = std::process::Command::new("sysctl")
        .args(["-n", "hw.model", "machdep.cpu.brand_string"])
        .output()
    {
        text.push_str(&String::from_utf8_lossy(&out.stdout));
    }
    let version = Path::new("/System/Library/CoreServices/SystemVersion.plist");
    if let Ok(fp) = vimmer_media::fingerprint(version) {
        text.push_str(&fp);
    }
    let mut dirs = vec![
        PathBuf::from("/System/Library/Fonts"),
        PathBuf::from("/Library/Fonts"),
    ];
    if let Some(home) = vimmer_media::platform::home_dir() {
        dirs.push(home.join("Library/Fonts"));
    }
    // Windows: the system's fonts and those installed for this user only.
    if let Some(windir) = std::env::var_os("WINDIR") {
        dirs.push(PathBuf::from(windir).join("Fonts"));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        dirs.push(PathBuf::from(local).join("Microsoft/Windows/Fonts"));
    }
    for dir in dirs {
        let mut files = Vec::new();
        let _ = walk_files(&dir, &mut files);
        for f in files {
            let len = fs::metadata(&f).map_or(0, |m| m.len());
            text.push_str(&format!("\n{}\0{len}", f.display()));
        }
    }
    vimmer_media::fingerprint_str(&text)
}

/// Files under `dir`, recursively, sorted; macOS `._*` and `.DS_Store` files are left out.
fn walk_files(dir: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    let mut entries: Vec<_> = fs::read_dir(dir)?.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let path = e.path();
        if is_junk(&path) {
            continue;
        }
        let ty = e.file_type()?;
        if ty.is_dir() {
            walk_files(&path, out)?;
        } else if ty.is_file() {
            out.push(path);
        }
    }
    Ok(())
}

fn is_junk(path: &Path) -> bool {
    path.file_name()
        .map(|n| n.to_string_lossy())
        .is_some_and(|n| n.starts_with("._") || n == ".DS_Store")
}

// ---------------------------------------------------------------------------------------------
// The store

/// One cached chunk in the index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// MP4 plus manifest.
    pub bytes: u64,
    pub frames: u32,
    /// Wall clock (ms) of the last store or reuse, as written into the index.
    pub last_used_ms: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Index {
    pub schema: u32,
    pub entries: BTreeMap<String, Entry>,
}

impl Index {
    pub fn total_bytes(&self) -> u64 {
        self.entries.values().map(|e| e.bytes).sum()
    }
}

/// Which keys to drop so that the cache fits `max_bytes`: least recently used first (ties by
/// key), never one of `protect` (the chunks of the render in progress).
pub fn plan_eviction(index: &Index, max_bytes: u64, protect: &BTreeSet<String>) -> Vec<String> {
    let mut total = index.total_bytes();
    let mut order: Vec<(&String, &Entry)> = index
        .entries
        .iter()
        .filter(|(k, _)| !protect.contains(*k))
        .collect();
    order.sort_by(|a, b| a.1.last_used_ms.cmp(&b.1.last_used_ms).then(a.0.cmp(b.0)));
    let mut out = Vec::new();
    for (key, entry) in order {
        if total <= max_bytes {
            break;
        }
        total -= entry.bytes;
        out.push(key.clone());
    }
    out
}

/// What [`ChunkStore::stats`] reports.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheStats {
    pub entries: usize,
    pub bytes: u64,
}

/// The cache folder. Safe to share between processes: files are renamed into place, the index is
/// changed only under `index.lock`, and a reader works on its own copy of a cached file.
#[derive(Debug, Clone)]
pub struct ChunkStore {
    pub dir: PathBuf,
    pub max_bytes: u64,
}

static PART_SEQ: AtomicU64 = AtomicU64::new(0);

impl ChunkStore {
    pub fn new(dir: PathBuf, max_bytes: u64) -> Self {
        Self { dir, max_bytes }
    }

    pub fn mp4(&self, key: &str) -> PathBuf {
        self.dir.join(format!("{key}.mp4"))
    }

    pub fn manifest_path(&self, key: &str) -> PathBuf {
        self.dir.join(format!("{key}.json"))
    }

    /// The cached MP4 of `key` when its stored manifest is exactly `manifest`.
    pub fn lookup(&self, key: &str, manifest: &str) -> Option<PathBuf> {
        let stored = fs::read(self.manifest_path(key)).ok()?;
        let mp4 = self.mp4(key);
        (stored == manifest.as_bytes() && mp4.is_file()).then_some(mp4)
    }

    /// Copies `rendered` into the cache as `key` (part file, then rename; manifest last), and
    /// records it in the index, evicting least-recently-used entries outside `protect` down to
    /// the size bound. Returns the keys evicted.
    pub fn insert(
        &self,
        key: &str,
        manifest: &str,
        rendered: &Path,
        frames: u32,
        protect: &BTreeSet<String>,
    ) -> io::Result<Vec<String>> {
        fs::create_dir_all(&self.dir)?;
        // The slow part (the copy) under part names, outside the lock ...
        let part_mp4 = self.part_path(key, "mp4");
        let part_manifest = self.part_path(key, "json");
        let copied = fs::copy(rendered, &part_mp4)
            .and_then(|n| {
                let want = fs::metadata(rendered)?.len();
                if n == want {
                    Ok(n)
                } else {
                    Err(io::Error::other(format!("copied {n} of {want} bytes")))
                }
            })
            .and_then(|n| fs::write(&part_manifest, manifest.as_bytes()).map(|()| n));
        let mp4_bytes = match copied {
            Ok(n) => n,
            Err(e) => {
                let _ = fs::remove_file(&part_mp4);
                let _ = fs::remove_file(&part_manifest);
                return Err(e);
            }
        };
        // ... then both renames and the index change under it, so no other render ever sees one
        // half of the pair without the other.
        let (mp4, manifest_path) = (self.mp4(key), self.manifest_path(key));
        let entry = Entry {
            bytes: mp4_bytes + manifest.len() as u64,
            frames,
            last_used_ms: now_ms(),
        };
        let mut evicted = Vec::new();
        let mut renamed = Ok(());
        let changed = self.with_index(|index| {
            renamed = fs::rename(&part_mp4, &mp4).and_then(|()| fs::rename(&part_manifest, &manifest_path));
            if renamed.is_ok() {
                index.entries.insert(key.to_string(), entry);
            } else {
                let _ = fs::remove_file(&mp4);
            }
            evicted = self.evict(index, protect);
        });
        let _ = fs::remove_file(&part_mp4);
        let _ = fs::remove_file(&part_manifest);
        drop_apple_double(&mp4);
        drop_apple_double(&manifest_path);
        changed?;
        renamed?;
        Ok(evicted)
    }

    /// Marks `key` used now (it survives eviction longest).
    pub fn touch(&self, key: &str) -> io::Result<()> {
        let mp4 = self.mp4(key);
        let manifest = self.manifest_path(key);
        self.with_index(|index| {
            let now = now_ms();
            match index.entries.get_mut(key) {
                Some(e) => e.last_used_ms = now,
                None => {
                    // Stored by a run that was killed before it wrote the index.
                    let bytes = file_len(&mp4) + file_len(&manifest);
                    index.entries.insert(
                        key.to_string(),
                        Entry {
                            bytes,
                            frames: 0,
                            last_used_ms: now,
                        },
                    );
                }
            }
        })
    }

    /// Removes `key` (a cached file that failed its check).
    pub fn discard(&self, key: &str) -> io::Result<()> {
        let _ = fs::remove_file(self.manifest_path(key));
        let _ = fs::remove_file(self.mp4(key));
        self.with_index(|index| {
            index.entries.remove(key);
        })
    }

    /// Removes every cached chunk; returns the bytes freed.
    pub fn clear(&self) -> io::Result<u64> {
        if !self.dir.is_dir() {
            return Ok(0);
        }
        let mut freed = 0;
        self.with_index(|index| {
            index.entries.clear();
            for e in fs::read_dir(&self.dir).into_iter().flatten().flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if name == LOCK_FILE || name == INDEX_FILE {
                    continue;
                }
                let bytes = e.metadata().map_or(0, |m| m.len());
                if e.file_type().is_ok_and(|t| t.is_file()) && fs::remove_file(e.path()).is_ok() {
                    freed += bytes;
                }
            }
        })?;
        Ok(freed)
    }

    /// Entries and bytes, from the index (brought in line with the folder first).
    pub fn stats(&self) -> io::Result<CacheStats> {
        if !self.dir.is_dir() {
            return Ok(CacheStats::default());
        }
        let mut stats = CacheStats::default();
        self.with_index(|index| {
            stats = CacheStats {
                entries: index.entries.len(),
                bytes: index.total_bytes(),
            };
        })?;
        Ok(stats)
    }

    /// Evicts down to the bound (without storing anything).
    pub fn trim(&self, protect: &BTreeSet<String>) -> io::Result<Vec<String>> {
        let mut evicted = Vec::new();
        if self.dir.is_dir() {
            self.with_index(|index| evicted = self.evict(index, protect))?;
        }
        Ok(evicted)
    }

    fn evict(&self, index: &mut Index, protect: &BTreeSet<String>) -> Vec<String> {
        let victims = plan_eviction(index, self.max_bytes, protect);
        for key in &victims {
            let _ = fs::remove_file(self.manifest_path(key));
            let _ = fs::remove_file(self.mp4(key));
            index.entries.remove(key);
        }
        victims
    }

    /// Runs `change` on the index under the lock, after bringing it in line with the folder, and
    /// writes it back (part file, then rename).
    fn with_index(&self, change: impl FnOnce(&mut Index)) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let _lock = self.lock()?;
        let mut index = self.read_index();
        self.reconcile(&mut index);
        change(&mut index);
        index.schema = CACHE_SCHEMA;
        let text = serde_json::to_vec_pretty(&index).expect("serializable");
        self.write_atomic(&self.dir.join(INDEX_FILE), &text)
    }

    fn read_index(&self) -> Index {
        fs::read(self.dir.join(INDEX_FILE))
            .ok()
            .and_then(|b| serde_json::from_slice::<Index>(&b).ok())
            .filter(|i| i.schema == CACHE_SCHEMA)
            .unwrap_or_default()
    }

    /// The index and the folder agree afterwards: entries without their files are dropped, pairs
    /// stored by a killed run (no index entry) are adopted as least recently used, lone halves,
    /// stale part files and macOS `._*` files are removed. Called under the lock.
    fn reconcile(&self, index: &mut Index) {
        let mut mp4s = BTreeSet::new();
        let mut manifests = BTreeSet::new();
        let now = now_ms();
        for e in fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with("._") {
                let _ = fs::remove_file(e.path());
            } else if let Some(rest) = name.strip_prefix(PART_PREFIX) {
                let born: u64 = rest.split('-').next().and_then(|t| t.parse().ok()).unwrap_or(0);
                if now.saturating_sub(born) > STALE_PART_MS {
                    let _ = fs::remove_file(e.path());
                }
            } else if let Some(key) = name.strip_suffix(".mp4") {
                mp4s.insert(key.to_string());
            } else if let Some(key) = name.strip_suffix(".json") {
                if name != INDEX_FILE {
                    manifests.insert(key.to_string());
                }
            }
        }
        index
            .entries
            .retain(|k, _| mp4s.contains(k) && manifests.contains(k));
        for key in mp4s.intersection(&manifests) {
            index.entries.entry(key.clone()).or_insert_with(|| Entry {
                bytes: file_len(&self.mp4(key)) + file_len(&self.manifest_path(key)),
                frames: 0,
                last_used_ms: 0,
            });
        }
        // A lone half: a killed run between the two renames (or one being written right now by
        // another render, which then only misses once).
        for key in mp4s.symmetric_difference(&manifests) {
            let _ = fs::remove_file(self.mp4(key));
            let _ = fs::remove_file(self.manifest_path(key));
        }
    }

    fn part_path(&self, key: &str, ext: &str) -> PathBuf {
        let n = PART_SEQ.fetch_add(1, Ordering::Relaxed);
        self.dir.join(format!(
            "{PART_PREFIX}{}-{}-{n}-{key}.{ext}",
            now_ms(),
            std::process::id()
        ))
    }

    fn write_atomic(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let part = self.part_path("w", "tmp");
        if let Err(e) = fs::write(&part, bytes).and_then(|()| fs::rename(&part, path)) {
            let _ = fs::remove_file(&part);
            return Err(e);
        }
        drop_apple_double(path);
        Ok(())
    }

    /// Takes `index.lock` (create-new). A lock whose writer is gone (its pid no longer runs) or
    /// that is older than [`STALE_LOCK_MS`] by the time written in it is broken. Gives up after
    /// about 20 s.
    fn lock(&self) -> io::Result<LockGuard> {
        let path = self.dir.join(LOCK_FILE);
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        loop {
            match fs::OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(mut f) => {
                    use std::io::Write;
                    let _ = write!(f, "{} {}", std::process::id(), now_ms());
                    return Ok(LockGuard { path });
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    let text = fs::read_to_string(&path).unwrap_or_default();
                    let mut it = text.split_whitespace();
                    let pid: Option<u32> = it.next().and_then(|p| p.parse().ok());
                    let born: Option<u64> = it.next().and_then(|t| t.parse().ok());
                    let stale = match (pid, born) {
                        (Some(pid), Some(born)) => {
                            now_ms().saturating_sub(born) > STALE_LOCK_MS || !process_alive(pid)
                        }
                        // Being written right now, or garbage: only stale by its age.
                        _ => file_age_unknown_stale(&path),
                    };
                    if stale {
                        let _ = fs::remove_file(&path);
                        continue;
                    }
                    if std::time::Instant::now() > deadline {
                        return Err(io::Error::other(format!(
                            "the render cache at {} is locked by another render",
                            self.dir.display()
                        )));
                    }
                    std::thread::sleep(Duration::from_millis(15));
                }
                Err(e) => return Err(e),
            }
        }
    }
}

struct LockGuard {
    path: PathBuf,
}

impl Drop for LockGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// A lock file without a readable pid and time: someone is between creating and writing it, or
/// it is garbage. Treated as stale once it has stayed that way for a while (checked by reading it
/// again, not by its mtime).
fn file_age_unknown_stale(path: &Path) -> bool {
    std::thread::sleep(Duration::from_millis(200));
    let text = fs::read_to_string(path).unwrap_or_default();
    text.split_whitespace().count() < 2
}

fn process_alive(pid: u32) -> bool {
    if pid == std::process::id() {
        return true;
    }
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(true)
}

/// macOS writes `._name` next to files it writes on exFAT; they are only noise here.
fn drop_apple_double(path: &Path) {
    if let (Some(dir), Some(name)) = (path.parent(), path.file_name()) {
        let _ = fs::remove_file(dir.join(format!("._{}", name.to_string_lossy())));
    }
}

fn file_len(path: &Path) -> u64 {
    fs::metadata(path).map_or(0, |m| m.len())
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------------------------
// Checking a file

/// What ffprobe says about an MP4's video stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Probed {
    pub frames: u32,
    pub width: u32,
    pub height: u32,
    /// `r_frame_rate` as `(num, den)`.
    pub rate: (u32, u32),
}

/// The ffprobe arguments that count the video packets (no decoding) and read size and rate.
pub fn probe_args(path: &Path) -> Vec<String> {
    [
        "-v",
        "error",
        "-select_streams",
        "v:0",
        "-count_packets",
        "-show_entries",
        "stream=nb_read_packets,width,height,r_frame_rate",
        "-of",
        "json",
    ]
    .iter()
    .map(|s| s.to_string())
    .chain([path.display().to_string()])
    .collect()
}

/// Reads [`probe_args`]' output.
pub fn parse_probe(json: &str) -> Option<Probed> {
    let v: Value = serde_json::from_str(json).ok()?;
    let s = v.get("streams")?.get(0)?;
    let num = |k: &str| -> Option<u32> {
        match s.get(k)? {
            Value::String(t) => t.parse().ok(),
            Value::Number(n) => n.as_u64().map(|n| n as u32),
            _ => None,
        }
    };
    let rate = s.get("r_frame_rate")?.as_str()?;
    let (n, d) = rate.split_once('/')?;
    Some(Probed {
        frames: num("nb_read_packets")?,
        width: num("width")?,
        height: num("height")?,
        rate: (n.parse().ok()?, d.parse().ok()?),
    })
}

/// Whether a probed file is the chunk the plan wants; the reason when it is not.
pub fn check_probe(p: &Probed, want: &Frames) -> Result<(), String> {
    if p.frames != want.count {
        return Err(format!("{} frames, the plan has {}", p.frames, want.count));
    }
    if (p.width, p.height) != (want.width, want.height) {
        return Err(format!(
            "{}x{}, the plan has {}x{}",
            p.width, p.height, want.width, want.height
        ));
    }
    let (n, d) = p.rate;
    if d == 0 || u64::from(n) != u64::from(want.fps) * u64::from(d) {
        return Err(format!("{n}/{d} fps, the plan has {}", want.fps));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        // A few KB, like the other unit tests' scratch files.
        let dir = std::env::temp_dir().join(format!("vimmer-chunk-cache-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn env() -> RenderEnv {
        RenderEnv {
            project: "p".into(),
            renderer: "chrome:1".into(),
            system: "s".into(),
        }
    }

    const FRAMES: Frames = Frames {
        start: 90,
        count: 60,
        fps: 30,
        width: 1920,
        height: 1080,
    };

    fn key(env: &RenderEnv, frames: Frames, files: &[(String, String)], props: &str) -> String {
        key_of(
            &Manifest {
                schema: CACHE_SCHEMA,
                args: REMOTION_ARGS,
                flags: REMOTION_FLAGS,
                env,
                frames,
                files,
                props,
            }
            .text(),
        )
    }

    /// Same inputs, same key; every ingredient changed on its own, another key.
    #[test]
    fn the_key_is_stable_and_every_ingredient_changes_it() {
        let e = env();
        let files = vec![("generated/a.png".to_string(), "f1".to_string())];
        let props = r#"{"fps":30}"#;
        let base = key(&e, FRAMES, &files, props);
        assert_eq!(base, key(&env(), FRAMES, &files.clone(), props));
        assert_eq!(base.len(), 32);

        let mut variants: Vec<(&str, String)> = Vec::new();
        variants.push(("props", key(&e, FRAMES, &files, r#"{"fps":30} "#)));
        for (what, f) in [
            ("start", Frames { start: 91, ..FRAMES }),
            ("count", Frames { count: 61, ..FRAMES }),
            ("fps", Frames { fps: 25, ..FRAMES }),
            ("width", Frames { width: 1080, ..FRAMES }),
            ("height", Frames { height: 1920, ..FRAMES }),
        ] {
            variants.push((what, key(&e, f, &files, props)));
        }
        let content = vec![("generated/a.png".to_string(), "f2".to_string())];
        variants.push(("file content", key(&e, FRAMES, &content, props)));
        let path = vec![("generated/b.png".to_string(), "f1".to_string())];
        variants.push(("file path", key(&e, FRAMES, &path, props)));
        variants.push(("no file", key(&e, FRAMES, &[], props)));
        for (what, changed) in [
            ("project", RenderEnv { project: "p2".into(), ..env() }),
            ("browser", RenderEnv { renderer: "chrome:2".into(), ..env() }),
            ("system", RenderEnv { system: "s2".into(), ..env() }),
        ] {
            variants.push((what, key(&changed, FRAMES, &files, props)));
        }
        let manifest = |schema: u32, args: &[&str], flags: &[&str]| {
            key_of(
                &Manifest {
                    schema,
                    args,
                    flags,
                    env: &e,
                    frames: FRAMES,
                    files: &files,
                    props,
                }
                .text(),
            )
        };
        assert_eq!(base, manifest(CACHE_SCHEMA, REMOTION_ARGS, REMOTION_FLAGS));
        variants.push(("schema", manifest(CACHE_SCHEMA + 1, REMOTION_ARGS, REMOTION_FLAGS)));
        variants.push(("composition", manifest(CACHE_SCHEMA, &["remotion", "render", "src/index.ts", "Other"], REMOTION_FLAGS)));
        variants.push(("encoding flags", manifest(CACHE_SCHEMA, REMOTION_ARGS, &["--muted", "--crf=18"])));
        let mut seen = BTreeSet::from([base.clone()]);
        for (what, k) in &variants {
            assert_ne!(*k, base, "{what} must change the key");
            assert!(seen.insert(k.clone()), "{what} collides with another variant");
        }
    }

    #[test]
    fn referenced_files_are_the_strings_that_name_files() {
        let dir = scratch("refs");
        fs::create_dir_all(dir.join("generated")).unwrap();
        fs::write(dir.join("generated/a.png"), b"a").unwrap();
        fs::write(dir.join("font.woff2"), b"f").unwrap();
        let props = serde_json::json!({
            "scenes": [{"image": "generated/a.png", "text": "generated/a.png is here", "id": "x"}],
            "brand": {"fonts": {"heading": {"src": "font.woff2"}}, "logo": {"src": "missing.png"}},
        });
        assert_eq!(
            referenced_files(&props, &dir),
            Some(vec!["font.woff2".to_string(), "generated/a.png".to_string()])
        );
        let remote = serde_json::json!({"scenes": [{"image": "https://example.com/a.png"}]});
        assert_eq!(referenced_files(&remote, &dir), None);
        let memo = FingerprintMemo::default();
        let before = file_fingerprints(&props, &dir, &memo).unwrap().unwrap();
        fs::write(dir.join("font.woff2"), b"g").unwrap();
        let after = file_fingerprints(&props, &dir, &FingerprintMemo::default())
            .unwrap()
            .unwrap();
        assert_ne!(before, after, "a file's content is in the key, not its path or time");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_project_digest_follows_sources_and_packages() {
        let dir = scratch("project");
        fs::create_dir_all(dir.join("src/components")).unwrap();
        fs::create_dir_all(dir.join("node_modules/remotion")).unwrap();
        fs::write(dir.join("src/index.ts"), "a").unwrap();
        fs::write(dir.join("src/components/X.tsx"), "x").unwrap();
        fs::write(dir.join("package-lock.json"), "{}").unwrap();
        fs::write(dir.join("node_modules/remotion/package.json"), r#"{"version":"4.0.1"}"#).unwrap();
        let base = project_digest(&dir).unwrap();
        assert_eq!(base, project_digest(&dir).unwrap());
        fs::write(dir.join("src/._X.tsx"), "apple double").unwrap();
        assert_eq!(base, project_digest(&dir).unwrap(), "macOS `._*` files are ignored");

        fs::write(dir.join("src/components/X.tsx"), "y").unwrap();
        let edited = project_digest(&dir).unwrap();
        assert_ne!(base, edited, "editing a component");
        fs::write(dir.join("src/components/Y.tsx"), "").unwrap();
        let added = project_digest(&dir).unwrap();
        assert_ne!(edited, added, "adding a file");
        fs::write(dir.join("package.json"), r#"{"type":"module","scripts":{"test":"a"},"dependencies":{"remotion":"4"}}"#).unwrap();
        let package = project_digest(&dir).unwrap();
        assert_ne!(added, package, "a package.json");
        fs::write(dir.join("package.json"), r#"{"type":"module","scripts":{"test":"a b"},"dependencies":{"remotion":"4"}}"#).unwrap();
        assert_eq!(package, project_digest(&dir).unwrap(), "its scripts are not the renderer");
        fs::write(dir.join("package.json"), r#"{"type":"module","scripts":{"test":"a b"},"dependencies":{"remotion":"5"}}"#).unwrap();
        let added = project_digest(&dir).unwrap();
        assert_ne!(package, added, "its dependencies are");
        fs::write(dir.join("package-lock.json"), "{ }").unwrap();
        let locked = project_digest(&dir).unwrap();
        assert_ne!(added, locked, "the lockfile");
        fs::write(dir.join("node_modules/remotion/package.json"), r#"{"version":"4.0.2"}"#).unwrap();
        assert_ne!(locked, project_digest(&dir).unwrap(), "the installed Remotion");
        assert!(project_digest(&dir.join("none")).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    /// The key leaves out exactly the sound fields; everything else, unknown keys included, stays.
    #[test]
    fn the_pixel_view_drops_only_what_the_sound_reads() {
        let props = serde_json::json!({
            "fps": 30,
            "music": {"source": "m.m4a"},
            "scenes": [{
                "id": "a", "text": "hi", "image": "x.png",
                "sfx": [{"src": "pop.wav", "at_ms": 0}],
                "audio": {"source": "n.wav", "offset_ms": 0},
                "narration": {"text": "hi"},
                "video": {"src": "c.mp4", "volume": 0.5, "fit": "cover"},
                "layers": [
                    {"id": "v", "kind": "video", "src": "l.mp4", "volume": 0.3},
                    {"id": "t", "kind": "text", "text": "x", "volume": 1},
                ],
                "something_new": 1,
            }],
            "chunk": {"start_frame": 0, "subtitles": []},
        });
        let view = pixel_view(&props);
        assert_eq!(
            view,
            serde_json::json!({
                "fps": 30,
                "scenes": [{
                    "id": "a", "text": "hi", "image": "x.png",
                    "video": {"src": "c.mp4", "fit": "cover"},
                    "layers": [
                        {"id": "v", "kind": "video", "src": "l.mp4"},
                        {"id": "t", "kind": "text", "text": "x", "volume": 1},
                    ],
                    "something_new": 1,
                }],
                "chunk": {"start_frame": 0, "subtitles": []},
            })
        );
        assert_eq!(pixel_view(&serde_json::json!([1, 2])), serde_json::json!([1, 2]));
    }

    #[test]
    fn sizes_parse_and_print() {
        assert_eq!(parse_size("0"), Ok(0));
        assert_eq!(parse_size("4G"), Ok(4 << 30));
        assert_eq!(parse_size("500M"), Ok(500 << 20));
        assert_eq!(parse_size("1.5GB"), Ok(3 << 29));
        assert_eq!(parse_size("800 MiB"), Ok(800 << 20));
        assert_eq!(parse_size("1048576"), Ok(1 << 20));
        assert!(parse_size("lots").is_err());
        assert!(parse_size("3X").is_err());
        assert_eq!(format_size(4 << 30), "4.0 GB");
        assert_eq!(format_size(350 << 20), "350 MB");
    }

    #[test]
    fn eviction_drops_least_recently_used_outside_the_render() {
        let entry = |bytes, last_used_ms| Entry {
            bytes,
            frames: 1,
            last_used_ms,
        };
        let mut index = Index::default();
        index.entries.insert("a".into(), entry(40, 10));
        index.entries.insert("b".into(), entry(40, 30));
        index.entries.insert("c".into(), entry(40, 20));
        index.entries.insert("d".into(), entry(40, 20));
        let none = BTreeSet::new();
        assert!(plan_eviction(&index, 160, &none).is_empty());
        assert_eq!(plan_eviction(&index, 120, &none), vec!["a"]);
        // Ties go by key.
        assert_eq!(plan_eviction(&index, 80, &none), vec!["a", "c"]);
        assert_eq!(plan_eviction(&index, 0, &none), vec!["a", "c", "d", "b"]);
        let protect = BTreeSet::from(["a".to_string(), "c".to_string()]);
        assert_eq!(plan_eviction(&index, 80, &protect), vec!["d", "b"]);
        // The render's own chunks stay even past the bound.
        assert_eq!(plan_eviction(&index, 0, &protect), vec!["d", "b"]);
    }

    #[test]
    fn probe_output_is_checked_against_the_plan() {
        let json = r#"{"programs":[],"streams":[{"width":1920,"height":1080,"r_frame_rate":"30/1","nb_read_packets":"60"}]}"#;
        let p = parse_probe(json).unwrap();
        assert_eq!(p, Probed { frames: 60, width: 1920, height: 1080, rate: (30, 1) });
        assert_eq!(check_probe(&p, &FRAMES), Ok(()));
        assert!(check_probe(&Probed { frames: 59, ..p }, &FRAMES).unwrap_err().contains("59 frames"));
        assert!(check_probe(&Probed { width: 1280, ..p }, &FRAMES).is_err());
        assert!(check_probe(&Probed { rate: (25, 1), ..p }, &FRAMES).is_err());
        assert_eq!(check_probe(&Probed { rate: (60, 2), ..p }, &FRAMES), Ok(()));
        assert_eq!(parse_probe(r#"{"streams":[]}"#), None);
        assert_eq!(parse_probe("not json"), None);
    }

    /// The store on disk: insert, exact-manifest lookup, a killed run's leftovers, eviction by
    /// the bound, discard and clear; the index is in the file contents.
    #[test]
    fn the_store_on_disk() {
        let dir = scratch("store");
        let src = dir.join("rendered.mp4");
        fs::write(&src, vec![7u8; 1000]).unwrap();
        let store = ChunkStore::new(dir.join("cache"), 2_600);
        let none = BTreeSet::new();
        assert_eq!(store.lookup("k1", "m1"), None);
        assert!(store.insert("k1", "m1", &src, 10, &none).unwrap().is_empty());
        assert_eq!(store.lookup("k1", "m1"), Some(store.mp4("k1")));
        assert_eq!(store.lookup("k1", "m1 "), None, "the manifest is compared in full");
        assert_eq!(fs::read(store.mp4("k1")).unwrap(), fs::read(&src).unwrap());
        let stats = store.stats().unwrap();
        assert_eq!(stats, CacheStats { entries: 1, bytes: 1002 });

        // A killed run: a part file from long ago, a fresh one (another render writing), a pair
        // without index entry, a lone MP4, a stale lock and an AppleDouble file.
        let cache = &store.dir;
        let old = cache.join(format!("{PART_PREFIX}1000-1-0-kx.mp4"));
        let fresh = cache.join(format!("{PART_PREFIX}{}-1-0-ky.mp4", now_ms()));
        fs::write(&old, b"x").unwrap();
        fs::write(&fresh, b"x").unwrap();
        fs::write(store.mp4("orphan"), vec![1u8; 500]).unwrap();
        fs::write(store.manifest_path("orphan"), b"mo").unwrap();
        fs::write(store.mp4("lone"), b"l").unwrap();
        fs::write(cache.join("._k1.mp4"), b"apple").unwrap();
        fs::write(cache.join(LOCK_FILE), "999999 1000").unwrap();
        let stats = store.stats().unwrap();
        assert_eq!(stats, CacheStats { entries: 2, bytes: 1504 });
        assert!(!old.exists() && fresh.exists());
        assert!(!store.mp4("lone").exists() && !cache.join("._k1.mp4").exists());
        assert!(!cache.join(LOCK_FILE).exists(), "the lock is released");
        let index: Index = serde_json::from_slice(&fs::read(cache.join(INDEX_FILE)).unwrap()).unwrap();
        assert_eq!(index.entries["orphan"].last_used_ms, 0, "adopted as least recently used");
        let _ = fs::remove_file(&fresh);

        // Over the bound: the adopted orphan goes first, then k1; the render's own keys stay, even
        // past the bound.
        store.touch("k1").unwrap();
        fs::write(&src, vec![8u8; 1500]).unwrap();
        let evicted = store.insert("k2", "m2", &src, 10, &none).unwrap();
        assert_eq!(evicted, vec!["orphan"]);
        let protect = BTreeSet::from(["k2".to_string(), "k3".to_string()]);
        let evicted = store.insert("k3", "m3", &src, 10, &protect).unwrap();
        assert_eq!(evicted, vec!["k1"]);
        assert!(store.lookup("k2", "m2").is_some() && store.lookup("k3", "m3").is_some());
        assert!(!store.mp4("k1").exists() && !store.mp4("orphan").exists());

        store.discard("k2").unwrap();
        assert_eq!(store.lookup("k2", "m2"), None);
        assert_eq!(store.stats().unwrap().entries, 1);
        assert_eq!(store.clear().unwrap(), 1502);
        assert_eq!(store.stats().unwrap(), CacheStats::default());
        let _ = fs::remove_dir_all(&dir);
    }

    /// Several writers at once (threads standing in for renders): every entry ends up whole and
    /// in the index, the bound holds, and no part file or lock is left.
    #[test]
    fn concurrent_writers_do_not_corrupt_the_store() {
        let dir = scratch("concurrent");
        let src = dir.join("rendered.mp4");
        fs::write(&src, vec![3u8; 2000]).unwrap();
        let store = ChunkStore::new(dir.join("cache"), 1 << 20);
        std::thread::scope(|s| {
            for t in 0..6 {
                let store = store.clone();
                let src = src.clone();
                s.spawn(move || {
                    for i in 0..10 {
                        // Half the keys are shared between threads (the same chunk rendered by
                        // two renders of one project).
                        let key = if i % 2 == 0 { format!("shared{i}") } else { format!("t{t}-{i}") };
                        let manifest = format!("manifest of {key}");
                        store.insert(&key, &manifest, &src, 1, &BTreeSet::new()).unwrap();
                        assert!(store.lookup(&key, &manifest).is_some());
                    }
                });
            }
        });
        let stats = store.stats().unwrap();
        assert_eq!(stats.entries, 5 + 6 * 5);
        for e in fs::read_dir(&store.dir).unwrap().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            assert!(!name.starts_with(PART_PREFIX) && name != LOCK_FILE, "left behind: {name}");
            if let Some(key) = name.strip_suffix(".mp4") {
                assert_eq!(fs::read(e.path()).unwrap().len(), 2000, "{key} is whole");
            }
        }
        // A small bound: eviction keeps the cache within it.
        let small = ChunkStore::new(store.dir.clone(), 10_000);
        small.trim(&BTreeSet::new()).unwrap();
        assert!(small.stats().unwrap().bytes <= 10_000);
        let _ = fs::remove_dir_all(&dir);
    }
}
