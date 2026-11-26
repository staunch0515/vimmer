//! A copy of Remotion's headless Chrome on the startup disk, for projects that live on a volume
//! Chrome cannot run from.
//!
//! `chrome-headless-shell` started from an exFAT (or FAT) volume never answers: Remotion fails with
//! "Target closed" and a rasterization times out. The same files copied to the startup disk work.
//! On macOS every other volume is mounted under `/Volumes/`, so a Chrome found there is copied once
//! to `~/Library/Caches/vimmer/chrome/<key>/` and used from there. The key is the executable's size
//! and modification time, so a browser Remotion replaces is copied again.

use std::path::{Path, PathBuf};

/// Whether an executable at `path` should be run from a copy on the startup disk.
pub fn needs_local_copy(path: &Path) -> bool {
    cfg!(target_os = "macos") && path.starts_with("/Volumes")
}

fn cache_root() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").filter(|h| !h.is_empty())?;
    Some(PathBuf::from(home).join("Library/Caches/vimmer/chrome"))
}

fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        // AppleDouble files (`._name`) that non-Apple filesystems keep next to each file.
        if name.to_string_lossy().starts_with("._") {
            continue;
        }
        let (src, dst) = (entry.path(), to.join(&name));
        if entry.file_type()?.is_dir() {
            copy_tree(&src, &dst)?;
        } else {
            std::fs::copy(&src, &dst)?;
        }
    }
    Ok(())
}

/// The executable to run in place of `exe` (Chrome's executable inside its own folder): `exe`
/// itself, or its copy under `cache` when `exe` is on a volume Chrome cannot run from. The folder
/// is copied the first time (to a temporary name, then renamed, so two renders starting together
/// do not see half a copy). `Err`: the copy could not be made.
pub fn local_chrome_in(exe: &Path, cache: &Path) -> std::io::Result<PathBuf> {
    if !needs_local_copy(exe) {
        return Ok(exe.to_path_buf());
    }
    let (Some(dir), Some(name)) = (exe.parent(), exe.file_name()) else {
        return Ok(exe.to_path_buf());
    };
    let meta = std::fs::metadata(exe)?;
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    let target = cache.join(format!("{}-{modified}", meta.len()));
    let local = target.join(name);
    if local.is_file() {
        return Ok(local);
    }
    std::fs::create_dir_all(cache)?;
    let staging = cache.join(format!(
        ".copy-{}-{modified}-{}",
        meta.len(),
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&staging);
    copy_tree(dir, &staging)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(staging.join(name), std::fs::Permissions::from_mode(0o755))?;
    }
    if std::fs::rename(&staging, &target).is_err() {
        // Another render finished the same copy first.
        let _ = std::fs::remove_dir_all(&staging);
    }
    if local.is_file() {
        Ok(local)
    } else {
        Err(std::io::Error::other(format!(
            "could not copy Chrome to {}",
            target.display()
        )))
    }
}

/// [`local_chrome_in`] with the user's cache folder. When the copy cannot be made, `exe` itself
/// (the caller then fails the way it did before).
pub fn local_chrome(exe: &Path) -> PathBuf {
    match cache_root() {
        Some(cache) => local_chrome_in(exe, &cache).unwrap_or_else(|_| exe.to_path_buf()),
        None => exe.to_path_buf(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_other_volumes_need_a_copy() {
        assert!(!needs_local_copy(Path::new(
            "/Users/me/p/node_modules/.remotion/chrome-headless-shell"
        )));
        assert_eq!(
            needs_local_copy(Path::new("/Volumes/Disk/p/chrome-headless-shell")),
            cfg!(target_os = "macos")
        );
    }

    #[test]
    fn a_chrome_on_the_startup_disk_is_used_as_it_is() {
        let exe = std::env::temp_dir().join("vimmer-chrome-local-test/chrome-headless-shell");
        assert_eq!(
            local_chrome_in(&exe, Path::new("/nonexistent")).unwrap(),
            exe
        );
    }

    #[test]
    fn the_folder_is_copied_without_appledouble_files() {
        let root = std::env::temp_dir().join(format!("vimmer-chrome-copy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("src/Helpers")).unwrap();
        std::fs::write(root.join("src/chrome"), b"x").unwrap();
        std::fs::write(root.join("src/._chrome"), b"x").unwrap();
        std::fs::write(root.join("src/Helpers/h"), b"y").unwrap();
        copy_tree(&root.join("src"), &root.join("dst")).unwrap();
        assert!(root.join("dst/chrome").is_file() && root.join("dst/Helpers/h").is_file());
        assert!(!root.join("dst/._chrome").exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
