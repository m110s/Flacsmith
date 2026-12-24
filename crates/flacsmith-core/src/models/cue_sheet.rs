use std::path::{Path, PathBuf};

use crate::models::audio_file::is_audio_ext;

/// Jedna numera (pesma) iz CUE sheet-a.
#[derive(Debug, Clone)]
pub struct CueTrack {
    pub number: u32,
    pub title: String,
    pub performer: Option<String>,
    pub start_ms: u64,
    /// Kraj numere; `None` znači "do kraja fajla".
    pub end_ms: Option<u64>,
    /// Ime FILE-a iz CUE sheet-a kome ova numera pripada.
    pub file: Option<String>,
    /// Putanja `.cue` fajla iz kog numera potiče (postavlja `AudioFile::expand_cue`).
    /// Koristi se pri move-u originala u `Original/` (CUE može biti i u podfolderu).
    pub cue_path: Option<PathBuf>,
}

/// Parsirani CUE sheet — jedan album opisan jednim (ili više) audio fajlom.
#[derive(Debug, Clone)]
pub struct CueSheet {
    /// Album artist (top-level PERFORMER).
    pub performer: Option<String>,
    /// Album naslov (top-level TITLE).
    pub title: Option<String>,
    /// Imena FILE-ova kojima CUE referiše (redosled, bez duplikata).
    pub files: Vec<String>,
    pub tracks: Vec<CueTrack>,
    /// `REM DISCNUMBER n` / `REM TOTALDISCS n` (EAC i drugi ih ponekad upisuju).
    pub disc_number: Option<u32>,
    pub disc_total: Option<u32>,
}

impl CueSheet {
    /// Učitava i parsira CUE fajl sa diska, uz detekciju kodnog rasporeda
    /// (vidi `decode_cue_bytes`).
    pub fn from_path(path: &Path) -> Option<CueSheet> {
        let bytes = std::fs::read(path).ok()?;
        let cue_dir = path.parent().unwrap_or_else(|| Path::new("."));
        let text = decode_cue_bytes(&bytes, Some(cue_dir));
        Self::parse(&text)
    }

    /// Parsira CUE sadržaj.
    pub fn parse(text: &str) -> Option<CueSheet> {
        // UTF-8 BOM bi inače "zalepio" prvu ključnu reč (npr. "\u{FEFF}PERFORMER").
        let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);

        let mut performer = None;
        let mut title = None;
        let mut files: Vec<String> = Vec::new();
        let mut cur_file: Option<String> = None;
        let mut tracks: Vec<CueTrack> = Vec::new();
        let mut in_track = false;
        let mut disc_number = None;
        let mut disc_total = None;

        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() {
                continue;
            }

            let mut it = line.splitn(2, char::is_whitespace);
            let keyword = it.next().unwrap_or("").to_uppercase();
            let rest = it.next().unwrap_or("").trim();

