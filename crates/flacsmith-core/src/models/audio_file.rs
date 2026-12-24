use crate::models::cue_sheet::{self, CueSheet, CueTrack};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Jedinstveni ID po redu — neophodan jer kod CUE albuma više redova deli istu putanju.
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

fn next_id() -> u64 {
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

/// Metapodaci pročitani iz audio fajla (properties + tagovi + cover), bilo kog formata.
#[derive(Debug, Clone, Default)]
pub struct TrackMeta {
    pub sample_rate: u32,
    pub bit_depth: u8,
    /// Bitrate u kbps (za lossy formate; FLAC i sl. nemaju fiksan bitrate prikaz).
    pub bitrate_kbps: Option<u32>,
    /// Kratka oznaka kodeka (FLAC, MP3, Opus, AAC, WAV…).
    pub codec: String,
    /// `true` za lossless formate (FLAC, WAV, AIFF, APE, WavPack).
    pub lossless: bool,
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
    /// Bitrate u kbps (lossy formati); None za lossless.
    pub bitrate_kbps: Option<u32>,
    /// Kratka oznaka kodeka (FLAC, MP3, Opus, AAC…).
    pub codec: String,
    /// `true` za lossless formate.
    pub lossless: bool,
    /// Veličina fajla; za CUE numeru je procena srazmerna trajanju.
    pub file_size: u64,
    /// Trajanje izvornog fajla u ms (0 ako nepoznato).
    pub total_ms: u64,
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
        let meta = Self::read_metadata(&path)?;

        Some(AudioFile {
            id: next_id(),
            path,
            filename,
            sample_rate: meta.sample_rate,
            bit_depth: meta.bit_depth,
            bitrate_kbps: meta.bitrate_kbps,
            codec: meta.codec.clone(),
            lossless: meta.lossless,
            file_size,
            total_ms: meta.total_ms,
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
    /// - `.cue`        → razdvaja na pojedinačne numere
    /// - audio fajl    → ako postoji sibling `.cue` (jedan fajl album) razdvaja, inače jedna pesma
    pub fn collect_from_path(path: PathBuf) -> Vec<AudioFile> {
        let mut files = Self::collect_from_path_tags(path);
        for f in files.iter_mut() {
            fill_disc_from_folder(f);
        }
        files
    }

    /// Kao `collect_from_path`, samo iz tagova / CUE-a (bez broja diska iz foldera).
    fn collect_from_path_tags(path: PathBuf) -> Vec<AudioFile> {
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
            Some(e) if is_audio_ext(e) => {
                // Tražimo single-file CUE za ovaj fajl: sibling istog imena, bilo koji
                // .cue u istom folderu ili podfolderu (npr. `cue/`) čiji FILE pokazuje
                // na ovaj fajl. Multi-disc CUE korisnik dodaje direktno (.cue).
                if let Some((cue_path, sheet)) = cue_sheet::find_cue_for_audio(&path) {
                    let tracks = Self::expand_cue(&cue_path, &sheet, Some(&path));
                    if !tracks.is_empty() {
                        return tracks;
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
        let mut meta_cache: HashMap<PathBuf, (TrackMeta, u64)> = HashMap::new();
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
                    let meta = Self::read_metadata(&source).unwrap_or_default();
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
            cue_track.cue_path = Some(cue_path.to_path_buf());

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
                bitrate_kbps: meta.bitrate_kbps,
                codec: meta.codec.clone(),
                lossless: meta.lossless,
                file_size: track_size,
                total_ms,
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
                // Disk: REM DISCNUMBER iz CUE-a, pa tagovi izvornog fajla.
                disc_number: sheet.disc_number.or(meta.disc_number),
                disc_total: sheet.disc_total.or(meta.disc_total),
                compilation: meta.compilation,
                has_embedded_cover: meta.has_cover,
                cue_track: Some(cue_track),
            });
        }

        result
    }

    /// Čita metapodatke + audio properties + cover iz bilo kog formata koji lofty
    /// podržava (FLAC, MP3, M4A/AAC, Opus, Vorbis, WAV, AIFF, APE, WavPack…).
    fn read_metadata(path: &Path) -> Option<TrackMeta> {
        use lofty::file::AudioFile as _;
        use lofty::file::TaggedFileExt;
        use lofty::prelude::{Accessor, ItemKey};

        let tagged = lofty::read_from_path(path).ok()?;
        let props = tagged.properties();
        let sample_rate = props.sample_rate().unwrap_or(0);
        let bit_depth = props.bit_depth().unwrap_or(0);
        let bitrate_kbps = props.audio_bitrate();
        let total_ms = props.duration().as_millis() as u64;
        let (codec, lossless) = codec_label(tagged.file_type());

        let mut meta = TrackMeta {
            sample_rate,
            bit_depth,
            bitrate_kbps,
            codec,
            lossless,
            total_ms,
            ..Default::default()
        };

        // Lofty `Accessor` mapira standardne pojmove na format-specifične ključeve
        // (vorbis TRACKNUMBER, ID3 TRCK, MP4 atomi…) automatski.
        if let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) {
            meta.has_cover = tag.picture_count() > 0;
            meta.title = tag.title().map(|s| s.to_string());
            meta.track_number = tag.track();
            meta.total_tracks = tag.track_total();
            meta.artist = tag.artist().map(|s| s.to_string());
            meta.album = tag.album().map(|s| s.to_string());
            meta.album_artist = tag.get_string(&ItemKey::AlbumArtist).map(|s| s.to_string());
            // Godina: pun datum (RecordingDate) ako postoji, inače Year, inače props.
            meta.year = tag
                .get_string(&ItemKey::RecordingDate)
                .or_else(|| tag.get_string(&ItemKey::Year))
                .map(|s| s.to_string())
                .or_else(|| tag.year().map(|y| y.to_string()));
            meta.genre = tag.genre().map(|s| s.to_string());
            meta.disc_number = tag.disk();
            meta.disc_total = tag.disk_total();
            meta.compilation = tag
                .get_string(&ItemKey::FlagCompilation)
                .map(|v| v.trim() == "1" || v.trim().eq_ignore_ascii_case("true"))
                .unwrap_or(false);
        }

        Some(meta)
    }

    /// Čita bytes embedovanog omota iz bilo kog formata (lofty picture): prednost ima
    /// "Cover (front)", pa "Other", pa prva slika. Mnogi fajlovi imaju staru sliku
    /// tipa Other ispred omota — "prva slika" bi tada pokazala pogrešnu.
    pub fn read_embedded_cover(path: &Path) -> Option<Vec<u8>> {
        use lofty::file::TaggedFileExt;
        use lofty::picture::PictureType;
        let tagged = lofty::read_from_path(path).ok()?;
        let tag = tagged.primary_tag().or_else(|| tagged.first_tag())?;
        let pics = tag.pictures();
        let pic = pics
            .iter()
            .find(|p| p.pic_type() == PictureType::CoverFront)
            .or_else(|| pics.iter().find(|p| p.pic_type() == PictureType::Other))
            .or_else(|| pics.first())?;
        Some(pic.data().to_vec())
    }

    /// Prikaz kvaliteta: "16-bit / 44.1 kHz" za lossless, "320 kbps / 44.1 kHz" za lossy.
    pub fn quality_string(&self) -> String {
        let khz = self.sample_rate as f64 / 1000.0;
        if self.bit_depth > 0 {
            format!("{}-bit / {:.1} kHz", self.bit_depth, khz)
        } else if let Some(k) = self.bitrate_kbps {
            format!("{} kbps / {:.1} kHz", k, khz)
        } else {
            format!("{:.1} kHz", khz)
        }
    }

    /// Naziv za prikaz u listi: za CUE numeru "NN - Naslov", inače ime fajla.
    pub fn display_name(&self) -> String {
        if let Some(t) = &self.cue_track {
            format!("{:02} - {}", t.number, t.title)
        } else {
            self.filename.clone()
        }
    }

    /// Naziv za prikaz u Tags modu: "NN.  Naslov" (+ "  —  Izvođač" za VA/kompilacije).
    /// Vraća `(tekst, is_untagged)`; `is_untagged=true` kad nema naslova → fallback na
    /// ime fajla (red se prikazuje zatamnjen/kurziv da se vidi da nije tagovan).
    pub fn tag_display_name(&self) -> (String, bool) {
        let num = self
            .cue_track
            .as_ref()
            .map(|t| t.number)
            .or(self.track_number);
        let title = self
            .cue_track
            .as_ref()
            .map(|t| t.title.clone())
            .or_else(|| self.title.clone())
            .filter(|s| !s.trim().is_empty());

        match title {
            Some(t) => {
                let base = match num {
                    Some(n) => format!("{:02}.  {}", n, t),
                    None => t,
                };
                let full = if self.compilation {
                    match self.artist.as_ref().filter(|s| !s.trim().is_empty()) {
                        Some(a) => format!("{}  —  {}", base, a),
                        None => base,
                    }
                } else {
                    base
                };
                (full, false)
            }
            None => (self.display_name(), true),
        }
    }

    /// Folder izlaznog fajla: folder izvora. Izuzetak su CUE image-i više delova u ISTOM
    /// folderu (npr. dva `.wv` + `.cue`): `separate_albums` (različiti ALBUM nazivi, vidi
    /// `disc_detect`) → podfolder po nazivu albuma; diskovi jednog albuma → `CD1/`, `CD2/`.
    pub fn output_dir(&self, separate_albums: bool) -> PathBuf {
        let dir = self.path.parent().unwrap_or(Path::new(".")).to_path_buf();
        if self.cue_track.is_none() || disc_folder_number(&dir).is_some() {
            return dir;
        }
        let album = self.album.as_deref().map(sanitize_filename).unwrap_or_default();
        match (self.disc_number, self.disc_total) {
            _ if separate_albums && !album.is_empty() => dir.join(album),
            (Some(d), Some(total)) if total > 1 => dir.join(format!("CD{d}")),
            _ => dir,
        }
    }

    /// Osnova imena izlaznog fajla (bez ekstenzije), očišćena za fajl-sistem. Običan
    /// fajl zadržava svoje ime; CUE numera dobija "NN - Naslov" (diskove razdvaja
    /// `output_dir`).
    pub fn output_stem(&self) -> String {
        if let Some(t) = &self.cue_track {
            format!("{:02} - {}", t.number, sanitize_filename(&t.title))
        } else {
            self.path
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "output".to_string())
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
        self.quality_string()
    }

    /// Trajanje numere u ms (CUE numera: od INDEX 01 do sledeće numere).
    pub fn duration_ms(&self) -> u64 {
        match &self.cue_track {
            Some(t) => t
                .end_ms
                .unwrap_or(self.total_ms)
                .saturating_sub(t.start_ms),
            None => self.total_ms,
        }
    }

    /// Trajanje za prikaz ("4:12"); prazno kad je nepoznato.
    pub fn format_duration(&self) -> String {
        match self.duration_ms() {
            0 => String::new(),
            ms => format_duration_ms(ms),
        }
    }

    /// Zašto ovu numeru treba konvertovati pre tagovanja (`None` = ciljni format):
    /// CUE image (posle split-a svaka numera ima svoj fajl), WAV/AIFF (nestandardni
    /// tagovi), APE/WavPack, i Hi-Res FLAC kad je `require_hires` (Preferences).
    /// Vraća kratku oznaku formata za prikaz ("WAV", "Hi-Res FLAC"…).
    pub fn conversion_reason(&self, require_hires: bool) -> Option<&'static str> {
        if self.cue_track.is_some() {
            return Some("CUE image");
        }
        match self.codec.as_str() {
            "WAV" => Some("WAV"),
            "AIFF" => Some("AIFF"),
            "APE" => Some("APE"),
            "WavPack" => Some("WavPack"),
            "FLAC" if require_hires && (self.bit_depth > 16 || self.sample_rate > 44100) => {
                Some("Hi-Res FLAC")
            }
            _ => None,
        }
    }
}

/// Audio ekstenzije koje umemo da učitamo (lofty čita tagove, ffmpeg konvertuje).
pub const AUDIO_EXTENSIONS: &[&str] = &[
    "flac", "mp3", "m4a", "m4b", "mp4", "aac", "ogg", "oga", "opus", "spx", "wav",
    "wave", "aiff", "aif", "aifc", "ape", "wv",
];

/// Normalizuje ime izvođača za poređenje: mala slova, bez dijakritika i
/// interpunkcije, "dj"/"đ" → "d". Tako su "Đorđe Balašević", "Djordje Balasevic"
/// i "Dorde Balasevic" isti izvođač.
pub fn fold_artist_name(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars().flat_map(|c| c.to_lowercase()) {
        let mapped = match ch {
            'č' | 'ć' | 'ç' => 'c',
            'š' => 's',
            'ž' => 'z',
            'đ' => 'd',
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ý' => 'y',
            'ñ' => 'n',
            c => c,
        };
        if mapped.is_alphanumeric() {
            out.push(mapped);
        }
    }
    out.replace("dj", "d")
}

/// Da li izvođač numere (ne-VA album) treba da prati izvođača albuma kad se on
/// promeni sa `old_album_artist` na `new_album_artist`: `true` ako je prazan,
/// jednak starom izvođaču albuma, ili je to isti izvođač drugačije napisan.
/// Numere sa stvarno drugačijim izvođačem ("X feat. Y") se ne diraju.
pub fn track_artist_follows_album(
    track_artist: Option<&str>,
    old_album_artist: Option<&str>,
    new_album_artist: Option<&str>,
) -> bool {
    let ta = match track_artist.map(str::trim).filter(|s| !s.is_empty()) {
        Some(a) => a,
        None => return true,
    };
    let ta_fold = fold_artist_name(ta);
    [old_album_artist, new_album_artist]
        .into_iter()
        .flatten()
        .any(|aa| aa.trim() == ta || (!ta_fold.is_empty() && fold_artist_name(aa) == ta_fold))
}

/// Izvođač numere za UPIS. Za ne-VA albume prazno ARTIST polje nasleđuje
/// Album Artist — mnogi playeri prikazuju per-track ARTIST, ne ALBUMARTIST,
/// pa bi inače stajalo "Unknown Artist". Za VA (kompilacije) ostaje per-track.
pub fn effective_track_artist(f: &AudioFile) -> Option<String> {
    if f.compilation {
        f.artist.clone()
    } else {
        match &f.artist {
            Some(a) if !a.trim().is_empty() => Some(a.clone()),
            _ => f.album_artist.clone(),
        }
    }
}

/// `Original/` folderi koje je konverzija mogla da ostavi za numeru (postojeći):
/// 1. pored numere (obična konverzija u isti folder);
/// 2. u folderu albuma iznad `CD1/`, `CD2/` (CUE diskovi);
/// 3. u folderu iznad podfoldera po nazivu albuma (dva CUE-a "priča prva/druga" u
///    jednom folderu → `Album/priča prva/…`, originali u `Album/Original/`) — samo ako
///    je u tom `Original/` CUE čiji naslov daje baš ime ovog podfoldera (inače bi kanta
///    ponudila brisanje tuđeg `Original/` foldera).
pub fn original_dirs_for(path: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let mut push = |d: PathBuf| {
        if !out.contains(&d) && d.is_dir() {
            out.push(d);
        }
    };
    let Some(dir) = path.parent() else { return out };
    push(dir.join("Original"));
    push(album_key(path).join("Original"));
    if let (Some(name), Some(up)) = (dir.file_name(), dir.parent()) {
        let original = up.join("Original");
        let name = name.to_string_lossy();
        if original.is_dir() && cue_titles_in(&original).iter().any(|t| sanitize_filename(t) == name) {
            push(original);
        }
    }
    out
}

/// Naslovi albuma (TITLE) svih `.cue` fajlova u folderu.
fn cue_titles_in(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .map(|r| {
            r.flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("cue")))
                .filter_map(|p| CueSheet::from_path(&p)?.title)
                .collect()
        })
        .unwrap_or_default()
}

