//! Priprema konverzije "na mestu" (jedini tok): originali se premeštaju u
//! `Original/` pored sebe, izlaz ide u folder albuma (ili podfolder po albumu kad
//! folder deli više albuma). Isto u Linux i Windows verziji.

use crate::album::{Album, CoverSource};
use crate::models::{AudioFile, ConversionProfile};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Sve što konverzija i povratak albuma posle nje trebaju.
pub struct InPlacePlan {
    /// (numera sa putanjom u `Original/`, izlazni fajl)
    pub tasks: Vec<(AudioFile, PathBuf)>,
    /// Omot po id-u numere (slika sa diska ili izvučen embedovan omot).
    pub covers: HashMap<u64, PathBuf>,
    /// `Original/` folderi (brisanje posle konverzije, ako je uključeno).
    pub original_dirs: Vec<PathBuf>,
    /// Numere koje se ne konvertuju — vraćaju se u listu (album ostaje ceo).
    pub unconverted: Vec<PathBuf>,
    /// Izabran omot po albumu: (putanje numera albuma posle konverzije, slika) —
    /// posle reload-a ostaje nesačuvana izmena.
    pub pending_cover: Vec<(Vec<PathBuf>, PathBuf)>,
}

/// Priprema i premeštanje originala. `Err` = poruka za korisnika; tada ništa nije
/// pomereno (osim greške usred premeštanja, koja se takođe javlja).
pub fn prepare_in_place(
    album: &Album,
    selected: Vec<AudioFile>,
    profile: ConversionProfile,
) -> Result<InPlacePlan, String> {
    // Omot za izlaz, po albumu: fajl sa diska direktno; embedovan → temp fajl jednom
    // (ffmpeg bi sporo čitao ceo veliki FLAC za svaku numeru).
    let mut covers: HashMap<u64, PathBuf> = HashMap::new();
    for g in album.groups() {
        let path = match album.cover_of(g.id) {
            CoverSource::Staged(p) | CoverSource::Folder(p) => Some(p),
            CoverSource::Embedded(src) => AudioFile::read_embedded_cover(&src).and_then(|bytes| {
                let ext = if bytes.starts_with(&[0x89, b'P', b'N', b'G']) { "png" } else { "jpg" };
                let tmp = std::env::temp_dir().join(format!("flacsmith_cover_{}.{}", g.id, ext));
                std::fs::write(&tmp, &bytes).ok()?;
                Some(tmp)
            }),
            CoverSource::None => None,
        };
        if let Some(p) = path {
            covers.extend(g.ids.iter().map(|id| (*id, p.clone())));
        }
    }

    let ext = profile.output_extension();
    let mut roots: Vec<PathBuf> = Vec::new();
    for af in &selected {
        let parent = af.path.parent().unwrap_or(Path::new(".")).to_path_buf();
        if !roots.contains(&parent) {
            roots.push(parent);
        }
    }
    if roots.iter().any(|r| r.join("Original").exists()) {
        return Err("An 'Original' folder already exists — move or remove it before converting.".into());
    }

    // Više albuma u ISTOM folderu → svaki u svoj podfolder (po folderu, ne po listi).
    let separate_dirs: HashSet<PathBuf> = {
        let mut by_dir: HashMap<PathBuf, HashSet<u32>> = HashMap::new();
        for f in album.files() {
            if let (Some(dir), Some(g)) = (f.path.parent(), album.group_of(f.id)) {
                by_dir.entry(dir.to_path_buf()).or_default().insert(g);
            }
        }
        by_dir.into_iter().filter(|(_, g)| g.len() > 1).map(|(d, _)| d).collect()
    };
    let separate = |af: &AudioFile| af.path.parent().is_some_and(|d| separate_dirs.contains(d));

    // Izlaz ne sme da pregazi postojeći fajl (osim izvora) ni drugi izlaz.
    {
        let sources: HashSet<&Path> = selected.iter().map(|f| f.path.as_path()).collect();
        let mut outputs: HashSet<PathBuf> = HashSet::new();
        for af in &selected {
            let out = af.output_dir(separate(af)).join(format!("{}.{}", af.output_stem(), ext));
            let taken = (out.exists() && !sources.contains(out.as_path())) || !outputs.insert(out.clone());
            if taken {
                return Err(format!(
                    "“{}” already exists — move or rename it before converting.",
                    out.strip_prefix(af.path.parent().unwrap_or(Path::new("."))).unwrap_or(&out).display()
                ));
            }
        }
    }

    let selected_ids: HashSet<u64> = selected.iter().map(|f| f.id).collect();
    let unconverted: Vec<PathBuf> =
        album.files().iter().filter(|f| !selected_ids.contains(&f.id)).map(|f| f.path.clone()).collect();

    // Premesti originale (svaki fizički fajl jednom — CUE numere dele `path`).
    let mut moved: HashMap<PathBuf, PathBuf> = HashMap::new();
    let mut tasks: Vec<(AudioFile, PathBuf)> = Vec::new();
    for af in selected {
        let root = af.path.parent().unwrap_or(Path::new(".")).to_path_buf();
        let out_dir = af.output_dir(separate(&af));
        std::fs::create_dir_all(&out_dir).map_err(|e| format!("Failed to create {}: {}", out_dir.display(), e))?;
        let output = out_dir.join(format!("{}.{}", af.output_stem(), ext));
        let new_path = match moved.get(&af.path) {
            Some(p) => p.clone(),
            None => {
                let original_dir = root.join("Original");
                std::fs::create_dir_all(&original_dir)
                    .map_err(|e| format!("Failed to create Original folder: {}", e))?;
                let dest = original_dir.join(af.path.file_name().unwrap_or_default());
                std::fs::rename(&af.path, &dest).map_err(|e| format!("Failed to move original file: {}", e))?;
                // `.cue` iz kog je album razdvojen ide uz original (reload ne re-splituje).
                if let Some(cue_src) = af.cue_track.as_ref().and_then(|t| t.cue_path.clone()) {
                    if cue_src.is_file() {
                        if let Some(name) = cue_src.file_name() {
                            let _ = std::fs::rename(&cue_src, original_dir.join(name));
                        }
                    }
                }
                moved.insert(af.path.clone(), dest.clone());
                dest
            }
        };
        let mut moved_af = af;
        moved_af.path = new_path;
        tasks.push((moved_af, output));
    }

    // Izabran omot (po albumu) ide samo u konvertovane numere → posle reload-a ostaje
    // izmena za ostale; album se prepoznaje po putanjama numera.
    let outputs: HashMap<u64, PathBuf> = tasks.iter().map(|(f, out)| (f.id, out.clone())).collect();
    let pending_cover = album
        .groups()
        .into_iter()
        .filter_map(|g| match album.cover_of(g.id) {
            CoverSource::Staged(p) => {
                let paths = album
                    .files()
                    .iter()
                    .filter(|f| g.ids.contains(&f.id))
                    .map(|f| outputs.get(&f.id).cloned().unwrap_or_else(|| f.path.clone()))
                    .collect();
                Some((paths, p))
            }
            _ => None,
        })
        .collect();

    Ok(InPlacePlan {
        tasks,
        covers,
        original_dirs: roots.iter().map(|r| r.join("Original")).collect(),
        unconverted,
        pending_cover,
    })
}

