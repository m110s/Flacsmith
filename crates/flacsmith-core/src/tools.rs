//! Where the external tools are (ffmpeg, metaflac) and how they are started.
//!
//! Every run of a tool goes through `command()`:
//!   - Linux: only the tool name, looked up in PATH (as before)
//!   - Windows: first next to the app's .exe (`bin\ffmpeg.exe`, bundled with the app),
//!     then the usual installs (Program Files\ffmpeg, winget), then PATH; the process
//!     starts without a console window (CREATE_NO_WINDOW), otherwise every job would
//!     open a black window

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex, OnceLock};

/// Command for an external tool, ready for `.args(...)`
pub fn command(bin: &str) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(resolve(bin));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Path to the tool; when it is not in a known place — just the name (PATH)
pub fn resolve(bin: &str) -> PathBuf {
    #[cfg(windows)]
    if let Some(found) = windows_candidates(bin).into_iter().find(|p| p.is_file()) {
        return found;
    }
    PathBuf::from(bin)
}

#[cfg(windows)]
fn windows_candidates(bin: &str) -> Vec<PathBuf> {
    let exe = format!("{}.exe", bin);
    let mut dirs: Vec<PathBuf> = Vec::new();

    // Bundled with the app: <app>\bin\ffmpeg.exe or <app>\ffmpeg.exe
    if let Some(app_dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())) {
        dirs.push(app_dir.join("bin"));
        dirs.push(app_dir);
    }

    let program_files: Vec<PathBuf> = ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"]
        .iter()
        .filter_map(|v| std::env::var_os(v).map(PathBuf::from))
        .collect();
    for pf in &program_files {
        dirs.push(pf.join("ffmpeg").join("bin"));
    }

    // `winget install Gyan.FFmpeg` changes PATH, but processes started before the
    // install (an old terminal, Explorer before signing out) don't see it
    if bin.starts_with("ff") {
        if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
            let winget = local.join("Microsoft").join("WinGet");
            dirs.push(winget.join("Links"));
            let packages = std::fs::read_dir(winget.join("Packages")).into_iter().flatten().flatten();
            for pkg in packages.filter(|e| e.file_name().to_string_lossy().starts_with("Gyan.FFmpeg")) {
                // Packages\Gyan.FFmpeg_…\ffmpeg-<version>-full_build\bin
                for build in std::fs::read_dir(pkg.path()).into_iter().flatten().flatten() {
                    dirs.push(build.path().join("bin"));
                }
            }
        }
    }

    dirs.into_iter().map(|d| d.join(&exe)).collect()
}

/// Whether the tool can be started — checked once per tool (cached). The first
/// check runs the tool (`-version`), which takes 1–3 s on Windows; a call while a
/// check is running (e.g. from `prefetch`) waits for it instead of starting another.
pub fn is_available(bin: &str) -> bool {
    static CACHE: OnceLock<Mutex<HashMap<String, Arc<OnceLock<bool>>>>> = OnceLock::new();
    let cell = {
        let mut cache = CACHE.get_or_init(|| Mutex::new(HashMap::new())).lock().unwrap();
        cache.entry(bin.to_string()).or_default().clone()
    };
    *cell.get_or_init(|| {
        let version_arg = if bin.starts_with("ff") { "-version" } else { "--version" };
        command(bin).arg(version_arg).output().is_ok()
    })
}

/// Check the tools in the background (at start), so the first job does not wait
/// for the tool to start on the UI thread
pub fn prefetch(bins: &'static [&'static str]) {
    std::thread::spawn(move || {
        for bin in bins {
            is_available(bin);
        }
    });
}
