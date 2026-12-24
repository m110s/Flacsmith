//! Stanje albuma koji se uređuje (model bez UI-ja): numere, sačuvano stanje
//! tagova (snapshot), albumi (grupe) sa omotom po albumu, aktivni album i "dirty".
//! Svaka izmena beleži događaje (`Event`) koje UI preuzima sa `take_events()`:
//! Linux ih pretvara u GObject signale (`AlbumSession`), Windows osvežava prikaz.
//!
//! Lista može da ima više albuma (ceo folder izvođača, dva CUE-a "priča prva/druga").
//! Album = grupa numera određena pri dodavanju (`group_key`: naziv albuma + izvođač
//! albuma, bez taga — folder) i NE menja se kad se tagovi promene. Aktivni album
//! (izbor u listi / prekidač u kartici) je onaj čiji se omot i podaci prikazuju i
//! na koji se alati primenjuju; Save upisuje svakom albumu njegov omot.

use crate::models::audio_file::{effective_track_artist, AudioFile};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Šta se promenilo (redom kako se desilo).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// Skup numera se promenio (dodavanje, uklanjanje, novi album, redosled).
    FilesChanged,
    /// Vrednosti tagova su se promenile (izmena, Revert, Save).
    TagsChanged,
    /// Omot (aktivnog albuma) se promenio.
    CoverChanged,
    /// Aktivni album se promenio (kartica, omot, alati).
    ActiveChanged,
    /// `is_dirty()` se promenio.
    DirtyChanged,
}

/// Odakle dolazi omot albuma.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum CoverSource {
    #[default]
    None,
    /// Već je u fajlovima — embedovan u ovaj audio fajl.
    Embedded(PathBuf),
    /// `cover.jpg`/`folder.jpg`… iz foldera albuma koji nema embedovan omot — predlog:
    /// prikazuje se i ide u konverziju, upisuje se pri sledećem Save-u, ali sam po
    /// sebi NIJE nesačuvana izmena.
    Folder(PathBuf),
    /// Slika koju je korisnik izabrao (DnD, dvoklik, dijalog) — izmena do Save.
    Staged(PathBuf),
}

impl CoverSource {
    pub fn is_some(&self) -> bool {
        *self != CoverSource::None
    }
}

/// Album u listi: id grupe i numere (redom kao u listi).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumGroup {
    pub id: u32,
    pub ids: Vec<u64>,
}

/// Ključevi albuma pri dodavanju numere (numera ide u album sa kojim deli BAR JEDAN
/// ključ): naziv albuma + izvođač albuma (bez izvođača — folder albuma); bez naziva —
/// folder albuma (`album_key`: CD1/CD2 su isti album). Bez obzira na velika slova,
/// dijakritike i interpunkciju.
///
/// Naziv sa oznakom diska ("CD1 - The Original Album" / "CD2 - Bonus material",
/// "Layla CD1" / "Layla CD2") je disk albuma, ne poseban album: ključ je naziv bez
/// oznake, ali i folder albuma — diskovi sa različitim podnaslovima u istom folderu
/// albuma su jedan album. Naziv bez oznake diska ("Album A" / "Album B" u box set-u
/// `CD1/`, `CD2/`) ostaje poseban album.
pub fn group_keys(f: &AudioFile) -> Vec<String> {
    use crate::models::audio_file::{album_key, fold_artist_name};
    use crate::models::disc_detect::album_disc_marker;
    let folder = || album_key(&f.path).to_string_lossy().to_string();
    let title = f.album.as_deref().unwrap_or("");
    let album = fold_artist_name(title);
    if album.is_empty() {
        return vec![format!("dir:{}", folder())];
    }
    let by = f
        .album_artist
        .as_deref()
        .map(fold_artist_name)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(folder);
    match album_disc_marker(title) {
        Some((_, rest)) => {
            let mut keys = vec![format!("discs:{}|{by}", folder())];
            let rest = fold_artist_name(&rest);
            if !rest.is_empty() {
                keys.push(format!("{rest}|{by}"));
            }
            keys
        }
        None => vec![format!("{album}|{by}")],
    }
}


#[derive(Debug, Default)]
pub struct Album {
    /// Numere albuma (redosled = prikaz: folder → disk → numera → ime).
    files: Vec<AudioFile>,
    /// Sačuvano stanje tagova po id-u (ono što je na disku) — za dirty i Revert.
    snapshot: HashMap<u64, AudioFile>,
    /// Imena fajlova pri učitavanju albuma — za "Reset Names".
    original_names: Vec<PathBuf>,
    /// Sledeće dodavanje ne pregazi `original_names` (reload posle rename-a).
    preserve_names: bool,
    /// Album (grupa) svake numere po id-u — određuje se pri dodavanju i ne menja se
    /// izmenom tagova (MusicBrainz / Edit Album ne "rasturaju" album).
    group_of: HashMap<u64, u32>,
    /// Ključ albuma (naziv + izvođač albuma pri učitavanju) po id-u grupe, redom
    /// nastanka — nove numere istog albuma idu u postojeću grupu.
    group_keys: Vec<(u32, String)>,
    next_group: u32,
    /// Aktivni album (kartica, omot, alati); 0 = nijedan.
    active: u32,
    /// Omot po albumu.
    covers: HashMap<u32, CoverSource>,
    /// Omot kakav je u fajlovima / predlog iz foldera — Revert vraća na njega.
    saved_covers: HashMap<u32, CoverSource>,
    dirty: bool,
    /// Preferences: Hi-Res FLAC se taguje tek posle konverzije.
    require_hires: bool,
    events: Vec<Event>,
}

