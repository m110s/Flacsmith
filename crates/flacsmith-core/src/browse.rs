//! browse.rs — Files tab bez UI-ja: lista foldera, bookmarks, provera imena,
//! kopiranje / premeštanje. Ponašanje kao GTK file browser
//! (src/sidebar/file_browser.rs, bookmarks.rs); ovo koristi Windows UI.

use crate::file_types::{natural_cmp, FileKind};
use crate::settings::AppSettings;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub struct FsEntry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub kind: FileKind,
    pub size: u64,
}

/// Folderi pa pesme, CUE i slike (Files tab ne prikazuje ostale), prirodan
/// redosled; skriveni (".ime", na Windowsu i atribut Hidden/System) se preskaču
pub fn list_dir(path: &Path) -> io::Result<Vec<FsEntry>> {
    let mut dirs_found = Vec::new();
    let mut files = Vec::new();
    for entry in fs::read_dir(path)?.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let full = entry.path();
        // fs::metadata prati symlink-ove (DirEntry::metadata ne)
        let Ok(meta) = fs::metadata(&full).or_else(|_| entry.metadata()) else { continue };
        if is_hidden(&meta) {
            continue;
        }
        let kind = FileKind::of(&full);
        if meta.is_dir() {
            dirs_found.push(FsEntry { name, path: full, is_dir: true, kind: FileKind::Other, size: 0 });
        } else if kind.is_shown() {
            files.push(FsEntry { name, path: full, is_dir: false, kind, size: meta.len() });
        }
    }
    let by_name = |a: &FsEntry, b: &FsEntry| natural_cmp(&a.name, &b.name).then_with(|| a.name.cmp(&b.name));
    dirs_found.sort_by(by_name);
    files.sort_by(by_name);
    dirs_found.extend(files);
    Ok(dirs_found)
}

#[cfg(windows)]
fn is_hidden(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const HIDDEN: u32 = 0x2;
    const SYSTEM: u32 = 0x4;
    meta.file_attributes() & (HIDDEN | SYSTEM) != 0
}

#[cfg(not(windows))]
fn is_hidden(_: &fs::Metadata) -> bool {
    false
}

/// Binarne jedinice, jedna decimala (kao Files tab u GTK verziji)
pub fn format_size(size: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let s = size as f64;
    if s >= GB {
        format!("{:.1} GB", s / GB)
    } else if s >= MB {
        format!("{:.1} MB", s / MB)
    } else if s >= KB {
        format!("{:.1} KB", s / KB)
    } else {
        format!("{} B", size)
    }
}

/// "Home", "Home › Music/Album" ili cela putanja van home foldera
pub fn breadcrumb(path: &Path) -> String {
    match dirs::home_dir().and_then(|home| path.strip_prefix(&home).ok().map(PathBuf::from)) {
        Some(rel) if rel.as_os_str().is_empty() => "Home".to_string(),
        Some(rel) => format!("Home › {}", rel.display()),
        None => path.display().to_string(),
    }
}