            match keyword.as_str() {
                "FILE" => {
                    let name = unquote(rest);
                    if !name.is_empty() {
                        cur_file = Some(name.clone());
                        if !files.contains(&name) {
                            files.push(name);
                        }
                    }
                }
                "TRACK" => {
                    let number = rest
                        .split_whitespace()
                        .next()
                        .and_then(|n| n.parse::<u32>().ok())
                        .unwrap_or(tracks.len() as u32 + 1);
                    tracks.push(CueTrack {
                        number,
                        title: String::new(),
                        performer: None,
                        start_ms: 0,
                        end_ms: None,
                        file: cur_file.clone(),
                        cue_path: None,
                    });
                    in_track = true;
                }
                "TITLE" => {
                    let value = unquote(rest);
                    if in_track {
                        if let Some(t) = tracks.last_mut() {
                            t.title = value;
                        }
                    } else {
                        title = Some(value);
                    }
                }
                "PERFORMER" => {
                    let value = unquote(rest);
                    if in_track {
                        if let Some(t) = tracks.last_mut() {
                            t.performer = Some(value);
                        }
                    } else {
                        performer = Some(value);
                    }
                }
                "INDEX" => {
                    let mut parts = rest.split_whitespace();
                    let idx = parts.next().unwrap_or("");
                    let time = parts.next().unwrap_or("");
                    // INDEX 01 je stvarni početak numere (INDEX 00 je pregap — ignorišemo).
                    if idx == "01" {
                        if let (Some(t), Some(ms)) = (tracks.last_mut(), parse_cue_time(time)) {
                            t.start_ms = ms;
                        }
                    }
                }
                "REM" => {
                    // "REM DISCNUMBER 2", "REM DISCNUMBER 2/3", "REM TOTALDISCS 3"
                    let mut parts = rest.split_whitespace();
                    let key = parts.next().unwrap_or("").to_uppercase();
                    let val = parts.next().unwrap_or("").trim_matches('"');
                    let mut nums = val.split('/').map(|n| n.trim().parse::<u32>().ok());
                    match key.as_str() {
                        "DISCNUMBER" => {
                            disc_number = nums.next().flatten().filter(|n| *n > 0);
                            if let Some(t) = nums.next().flatten() {
                                disc_total = Some(t);
                            }
                        }
                        "TOTALDISCS" | "DISCTOTAL" => {
                            disc_total = nums.next().flatten().filter(|n| *n > 0);
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }

        if tracks.is_empty() {
            return None;
        }

        // Numere bez ispravnog naslova dobijaju fallback.
        for t in &mut tracks {
            if t.title.is_empty() {
                t.title = format!("Track {:02}", t.number);
            }
        }

        // Kraj svake numere = početak sledeće numere u ISTOM fajlu.
        for i in 0..tracks.len() {
            let file = tracks[i].file.clone();
            let next_start = tracks[i + 1..]
                .iter()
                .find(|t| t.file == file)
                .map(|t| t.start_ms);
            tracks[i].end_ms = next_start;
        }

        Some(CueSheet {
            disc_number,
            disc_total,
            performer,
            title,
            files,
            tracks,
        })
    }

    /// `true` ako CUE opisuje samo jedan audio fajl (tipičan "ceo album u jednom .flac").
    pub fn is_single_file(&self) -> bool {
        self.files.len() <= 1
    }
}

// ---------------------------------------------------------------------------
// Kodni raspored
// ---------------------------------------------------------------------------

/// Dekodira sirove bajtove CUE fajla u tekst.
///
/// Redosled:
/// 1. BOM (UTF-8 / UTF-16 LE / UTF-16 BE) — EAC ume da snimi i UTF-16;
/// 2. ispravan UTF-8;
/// 3. legacy Windows kodne strane (1250 → 1251 → 1252). Pobeđuje ona kod koje se
///    `FILE "…"` iz CUE-a poklapa sa stvarnim fajlom na disku (`cue_dir`), a zatim
///    ona sa najviše "smislenih" slova (`plausibility_score`). Kod nerešenog
///    rezultata prednost ima redosled (1250 — najčešći za ex-YU rip-ove).
pub fn decode_cue_bytes(bytes: &[u8], cue_dir: Option<&Path>) -> String {
    if let Some((enc, bom_len)) = encoding_rs::Encoding::for_bom(bytes) {
        let (text, _) = enc.decode_without_bom_handling(&bytes[bom_len..]);
        return text.into_owned();
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }

    let candidates = [
        encoding_rs::WINDOWS_1250,
        encoding_rs::WINDOWS_1251,
        encoding_rs::WINDOWS_1252,
    ];
    let mut best: Option<(i64, String)> = None;
    for enc in candidates {
        let (text, _) = enc.decode_without_bom_handling(bytes);
        let mut score = plausibility_score(&text);
        if let Some(dir) = cue_dir {
            if file_refs_exist(&text, dir) {
                score += 1_000;
            }
        }
        // Strogo `>`: kod izjednačenja ostaje raniji kandidat (redosled = prioritet).
        if best.as_ref().map_or(true, |(s, _)| score > *s) {
            best = Some((score, text.into_owned()));
        }
    }
    best.map(|(_, t)| t).unwrap_or_default()
}

/// `true` ako CUE ima bar jedan `FILE` i svaki se razrešava u fajl na disku
/// tačno po imenu (bez fallback-a na drugačiji stem) — znak da je dekodiranje ispravno.
fn file_refs_exist(text: &str, cue_dir: &Path) -> bool {
    let mut any = false;
    for raw in text.lines() {
        let line = raw.trim();
        let mut it = line.splitn(2, char::is_whitespace);
        if !it.next().unwrap_or("").eq_ignore_ascii_case("FILE") {
            continue;
        }
        let name = unquote(it.next().unwrap_or(""));
        if name.is_empty() {
            continue;
        }
        any = true;
        match resolve_file(cue_dir, &name) {
            Some(p) => {
                let wanted = file_stem_of(&name).to_lowercase();
                let got = p
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .map(|s| s.to_lowercase());
                if got.as_deref() != Some(wanted.as_str()) {
                    return false;
                }
            }
            None => return false,
        }
    }
    any
}

/// Heuristička ocena koliko dekodirani tekst liči na pravi tekst (a ne mojibake).
/// - kontrolni znakovi C1 / U+FFFD → velika kazna (nedefinisan bajt u toj kodnoj strani);
/// - reč koja meša latinicu i ćirilicu → kazna (tipičan 1250↔1251 mojibake);
/// - čista ćirilična reč → plus;
/// - latinična reč: ex-YU dijakritici (čćžšđ) +2, uobičajeni zapadni +1, retki −2;
///   reč sastavljena samo od ne-ASCII latiničnih slova → kazna.
fn plausibility_score(text: &str) -> i64 {
    let mut score = 0i64;
    for ch in text.chars() {
        if ch == '\u{FFFD}' || ('\u{80}'..='\u{9F}').contains(&ch) {
            score -= 20;
        }
    }
    for word in text.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty()) {
        let (mut ascii, mut ext, mut cyr, mut weight) = (0i64, 0i64, 0i64, 0i64);
        for ch in word.chars() {
            if ch.is_ascii_alphabetic() {
                ascii += 1;
            } else if ('\u{0400}'..='\u{04FF}').contains(&ch) {
                cyr += 1;
            } else {
                ext += 1;
                weight += letter_weight(ch);
            }
        }
        if cyr > 0 && ascii + ext > 0 {
            score -= 10;
        } else if cyr > 0 {
            score += cyr;
        } else if ext > 0 {
            if ascii == 0 && ext >= 2 {
                score -= 2 * ext;
            } else {
                score += weight;
            }
        }
    }
    score
}

fn letter_weight(ch: char) -> i64 {
    let lc = ch.to_lowercase().next().unwrap_or(ch);
    match lc {
        'č' | 'ć' | 'ž' | 'š' | 'đ' => 2,
        'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'é' | 'è' | 'ê' | 'ë' | 'í' | 'ì' | 'î' | 'ï'
        | 'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' | 'ú' | 'ù' | 'û' | 'ü' | 'ý' | 'ñ' | 'ç'
        | 'ß' => 1,
        _ => -2,
    }
}

// ---------------------------------------------------------------------------
// Pronalaženje CUE-a i razrešavanje FILE-a
// ---------------------------------------------------------------------------

/// Folderi koje nikad ne pretražujemo (rezultat/izvor in-place konverzije).
fn is_skipped_dir(name: &str) -> bool {
    name == "Converted" || name == "Original" || name.starts_with('.')
}

/// Svi `.cue` fajlovi (case-insensitive ekstenzija) u datom folderu, sortirani.
fn list_cues(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.is_file()
                        && p.extension()
                            .and_then(|e| e.to_str())
                            .map(|e| e.eq_ignore_ascii_case("cue"))
                            .unwrap_or(false)
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

/// Podfolderi (jedan nivo) datog foldera, bez `Original/`, `Converted/` i skrivenih.
fn list_subdirs(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.is_dir()
                        && p.file_name()
                            .and_then(|n| n.to_str())
                            .map(|n| !is_skipped_dir(n))
                            .unwrap_or(false)
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

/// Broj audio fajlova direktno u folderu.
fn count_audio_files(dir: &Path) -> usize {
    std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| {
                    let p = e.path();
                    p.is_file()
                        && p.extension()
                            .and_then(|x| x.to_str())
                            .map(|x| is_audio_ext(&x.to_lowercase()))
                            .unwrap_or(false)
                })
                .count()
        })
        .unwrap_or(0)
}

