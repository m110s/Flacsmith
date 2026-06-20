use crate::models::cue_sheet::{self, CueSheet, CueTrack};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Jedinstveni ID po redu — neophodan jer kod CUE albuma više redova deli istu putanju.
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

fn next_id() -> u64 {
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

/// Metapodaci pročitani iz FLAC fajla (StreamInfo + vorbis komentari + cover).
#[derive(Debug, Clone, Default)]
pub struct FlacMeta {
    pub sample_rate: u32,
    pub bit_depth: u8,
    pub total_ms: u64,
    pub has_cover: bool,
    pub title: Option<String>,
    pub track_number: Option<u32>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub year: Option<String>,
    pub genre: Option<String>,
    /// Ukupan broj numera na albumu (vorbis TRACKTOTAL).
    pub total_tracks: Option<u32>,
    /// Broj diska (vorbis DISCNUMBER).
    pub disc_number: Option<u32>,
    /// Ukupan broj diskova (vorbis DISCTOTAL/TOTALDISCS).
    pub disc_total: Option<u32>,
    /// `true` ako je album kompilacija (vorbis COMPILATION=1).
    pub compilation: bool,
}

#[derive(Debug, Clone)]
pub struct AudioFile {
    /// Jedinstveni ID ovog reda (CUE numere dele istu `path`).
    pub id: u64,
    pub path: PathBuf,
    pub filename: String,
    pub sample_rate: u32,
    pub bit_depth: u8,
    /// Veličina fajla; za CUE numeru je procena srazmerna trajanju.
    pub file_size: u64,
    /// Trajanje izvornog fajla u ms (0 ako nepoznato).
    pub total_ms: u64,
    pub selected: bool,
    /// Naziv pesme (vorbis TITLE); za CUE je sheet naslov numere.
    pub title: Option<String>,
    /// Redni broj (vorbis TRACKNUMBER); za CUE je broj numere.
    pub track_number: Option<u32>,
    pub artist: Option<String>,
    pub album: Option<String>,
    /// Album artist (vorbis ALBUMARTIST); za CUE je sheet PERFORMER.
    pub album_artist: Option<String>,
    /// Godina (vorbis DATE).
    pub year: Option<String>,
    /// Žanr (vorbis GENRE).
    pub genre: Option<String>,
    /// Ukupan broj numera na albumu (vorbis TRACKTOTAL) — daje "N/Ukupno" prikaz.
    pub total_tracks: Option<u32>,
    /// Broj diska (vorbis DISCNUMBER); za multi-disc album.
    pub disc_number: Option<u32>,
    /// Ukupan broj diskova (vorbis DISCTOTAL/TOTALDISCS).
    pub disc_total: Option<u32>,
    /// `true` ako je album kompilacija (vorbis COMPILATION=1) — Various Artists.
    pub compilation: bool,
    /// `true` ako izvorni FLAC sadrži embedovan cover (PICTURE blok).
    pub has_embedded_cover: bool,
    /// Prisutno ako je ovaj red jedna numera iz CUE albuma.
    pub cue_track: Option<CueTrack>,
}

impl AudioFile {
    pub fn new(path: PathBuf) -> Option<Self> {
        let filename = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("Unknown")
            .to_string();

        let file_size = std::fs::metadata(&path).ok()?.len();
        let meta = Self::read_flac_metadata(&path)?;

        Some(AudioFile {
            id: next_id(),
            path,
            filename,
            sample_rate: meta.sample_rate,
            bit_depth: meta.bit_depth,
            file_size,
            total_ms: meta.total_ms,
            selected: true,
            title: meta.title,
            track_number: meta.track_number,
            artist: meta.artist,
            album: meta.album,
            album_artist: meta.album_artist,
            year: meta.year,
            genre: meta.genre,
            total_tracks: meta.total_tracks,
            disc_number: meta.disc_number,
            disc_total: meta.disc_total,
            compilation: meta.compilation,
            has_embedded_cover: meta.has_cover,
            cue_track: None,
        })
    }

    /// Sakuplja jedan ili više `AudioFile`-ova iz date putanje:
    /// - `.cue`  → razdvaja na pojedinačne numere
    /// - `.flac` → ako postoji sibling `.cue` (jedan fajl album) razdvaja, inače jedna pesma
    pub fn collect_from_path(path: PathBuf) -> Vec<AudioFile> {
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_lowercase());

        match ext.as_deref() {
            Some("cue") => {
                if let Some(sheet) = CueSheet::from_path(&path) {
                    let tracks = Self::expand_cue(&path, &sheet, None);
                    if !tracks.is_empty() {
                        return tracks;
                    }
                }
                Vec::new()
            }
            Some("flac") => {
                // Tražimo sibling CUE (album.flac → album.cue). Samo single-file CUE
                // se automatski širi; multi-disc CUE korisnik dodaje direktno (.cue).
                if let Some(cue_path) = cue_sheet::find_cue_for_flac(&path) {
                    if let Some(sheet) = CueSheet::from_path(&cue_path) {
                        if sheet.is_single_file() {
                            let tracks = Self::expand_cue(&cue_path, &sheet, Some(&path));
                            if !tracks.is_empty() {
                                return tracks;
                            }
                        }
                    }
                }
                Self::new(path).into_iter().collect()
            }
            _ => Vec::new(),
        }
    }

    /// Pravi po jedan `AudioFile` za svaku numeru CUE sheet-a.
    /// `forced_source` se koristi za single-file CUE (stvarni .flac koji je korisnik dodao).
    fn expand_cue(cue_path: &Path, sheet: &CueSheet, forced_source: Option<&Path>) -> Vec<AudioFile> {
        let cue_dir = cue_path.parent().unwrap_or_else(|| Path::new("."));
        let single = sheet.is_single_file();

        // Keširamo metapodatke po izvornom fajlu (single-file CUE → čitamo jednom).
        let mut meta_cache: HashMap<PathBuf, (FlacMeta, u64)> = HashMap::new();
        let mut result = Vec::new();

        for track in &sheet.tracks {
            // Razrešavanje izvornog fajla za ovu numeru.
            let source = if single {
                match forced_source {
                    Some(p) => p.to_path_buf(),
                    None => match &track.file {
                        Some(f) => match cue_sheet::resolve_file(cue_dir, f) {
                            Some(p) => p,
                            None => continue,
                        },
                        None => continue,
                    },
                }
            } else {
                match &track.file {
                    Some(f) => match cue_sheet::resolve_file(cue_dir, f) {
                        Some(p) => p,
                        None => continue,
                    },
                    None => continue,
                }
            };

            // Metapodaci izvornog fajla.
            let (meta, file_size) = match meta_cache.get(&source) {
                Some(m) => m.clone(),
                None => {
                    let file_size = std::fs::metadata(&source).map(|m| m.len()).unwrap_or(0);
                    let meta = Self::read_flac_metadata(&source).unwrap_or_default();
                    let entry = (meta, file_size);
                    meta_cache.insert(source.clone(), entry.clone());
                    entry
                }
            };
            let total_ms = meta.total_ms;

            // Kraj poslednje numere: ako CUE ne zna, idemo do kraja fajla.
            let end_ms = track.end_ms.or(if total_ms > 0 { Some(total_ms) } else { None });

            // Procena veličine numere srazmerno trajanju (za info panel).
            let track_size = match (end_ms, total_ms) {
                (Some(end), total) if total > 0 => {
                    let dur = end.saturating_sub(track.start_ms);
                    ((file_size as u128 * dur as u128) / total as u128) as u64
                }
                _ => 0,
            };

            let mut cue_track = track.clone();
            cue_track.end_ms = end_ms;

            let filename = source
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("Unknown")
                .to_string();

            result.push(AudioFile {
                id: next_id(),
                path: source,
                filename,
                sample_rate: meta.sample_rate,
                bit_depth: meta.bit_depth,
                file_size: track_size,
                total_ms,
                selected: true,
                title: Some(track.title.clone()),
                track_number: Some(track.number),
                artist: track.performer.clone().or_else(|| sheet.performer.clone()),
                album: sheet.title.clone(),
                // Album artist iz CUE PERFORMER-a; godina/žanr iz tagova FLAC-a.
                album_artist: sheet.performer.clone().or_else(|| meta.album_artist.clone()),
                year: meta.year.clone(),
                genre: meta.genre.clone(),
                // CUE: ukupan broj numera je broj numera u sheet-u.
                total_tracks: Some(sheet.tracks.len() as u32),
                // Disc info iz tagova izvornog FLAC-a (CUE sheet ih retko nosi).
                disc_number: meta.disc_number,
                disc_total: meta.disc_total,
                compilation: meta.compilation,
                has_embedded_cover: meta.has_cover,
                cue_track: Some(cue_track),
            });
        }

        result
    }

    fn read_flac_metadata(path: &PathBuf) -> Option<FlacMeta> {
        let tag = metaflac::Tag::read_from_path(path).ok()?;

        let streaminfo = tag.get_streaminfo()?;
        let sample_rate = streaminfo.sample_rate;
        let bit_depth = streaminfo.bits_per_sample as u8;
        let total_ms = if sample_rate > 0 {
            streaminfo.total_samples * 1000 / sample_rate as u64
        } else {
            0
        };

        let has_cover = tag.pictures().next().is_some();

        let mut meta = FlacMeta {
            sample_rate,
            bit_depth,
            total_ms,
            has_cover,
            ..Default::default()
        };

        if let Some(vorbis) = tag.vorbis_comments() {
            let first = |key: &str| {
                vorbis
                    .get(key)
                    .and_then(|v| v.first())
                    .map(|s| s.to_string())
            };
            meta.title = first("TITLE");
            // TRACKNUMBER može biti "3", "03" ili "3/12" — uzimamo deo pre '/'.
            meta.track_number = first("TRACKNUMBER")
                .and_then(|s| s.split('/').next().unwrap_or("").trim().parse::<u32>().ok());
            // TRACKTOTAL/TOTALTRACKS, ili deo posle '/' u TRACKNUMBER ("3/12").
            meta.total_tracks = first("TRACKTOTAL")
                .or_else(|| first("TOTALTRACKS"))
                .or_else(|| {
                    first("TRACKNUMBER")
                        .and_then(|s| s.split('/').nth(1).map(|x| x.trim().to_string()))
                })
                .and_then(|s| s.trim().parse::<u32>().ok());
            meta.artist = vorbis
                .artist()
                .and_then(|a| a.first().map(|s| s.to_string()));
            meta.album = vorbis
                .album()
                .and_then(|a| a.first().map(|s| s.to_string()));
            meta.album_artist = first("ALBUMARTIST").or_else(|| first("ALBUM ARTIST"));
            meta.year = first("DATE").or_else(|| first("YEAR"));
            meta.genre = first("GENRE");
            // DISCNUMBER može biti "1" ili "1/2"; uzimamo deo pre '/'.
            meta.disc_number = first("DISCNUMBER")
                .and_then(|s| s.split('/').next().unwrap_or("").trim().parse::<u32>().ok());
            // DISCTOTAL/TOTALDISCS, ili deo posle '/' u DISCNUMBER ("1/2").
            meta.disc_total = first("DISCTOTAL")
                .or_else(|| first("TOTALDISCS"))
                .or_else(|| {
                    first("DISCNUMBER")
                        .and_then(|s| s.split('/').nth(1).map(|x| x.trim().to_string()))
                })
                .and_then(|s| s.trim().parse::<u32>().ok());
            // COMPILATION=1 (iTunes/standard) → kompilacija (Various Artists).
            meta.compilation = first("COMPILATION")
                .map(|s| s.trim() == "1" || s.trim().eq_ignore_ascii_case("true"))
                .unwrap_or(false);
        }

        Some(meta)
    }

    /// Čita bytes prvog embedovanog cover-a iz FLAC-a (PICTURE blok).
    pub fn read_embedded_cover(path: &Path) -> Option<Vec<u8>> {
        let tag = metaflac::Tag::read_from_path(path).ok()?;
        let picture = tag.pictures().next()?;
        Some(picture.data.clone())
    }

    /// Naziv za prikaz u listi: za CUE numeru "NN - Naslov", inače ime fajla.
    pub fn display_name(&self) -> String {
        if let Some(t) = &self.cue_track {
            format!("{:02} - {}", t.number, t.title)
        } else {
            self.filename.clone()
        }
    }

    /// Osnova imena izlaznog fajla (bez ekstenzije), očišćena za fajl-sistem.
    /// Multi-disc (disc_total > 1): prefiks "D-" ispred broja numere da se istoimene
    /// numere sa različitih diskova ne pregaze u istom Converted/ folderu.
    pub fn output_stem(&self) -> String {
        let disc_prefix = match (self.disc_total, self.disc_number) {
            (Some(total), Some(disc)) if total > 1 => format!("{}-", disc),
            _ => String::new(),
        };

        if let Some(t) = &self.cue_track {
            format!("{}{:02} - {}", disc_prefix, t.number, sanitize_filename(&t.title))
        } else if disc_prefix.is_empty() {
            self.path
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "output".to_string())
        } else {
            // Pojedinačni fajl na multi-disc albumu: prefiksuj originalno ime fajla.
            let stem = self
                .path
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "output".to_string());
            format!("{}{}", disc_prefix, stem)
        }
    }

    pub fn format_size(&self) -> String {
        // Za CUE numeru prikazujemo trajanje (tačnije i korisnije od procenjene veličine).
        if let Some(t) = &self.cue_track {
            if let Some(end) = t.end_ms {
                return format_duration_ms(end.saturating_sub(t.start_ms));
            }
        }

        const KB: u64 = 1024;
        const MB: u64 = KB * 1024;
        const GB: u64 = MB * 1024;

        if self.file_size >= GB {
            format!("{:.2} GB", self.file_size as f64 / GB as f64)
        } else if self.file_size >= MB {
            format!("{:.2} MB", self.file_size as f64 / MB as f64)
        } else if self.file_size >= KB {
            format!("{:.2} KB", self.file_size as f64 / KB as f64)
        } else {
            format!("{} B", self.file_size)
        }
    }

    pub fn format_quality(&self) -> String {
        format!(
            "{}-bit / {:.1} kHz",
            self.bit_depth,
            self.sample_rate as f64 / 1000.0
        )
    }
}

fn format_duration_ms(ms: u64) -> String {
    let total_secs = ms / 1000;
    let mins = total_secs / 60;
    let secs = total_secs % 60;
    format!("{}:{:02}", mins, secs)
}

/// Uklanja znakove nedozvoljene u imenima fajlova.
fn sanitize_filename(name: &str) -> String {
    name.chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            _ => c,
        })
        .collect::<String>()
        .trim()
        .to_string()
}