/// Preferences › Files › Start In (izabran ili poslednji folder), pa Music, pa Home
pub fn initial_path() -> PathBuf {
    AppSettings::load()
        .startup_folder()
        .filter(|p| p.is_dir())
        .or_else(|| dirs::audio_dir().filter(|p| p.is_dir()))
        .or_else(|| dirs::home_dir().filter(|p| p.is_dir()))
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// Posebni folderi (za ikonice): Home / Videos / Downloads / Music
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpecialFolder {
    Home,
    Videos,
    Downloads,
    Music,
    Other,
}

pub fn special_folder(path: &Path) -> SpecialFolder {
    let is = |dir: Option<PathBuf>| dir.is_some_and(|d| d == path);
    if is(dirs::home_dir()) {
        SpecialFolder::Home
    } else if is(dirs::video_dir()) {
        SpecialFolder::Videos
    } else if is(dirs::download_dir()) {
        SpecialFolder::Downloads
    } else if is(dirs::audio_dir()) {
        SpecialFolder::Music
    } else {
        SpecialFolder::Other
    }
}

// ── Bookmarks (bookmarks.json, isti format kao GTK verzija) ─────────────────

fn bookmarks_path() -> PathBuf {
    AppSettings::config_dir().join("bookmarks.json")
}

/// (ime, putanja); prvo pokretanje: Music, Downloads, Home
pub fn load_bookmarks() -> Vec<(String, String)> {
    let saved = fs::read_to_string(bookmarks_path())
        .ok()
        .and_then(|c| serde_json::from_str::<Vec<(String, String)>>(&c).ok());
    saved.unwrap_or_else(|| {
        let defaults: Vec<(String, String)> = [
            ("Music", dirs::audio_dir()),
            ("Downloads", dirs::download_dir()),
            ("Home", dirs::home_dir()),
        ]
        .into_iter()
        .filter_map(|(name, dir)| dir.map(|d| (name.to_string(), d.to_string_lossy().to_string())))
        .collect();
        save_bookmarks(&defaults);
        defaults
    })
}

pub fn save_bookmarks(bookmarks: &[(String, String)]) {
    if let Ok(json) = serde_json::to_string_pretty(bookmarks) {
        let _ = fs::create_dir_all(AppSettings::config_dir());
        let _ = fs::write(bookmarks_path(), json);
    }
}

// ── Imena i operacije nad fajlovima ─────────────────────────────────────────

/// Windows ne dozvoljava ova imena (ni sa ekstenzijom: "con.txt")
const WINDOWS_RESERVED: &[&str] = &[
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8", "com9", "lpt1",
    "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// (može, poruka): novo ime u folderu `dir`; `current` = staro ime pri preimenovanju
pub fn validate_name(name: &str, current: Option<&str>, dir: &Path) -> (bool, Option<&'static str>) {
    if name.is_empty() || Some(name) == current {
        return (false, None);
    }
    if name == "." || name == ".." {
        return (false, Some("This name is reserved"));
    }
    if name.contains('/') || name.contains('\0') {
        return (false, Some("Names can't contain “/”"));
    }
    if cfg!(windows) {
        if name.chars().any(|c| matches!(c, '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')) {
            return (false, Some("Names can't contain \\ : * ? \" < > |"));
        }
        if name.ends_with(' ') || name.ends_with('.') {
            return (false, Some("Names can't end with a space or a dot"));
        }
        let stem = name.split('.').next().unwrap_or("").to_ascii_lowercase();
        if WINDOWS_RESERVED.contains(&stem.as_str()) {
            return (false, Some("This name is reserved by Windows"));
        }
    }
    if name.len() > 255 {
        return (false, Some("This name is too long"));
    }
    let target = dir.join(name);
    if target.exists() {
        // Promena samo velikih/malih slova na case-insensitive fajl sistemu
        let case_change = current.is_some_and(|c| c.to_lowercase() == name.to_lowercase());
        if !case_change {
            return (false, Some("A file or folder with this name already exists"));
        }
    }
    if name.starts_with('.') {
        return (true, Some("Names starting with “.” are hidden"));
    }
    (true, None)
}

/// "ime (1).flac", "ime (2).flac", ... (folderi: "Folder (1)")
pub fn unique_destination(path: &Path) -> PathBuf {
    if fs::symlink_metadata(path).is_err() {
        return path.to_path_buf();
    }
    let parent = path.parent().unwrap_or(Path::new("/"));
    let is_dir = path.is_dir();
    let name = display_name(path);
    let (stem, ext) = match (is_dir, name.rfind('.')) {
        (false, Some(i)) if i > 0 => (name[..i].to_string(), name[i..].to_string()),
        _ => (name.clone(), String::new()),
    };
    (1..)
        .map(|n| parent.join(format!("{} ({}){}", stem, n, ext)))
        .find(|p| fs::symlink_metadata(p).is_err())
        .unwrap()
}

pub fn display_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| path.display().to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipOp {
    Copy,
    Cut,
}

#[derive(Debug, Clone)]
pub enum PasteResult {
    Done(String),
    Skipped(String, &'static str),
    Failed(String, String),
}

/// Kopiraj / premesti sve izvore u `dest_dir` (zovi iz pozadinskog thread-a)
pub fn paste_items(sources: &[PathBuf], dest_dir: &Path, op: ClipOp) -> Vec<PasteResult> {
    sources
        .iter()
        .map(|src| {
            let name = display_name(src);
            if fs::symlink_metadata(src).is_err() {
                return PasteResult::Failed(name, "no longer exists".into());
            }
            if op == ClipOp::Cut && src.parent() == Some(dest_dir) {
                return PasteResult::Skipped(name, "is already in this folder");
            }
            if src.is_dir() && dest_dir.starts_with(src) {
                return PasteResult::Failed(name, "can't paste a folder into itself".into());
            }
            let dest = unique_destination(&dest_dir.join(src.file_name().unwrap_or_default()));
            let result = match op {
                ClipOp::Copy => copy_with_cleanup(src, &dest),
                ClipOp::Cut => move_path(src, &dest),
            };
            match result {
                Ok(()) => PasteResult::Done(display_name(&dest)),
                Err(e) => PasteResult::Failed(name, e.to_string()),
            }
        })
        .collect()
}

/// Kopija; ako ne uspe, ukloni nepotpun rezultat
fn copy_with_cleanup(src: &Path, dst: &Path) -> io::Result<()> {
    copy_recursive(src, dst).inspect_err(|_| {
        let _ = if dst.is_dir() { fs::remove_dir_all(dst) } else { fs::remove_file(dst) };
    })
}

fn copy_recursive(src: &Path, dst: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(src)?;
    if meta.file_type().is_symlink() {
        copy_symlink(src, dst)
    } else if meta.is_dir() {
        fs::create_dir(dst)?;
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            copy_recursive(&entry.path(), &dst.join(entry.file_name()))?;
        }
        Ok(())
    } else {
        fs::copy(src, dst).map(|_| ())
    }
}

#[cfg(unix)]
fn copy_symlink(src: &Path, dst: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(fs::read_link(src)?, dst)
}

/// Windows: link se kopira kao ono na šta pokazuje (pravljenje linka traži posebna prava)
#[cfg(not(unix))]
fn copy_symlink(src: &Path, dst: &Path) -> io::Result<()> {
    if src.is_dir() {
        copy_recursive(&fs::canonicalize(src)?, dst)
    } else {
        fs::copy(src, dst).map(|_| ())
    }
}

/// Premeštanje; između različitih diskova = kopija + brisanje izvora
fn move_path(src: &Path, dst: &Path) -> io::Result<()> {
    // EXDEV (Linux) / ERROR_NOT_SAME_DEVICE (Windows)
    const CROSS_DEVICE: i32 = if cfg!(windows) { 17 } else { 18 };
    match fs::rename(src, dst) {
        Err(e) if e.raw_os_error() == Some(CROSS_DEVICE) => {
            copy_with_cleanup(src, dst)?;
            if fs::symlink_metadata(src)?.is_dir() {
                fs::remove_dir_all(src)
            } else {
                fs::remove_file(src)
            }
        }
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        let dir = std::env::temp_dir();
        assert_eq!(validate_name("", None, &dir).0, false);
        assert_eq!(validate_name("..", None, &dir).0, false);
        assert_eq!(validate_name("a/b", None, &dir).0, false);
        assert!(validate_name("Novi folder flacsmith-test", None, &dir).0);
        if cfg!(windows) {
            assert_eq!(validate_name("con.txt", None, &dir).0, false);
            assert_eq!(validate_name("a:b", None, &dir).0, false);
            assert_eq!(validate_name("trailing.", None, &dir).0, false);
        }
    }

    #[test]
    fn listing_and_paste() {
        let dir = std::env::temp_dir().join(format!("flacsmith-browse-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("Sub")).unwrap();
        fs::write(dir.join("b10.flac"), b"x").unwrap();
        fs::write(dir.join("b2.flac"), b"x").unwrap();
        fs::write(dir.join("notes.txt"), b"x").unwrap();
        fs::write(dir.join("b2.cue"), b"x").unwrap();
        let names: Vec<String> = list_dir(&dir).unwrap().into_iter().map(|e| e.name).collect();
        assert_eq!(names, ["Sub", "b2.cue", "b2.flac", "b10.flac"]);

        let r = paste_items(&[dir.join("b2.flac")], &dir, ClipOp::Copy);
        assert!(matches!(&r[0], PasteResult::Done(n) if n == "b2 (1).flac"), "{r:?}");
        let r = paste_items(&[dir.join("b2 (1).flac")], &dir.join("Sub"), ClipOp::Cut);
        assert!(matches!(&r[0], PasteResult::Done(_)), "{r:?}");
        assert!(dir.join("Sub").join("b2 (1).flac").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sizes() {
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(706 * 1024 * 1024 + 400 * 1024), "706.4 MB");
    }
}