impl Album {
    pub fn new() -> Self {
        Self::default()
    }

    /// Događaji od poslednjeg poziva (redom).
    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    fn emit(&mut self, e: Event) {
        self.events.push(e);
    }

    // ── Čitanje ──────────────────────────────────────────────────────────────

    pub fn files(&self) -> &Vec<AudioFile> {
        &self.files
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Putanje fajlova na disku (CUE numere dele jednu).
    pub fn paths(&self) -> HashSet<PathBuf> {
        self.files.iter().map(|f| f.path.clone()).collect()
    }

    /// Folderi albuma (`album_key`) — da li novo dodavanje pripada ovom albumu.
    pub fn album_keys(&self) -> HashSet<PathBuf> {
        use crate::models::audio_file::album_key;
        self.files.iter().map(|f| album_key(&f.path)).collect()
    }

    pub fn is_cue(&self) -> bool {
        self.files.iter().any(|f| f.cue_track.is_some())
    }

    /// Omot aktivnog albuma.
    pub fn cover(&self) -> CoverSource {
        self.cover_of(self.active)
    }

    pub fn cover_of(&self, group: u32) -> CoverSource {
        self.covers.get(&group).cloned().unwrap_or_default()
    }

    /// Bajtovi omota albuma (slika sa diska ili embedovan omot).
    pub fn cover_bytes_of(&self, group: u32) -> Option<Vec<u8>> {
        match self.cover_of(group) {
            CoverSource::None => None,
            CoverSource::Embedded(src) => AudioFile::read_embedded_cover(&src),
            CoverSource::Folder(p) | CoverSource::Staged(p) => std::fs::read(p).ok(),
        }
    }

    // ── Albumi (grupe) ───────────────────────────────────────────────────────

    /// Albumi redom kako su u listi.
    pub fn groups(&self) -> Vec<AlbumGroup> {
        let mut out: Vec<AlbumGroup> = Vec::new();
        for f in self.files.iter() {
            let Some(&g) = self.group_of.get(&f.id) else { continue };
            match out.iter_mut().find(|a| a.id == g) {
                Some(a) => a.ids.push(f.id),
                None => out.push(AlbumGroup { id: g, ids: vec![f.id] }),
            }
        }
        out
    }

    pub fn group_of(&self, file_id: u64) -> Option<u32> {
        self.group_of.get(&file_id).copied()
    }

    /// Aktivni album (0 = prazna lista).
    pub fn active_group(&self) -> u32 {
        self.active
    }

    /// Numere aktivnog albuma.
    pub fn active_files(&self) -> Vec<AudioFile> {
        self.files_of(self.active)
    }

    pub fn files_of(&self, group: u32) -> Vec<AudioFile> {
        self.files
            .iter()
            .filter(|f| self.group_of.get(&f.id) == Some(&group))
            .cloned()
            .collect()
    }

    /// Izaberi aktivni album (izbor numere u listi, prekidač u kartici).
    pub fn set_active_group(&mut self, group: u32) {
        let exists = self.group_keys.iter().any(|(g, _)| *g == group);
        if exists && self.active != group {
            self.active = group;
            self.emit(Event::ActiveChanged);
            self.emit(Event::CoverChanged);
        }
    }

    pub fn original_names(&self) -> Vec<PathBuf> {
        self.original_names.clone()
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn require_hires(&self) -> bool {
        self.require_hires
    }

    /// Zašto numeru treba konvertovati pre tagovanja (vidi `AudioFile::conversion_reason`).
    pub fn conversion_reason(&self, f: &AudioFile) -> Option<&'static str> {
        f.conversion_reason(self.require_hires)
    }

    /// Tagovanje je zaključano dok se ne konvertuje (bar jedna numera nije u ciljnom
    /// formatu: CUE, WAV/AIFF, APE/WavPack, Hi-Res FLAC).
    pub fn needs_conversion(&self) -> bool {
        self.files.iter().any(|f| self.conversion_reason(f).is_some())
    }

    /// Tekst za banner zaključanog albuma (`None` = tagovanje je dozvoljeno).
    pub fn lock_message(&self) -> Option<String> {
        let reasons: Vec<&str> = self.files.iter().filter_map(|f| self.conversion_reason(f)).collect();
        let first = *reasons.first()?;
        if first == "CUE image" {
            return Some(
                "This album is a CUE image — convert it to split the tracks and enable tagging"
                    .into(),
            );
        }
        let (n, total) = (reasons.len(), self.files.len());
        Some(if reasons.iter().all(|r| *r == first) {
            match (n, total) {
                (1, 1) => format!("The track is {first} — convert it to enable tagging"),
                (n, t) if n == t => format!("All {n} tracks are {first} — convert them to enable tagging"),
                (1, t) => format!("1 of {t} tracks is {first} — convert it to enable tagging"),
                (n, t) => format!("{n} of {t} tracks are {first} — convert them to enable tagging"),
            }
        } else {
            format!("{n} tracks need conversion before tagging")
        })
    }

    /// Preferences "Require conversion for Hi-Res FLAC" — menja zaključavanje.
    pub fn set_require_hires(&mut self, on: bool) {
        if self.require_hires != on {
            self.require_hires = on;
            self.emit(Event::FilesChanged);
        }
    }

    /// Naslov aktivnog albuma i izvođač za prikaz (iz njegove prve numere).
    pub fn title_and_artist(&self) -> Option<(String, String)> {
        let files = self.active_files();
        let first = files.first()?;
        let nonempty = |o: &Option<String>| o.clone().filter(|s| !s.trim().is_empty());
        Some((
            nonempty(&first.album).unwrap_or_else(|| "Unknown Album".into()),
            nonempty(&first.album_artist)
                .or_else(|| nonempty(&first.artist))
                .unwrap_or_else(|| "Unknown Artist".into()),
        ))
    }

    /// Albumi liste za izbor u alatima i prekidaču: (naziv, id-evi numera) redom kao
    /// u listi + indeks aktivnog. Različiti izvođači albuma → "Izvođač — Album".
    pub fn album_choices(&self) -> (Vec<(String, Vec<u64>)>, usize) {
        let groups = self.groups();
        let first_of = |ids: &[u64]| self.files.iter().find(|f| Some(&f.id) == ids.first()).cloned();
        let nonempty = |o: &Option<String>| o.clone().filter(|s| !s.trim().is_empty());
        let artist_of = |f: &AudioFile| nonempty(&f.album_artist).or_else(|| nonempty(&f.artist));
        let artists: HashSet<String> = groups
            .iter()
            .filter_map(|g| first_of(&g.ids).and_then(|f| artist_of(&f)))
            .map(|a| crate::models::audio_file::fold_artist_name(&a))
            .collect();
        let with_artist = artists.len() > 1;
        let choices = groups
            .iter()
            .map(|g| {
                let first = first_of(&g.ids);
                let album = first.as_ref().and_then(|f| nonempty(&f.album)).unwrap_or_else(|| "Unknown Album".into());
                let label = match first.as_ref().and_then(artist_of) {
                    Some(a) if with_artist => format!("{a} — {album}"),
                    _ => album,
                };
                (label, g.ids.clone())
            })
            .collect();
        let active = groups.iter().position(|g| g.id == self.active_group()).unwrap_or(0);
        (choices, active)
    }

    /// Podaci aktivnog albuma za karticu: "izvođač · godina · žanr" i "N tracks ·
    /// trajanje · format · veličina".
    pub fn header_lines(&self) -> Option<(String, String)> {
        let (_, artist) = self.title_and_artist()?;
        let files = self.active_files();
        let first = files.first()?;
        let mut l2 = vec![artist];
        l2.extend(first.year.clone().filter(|s| !s.trim().is_empty()));
        l2.extend(first.genre.clone().filter(|s| !s.trim().is_empty()));
        let n = files.len();
        let total_ms: u64 = files.iter().map(|f| f.duration_ms()).sum();
        // CUE numere dele fajl — veličina po fizičkom fajlu.
        let mut seen = HashSet::new();
        let size: u64 = files
            .iter()
            .filter(|f| seen.insert(f.path.clone()))
            .map(|f| std::fs::metadata(&f.path).map(|m| m.len()).unwrap_or(f.file_size))
            .sum();
        let mut l3 = vec![format!("{} track{}", n, if n == 1 { "" } else { "s" })];
        if total_ms > 0 {
            l3.push(crate::library::format_total_duration(total_ms));
        }
        let fmt = |f: &AudioFile| format!("{} {}", f.codec, f.quality_string());
        let first_fmt = fmt(first);
        l3.push(if files.iter().all(|f| fmt(f) == first_fmt) { first_fmt } else { "Mixed formats".to_string() });
        l3.push(crate::library::format_file_size(size));
        Some((l2.join(" · "), l3.join(" · ")))
    }

    // ── Izmene ───────────────────────────────────────────────────────────────

    /// Dodaje numere u album (bez duplikata: putanja + CUE početak). Vraća broj
    /// stvarno dodatih. Novi album: prvo `clear()`.
    pub fn add(&mut self, new_files: Vec<AudioFile>) -> usize {
        let key = |f: &AudioFile| (f.path.clone(), f.cue_track.as_ref().map(|t| t.start_ms));
        let mut seen: HashSet<_> = self.files.iter().map(key).collect();
        let mut added = 0;
        for f in new_files {
            if seen.insert(key(&f)) {
                self.snapshot.insert(f.id, f.clone());
                self.files.push(f);
                added += 1;
            }
        }
        if added == 0 {
            return 0;
        }
        sort_files(&mut self.files);

        // Imena pri učitavanju (Reset Names) — reload posle rename-a ih ne pregazi.
        if !std::mem::take(&mut self.preserve_names) {
            self.original_names = self.files.iter().map(|f| f.path.clone()).collect();
        }

        self.assign_groups();
        // Omot po albumu: novi album ga traži; dodavanje u album sa predlogom iz
        // foldera može doneti embedovan omot (on pobeđuje predlog). Ručni izbor ostaje.
        self.detect_covers();
        self.emit(Event::FilesChanged);
        self.update_dirty();
        added
    }

    /// Novi album zamenjuje trenutni — jedan `FilesChanged` (bez treptanja praznog
    /// ekrana između). Vraća broj dodatih numera.
    pub fn replace(&mut self, new_files: Vec<AudioFile>) -> usize {
        self.files.clear();
        self.snapshot.clear();
        self.reset_groups();
        let added = self.add(new_files);
        self.emit(Event::CoverChanged);
        if added == 0 {
            self.emit(Event::FilesChanged);
            self.update_dirty();
        }
        added
    }

    /// Uklanja numere po id-u. Prazan album gubi i omot.
    pub fn remove(&mut self, ids: &HashSet<u64>) {
        if ids.is_empty() {
            return;
        }
        let before = self.files.len();
        self.files.retain(|f| !ids.contains(&f.id));
        if self.files.len() == before {
            return;
        }
        for id in ids {
            self.snapshot.remove(id);
        }
        if self.files.is_empty() {
            self.reset_groups();
            self.emit(Event::CoverChanged);
        } else {
            self.prune_groups(ids);
        }
        self.emit(Event::FilesChanged);
        self.update_dirty();
    }

    /// Prazni album (numere, snapshot, omot). `original_names` ostaje za Reset Names.
    pub fn clear(&mut self) {
        self.files.clear();
        self.snapshot.clear();
        self.reset_groups();
        self.emit(Event::CoverChanged);
        self.emit(Event::FilesChanged);
        self.update_dirty();
    }

    /// Sledeće dodavanje (reload posle rename-a) zadržava imena pri učitavanju.
    pub fn preserve_names_on_next_add(&mut self) {
        self.preserve_names = true;
    }

    /// Izmena tagova (pending do Save). Zatvaranje dobija sve numere.
    pub fn edit<R>(&mut self, f: impl FnOnce(&mut Vec<AudioFile>) -> R) -> R {
        let r = f(&mut self.files);
        self.emit(Event::TagsChanged);
        self.update_dirty();
        r
    }

    /// Odbacuje sve nesačuvane izmene: tagove i omot.
    pub fn revert(&mut self) {
        if self.covers != self.saved_covers {
            self.covers = self.saved_covers.clone();
            self.emit(Event::CoverChanged);
        }
        self.revert_tags();
    }

    /// Vraća tagove na sačuvano stanje (omot se ne dira).
    pub fn revert_tags(&mut self) {
        for f in self.files.iter_mut() {
            if let Some(o) = self.snapshot.get(&f.id) {
                f.title = o.title.clone();
                f.track_number = o.track_number;
                f.artist = o.artist.clone();
                f.album = o.album.clone();
                f.album_artist = o.album_artist.clone();
                f.year = o.year.clone();
                f.genre = o.genre.clone();
                f.total_tracks = o.total_tracks;
                f.disc_number = o.disc_number;
                f.disc_total = o.disc_total;
                f.compilation = o.compilation;
                f.cue_track = o.cue_track.clone();
            }
        }
        self.emit(Event::TagsChanged);
        self.update_dirty();
    }

    /// Posle uspešnog upisa: trenutno stanje postaje sačuvano. ARTIST u snapshot-u je
    /// EFEKTIVNA vrednost (ono što je upisano: za ne-VA = album artist), dok
    /// `f.artist` u memoriji ostaje prazan da i dalje prati album artist.
    pub fn mark_saved(&mut self, wrote_cover: &HashSet<u32>) {
        self.snapshot.clear();
        for f in self.files.iter() {
            let mut entry = f.clone();
            entry.artist = effective_track_artist(f);
            self.snapshot.insert(f.id, entry);
        }
        // Upisan omot je sada embedovan u numere tog albuma.
        let before = self.cover();
        for g in self.groups().into_iter().filter(|g| wrote_cover.contains(&g.id)) {
            let first = self.files.iter().find(|f| f.id == g.ids[0]).map(|f| f.path.clone());
            if let Some(p) = first {
                self.covers.insert(g.id, CoverSource::Embedded(p));
            }
        }
        self.saved_covers = self.covers.clone();
        if self.cover() != before {
            self.emit(Event::CoverChanged);
        }
        self.update_dirty();
    }

    /// Omot sa diska za AKTIVNI album (pending do Save). Ručni izbor pobeđuje
    /// embedovan omot.
    pub fn set_cover(&mut self, path: PathBuf) {
        self.set_cover_for(self.active, path);
    }

    /// Omot sa diska za album `group` (pending do Save).
    pub fn set_cover_for(&mut self, group: u32, path: PathBuf) {
        if group == 0 {
            return;
        }
        let cover = CoverSource::Staged(path);
        if self.covers.get(&group) != Some(&cover) {
            self.covers.insert(group, cover);
            if group == self.active {
                self.emit(Event::CoverChanged);
            }
        }
        self.update_dirty();
    }

    /// Spaja albume u jedan (prvi po redu u listi) — npr. MusicBrainz "All Albums as
    /// Discs": albumi su bili diskovi jednog izdanja. Omot: prvi album koji ga ima.
    /// Revert vraća tagove, ali albumi ostaju spojeni.
    pub fn merge_groups(&mut self, which: &HashSet<u32>) {
        let order: Vec<u32> = self.groups().into_iter().map(|g| g.id).filter(|g| which.contains(g)).collect();
        let Some((&target, others)) = order.split_first() else { return };
        if others.is_empty() {
            return;
        }
        for v in self.group_of.values_mut() {
            if others.contains(v) {
                *v = target;
            }
        }
        for (g, _) in self.group_keys.iter_mut() {
            if others.contains(g) {
                *g = target;
            }
        }
        let mut seen = HashSet::new();
        self.group_keys.retain(|k| seen.insert(k.clone()));
        for m in [&mut self.covers, &mut self.saved_covers] {
            let cover = order.iter().filter_map(|g| m.get(g)).find(|c| c.is_some()).cloned();
            for g in others {
                m.remove(g);
            }
            match cover {
                Some(c) => m.insert(target, c),
                None => m.remove(&target),
            };
        }
        if others.contains(&self.active) {
            self.active = target;
        }
        sort_files(&mut self.files);
        self.emit(Event::ActiveChanged);
        self.emit(Event::CoverChanged);
        self.emit(Event::FilesChanged);
        self.update_dirty();
    }

    // ── Interno ──────────────────────────────────────────────────────────────

    fn reset_groups(&mut self) {
        self.group_of.clear();
        self.group_keys.clear();
        self.covers.clear();
        self.saved_covers.clear();
        self.active = 0;
    }

    /// Nove numere u album: postojeći album istog ključa ili novi. Bez aktivnog →
    /// prvi album u listi.
    fn assign_groups(&mut self) {
        let new: Vec<(u64, Vec<String>)> = self
            .files
            .iter()
            .filter(|f| !self.group_of.contains_key(&f.id))
            .map(|f| (f.id, group_keys(f)))
            .collect();
        for (id, mine) in new {
            let g = match self.group_keys.iter().find(|(_, k)| mine.contains(k)) {
                Some((g, _)) => *g,
                None => {
                    self.next_group += 1;
                    self.next_group
                }
            };
            for k in mine {
                if !self.group_keys.iter().any(|(kg, kk)| *kg == g && *kk == k) {
                    self.group_keys.push((g, k));
                }
            }
            self.group_of.insert(id, g);
        }
        let active = self.active;
        if active == 0 || !self.groups().iter().any(|g| g.id == active) {
            if let Some(first) = self.groups().first() {
                self.active = first.id;
                self.emit(Event::ActiveChanged);
            }
        }
    }

    /// Uklonjene numere: prazni albumi nestaju (sa omotom); aktivni → prvi preostali.
    fn prune_groups(&mut self, removed: &HashSet<u64>) {
        for id in removed {
            self.group_of.remove(id);
        }
        let alive: HashSet<u32> = self.groups().iter().map(|g| g.id).collect();
        self.group_keys.retain(|(g, _)| alive.contains(g));
        self.covers.retain(|g, _| alive.contains(g));
        self.saved_covers.retain(|g, _| alive.contains(g));
        if !alive.contains(&self.active) {
            if let Some(first) = self.groups().first() {
                self.active = first.id;
                self.emit(Event::ActiveChanged);
                self.emit(Event::CoverChanged);
            }
        }
    }

    /// Omot za albume bez njega (i bez ručnog izbora): embedovan u numeru albuma →
    /// slika iz foldera (`folder_covers`). Predlog — postaje i sačuvano stanje.
    fn detect_covers(&mut self) {
        let before = self.cover();
        let mut need: Vec<(u32, PathBuf)> = Vec::new();
        for g in self.groups() {
            let cur = self.cover_of(g.id);
            let saved = self.saved_covers.get(&g.id).cloned().unwrap_or_default();
            if cur != saved || matches!(cur, CoverSource::Embedded(_)) {
                continue;
            }
            let files = self.files_of(g.id);
            if let Some(src) = files.iter().find(|f| f.has_embedded_cover) {
                let c = CoverSource::Embedded(src.path.clone());
                self.covers.insert(g.id, c.clone());
                self.saved_covers.insert(g.id, c);
            } else if !cur.is_some() {
                if let Some(dir) = files.first().and_then(|f| f.path.parent().map(Path::to_path_buf)) {
                    need.push((g.id, dir));
                }
            }
        }
        for (g, img) in folder_covers(&need) {
            let c = CoverSource::Folder(img);
            self.covers.insert(g, c.clone());
            self.saved_covers.insert(g, c);
        }
        if self.cover() != before {
            self.emit(Event::CoverChanged);
        }
    }

    fn update_dirty(&mut self) {
        let dirty = self.compute_dirty();
        if self.dirty != dirty {
            self.dirty = dirty;
            self.emit(Event::DirtyChanged);
        }
    }

    /// Ima li izmena za upis: tagovi vs snapshot, ili omot koji je izabrao korisnik.
    fn compute_dirty(&self) -> bool {
        if self.covers != self.saved_covers {
            return true;
        }
        let norm = |o: &Option<String>| {
            o.as_ref()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        };
        self.files.iter().any(|f| {
            let Some(o) = self.snapshot.get(&f.id) else {
                return false;
            };
            let album_level = f.album != o.album
                || f.album_artist != o.album_artist
                || f.year != o.year
                || f.genre != o.genre
                || f.total_tracks != o.total_tracks
                || f.disc_number != o.disc_number
                || f.disc_total != o.disc_total
                || f.compilation != o.compilation;
            // Per-track se piše samo za pojedinačne fajlove (CUE = jedan fajl).
            // ARTIST preko effective_track_artist: ne-VA album sa praznim ARTIST i
            // popunjenim Album Artist bi upisom dobio ARTIST → to je izmena.
            let per_track = f.cue_track.is_none()
                && (f.title != o.title
                    || f.track_number != o.track_number
                    || norm(&effective_track_artist(f)) != norm(&o.artist));
            album_level || per_track
        })
    }
}

/// Redosled: folder, pa disk, numera i ime fajla (prirodno) — pesme dodate jedna
/// po jedna stoje po redu albuma, a više foldera ne meša numere.
fn sort_files(files: &mut [AudioFile]) {
    use crate::models::album_parts::{album_of, album_titles};
    use crate::file_types::natural_cmp;
    // Više albuma u listi (npr. "priča prva" / "priča druga"): prvo po albumu, redom.
    let titles = album_titles(files);
    let album_idx = |f: &AudioFile| {
        if titles.len() > 1 {
            titles.iter().position(|t| *t == album_of(f)).unwrap_or(0)
        } else {
            0
        }
    };
    files.sort_by(|a, b| {
        let da = a.path.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
        let db = b.path.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
        album_idx(a)
            .cmp(&album_idx(b))
            .then_with(|| natural_cmp(&da, &db))
            .then(a.disc_number.unwrap_or(0).cmp(&b.disc_number.unwrap_or(0)))
            .then(a.track_number.unwrap_or(0).cmp(&b.track_number.unwrap_or(0)))
            .then_with(|| natural_cmp(&a.filename, &b.filename))
    });
}

/// Slika iz foldera za albume bez omota (`(album, folder njegove prve numere)`,
/// redom kao u listi):
/// 1. `cover.jpg` / `folder.jpg`… u folderu albuma;
/// 2. inače slike u folderu albuma — ili u folderu iznad, kad je u njemu više albuma
///    (posebni albumi iz CUE-a u podfolderima): jedna slika za jedan album, ili
///    tačno onoliko slika koliko albuma, sa različitim brojem u imenu ("Koncert1.jpg",
///    "Koncert2.jpg") → redom po broju.
fn folder_covers(need: &[(u32, PathBuf)]) -> Vec<(u32, PathBuf)> {
    let mut out = Vec::new();
    let mut rest: Vec<(u32, PathBuf)> = Vec::new();
    for (g, dir) in need {
        match find_folder_cover(dir) {
            Some(img) => out.push((*g, img)),
            None => rest.push((*g, dir.clone())),
        }
    }
    // Folder slika za svaki preostali album: njegov folder ako ima slika, inače
    // folder iznad ako ga deli sa još nekim albumom.
    let shared_parent = |dir: &Path| {
        let parent = dir.parent();
        parent.is_some() && rest.iter().filter(|(_, d)| d.parent() == parent).count() > 1
    };
    let mut buckets: Vec<(PathBuf, Vec<u32>)> = Vec::new();
    for (g, dir) in &rest {
        let img_dir = if !images_in(dir).is_empty() {
            Some(dir.clone())
        } else if shared_parent(dir) {
            dir.parent().map(Path::to_path_buf)
        } else {
            None
        };
        let Some(img_dir) = img_dir else { continue };
        match buckets.iter_mut().find(|(d, _)| *d == img_dir) {
            Some((_, gs)) => gs.push(*g),
            None => buckets.push((img_dir, vec![*g])),
        }
    }
    for (dir, groups) in buckets {
        let imgs = images_in(&dir);
        if groups.len() == 1 && imgs.len() == 1 {
            out.push((groups[0], imgs[0].clone()));
            continue;
        }
        if imgs.len() != groups.len() {
            continue;
        }
        let mut numbered: Vec<(u64, PathBuf)> =
            imgs.iter().filter_map(|p| Some((trailing_number(p)?, p.clone()))).collect();
        numbered.sort();
        numbered.dedup_by_key(|(n, _)| *n);
        if numbered.len() == groups.len() {
            out.extend(groups.into_iter().zip(numbered.into_iter().map(|(_, p)| p)));
        }
    }
    out
}

/// Slike u folderu (jpg, png, webp), prirodnim redom.
fn images_in(dir: &Path) -> Vec<PathBuf> {
    let mut imgs: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|r| {
            r.flatten()
                .map(|e| e.path())
                .filter(|p| p.is_file())
                .filter(|p| {
                    p.extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| ["jpg", "jpeg", "png", "webp"].contains(&e.to_lowercase().as_str()))
                })
                .collect()
        })
        .unwrap_or_default();
    imgs.sort_by(|a, b| {
        crate::file_types::natural_cmp(&a.to_string_lossy(), &b.to_string_lossy())
    });
    imgs
}

