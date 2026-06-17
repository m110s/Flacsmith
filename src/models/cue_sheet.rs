use std::path::{Path, PathBuf};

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
}

impl CueSheet {
    /// Učitava i parsira CUE fajl sa diska. Pokušava UTF-8, pa lossy fallback.
    pub fn from_path(path: &Path) -> Option<CueSheet> {
        let bytes = std::fs::read(path).ok()?;
        let text = match String::from_utf8(bytes) {
            Ok(s) => s,
            Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
        };
        Self::parse(&text)
    }

    /// Parsira CUE sadržaj.
    pub fn parse(text: &str) -> Option<CueSheet> {
        let mut performer = None;
        let mut title = None;
        let mut files: Vec<String> = Vec::new();
        let mut cur_file: Option<String> = None;
        let mut tracks: Vec<CueTrack> = Vec::new();
        let mut in_track = false;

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

/// Traži CUE fajl za dati FLAC: prvo sibling sa istim imenom (`album.flac` → `album.cue`).
pub fn find_cue_for_flac(flac: &Path) -> Option<PathBuf> {
    let parent = flac.parent()?;
    let stem = flac.file_stem()?.to_str()?;

    // album.flac → album.cue / album.CUE
    for ext in ["cue", "CUE", "Cue"] {
        let candidate = parent.join(format!("{}.{}", stem, ext));
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Razrešava ime FILE-a iz CUE-a u stvarnu putanju na disku.
/// Pokušava tačno ime, pa isti stem sa .flac ekstenzijom u istom folderu.
pub fn resolve_file(cue_dir: &Path, file_name: &str) -> Option<PathBuf> {
    let direct = cue_dir.join(file_name);
    if direct.is_file() {
        return Some(direct);
    }
    // CUE često referiše .wav iako na disku postoji .flac istog imena.
    let stem = Path::new(file_name).file_stem()?.to_str()?;
    for ext in ["flac", "wav", "ape", "wv"] {
        let candidate = cue_dir.join(format!("{}.{}", stem, ext));
        if candidate.is_file() {
            return Some(candidate);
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
}
