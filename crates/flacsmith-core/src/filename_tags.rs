//! Tagovi iz imena fajlova (bez UI-ja): obrasci ("%n - %t"…), auto-detect i plan
//! izmena koji koriste i pregled i Apply u Tags from Filenames dijalogu.

use crate::models::AudioFile;

/// Parsed tag data extracted from a filename stem.
#[derive(Debug, Default, Clone)]
pub struct FilenameTagResult {
    pub disc_number: Option<u32>,
    pub track_number: Option<u32>,
    pub artist: Option<String>,
    pub title: Option<String>,
}

/// Obrasci imena fajlova za "Tags from Filenames" (prvi = auto-detect).
pub const FILENAME_PATTERNS: &[&str] = &[
    "Auto-detect",
    "%n_%t",
    "%n - %t",
    "%n. %t",
    "%n %t",
    "%a - %t",
    "%n - %a - %t",
    "%n_%a_%t",
    "%t",
    "%d-%n - %t",
    "%d.%n. %t",
];

/// Objašnjenje obrazaca.
pub const FILENAME_PATTERN_HELP: &str =
    "%n = track number  •  %t = title  •  %a = artist  •  %d = disc. Auto-detect tries common formats.";

/// Pokušava da parsira disc, track, artist i title iz stem-a fajla.
/// Testira obrasce od najspecifičnijeg ka najopštijem.
pub fn parse_filename_tags(stem: &str) -> FilenameTagResult {
    let s = stem.trim();

    // Pomoćna: pokušaj parse u32 od stringa koji može imati vodeće nule.
    fn to_u32(s: &str) -> Option<u32> {
        s.trim().parse().ok()
    }

    // d.n. a - t  →  "1.01. Artist - Title"
    if let Some(rest) = try_disc_track_dot(s) {
        if let Some((disc, track, remainder)) = rest {
            if let Some((artist, title)) = split_artist_title(remainder) {
                return FilenameTagResult { disc_number: Some(disc), track_number: Some(track), artist: Some(artist), title: Some(title) };
            }
            // d.n. t  →  "1.01. Title"
            return FilenameTagResult { disc_number: Some(disc), track_number: Some(track), title: Some(remainder.to_string()), ..Default::default() };
        }
    }

    // d-n - a - t  →  "1-01 - Artist - Title"
    if let Some((disc, track, remainder)) = try_disc_track_dash(s) {
        if let Some((artist, title)) = split_artist_title(remainder) {
            return FilenameTagResult { disc_number: Some(disc), track_number: Some(track), artist: Some(artist), title: Some(title) };
        }
        // d-n - t
        return FilenameTagResult { disc_number: Some(disc), track_number: Some(track), title: Some(remainder.to_string()), ..Default::default() };
    }

    // n - a - t  →  "01 - Artist - Title"
    // n. a - t   →  "01. Artist - Title"
    if let Some((track_str, remainder)) = try_track_prefix(s) {
        if let Some(track) = to_u32(track_str) {
            if let Some((artist, title)) = split_artist_title(remainder) {
                return FilenameTagResult { track_number: Some(track), artist: Some(artist), title: Some(title), ..Default::default() };
            }
            // n - t / n. t
            return FilenameTagResult { track_number: Some(track), title: Some(remainder.to_string()), ..Default::default() };
        }
    }

    // Samo naslov
    FilenameTagResult { title: Some(s.to_string()), ..Default::default() }
}

/// Šta Tags from Filenames radi za jednu numeru.
#[derive(Debug, Clone, Default)]
pub struct NamePlan {
    pub id: u64,
    pub filename: String,
    /// Polja koja se postavljaju (samo ona koja se stvarno menjaju).
    pub set: FilenameTagResult,
    /// Opis izmena za pregled ("title: Staro → Novo").
    pub changes: Vec<String>,
    /// Izmene koje "Only Fill Empty Tags" zadržava (polje već ima vrednost).
    pub blocked: Vec<String>,
}

/// Plan popunjavanja tagova iz imena fajlova — isti za pregled i za Apply.
/// Vrednost jednaka postojećoj nije izmena; sa `only_empty` popunjena polja ostaju.
pub fn plan_from_filenames(files: &[AudioFile], pattern: &str, only_empty: bool) -> Vec<NamePlan> {
    fn text(o: &Option<String>) -> Option<String> {
        o.as_ref().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
    }
    fn describe(field: &str, old: Option<String>, new: &str) -> String {
        match old {
            Some(o) => format!("{field}: {o} → {new}"),
            None => format!("{field}: {new}"),
        }
    }
    files
        .iter()
        .filter(|f| f.cue_track.is_none())
        .map(|f| {
            let stem = f.path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            let parsed = parse_filename_for(pattern, stem);
            let mut plan = NamePlan { id: f.id, filename: f.filename.clone(), ..Default::default() };
            let mut consider = |field: &str, old: Option<String>, new: Option<String>| -> bool {
                let Some(new) = new else { return false };
                if old.as_deref() == Some(new.as_str()) {
                    return false;
                }
                if only_empty && old.is_some() {
                    plan.blocked.push(describe(field, old, &new));
                    return false;
                }
                plan.changes.push(describe(field, old, &new));
                true
            };
            let num = |n: Option<u32>| n.map(|n| n.to_string());
            if consider("disc", num(f.disc_number), num(parsed.disc_number)) {
                plan.set.disc_number = parsed.disc_number;
            }
            if consider("track", num(f.track_number), num(parsed.track_number)) {
                plan.set.track_number = parsed.track_number;
            }
            if consider("artist", text(&f.artist), text(&parsed.artist)) {
                plan.set.artist = text(&parsed.artist);
            }
            if consider("title", text(&f.title), text(&parsed.title)) {
                plan.set.title = text(&parsed.title);
            }
            plan
        })
        .collect()
}