/// Formati koji se nude: oni u kojima bar jedna numera već nije.
pub fn offered_formats(files: &[AudioFile]) -> Vec<ConversionProfile> {
    crate::models::conversion_profile::FORMATS
        .iter()
        .copied()
        .filter(|p| files.iter().any(|f| !p.already_in(f)))
        .collect()
}

/// Početni izbor: poslednji korišćen ako je ponuđen, inače prvi ponuđen.
pub fn initial_profile(last: ConversionProfile, offered: &[ConversionProfile]) -> ConversionProfile {
    if offered.iter().any(|p| p.same_format(&last)) {
        last
    } else {
        offered.first().copied().unwrap_or_default()
    }
}

/// Procena veličine izlaza (bajtova).
pub fn estimate_output(f: &AudioFile, profile: ConversionProfile) -> u64 {
    let secs = f.duration_ms() as f64 / 1000.0;
    if secs <= 0.0 {
        return f.file_size;
    }
    match profile {
        ConversionProfile::CdQualityFlac => {
            let raw_cd = secs * 176_400.0; // 16 bit × 2 kanala × 44.1 kHz
            let ratio = if f.codec == "FLAC" && f.bit_depth > 0 && f.sample_rate > 0 {
                let raw_src = secs * f.sample_rate as f64 * f.bit_depth as f64 / 8.0 * 2.0;
                (f.file_size as f64 / raw_src).clamp(0.3, 1.0)
            } else {
                0.6
            };
            (raw_cd * ratio) as u64
        }
        ConversionProfile::Mp3(kbps) | ConversionProfile::Opus(kbps) => (secs * kbps as f64 * 1000.0 / 8.0) as u64,
    }
}