/// Folder albuma kome fajl pripada: roditeljski folder, a za podfolder diska
/// (`CD1`, `Disc 2`, `disk_3`) ili CUE podfolder (`cue`) — folder iznad.
/// Služi da se odluči da li novo dodavanje pripada albumu koji je već u listi.
pub fn album_key(path: &std::path::Path) -> std::path::PathBuf {
    let dir = path.parent().unwrap_or(path);
    let is_cue = dir
        .file_name()
        .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("cue"));
    let is_sub = is_cue || disc_folder_number(dir).is_some();
    match (is_sub, dir.parent()) {
        (true, Some(up)) => up.to_path_buf(),
        _ => dir.to_path_buf(),
    }
}

/// Broj diska iz imena foldera: `CD1`, `CD 2`, `Disc_3`, `disk-4`, `cd.5` → 1…5, i
/// sa podnaslovom diska: `CD1 - The Original Album`, `Disc 2 (Bonus)`.
pub fn disc_folder_number(dir: &Path) -> Option<u32> {
    let name = dir.file_name()?.to_string_lossy().to_string();
    super::disc_detect::leading_disc_marker(&name).map(|(n, _)| n)
}

/// Numera iz disk-foldera (`Album/CD2/…`) bez DISCNUMBER taga dobija broj diska iz
/// imena foldera, a bez DISCTOTAL taga — najveći broj disk-foldera pored njega.
/// Inače (obična numera, ne CUE) — iz oznake u nazivu albuma ("Layla CD2",
/// "CD1 - The Original Album").
fn fill_disc_from_folder(f: &mut AudioFile) {
    let Some(dir) = f.path.parent() else { return };
    let Some(n) = disc_folder_number(dir) else {
        if f.disc_number.is_none() && f.cue_track.is_none() {
            f.disc_number = f
                .album
                .as_deref()
                .and_then(super::disc_detect::album_disc_marker)
                .map(|(n, _)| n);
        }
        return;
    };
    if f.disc_number.is_none() {
        f.disc_number = Some(n);
    }
    if f.disc_total.is_none() {
        let siblings = dir
            .parent()
            .and_then(|album| std::fs::read_dir(album).ok())
            .map(|rd| {
                rd.flatten()
                    .filter(|e| e.path().is_dir())
                    .filter_map(|e| disc_folder_number(&e.path()))
                    .max()
                    .unwrap_or(n)
            })
            .unwrap_or(n);
        f.disc_total = Some(siblings.max(n));
    }
}