/// Parsiraj stem prema izabranom obrascu. "Auto-detect" koristi heuristiku;
/// inače se primenjuje konkretan pattern (npr. "%n_%t").
pub fn parse_filename_for(pattern_label: &str, stem: &str) -> FilenameTagResult {
    if pattern_label == "Auto-detect" {
        parse_filename_tags(stem)
    } else {
        parse_with_pattern(pattern_label, stem).unwrap_or_default()
    }
}

/// Token u obrascu imena fajla.
pub enum PatTok {
    /// `%n` (track) ili `%d` (disc) — cifre.
    Num(char),
    /// `%t` (title) ili `%a` (artist) — tekst.
    Txt(char),
    /// Literalni razdvajač (npr. "_", " - ", ". ").
    Lit(String),
}

/// Razloži pattern string na niz tokena (placeholderi + literali).
pub fn tokenize_pattern(pattern: &str) -> Vec<PatTok> {
    let mut toks = Vec::new();
    let mut lit = String::new();
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '%' {
            match chars.peek() {
                Some('n') | Some('d') => {
                    if !lit.is_empty() {
                        toks.push(PatTok::Lit(std::mem::take(&mut lit)));
                    }
                    toks.push(PatTok::Num(*chars.peek().unwrap()));
                    chars.next();
                }
                Some('t') | Some('a') => {
                    if !lit.is_empty() {
                        toks.push(PatTok::Lit(std::mem::take(&mut lit)));
                    }
                    toks.push(PatTok::Txt(*chars.peek().unwrap()));
                    chars.next();
                }
                _ => lit.push(c),
            }
        } else {
            lit.push(c);
        }
    }
    if !lit.is_empty() {
        toks.push(PatTok::Lit(lit));
    }
    toks
}

/// Pokušaj da parsiraš stem prema eksplicitnom obrascu. Vraća None ako ne odgovara.
/// `%n`/`%d` = cifre; `%a`/`%t` = tekst do sledećeg literalnog razdvajača (ili do kraja).
pub fn parse_with_pattern(pattern: &str, stem: &str) -> Option<FilenameTagResult> {
    let toks = tokenize_pattern(pattern);
    let mut res = FilenameTagResult::default();
    let mut rest = stem.trim();

    for i in 0..toks.len() {
        match &toks[i] {
            PatTok::Lit(s) => {
                rest = rest.strip_prefix(s.as_str())?;
            }
            PatTok::Num(kind) => {
                let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
                if digits.is_empty() {
                    return None;
                }
                rest = &rest[digits.len()..];
                let val: u32 = digits.parse().ok()?;
                match kind {
                    'n' => res.track_number = Some(val),
                    'd' => res.disc_number = Some(val),
                    _ => {}
                }
            }
            PatTok::Txt(kind) => {
                // Granica je sledeći literal (prva pojava), inače kraj stringa.
                let end = match toks.get(i + 1) {
                    Some(PatTok::Lit(next)) => rest.find(next.as_str())?,
                    _ => rest.len(),
                };
                let val = rest[..end].trim().to_string();
                if val.is_empty() {
                    return None;
                }
                rest = &rest[end..];
                match kind {
                    't' => res.title = Some(val),
                    'a' => res.artist = Some(val),
                    _ => {}
                }
            }
        }
    }

    Some(res)
}

/// `1.01. remainder` → Some((1, 1, "remainder"))
pub fn try_disc_track_dot(s: &str) -> Option<Option<(u32, u32, &str)>> {
    // Format: D.NN. remainder  (D = 1-2 cifre, NN = 1-3 cifre, tačka, razmak)
    let mut iter = s.splitn(2, '.');
    let disc_str = iter.next()?.trim();
    let rest = iter.next()?;
    let disc: u32 = disc_str.parse().ok()?;

    let mut iter2 = rest.splitn(2, '.');
    let track_str = iter2.next()?.trim();
    let remainder = iter2.next()?.trim();
    let track: u32 = track_str.parse().ok()?;

    Some(Some((disc, track, remainder)))
}

