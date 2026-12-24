//! Otvaranje albuma bez UI-ja: koji fajlovi se dodaju, skeniranje foldera, čitanje
//! metapodataka i formatiranje (veličina, trajanje) — isto u Linux i Windows verziji.

use crate::models::audio_file::{is_audio_ext, original_dirs_for};
use crate::models::AudioFile;
use std::path::{Path, PathBuf};

/// `true` za fajlove koje umemo da dodamo direktno (audio format ili CUE sheet).
pub fn is_supported_input(path: &Path) -> bool {
    match ext_lower(path).as_deref() {
        Some("cue") => true,
        Some(e) => is_audio_ext(e),
        None => false,
    }
}

/// `true` za slike koje prihvatamo kao omot.
pub fn is_image_file(path: &Path) -> bool {
    matches!(ext_lower(path).as_deref(), Some("jpg" | "jpeg" | "png" | "webp" | "bmp" | "gif"))
}

fn ext_lower(path: &Path) -> Option<String> {
    path.extension().and_then(|s| s.to_str()).map(|s| s.to_lowercase())
}

/// Putanje za dodavanje: folderi se skeniraju rekurzivno (bez `Original/` i
/// `Converted/`), fajlovi koji nisu audio / CUE se preskaču.
pub fn collect_inputs(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for path in paths {
        if path.is_dir() {
            scan_dir(path, &mut out);
        } else if is_supported_input(path) {
            out.push(path.clone());
        }
    }
    out
}

fn scan_dir(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if name == "Converted" || name == "Original" {
                continue;
            }
            scan_dir(&path, out);
        } else if ext_lower(&path).is_some_and(|e| is_audio_ext(&e)) {
            out.push(path);
        }
    }
}

/// Metapodaci svih fajlova (zvati iz pozadinske niti): CUE image se razdvaja na
/// numere. Redosled: disk, broj numere, ime fajla.
pub fn read_audio_files(paths: Vec<PathBuf>) -> Vec<AudioFile> {
    let mut all: Vec<AudioFile> = Vec::new();
    for path in paths {
        let expanded = AudioFile::collect_from_path(path.clone());
        if expanded.is_empty() {
            eprintln!("Failed to read audio file: {:?}", path);
        }
        all.extend(expanded);
    }
    all.sort_by(|a, b| {
        a.disc_number
            .unwrap_or(0)
            .cmp(&b.disc_number.unwrap_or(0))
            .then(a.track_number.unwrap_or(0).cmp(&b.track_number.unwrap_or(0)))
            .then(a.filename.cmp(&b.filename))
    });
    all
}

/// `Original/` folderi albuma (tu konverzija ostavlja originale). Po folderu numera —
/// CUE se čita, a poziva se često.
pub fn original_dirs(files: &[AudioFile]) -> Vec<PathBuf> {
    let mut seen: std::collections::HashSet<PathBuf> = Default::default();
    let mut dirs: Vec<PathBuf> = Vec::new();
    for f in files {
        if !f.path.parent().is_some_and(|p| seen.insert(p.to_path_buf())) {
            continue;
        }
        for d in original_dirs_for(&f.path) {
            if !dirs.contains(&d) {
                dirs.push(d);
            }
        }
    }
    dirs
}

/// Svi fajlovi u folderu (rekurzivno) sa veličinom, sortirani po putanji.
pub fn files_in_tree(dir: &Path) -> Vec<(PathBuf, u64)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let Ok(meta) = e.metadata() else { continue };
            if meta.is_dir() {
                stack.push(e.path());
            } else {
                out.push((e.path(), meta.len()));
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// Ukupno trajanje albuma: "48 min" / "1 h 12 min".
pub fn format_total_duration(ms: u64) -> String {
    let mins = (ms + 30_000) / 60_000;
    if mins >= 60 {
        format!("{} h {} min", mins / 60, mins % 60)
    } else {
        format!("{} min", mins.max(1))
    }
}

pub fn format_file_size(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = KB * 1024;
    const GB: u64 = MB * 1024;
    if bytes >= GB {
        format!("{:.2} GB", bytes as f64 / GB as f64)
    } else if bytes >= MB {
        format!("{:.1} MB", bytes as f64 / MB as f64)
    } else if bytes >= KB {
        format!("{:.1} KB", bytes as f64 / KB as f64)
    } else {
        format!("{} B", bytes)
    }
}

/// Trajanje konverzije: "12 seconds", "3 min 4 sec", "1 hr 2 min".
pub fn format_elapsed(duration: std::time::Duration) -> String {
    let secs = duration.as_secs();
    if secs < 60 {
        format!("{} seconds", secs)
    } else if secs < 3600 {
        format!("{} min {} sec", secs / 60, secs % 60)
    } else {
        format!("{} hr {} min", secs / 3600, (secs % 3600) / 60)
    }
}

/// Naslov numere za prikaz (CUE naslov ili TITLE tag), `None` = bez naslova.
pub fn track_title(f: &AudioFile) -> Option<String> {
    f.cue_track
        .as_ref()
        .map(|t| t.title.clone())
        .or_else(|| f.title.clone())
        .filter(|s| !s.trim().is_empty())
}

/// Redni broj numere (CUE broj ili TRACKNUMBER).
pub fn track_number(f: &AudioFile) -> Option<u32> {
    f.cue_track.as_ref().map(|t| t.number).or(f.track_number)
}
