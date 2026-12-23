//! Where the app's own files are: the folder an installed app carries (`runtime/` in its
//! resources), else this repository (running from the source tree, `tauri dev`).
//!
//! An installer's `runtime/` (made by `desktop/scripts/stage-runtime.mjs`) holds:
//! - `templates/`, `recipes/`, `scene-templates/`, `photo-library/`: read where they are;
//! - `renderer/`: the Remotion project with its production packages and Remotion's headless
//!   browser. A render writes into its `public/` (narration clips, prepared pictures), so the app
//!   uses a copy in its data folder (`runtime/renderer`), made on the first launch and again when
//!   the app's version changes;
//! - `node/`: the Node that runs Remotion (`bin/node`, `node.exe` on Windows).
//!
//! Each folder can still be pointed elsewhere by its variable (`VIMMER_TEMPLATES`, …), as before.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The installed app's folders; unset when running from the source tree.
#[derive(Debug, Clone)]
pub struct Runtime {
    /// `<resources>/runtime`.
    pub bundled: PathBuf,
    /// The writable copy of the renderer.
    pub renderer: PathBuf,
    pub node: Option<PathBuf>,
}

static RUNTIME: OnceLock<Option<Runtime>> = OnceLock::new();

/// The installed app's folders, when it is one.
pub fn get() -> Option<&'static Runtime> {
    RUNTIME.get().and_then(Option::as_ref)
}

/// A folder of the bundled runtime (`templates`, `recipes`, `scene-templates`, `photo-library`).
pub fn bundled(name: &str) -> Option<PathBuf> {
    get().map(|r| r.bundled.join(name)).filter(|p| p.is_dir())
}

/// The renderer the app renders with (the writable copy), when installed.
pub fn renderer() -> Option<PathBuf> {
    get().map(|r| r.renderer.clone())
}

/// The bundled Node, when installed.
pub fn node() -> Option<PathBuf> {
    get().and_then(|r| r.node.clone())
}

/// Sets up the installed app's folders (`resources`: the app's resource folder, `data`: its data
/// folder): nothing when the resources carry no runtime (the source tree). Called once at start.
pub fn init(resources: Option<&Path>, data: &Path) -> Result<(), String> {
    // A debug build (`tauri dev`) uses the repository, even where a staged runtime was copied
    // beside it, unless asked to try the runtime (`VIMMER_USE_RUNTIME=1`).
    let resources = resources.filter(|_| !cfg!(debug_assertions) || std::env::var_os("VIMMER_USE_RUNTIME").is_some_and(|v| v == "1"));
    let found = match resources.map(|r| r.join("runtime")).filter(|r| r.join("renderer").join("package.json").is_file()) {
        None => None,
        Some(bundled) => {
            let renderer = prepare_renderer(&bundled.join("renderer"), &data.join("runtime"))?;
            let exe = if cfg!(windows) { "node.exe" } else { "bin/node" };
            let node = Some(bundled.join("node").join(exe)).filter(|n| n.is_file());
            Some(Runtime { bundled, renderer, node })
        }
    };
    let _ = RUNTIME.set(found);
    Ok(())
}

/// The marker the copy carries: the bundled renderer's `VERSION`.
const MARKER: &str = ".vimmer-runtime-version";

/// The writable copy of `bundled` under `data`, made when missing or from another version.
pub fn prepare_renderer(bundled: &Path, data: &Path) -> Result<PathBuf, String> {
    let version = std::fs::read_to_string(bundled.join("VERSION")).unwrap_or_default().trim().to_string();
    let target = data.join("renderer");
    let current = std::fs::read_to_string(target.join(MARKER)).unwrap_or_default();
    if target.join("package.json").is_file() && current.trim() == version && !version.is_empty() {
        return Ok(target);
    }
    std::fs::create_dir_all(data).map_err(|e| format!("Could not create {}: {e}", data.display()))?;
    // Made beside the target and swapped in, so a copy cut short is never used.
    let fresh = data.join("renderer.new");
    let _ = std::fs::remove_dir_all(&fresh);
    copy_tree(bundled, &fresh).map_err(|e| format!("Could not prepare the renderer in {}: {e}", fresh.display()))?;
    // What earlier renders made (narration, prepared pictures) is kept: it is a cache.
    let old_generated = target.join("public").join("generated");
    if old_generated.is_dir() {
        let _ = std::fs::remove_dir_all(fresh.join("public").join("generated"));
        let _ = std::fs::rename(&old_generated, fresh.join("public").join("generated"));
    }
    std::fs::write(fresh.join(MARKER), &version).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_dir_all(&target);
    std::fs::rename(&fresh, &target).map_err(|e| format!("Could not put the renderer in place: {e}"))?;
    Ok(target)
}