/// `1-01 - remainder` → Some((1, 1, "remainder"))
pub fn try_disc_track_dash(s: &str) -> Option<(u32, u32, &str)> {
    // Format: D-NN - remainder
    let (left, remainder) = s.split_once(" - ")?;
    let (disc_str, track_str) = left.split_once('-')?;
    let disc: u32 = disc_str.trim().parse().ok()?;
    let track: u32 = track_str.trim().parse().ok()?;
    Some((disc, track, remainder.trim()))
}

/// `01 - remainder`, `01. remainder`, `01_remainder` ili `01 remainder`
/// → Some(("01", "remainder"))
pub fn try_track_prefix(s: &str) -> Option<(&str, &str)> {
    // Format: NN - rest  ili  NN. rest
    if let Some((left, right)) = s.split_once(" - ") {
        let left = left.trim();
        if left.chars().all(|c| c.is_ascii_digit()) && !left.is_empty() {
            return Some((left, right.trim()));
        }
    }
    if let Some((left, right)) = s.split_once(". ") {
        let left = left.trim();
        if left.chars().all(|c| c.is_ascii_digit()) && !left.is_empty() {
            return Some((left, right.trim()));
        }
    }
    // NN_rest ili NN rest (donja crta / razmak bez crtice) — vodeće cifre = broj.
    let digits: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
    if !digits.is_empty() && digits.len() < s.len() {
        let rest = &s[digits.len()..];
        if let Some(after) = rest.strip_prefix('_').or_else(|| rest.strip_prefix(' ')) {
            let after = after.trim();
            if !after.is_empty() {
                return Some((&s[..digits.len()], after));
            }
        }
    }
    None
}

/// `"Artist - Title"` → Some(("Artist", "Title")), None ako nema " - ".
pub fn split_artist_title(s: &str) -> Option<(String, String)> {
    let (artist, title) = s.split_once(" - ")?;
    Some((artist.trim().to_string(), title.trim().to_string()))
}

#[cfg(test)]
mod name_plan_tests {
    use super::*;
    use std::path::PathBuf;

    fn track(name: &str, n: u32, title: Option<&str>) -> AudioFile {
        let path = PathBuf::from(format!("/nonexistent/album/{name}"));
        AudioFile {
            id: n as u64 + 9_000_000,
            filename: name.into(),
            path,
            sample_rate: 44100,
            bit_depth: 16,
            bitrate_kbps: None,
            codec: "FLAC".into(),
            lossless: true,
            file_size: 1,
            total_ms: 1000,
            title: title.map(Into::into),
            track_number: Some(n),
            artist: None,
            album: None,
            album_artist: None,
            year: None,
            genre: None,
            total_tracks: None,
            disc_number: None,
            disc_total: None,
            compilation: false,
            has_embedded_cover: false,
            cue_track: None,
        }
    }

    #[test]
    fn disc_from_folder_survives_tags_from_filenames() {
        // Fajl bez tagova u CD2/ (disk 2 iz foldera), ime bez broja diska:
        // Tags from Filenames popuni broj numere i naslov, a disk ne dira.
        let mut f = track("01 Prica o Vasi Ladackom.flac", 1, None);
        f.track_number = None;
        f.disc_number = Some(2);
        f.disc_total = Some(2);
        for only_empty in [true, false] {
            let plan = &plan_from_filenames(std::slice::from_ref(&f), "Auto-detect", only_empty)[0];
            assert_eq!(plan.set.track_number, Some(1));
            assert_eq!(plan.set.title.as_deref(), Some("Prica o Vasi Ladackom"));
            assert_eq!(plan.set.disc_number, None, "disk ostaje iz foldera");
            assert!(!plan.changes.iter().any(|c| c.contains("disc")));
        }
    }

    #[test]
    fn wrong_titles_are_kept_with_only_empty_and_replaced_without() {
        let files = vec![
            track("01 - Total Eclipse of the Heart.flac", 1, Some("It's a Heartache")),
            track("02 - Holding Out for a Hero.flac", 2, None),
            track("03 - Here She Comes.flac", 3, Some("Here She Comes")),
        ];
        let on = plan_from_filenames(&files, "Auto-detect", true);
        assert!(on[0].changes.is_empty());
        assert_eq!(on[0].blocked, vec!["title: It's a Heartache → Total Eclipse of the Heart"]);
        assert_eq!(on[1].changes, vec!["title: Holding Out for a Hero"]);
        // Ista vrednost nije izmena.
        assert!(on[2].changes.is_empty() && on[2].blocked.is_empty());

        let off = plan_from_filenames(&files, "Auto-detect", false);
        assert_eq!(off[0].set.title.as_deref(), Some("Total Eclipse of the Heart"));
        assert_eq!(off.iter().filter(|p| !p.changes.is_empty()).count(), 2);
    }
}
