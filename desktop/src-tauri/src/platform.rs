//! The few things the app does differently on Windows: where the user's PATH and variables come
//! from (the registry instead of a login shell), showing a file in Explorer instead of Finder,
//! opening a page, and the Recycle Bin instead of the Trash.

use std::path::Path;
use std::process::{Command, Stdio};

/// A command that opens no console window on Windows (the app has none of its own).
pub fn quiet(program: impl AsRef<std::ffi::OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, vimmer_media::process::CREATE_NO_WINDOW);
    cmd
}

/// Shows `path` selected in Finder (macOS) or Explorer (Windows).
pub fn reveal(path: &Path) -> Result<(), String> {
    let status = if cfg!(windows) {
        // Explorer wants `/select,` and the path as one argument, and exits with 1 even when it
        // worked, so only a failure to start it counts.
        let mut arg = std::ffi::OsString::from("/select,");
        arg.push(path.as_os_str());
        return quiet("explorer").arg(arg).spawn().map(|_| ()).map_err(|e| e.to_string());
    } else {
        Command::new("open").arg("-R").arg(path).status()
    };
    status.map(|_| ()).map_err(|e| e.to_string())
}

/// Opens a web page in the user's browser.
pub fn open_url(url: &str) -> Result<(), String> {
    let spawned = if cfg!(windows) {
        // `explorer <url>` hands the address to the default browser, with no shell to quote for.
        quiet("explorer").arg(url).spawn()
    } else {
        Command::new("open").arg(url).spawn()
    };
    spawned.map(|_| ()).map_err(|e| e.to_string())
}

/// Moves a file or folder to the Recycle Bin (Windows), through .NET's own call for it.
#[cfg(windows)]
pub fn recycle(path: &Path) -> Result<(), String> {
    let kind = if path.is_dir() { "DeleteDirectory" } else { "DeleteFile" };
    // The path travels as an argument (`$args[0]`), never inside the script text.
    let script = format!(
        "Add-Type -AssemblyName Microsoft.VisualBasic; [Microsoft.VisualBasic.FileIO.FileSystem]::{kind}($args[0], 'OnlyErrorDialogs', 'SendToRecycleBin')"
    );
    let out = quiet("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .arg(path)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("Could not move {} to the Recycle Bin: {e}", path.display()))?;
    if out.status.success() && !path.exists() {
        Ok(())
    } else {
        Err(format!(
            "Could not move {} to the Recycle Bin: {}",
            path.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

/// The user's environment variable `name` as Windows keeps it (`HKCU\Environment`, set in
/// Settings or with `setx`): seen without restarting the app, as a login shell's `~/.zshrc` is
/// on macOS. `%VAR%` references in it are expanded. `None` elsewhere.
pub fn user_var(name: &str) -> Option<String> {
    if !cfg!(windows) {
        return None;
    }
    registry_value(r"HKCU\Environment", name)
}

/// The PATH a newly opened Windows terminal would have: the system's and the user's PATH from
/// the registry (so a program installed after the app started is found), then this process's.
pub fn windows_path() -> String {
    let mut dirs: Vec<String> = Vec::new();
    let parts = [
        registry_value(r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Environment", "Path"),
        registry_value(r"HKCU\Environment", "Path"),
        std::env::var("PATH").ok(),
    ];
    for part in parts.into_iter().flatten() {
        for dir in part.split(';').map(str::trim).filter(|d| !d.is_empty()) {
            if !dirs.iter().any(|d| d.eq_ignore_ascii_case(dir)) {
                dirs.push(dir.to_string());
            }
        }
    }
    dirs.join(";")
}

/// One value from `reg query <key> /v <name>`, `%VAR%` expanded.
fn registry_value(key: &str, name: &str) -> Option<String> {
    if !cfg!(windows) || name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    let out = quiet("reg")
        .args(["query", key, "/v", name])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())?;
    parse_reg_value(&String::from_utf8_lossy(&out.stdout), name, &|v| std::env::var(v).ok())
}

/// The value of `name` in `reg query` output: lines `    NAME    REG_SZ    value`.
fn parse_reg_value(output: &str, name: &str, env: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    output.lines().find_map(|line| {
        let mut parts = line.trim_start().splitn(3, "    ");
        let (n, kind, value) = (parts.next()?, parts.next()?.trim(), parts.next()?.trim());
        if !n.eq_ignore_ascii_case(name) || !kind.starts_with("REG_") {
            return None;
        }
        let value = if kind == "REG_EXPAND_SZ" { expand(value, env) } else { value.to_string() };
        Some(value).filter(|v| !v.is_empty())
    })
}

/// `%VAR%` replaced by its value; unknown ones are kept as written.
fn expand(text: &str, env: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('%') {
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) if end > 0 => {
                out.push_str(&rest[..start]);
                let var = &after[..end];
                out.push_str(&env(var).unwrap_or_else(|| format!("%{var}%")));
                rest = &after[end + 1..];
            }
            _ => {
                out.push_str(&rest[..=start]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_output_is_read_and_expanded() {
        let env = |v: &str| (v == "USERPROFILE").then(|| r"C:\Users\ann".to_string());
        let out = "\r\nHKEY_CURRENT_USER\\Environment\r\n    Path    REG_EXPAND_SZ    %USERPROFILE%\\bin;%NOPE%;C:\\x\r\n\r\n";
        assert_eq!(parse_reg_value(out, "path", &env).as_deref(), Some(r"C:\Users\ann\bin;%NOPE%;C:\x"));
        let key = "\r\nHKEY_CURRENT_USER\\Environment\r\n    ANTHROPIC_API_KEY    REG_SZ    sk-ant-1 2\r\n";
        assert_eq!(parse_reg_value(key, "ANTHROPIC_API_KEY", &env).as_deref(), Some("sk-ant-1 2"));
        assert_eq!(parse_reg_value(key, "OTHER", &env), None);
        assert_eq!(expand("100% sure %", &env), "100% sure %");
    }

    #[test]
    fn nothing_is_read_from_a_registry_off_windows() {
        if !cfg!(windows) {
            assert_eq!(user_var("PATH"), None);
        }
    }
}