/// Copies `from` to `to` (which must not exist). On macOS a clone (`cp -c`: instant and taking no
/// space on the same APFS volume), on Windows hard links where possible, else a plain copy.
fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        let cloned = std::process::Command::new("/bin/cp").arg("-cR").arg(from).arg(to).status();
        if cloned.is_ok_and(|s| s.success()) {
            return Ok(());
        }
        let _ = std::fs::remove_dir_all(to);
    }
    copy_dir(from, to)
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let kind = e.file_type()?;
        let dst = to.join(e.file_name());
        if kind.is_dir() {
            copy_dir(&e.path(), &dst)?;
        } else if kind.is_symlink() {
            let target = std::fs::read_link(e.path())?;
            #[cfg(unix)]
            std::os::unix::fs::symlink(&target, &dst)?;
            #[cfg(windows)]
            {
                let _ = target;
                std::fs::copy(e.path(), &dst)?;
            }
        } else {
            place_file(&e.path(), &dst)?;
        }
    }
    Ok(())
}

/// One file of the copy. Windows: a hard link when the app and its data are on the same drive (a
/// per-user install: both under %LOCALAPPDATA%), instant where copying ~700 MB of small files
/// takes minutes; a copy otherwise. Elsewhere a copy (macOS clones the whole tree first).
fn place_file(from: &Path, to: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    if std::fs::hard_link(from, to).is_ok() {
        return Ok(());
    }
    std::fs::copy(from, to).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_renderer_is_copied_once_per_version_and_keeps_its_cache() {
        let base = std::env::temp_dir().join(format!("vimmer-runtime-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let bundled = base.join("bundled");
        std::fs::create_dir_all(bundled.join("public/assets")).unwrap();
        std::fs::write(bundled.join("package.json"), "{}").unwrap();
        std::fs::write(bundled.join("VERSION"), "1").unwrap();
        std::fs::write(bundled.join("public/assets/a.png"), "a").unwrap();
        let data = base.join("data");
        let r = prepare_renderer(&bundled, &data).unwrap();
        assert!(r.join("public/assets/a.png").is_file());
        // A render's cache, then the same version: nothing is copied again.
        std::fs::create_dir_all(r.join("public/generated/tts")).unwrap();
        std::fs::write(r.join("public/generated/tts/x.wav"), "x").unwrap();
        std::fs::write(r.join("touched"), "").unwrap();
        prepare_renderer(&bundled, &data).unwrap();
        assert!(r.join("touched").is_file(), "same version: kept as it is");
        // A new version: a fresh copy, the cache carried over.
        std::fs::write(bundled.join("VERSION"), "2").unwrap();
        std::fs::write(bundled.join("public/assets/b.png"), "b").unwrap();
        let r = prepare_renderer(&bundled, &data).unwrap();
        assert!(!r.join("touched").exists() && r.join("public/assets/b.png").is_file());
        assert_eq!(std::fs::read_to_string(r.join("public/generated/tts/x.wav")).unwrap(), "x");
        assert!(!data.join("renderer.new").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn the_source_tree_has_no_runtime() {
        let base = std::env::temp_dir().join(format!("vimmer-runtime-none-{}", std::process::id()));
        std::fs::create_dir_all(base.join("res")).unwrap();
        // No `runtime/renderer/package.json` in the resources: the repository is used.
        assert!(base.join("res/runtime").read_dir().is_err());
        let _ = std::fs::remove_dir_all(&base);
    }
}
