use std::path::Path;
use std::process::Command;

fn main() {
    ocr_helper();
    tauri_build::build()
}

/// The text recognition helper of "Import a video…" (`vimmer-media`'s `ocr_helper.swift`, macOS
/// Vision), compiled now with the Xcode tools of the machine that builds the app, so the app ships
/// it (`bundle.resources`) and a user's Mac needs no Command Line Tools (macOS 12 or later, as
/// the helper uses Vision APIs of macOS 12). Universal (arm64 and
/// x86_64) when both compile, else this machine's architecture. When it cannot be compiled the
/// file is left empty and the app compiles it on first use, as the command line does.
fn ocr_helper() {
    let src = Path::new("../../rust-core/crates/vimmer-media/src/breakdown/ocr_helper.swift");
    let out = Path::new("resources/vimmer-ocr");
    println!("cargo:rerun-if-changed={}", src.display());
    println!("cargo:rerun-if-changed={}", out.display());
    let _ = std::fs::create_dir_all("resources");
    let fresh = match (std::fs::metadata(src).and_then(|m| m.modified()), std::fs::metadata(out)) {
        (Ok(s), Ok(o)) => o.len() > 0 && o.modified().is_ok_and(|t| t >= s),
        _ => false,
    };
    if fresh {
        return;
    }
    let placeholder = || {
        if !out.exists() {
            let _ = std::fs::write(out, b"");
        }
    };
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        placeholder();
        return;
    }
    let compile = |target: &str, to: &Path| -> Result<(), String> {
        let o = Command::new("xcrun")
            .args(["swiftc", "-O", "-target", target, "-o"])
            .arg(to)
            .arg(src)
            .output()
            .map_err(|e| e.to_string())?;
        if o.status.success() {
            Ok(())
        } else {
            let err = String::from_utf8_lossy(&o.stderr).to_string();
            Err(err.lines().find(|l| l.contains("error")).unwrap_or("swiftc failed").trim().to_string())
        }
    };
    let arm = Path::new("resources/vimmer-ocr-arm64.part");
    let x86 = Path::new("resources/vimmer-ocr-x86_64.part");
    let a = compile("arm64-apple-macos12", arm);
    let b = compile("x86_64-apple-macos12", x86);
    let made = match (&a, &b) {
        (Ok(()), Ok(())) => Command::new("lipo").args(["-create", "-output"]).arg(out).arg(arm).arg(x86).status().is_ok_and(|s| s.success()),
        _ => {
            let host = if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("x86_64") { x86 } else { arm };
            let ok = if host == arm { a.is_ok() } else { b.is_ok() };
            ok && std::fs::copy(host, out).is_ok()
        }
    };
    let _ = std::fs::remove_file(arm);
    let _ = std::fs::remove_file(x86);
    if made {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(out, std::fs::Permissions::from_mode(0o755));
        }
    } else {
        println!(
            "cargo:warning=the text recognition helper was not compiled ({}); the app will compile it on first use, which needs the Command Line Tools",
            a.err().or(b.err()).unwrap_or_default()
        );
        let _ = std::fs::write(out, b"");
    }
}