/// Broj na kraju imena slike ("NovogodisnjiKoncert2" → 2, "scan_01" → 1).
fn trailing_number(p: &Path) -> Option<u64> {
    let stem = p.file_stem()?.to_str()?;
    let digits: String = stem.chars().rev().take_while(|c| c.is_ascii_digit()).collect();
    digits.chars().rev().collect::<String>().parse().ok()
}

/// Slika omota u folderu albuma (cover / folder / front / album; jpg, png, webp).
fn find_folder_cover(dir: &Path) -> Option<PathBuf> {
    const NAMES: [&str; 4] = ["cover", "folder", "front", "album"];
    const EXTS: [&str; 4] = ["jpg", "jpeg", "png", "webp"];
    let files: Vec<(PathBuf, String, String)> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let stem = p.file_stem()?.to_str()?.to_lowercase();
            let ext = p.extension()?.to_str()?.to_lowercase();
            Some((p, stem, ext))
        })
        .collect();
    NAMES.iter().find_map(|name| {
        EXTS.iter().find_map(|ext| {
            files
                .iter()
                .find(|(_, s, e)| s == name && e == ext)
                .map(|(p, _, _)| p.clone())
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(dir: &str, n: u32, title: &str) -> AudioFile {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1_000_000);
        let path = PathBuf::from(format!("/nonexistent/{dir}/{n:02}.flac"));
        AudioFile {
            id: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            filename: path.file_name().unwrap().to_string_lossy().into(),
            path,
            sample_rate: 44100,
            bit_depth: 16,
            bitrate_kbps: None,
            codec: "FLAC".into(),
            lossless: true,
            file_size: 1,
            total_ms: 1000,
            title: Some(title.into()),
            track_number: Some(n),
            artist: Some("Artist".into()),
            album: Some("Album".into()),
            album_artist: Some("Artist".into()),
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
    fn lock_message_by_format() {
        let mut s = Album::new();
        s.set_require_hires(true);
        let mut a = track("l", 1, "A");
        a.bit_depth = 24;
        let b = track("l", 2, "B");
        s.add(vec![a, b]);
        assert_eq!(
            s.lock_message().as_deref(),
            Some("1 of 2 tracks is Hi-Res FLAC — convert it to enable tagging")
        );
        s.set_require_hires(false);
        assert!(!s.needs_conversion());
        assert_eq!(s.lock_message(), None);
    }

    #[test]
    fn add_dedups_and_sorts() {
        let mut s = Album::new();
        let (a, b) = (track("x", 2, "B"), track("x", 1, "A"));
        assert_eq!(s.add(vec![a.clone(), b]), 2);
        assert_eq!(s.files()[0].track_number, Some(1));
        // Ista putanja = duplikat, čak i sa drugim id-em.
        assert_eq!(s.add(vec![track("x", 2, "B")]), 0);
        assert!(!s.is_dirty());
    }

    #[test]
    fn edit_revert_save() {
        let mut s = Album::new();
        s.add(vec![track("y", 1, "A")]);
        s.edit(|f| f[0].title = Some("New".into()));
        assert!(s.is_dirty());
        s.revert_tags();
        assert!(!s.is_dirty());
        assert_eq!(s.files()[0].title.as_deref(), Some("A"));

        s.edit(|f| f[0].year = Some("1991".into()));
        s.mark_saved(&HashSet::new());
        assert!(!s.is_dirty());
        s.revert_tags();
        assert_eq!(s.files()[0].year.as_deref(), Some("1991"));
    }

    #[test]
    fn empty_track_artist_follows_album_artist_after_save() {
        let mut s = Album::new();
        let mut t = track("z", 1, "A");
        t.artist = None;
        s.add(vec![t]);
        // Upis bi popunio ARTIST iz Album Artist-a → to je nesačuvana izmena.
        assert!(s.is_dirty());
        s.mark_saved(&HashSet::new());
        assert!(!s.is_dirty());
        assert_eq!(s.files()[0].artist, None);
    }

    #[test]
    fn folder_cover_is_a_suggestion_not_a_change() {
        let dir = std::env::temp_dir().join(format!("flacsmith-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Cover.JPG"), b"x").unwrap();
        let mut t = track("ignored", 1, "A");
        t.path = dir.join("01.flac");
        let mut s = Album::new();
        s.add(vec![t]);
        assert_eq!(s.cover(), CoverSource::Folder(dir.join("Cover.JPG")));
        assert!(!s.is_dirty());
        // Ručni izbor jeste izmena; Revert vraća predlog iz foldera.
        s.set_cover(dir.join("other.png"));
        assert!(s.is_dirty());
        s.revert();
        assert_eq!(s.cover(), CoverSource::Folder(dir.join("Cover.JPG")));
        assert!(!s.is_dirty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn albums_have_their_own_cover_and_active_album() {
        let dir = std::env::temp_dir().join(format!("flacsmith-groups-{}", std::process::id()));
        let (a_dir, b_dir) = (dir.join("prva"), dir.join("druga"));
        std::fs::create_dir_all(&a_dir).unwrap();
        std::fs::create_dir_all(&b_dir).unwrap();
        // Slike u folderu iznad (posebni albumi iz CUE-a), redom po broju.
        std::fs::write(dir.join("Koncert2.jpg"), b"x").unwrap();
        std::fs::write(dir.join("Koncert1.jpg"), b"x").unwrap();
        let mut a = track("a", 1, "A");
        a.path = a_dir.join("01.flac");
        a.album = Some("Koncert, priča prva".into());
        let mut b = track("b", 1, "B");
        b.path = b_dir.join("01.flac");
        b.album = Some("Koncert, priča druga".into());
        let (a_id, b_id) = (a.id, b.id);
        let mut s = Album::new();
        s.add(vec![a, b]);
        let groups = s.groups();
        assert_eq!(groups.len(), 2);
        let (ga, gb) = (s.group_of(a_id).unwrap(), s.group_of(b_id).unwrap());
        assert_eq!(s.cover_of(ga), CoverSource::Folder(dir.join("Koncert1.jpg")));
        assert_eq!(s.cover_of(gb), CoverSource::Folder(dir.join("Koncert2.jpg")));
        assert!(!s.is_dirty());

        // Omot ide samo aktivnom albumu.
        s.set_active_group(gb);
        s.set_cover(PathBuf::from("/nonexistent/new.png"));
        assert_eq!(s.cover_of(gb), CoverSource::Staged(PathBuf::from("/nonexistent/new.png")));
        assert_eq!(s.cover_of(ga), CoverSource::Folder(dir.join("Koncert1.jpg")));
        assert!(s.is_dirty());

        // Promena naziva albuma ne menja grupu.
        s.edit(|f| f.iter_mut().for_each(|f| f.album = Some("Isti".into())));
        assert_eq!(s.groups().len(), 2);

        // Uklonjen aktivni album → aktivan je preostali.
        s.remove(&[b_id].into_iter().collect());
        assert_eq!(s.active_group(), ga);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn same_album_in_disc_folders_is_one_group() {
        let mut a = track("Album/CD1", 1, "A");
        a.disc_number = Some(1);
        let mut b = track("Album/CD2", 1, "B");
        b.disc_number = Some(2);
        let mut other = track("Other", 1, "C");
        other.album_artist = Some("Someone Else".into());
        let mut s = Album::new();
        s.add(vec![a, b, other]);
        assert_eq!(s.groups().len(), 2);
        assert_eq!(s.groups()[0].ids.len(), 2);
    }

    #[test]
    fn disc_marked_titles_are_one_album() {
        // Korisnikov slučaj: "CD1 - The Original Album" / "CD2 - Bonus material" u
        // folderima istih imena = diskovi jednog albuma.
        let mut a = track("Layla/CD1 - The Original Album", 1, "A");
        a.album = Some("CD1 - The Original Album".into());
        let mut b = track("Layla/CD2 - Bonus material", 1, "B");
        b.album = Some("CD2 - Bonus material".into());
        // "Live CD1" / "Live CD2" u različitim folderima — isti naziv bez oznake.
        let mut c = track("Live A", 1, "C");
        c.album = Some("Live CD1".into());
        let mut d = track("Live B", 1, "D");
        d.album = Some("Live (CD 2)".into());
        // Box set: CD1/ i CD2/ sa pravim, različitim nazivima — ostaju dva albuma.
        let mut e = track("Box/CD1", 1, "E");
        e.album = Some("Album A".into());
        let mut f = track("Box/CD2", 1, "F");
        f.album = Some("Album B".into());
        let mut s = Album::new();
        s.add(vec![a.clone(), b.clone(), c.clone(), d.clone(), e.clone(), f.clone()]);
        let g = |x: &AudioFile| s.group_of(x.id).unwrap();
        assert_eq!(g(&a), g(&b));
        assert_eq!(g(&c), g(&d));
        assert_ne!(g(&a), g(&c));
        assert_ne!(g(&e), g(&f));
        assert_eq!(s.groups().len(), 4);
    }

    #[test]
    fn merged_albums_keep_one_cover() {
        let mut a = track("m1", 1, "A");
        a.album = Some("One".into());
        let mut b = track("m2", 1, "B");
        b.album = Some("Two".into());
        let (a_id, b_id) = (a.id, b.id);
        let mut s = Album::new();
        s.add(vec![a, b]);
        let (ga, gb) = (s.group_of(a_id).unwrap(), s.group_of(b_id).unwrap());
        s.set_active_group(gb);
        s.set_cover(PathBuf::from("/nonexistent/b.jpg"));
        s.merge_groups(&[ga, gb].into_iter().collect());
        assert_eq!(s.groups().len(), 1);
        assert_eq!(s.group_of(b_id), Some(ga));
        assert_eq!(s.active_group(), ga);
        assert_eq!(s.cover(), CoverSource::Staged(PathBuf::from("/nonexistent/b.jpg")));
        assert!(s.is_dirty());
        s.revert();
        assert_eq!(s.groups().len(), 1);
        assert!(!s.is_dirty());
    }

    #[test]
    fn staged_cover_is_dirty_and_remove_empties() {
        let mut s = Album::new();
        let t = track("w", 1, "A");
        let id = t.id;
        s.add(vec![t]);
        s.set_cover(PathBuf::from("/nonexistent/cover.jpg"));
        assert!(s.is_dirty());
        s.revert();
        assert!(!s.is_dirty());
        assert_eq!(s.cover(), CoverSource::None);
        s.set_cover(PathBuf::from("/nonexistent/cover.jpg"));
        s.remove(&[id].into_iter().collect());
        assert!(s.is_empty());
        assert_eq!(s.cover(), CoverSource::None);
        assert!(!s.is_dirty());
    }
}
