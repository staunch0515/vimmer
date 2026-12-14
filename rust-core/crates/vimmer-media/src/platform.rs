//! What differs between macOS and Windows for finding the user's files and programs, and for
//! telling the user how to set a variable. Everything else in Vimmer is the same on both.

use std::path::{Path, PathBuf};

/// The user's home folder: `$HOME` (macOS, Linux), else `%USERPROFILE%` (Windows).
pub fn home_dir() -> Option<PathBuf> {
    ["HOME", "USERPROFILE"]
        .iter()
        .find_map(|v| std::env::var_os(v).filter(|h| !h.is_empty()))
        .map(PathBuf::from)
}

/// How to set an environment variable for Vimmer on this system, for messages: e.g. "export
/// ANTHROPIC_API_KEY=… in ~/.zshrc and open a new shell".
pub fn set_var_hint(name: &str) -> String {
    if cfg!(windows) {
        format!("set {name} in Windows' environment variables (Settings › System › About › Advanced system settings › Environment Variables, or `setx {name} …`)")
    } else {
        format!("export {name}=… in ~/.zshrc and open a new shell")
    }
}

/// "export it in ~/.zshrc and open a new shell", or the Windows way to set a variable, for
/// messages about a missing key ("ANTHROPIC_API_KEY is not set; …").
pub fn set_it_hint() -> &'static str {
    if cfg!(windows) {
        "set it in Windows' environment variables and restart Vimmer"
    } else {
        "export it in ~/.zshrc and open a new shell"
    }
}

/// The file a shell would put after `~/.zshrc`-style hints: "~/.zshrc" on macOS, "Windows'
/// environment variables" on Windows.
pub fn var_home() -> &'static str {
    if cfg!(windows) {
        "Windows' environment variables"
    } else {
        "~/.zshrc"
    }
}

/// A program name that names a file itself (`/usr/bin/x`, `C:\x\y.exe`, `./x`) rather than one
/// to look up on PATH.
pub fn is_path(name: &str) -> bool {
    name.contains('/') || (cfg!(windows) && (name.contains('\\') || Path::new(name).is_absolute()))
}

/// The file names `name` may have on disk: itself, and on Windows also with the extensions a
/// command line runs (`ffmpeg` → `ffmpeg.exe`, `npx` → `npx.cmd`).
pub fn executable_names(name: &str) -> Vec<String> {
    let mut names = vec![name.to_string()];
    if cfg!(windows) && Path::new(name).extension().is_none() {
        names.extend([".exe", ".cmd", ".bat"].iter().map(|e| format!("{name}{e}")));
    }
    names
}

/// The first `name` (see [`executable_names`]) in the directories of `path_var` (PATH syntax of
/// this system: `:` on macOS, `;` on Windows).
pub fn find_in_path_var(name: &str, path_var: &str) -> Option<PathBuf> {
    let names = executable_names(name);
    std::env::split_paths(path_var).find_map(|dir| {
        names.iter().map(|n| dir.join(n)).find(|c| c.is_file())
    })
}

/// A path given as a program: itself when it is a file, else (Windows) with `.exe`.
pub fn existing_program(path: &Path) -> Option<PathBuf> {
    executable_names(&path.to_string_lossy())
        .into_iter()
        .map(PathBuf::from)
        .find(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_are_found_in_a_path_list() {
        let dir = std::env::temp_dir().join(format!("vimmer-platform-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = if cfg!(windows) { "tool.exe" } else { "tool" };
        std::fs::write(dir.join(file), b"").unwrap();
        let list = std::env::join_paths([Path::new("/nowhere"), dir.as_path()]).unwrap();
        assert_eq!(find_in_path_var("tool", list.to_str().unwrap()), Some(dir.join(file)));
        assert_eq!(find_in_path_var("absent", list.to_str().unwrap()), None);
        assert_eq!(existing_program(&dir.join("tool")), Some(dir.join(file)));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn names_and_paths() {
        assert!(is_path("/usr/bin/say") && is_path("./x") && !is_path("ffmpeg"));
        assert_eq!(executable_names("ffmpeg").len(), if cfg!(windows) { 4 } else { 1 });
        assert_eq!(executable_names("node.exe"), vec!["node.exe".to_string()]);
        assert!(set_var_hint("X").contains('X'));
    }
}