fn same_file(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

/// Traži single-file CUE za dati audio fajl (album u jednom `.flac`/`.wv`/`.ape`…).
///
/// Redosled:
/// 1. sibling istog imena (`album.flac` → `album.cue`, bilo koja veličina slova ekstenzije);
/// 2. bilo koji `.cue` u istom folderu ili u podfolderu jedan nivo niže (npr. `cue/`),
///    čiji se `FILE` razrešava baš u ovaj audio fajl;
/// 3. fallback: ako postoji tačno jedan kandidat, a u folderu je samo ovaj audio
///    fajl i `FILE` ne pokazuje na neki drugi postojeći fajl (preimenovan rip).
///
/// Vraća samo CUE koji opisuje jedan fajl (`is_single_file`).
pub fn find_cue_for_audio(audio: &Path) -> Option<(PathBuf, CueSheet)> {
    let parent = audio.parent()?;
    let stem = audio.file_stem()?.to_str()?;

    let mut candidates = list_cues(parent);
    for sub in list_subdirs(parent) {
        candidates.extend(list_cues(&sub));
    }
    if candidates.is_empty() {
        return None;
    }

    // 1) sibling istog imena — klasičan raspored, bez dodatne provere.
    if let Some(c) = candidates
        .iter()
        .find(|c| c.parent() == Some(parent) && c.file_stem().and_then(|s| s.to_str()) == Some(stem))
    {
        if let Some(sheet) = CueSheet::from_path(c) {
            if sheet.is_single_file() {
                return Some((c.clone(), sheet));
            }
        }
    }

    // 2) CUE čiji FILE pokazuje na ovaj audio fajl.
    let mut parsed: Vec<(PathBuf, CueSheet)> = Vec::new();
    for c in &candidates {
        let Some(sheet) = CueSheet::from_path(c) else { continue };
        if !sheet.is_single_file() {
            continue;
        }
        let cue_dir = c.parent().unwrap_or(parent);
        let resolved = sheet.files.first().and_then(|f| resolve_file(cue_dir, f));
        if resolved.as_deref().map(|r| same_file(r, audio)).unwrap_or(false) {
            return Some((c.clone(), sheet));
        }
        parsed.push((c.clone(), sheet));
    }

    // 3) Jedan CUE + jedan audio fajl u folderu (FILE ne pokazuje ni na šta drugo).
    if candidates.len() == 1 && parsed.len() == 1 && count_audio_files(parent) == 1 {
        let (c, sheet) = parsed.pop()?;
        let cue_dir = c.parent().unwrap_or(parent);
        let points_elsewhere = sheet
            .files
            .first()
            .and_then(|f| resolve_file(cue_dir, f))
            .is_some();
        if !points_elsewhere {
            return Some((c, sheet));
        }
    }

    None
}

/// Ime fajla bez putanje — FILE ponekad nosi Windows putanju (`..\Album.wav`).
fn base_name(file_name: &str) -> &str {
    file_name.rsplit(['/', '\\']).next().unwrap_or(file_name)
}

fn file_stem_of(file_name: &str) -> &str {
    let base = base_name(file_name);
    match base.rfind('.') {
        Some(i) if i > 0 => &base[..i],
        _ => base,
    }
}

/// Prioritet ekstenzije kad više fajlova deli isti stem (npr. `album.flac` + `album.ape`).
fn ext_priority(ext: &str) -> usize {
    const ORDER: [&str; 6] = ["flac", "wv", "ape", "wav", "aiff", "aif"];
    ORDER.iter().position(|e| *e == ext).unwrap_or(ORDER.len())
}

/// Razrešava ime FILE-a iz CUE-a u stvarnu putanju na disku.
///
/// Traži u folderu CUE-a, pa u folderu iznad (CUE u podfolderu `cue/`, audio pored).
/// Prvo tačno ime, pa audio fajl istog stem-a bez obzira na veličinu slova i
/// ekstenziju (CUE često referiše `.wav` iako je na disku `.flac`).
pub fn resolve_file(cue_dir: &Path, file_name: &str) -> Option<PathBuf> {
    let mut dirs: Vec<&Path> = vec![cue_dir];
    if let Some(p) = cue_dir.parent() {
        if !p.as_os_str().is_empty() {
            dirs.push(p);
        }
    }

    let normalized = file_name.replace('\\', "/");
    let direct = cue_dir.join(&normalized);
    if direct.is_file() {
        return Some(direct);
    }
    let base = base_name(file_name);
    for dir in &dirs {
        let p = dir.join(base);
        if p.is_file() {
            return Some(p);
        }
    }

    let stem_lc = file_stem_of(file_name).to_lowercase();
    for dir in &dirs {
        let Ok(rd) = std::fs::read_dir(dir) else { continue };
        let mut matches: Vec<(usize, PathBuf)> = rd
            .flatten()
            .map(|e| e.path())
            .filter_map(|p| {
                if !p.is_file() {
                    return None;
                }
                let ext = p.extension()?.to_str()?.to_lowercase();
                if !is_audio_ext(&ext) {
                    return None;
                }
                let s = p.file_stem()?.to_str()?.to_lowercase();
                (s == stem_lc).then(|| (ext_priority(&ext), p))
            })
            .collect();
        matches.sort();
        if let Some((_, p)) = matches.into_iter().next() {
            return Some(p);
        }
    }
    None
}

/// `MM:SS:FF` (FF = frejmovi, 75 po sekundi) → milisekunde.
fn parse_cue_time(s: &str) -> Option<u64> {
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() != 3 {
        return None;
    }
    let minutes: u64 = parts[0].trim().parse().ok()?;
    let seconds: u64 = parts[1].trim().parse().ok()?;
    let frames: u64 = parts[2].trim().parse().ok()?;
    Some((minutes * 60 + seconds) * 1000 + frames * 1000 / 75)
}

/// Izvlači vrednost između navodnika; ako ih nema, vraća ceo trim-ovani string.
fn unquote(s: &str) -> String {
    let t = s.trim();
    if let (Some(a), Some(b)) = (t.find('"'), t.rfind('"')) {
        if b > a {
            return t[a + 1..b].to_string();
        }
    }
    t.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rem_disc_number() {
        let cue = "REM DISCNUMBER 2/3\r\nTITLE \"A\"\r\nFILE \"a.wv\" WAVE\r\n  TRACK 01 AUDIO\r\n    INDEX 01 00:00:00\r\n";
        let s = CueSheet::parse(cue).unwrap();
        assert_eq!((s.disc_number, s.disc_total), (Some(2), Some(3)));
        let s = CueSheet::parse("REM TOTALDISCS 2\nREM DISCNUMBER 1\nTITLE \"A\"\nFILE \"a.wv\" WAVE\n  TRACK 01 AUDIO\n    INDEX 01 00:00:00\n").unwrap();
        assert_eq!((s.disc_number, s.disc_total), (Some(1), Some(2)));
    }

    #[test]
    fn parses_single_file_album() {
        let cue = r#"
PERFORMER "Pink Floyd"
TITLE "The Wall"
FILE "The Wall.flac" WAVE
  TRACK 01 AUDIO
    TITLE "In the Flesh?"
    INDEX 01 00:00:00
  TRACK 02 AUDIO
    TITLE "The Thin Ice"
    PERFORMER "Pink Floyd"
    INDEX 00 03:14:50
    INDEX 01 03:16:00
  TRACK 03 AUDIO
    TITLE "Another Brick"
    INDEX 01 05:53:33
"#;
        let sheet = CueSheet::parse(cue).expect("parse");
        assert_eq!(sheet.performer.as_deref(), Some("Pink Floyd"));
        assert_eq!(sheet.title.as_deref(), Some("The Wall"));
        assert!(sheet.is_single_file());
        assert_eq!(sheet.tracks.len(), 3);

        // INDEX 01 03:16:00 = (3*60+16)*1000 = 196000 ms (INDEX 00 se ignoriše)
        assert_eq!(sheet.tracks[1].start_ms, 196_000);
        // kraj numere 1 = start numere 2
        assert_eq!(sheet.tracks[0].end_ms, Some(196_000));
        // kraj numere 2 = start numere 3 = (5*60+53)*1000 + 33*1000/75
        assert_eq!(sheet.tracks[1].end_ms, Some(353_000 + 440));
        // poslednja numera nema kraj iz CUE-a
        assert_eq!(sheet.tracks[2].end_ms, None);
    }

    #[test]
    fn cue_time_frames() {
        // 75 frejmova = 1 sekunda
        assert_eq!(parse_cue_time("00:00:75"), Some(1000));
        assert_eq!(parse_cue_time("01:30:00"), Some(90_000));
    }

    // --- kodni raspored ---

    const SAMPLE: &str = "REM DATE 1986\r\nPERFORMER \"Đorđe Balašević\"\r\nTITLE \"Bezdan\"\r\nFILE \"Đorđe Balašević - Bezdan.wv\" WAVE\r\n  TRACK 01 AUDIO\r\n    TITLE \"Sve je otišlo u Honduras\"\r\n    INDEX 01 00:00:00\r\n  TRACK 02 AUDIO\r\n    TITLE \"Nema više benda kao Neoplanti\"\r\n    INDEX 01 03:53:00\r\n";

    #[test]
    fn decodes_windows_1250_serbian_latin() {
        let (bytes, _, _) = encoding_rs::WINDOWS_1250.encode(SAMPLE);
        assert!(std::str::from_utf8(&bytes).is_err());
        let text = decode_cue_bytes(&bytes, None);
        let sheet = CueSheet::parse(&text).expect("parse");
        assert_eq!(sheet.performer.as_deref(), Some("Đorđe Balašević"));
        assert_eq!(sheet.tracks[0].title, "Sve je otišlo u Honduras");
        assert_eq!(sheet.files[0], "Đorđe Balašević - Bezdan.wv");
    }

    #[test]
    fn decodes_windows_1251_serbian_cyrillic() {
        let src = "PERFORMER \"Ђорђе Балашевић\"\nTITLE \"Бездан\"\nFILE \"album.wav\" WAVE\n  TRACK 01 AUDIO\n    TITLE \"Све је отишло у Хондурас\"\n    INDEX 01 00:00:00\n";
        let (bytes, _, _) = encoding_rs::WINDOWS_1251.encode(src);
        let sheet = CueSheet::parse(&decode_cue_bytes(&bytes, None)).expect("parse");
        assert_eq!(sheet.performer.as_deref(), Some("Ђорђе Балашевић"));
        assert_eq!(sheet.tracks[0].title, "Све је отишло у Хондурас");
    }

    #[test]
    fn utf8_bom_does_not_break_first_line() {
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice("PERFORMER \"Đorđe\"\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n".as_bytes());
        let sheet = CueSheet::parse(&decode_cue_bytes(&bytes, None)).expect("parse");
        assert_eq!(sheet.performer.as_deref(), Some("Đorđe"));
    }

    #[test]
    fn decodes_utf16le_with_bom() {
        let src = "PERFORMER \"Đorđe Balašević\"\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n";
        let mut bytes = vec![0xFF, 0xFE];
        for u in src.encode_utf16() {
            bytes.extend_from_slice(&u.to_le_bytes());
        }
        let sheet = CueSheet::parse(&decode_cue_bytes(&bytes, None)).expect("parse");
        assert_eq!(sheet.performer.as_deref(), Some("Đorđe Balašević"));
    }

    // --- pronalaženje CUE-a na disku ---

    fn temp_album(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "flacsmith-cue-test-{}-{}",
            name,
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn finds_cue_in_subfolder_and_resolves_audio_in_parent() {
        let album = temp_album("subfolder");
        let audio = album.join("Đorđe Balašević - Bezdan.wv");
        std::fs::write(&audio, b"").unwrap();
        std::fs::create_dir_all(album.join("cue")).unwrap();
        let cue = album.join("cue").join("Đorđe Balašević - Bezdan.cue");
        let (bytes, _, _) = encoding_rs::WINDOWS_1250.encode(SAMPLE);
        std::fs::write(&cue, &bytes).unwrap();

        let (found, sheet) = find_cue_for_audio(&audio).expect("cue found");
        assert_eq!(found, cue);
        assert_eq!(sheet.performer.as_deref(), Some("Đorđe Balašević"));
        assert_eq!(
            resolve_file(&album.join("cue"), &sheet.files[0]).as_deref(),
            Some(audio.as_path())
        );
        let _ = std::fs::remove_dir_all(&album);
    }

    #[test]
    fn finds_differently_named_cue_in_same_folder() {
        let album = temp_album("samedir");
        let audio = album.join("CDImage.flac");
        std::fs::write(&audio, b"").unwrap();
        // CUE referiše .wav, a na disku je .flac istog imena.
        let cue = album.join("Album (1986).cue");
        std::fs::write(&cue, "FILE \"CDImage.wav\" WAVE\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n").unwrap();

        let (found, _) = find_cue_for_audio(&audio).expect("cue found");
        assert_eq!(found, cue);
        let _ = std::fs::remove_dir_all(&album);
    }

    #[test]
    fn ignores_cue_for_other_file() {
        let album = temp_album("other");
        std::fs::write(album.join("01 - A.flac"), b"").unwrap();
        std::fs::write(album.join("02 - B.flac"), b"").unwrap();
        std::fs::write(
            album.join("Image.cue"),
            "FILE \"Image.wav\" WAVE\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
        )
        .unwrap();
        assert!(find_cue_for_audio(&album.join("01 - A.flac")).is_none());
        let _ = std::fs::remove_dir_all(&album);
    }

    #[test]
    fn ignores_multi_file_cue_for_split_tracks() {
        let album = temp_album("multi");
        let a = album.join("01 - A.flac");
        std::fs::write(&a, b"").unwrap();
        std::fs::write(
            album.join("Album.cue"),
            "FILE \"01 - A.flac\" WAVE\nTRACK 01 AUDIO\nINDEX 01 00:00:00\nFILE \"02 - B.flac\" WAVE\nTRACK 02 AUDIO\nINDEX 01 00:00:00\n",
        )
        .unwrap();
        assert!(find_cue_for_audio(&a).is_none());
        let _ = std::fs::remove_dir_all(&album);
    }
}
