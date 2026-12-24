//! Rename Files: novo ime fajla iz tagova po obrascu, preimenovanje i vraćanje
//! imena iz vremena učitavanja (Reset Names).

use crate::models::AudioFile;
use std::path::{Path, PathBuf};

/// Obrasci u Rename Files (prvi je podrazumevan).
pub const RENAME_PATTERNS: &[&str] = &[
    "%n - %t",
    "%n. %t",
    "%n - %a - %t",
    "%n. %a - %t",
    "%t",
    "%d-%n - %t",
    "%d.%n. %t",
    "%d.%n. %a - %t",
];

pub const PATTERN_HELP: &str = "%n = track number  •  %t = title  •  %a = artist  •  %d = disc";

/// Primeni obrazac na jedan fajl i vrati novi stem (bez ekstenzije).
/// %n = broj numere (dve cifre), %t = naslov, %a = izvođač, %d = broj diska
pub fn apply_rename_pattern(pattern: &str, file: &AudioFile) -> String {
    let num = file.track_number.map(|n| format!("{:02}", n)).unwrap_or_default();
    let title = file.title.as_deref().unwrap_or("Unknown Title");
    let artist = file
        .artist
        .as_deref()
        .or(file.album_artist.as_deref())
        .unwrap_or("Unknown Artist");
    let disc = file.disc_number.map(|d| d.to_string()).unwrap_or_default();
    let result = pattern
        .replace("%n", &num)
        .replace("%t", title)
        .replace("%a", artist)
        .replace("%d", &disc);
    // Ukloni znakove koji su problematični u imenima fajlova.
    result
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            c => c,
        })
        .collect::<String>()
        .trim()
        .to_string()
}

/// Novo ime fajla (sa ekstenzijom).
pub fn new_file_name(pattern: &str, file: &AudioFile) -> String {
    let ext = file.path.extension().and_then(|e| e.to_str()).unwrap_or_default();
    format!("{}.{}", apply_rename_pattern(pattern, file), ext)
}

/// Ishod preimenovanja: broj preimenovanih, broj grešaka, putanje fajlova posle.
pub struct RenameOutcome {
    pub renamed: u32,
    pub errors: u32,
    pub paths: Vec<PathBuf>,
}

impl RenameOutcome {
    pub fn message(&self, verb: &str) -> String {
        if self.errors == 0 {
            format!("{verb} {} file(s)", self.renamed)
        } else {
            format!("{verb} {}, {} error(s)", self.renamed, self.errors)
        }
    }
}

/// Preimenuje sve fajlove po obrascu (preskače one čije se ime ne menja).
pub fn rename_files(files: &[AudioFile], pattern: &str) -> RenameOutcome {
    let mut out = RenameOutcome { renamed: 0, errors: 0, paths: Vec::new() };
    for file in files {
        let new_path = file.path.with_file_name(new_file_name(pattern, file));
        if new_path != file.path {
            match std::fs::rename(&file.path, &new_path) {
                Ok(_) => out.renamed += 1,
                Err(e) => {
                    eprintln!("Rename error {}: {}", file.path.display(), e);
                    out.errors += 1;
                }
            }
        }
    }
    out.paths = files
        .iter()
        .map(|f| f.path.with_file_name(new_file_name(pattern, f)))
        .filter(|p| p.exists())
        .collect();
    out
}

/// Vraća imena iz vremena učitavanja (`originals`, istim redom kao `current`).
/// `None` kad nema šta da se vrati (drugi broj fajlova).
pub fn reset_names(current: &[PathBuf], originals: &[PathBuf]) -> Option<RenameOutcome> {
    if originals.is_empty() || originals.len() != current.len() {
        return None;
    }
    let mut out = RenameOutcome { renamed: 0, errors: 0, paths: originals.to_vec() };
    for (cur, orig) in current.iter().zip(originals) {
        if cur == orig || !cur.exists() {
            continue;
        }
        match std::fs::rename(cur, orig) {
            Ok(_) => out.renamed += 1,
            Err(e) => {
                eprintln!("Reset name error {}: {}", cur.display(), e);
                out.errors += 1;
            }
        }
    }
    Some(out)
}

/// Da li se imena razlikuju od onih pri učitavanju (Restore Original Names aktivno).
pub fn names_differ(current: &[&Path], originals: &[PathBuf]) -> bool {
    originals.len() == current.len() && current.iter().zip(originals).any(|(c, o)| *c != o.as_path())
}