/// `true` ako je ekstenzija (bez tačke, lowercase) podržan audio format.
pub fn is_audio_ext(ext: &str) -> bool {
    AUDIO_EXTENSIONS.contains(&ext)
}

/// Kratka oznaka kodeka + da li je lossless, iz lofty `FileType`.
fn codec_label(ft: lofty::file::FileType) -> (String, bool) {
    use lofty::file::FileType;
    match ft {
        FileType::Flac => ("FLAC".to_string(), true),
        FileType::Wav => ("WAV".to_string(), true),
        FileType::Aiff => ("AIFF".to_string(), true),
        FileType::Ape => ("APE".to_string(), true),
        FileType::WavPack => ("WavPack".to_string(), true),
        FileType::Mpeg => ("MP3".to_string(), false),
        FileType::Opus => ("Opus".to_string(), false),
        FileType::Vorbis => ("Vorbis".to_string(), false),
        FileType::Speex => ("Speex".to_string(), false),
        FileType::Aac => ("AAC".to_string(), false),
        // MP4 kontejner može nositi AAC (lossy) ili ALAC (lossless) — ne znamo pouzdano.
        FileType::Mp4 => ("AAC/ALAC".to_string(), false),
        _ => ("Audio".to_string(), false),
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

#[cfg(test)]
mod album_key_tests {
    use super::*;

    fn file_at(path: PathBuf) -> AudioFile {
        AudioFile {
            id: 0,
            filename: String::new(),
            path,
            sample_rate: 44_100,
            bit_depth: 16,
            bitrate_kbps: None,
            codec: "FLAC".into(),
            lossless: true,
            file_size: 0,
            total_ms: 0,
            title: None,
            track_number: None,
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
    fn disc_and_cue_subfolders_belong_to_album() {
        let a = PathBuf::from("/m/Artist - Album");
        assert_eq!(album_key(Path::new("/m/Artist - Album/01.flac")), a);
        assert_eq!(album_key(Path::new("/m/Artist - Album/CD1/01.flac")), a);
        assert_eq!(album_key(Path::new("/m/Artist - Album/Disc 2/01.flac")), a);
        assert_eq!(album_key(Path::new("/m/Artist - Album/disk_3/01.flac")), a);
        assert_eq!(album_key(Path::new("/m/Artist - Album/cue/Album.cue")), a);
        // "CD Singles" / "Discography" nisu diskovi
        assert_eq!(album_key(Path::new("/m/CD Singles/01.flac")), PathBuf::from("/m/CD Singles"));
        assert_eq!(album_key(Path::new("/m/Discography/01.flac")), PathBuf::from("/m/Discography"));
    }

    #[test]
    fn cue_discs_convert_into_cd_folders() {
        let mut f = file_at(PathBuf::from("/m/Album/Disk prva.wv"));
        f.cue_track = Some(crate::models::cue_sheet::CueTrack {
            number: 3,
            title: "Naslov: tri".into(),
            performer: None,
            start_ms: 0,
            end_ms: None,
            file: None,
            cue_path: None,
        });
        // Jedan disk: izlaz pored izvora.
        assert_eq!(f.output_dir(false), PathBuf::from("/m/Album"));
        assert_eq!(f.output_stem(), "03 - Naslov- tri");
        // Posebni albumi u istom folderu → podfolder po nazivu albuma.
        f.album = Some("Koncert, priča prva".into());
        assert_eq!(f.output_dir(true), PathBuf::from("/m/Album/Koncert, priča prva"));
        // Više diskova jednog albuma u istom folderu → CD2/.
        f.disc_number = Some(2);
        f.disc_total = Some(2);
        assert_eq!(f.output_dir(false), PathBuf::from("/m/Album/CD2"));
        // Već u disk-folderu → ostaje tu.
        f.path = PathBuf::from("/m/Album/CD2/x.wv");
        assert_eq!(f.output_dir(true), PathBuf::from("/m/Album/CD2"));
        // Običan fajl (ne CUE) nikad ne menja folder.
        let mut g = file_at(PathBuf::from("/m/Album/01.flac"));
        g.disc_number = Some(2);
        g.disc_total = Some(2);
        assert_eq!(g.output_dir(true), PathBuf::from("/m/Album"));
    }

    #[test]
    fn disc_number_from_folder() {
        assert_eq!(disc_folder_number(Path::new("/m/A/CD2")), Some(2));
        assert_eq!(disc_folder_number(Path::new("/m/A/Disc 3")), Some(3));
        assert_eq!(disc_folder_number(Path::new("/m/A/disk_10")), Some(10));
        assert_eq!(disc_folder_number(Path::new("/m/A/CD Singles")), None);
        assert_eq!(disc_folder_number(Path::new("/m/A/CD0")), None);
        assert_eq!(disc_folder_number(Path::new("/m/A/CD1 - The Original Album")), Some(1));
        assert_eq!(disc_folder_number(Path::new("/m/A/CD2 - Bonus material")), Some(2));
        assert_eq!(disc_folder_number(Path::new("/m/A/Disco Inferno")), None);
        assert_eq!(disc_folder_number(Path::new("/m/A/Layla CD2")), None);

        let root = std::env::temp_dir().join(format!("flacsmith-discs-{}", std::process::id()));
        for d in ["CD1", "CD2", "CD3", "Covers"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        let mut f = file_at(root.join("CD2/01.flac"));
        fill_disc_from_folder(&mut f);
        assert_eq!((f.disc_number, f.disc_total), (Some(2), Some(3)));
        // Tag ima prednost nad folderom.
        let mut g = file_at(root.join("CD2/02.flac"));
        g.disc_number = Some(5);
        g.disc_total = Some(6);
        fill_disc_from_folder(&mut g);
        assert_eq!((g.disc_number, g.disc_total), (Some(5), Some(6)));
        // Običan folder albuma: bez broja diska.
        let mut h = file_at(root.join("01.flac"));
        fill_disc_from_folder(&mut h);
        assert_eq!(h.disc_number, None);
        // ... osim kad naziv albuma nosi oznaku diska.
        h.album = Some("Layla CD2".into());
        fill_disc_from_folder(&mut h);
        assert_eq!(h.disc_number, Some(2));
        // "CD1 - …" folder.
        std::fs::create_dir_all(root.join("CD1 - The Original Album")).unwrap();
        let mut k = file_at(root.join("CD1 - The Original Album/01.flac"));
        fill_disc_from_folder(&mut k);
        assert_eq!((k.disc_number, k.disc_total), (Some(1), Some(3)));
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod original_dirs_tests {
    use super::*;

    #[test]
    fn originals_of_separate_albums_are_one_folder_up() {
        let root = std::env::temp_dir().join(format!("flacsmith-orig-{}", std::process::id()));
        let album = root.join("Novogodišnji koncert, priča prva");
        let other = root.join("Nešto drugo");
        std::fs::create_dir_all(&album).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        std::fs::create_dir_all(root.join("Original")).unwrap();
        std::fs::write(
            root.join("Original").join("a.cue"),
            "TITLE \"Novogodišnji koncert, priča prva\"\nFILE \"a.wv\" WAVE\n  TRACK 01 AUDIO\n    INDEX 01 00:00:00\n",
        )
        .unwrap();
        assert_eq!(original_dirs_for(&album.join("01 - Kad odem.flac")), [root.join("Original")]);
        // Podfolder koji nije nastao iz tog CUE-a ne vidi tuđi `Original/`.
        assert!(original_dirs_for(&other.join("01.flac")).is_empty());
        std::fs::remove_dir_all(&root).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_serbian_artist_spellings() {
        let a = fold_artist_name("Đorđe Balašević");
        assert_eq!(a, fold_artist_name("Djordje Balasevic"));
        assert_eq!(a, fold_artist_name("Dorde Balasevic"));
        assert_eq!(a, fold_artist_name("ĐORĐE BALAŠEVIĆ"));
        assert_ne!(a, fold_artist_name("Bajaga"));
    }

    #[test]
    fn track_artist_follow_rules() {
        let new = Some("Đorđe Balašević");
        // prazan → prati
        assert!(track_artist_follows_album(None, None, new));
        assert!(track_artist_follows_album(Some("  "), None, new));
        // isti izvođač drugačije napisan → prati
        assert!(track_artist_follows_album(Some("Djordje Balasevic"), None, new));
        // jednak starom izvođaču albuma (preimenovanje) → prati
        assert!(track_artist_follows_album(Some("Old Name"), Some("Old Name"), Some("New Name")));
        // drugi izvođač / gostovanje → ne dira se
        assert!(!track_artist_follows_album(Some("Đorđe Balašević feat. Bajaga"), None, new));
        assert!(!track_artist_follows_album(Some("Bajaga"), Some("Đorđe Balašević"), new));
    }
}
