//! Stanje albuma koji se uređuje (model bez UI-ja): numere, sačuvano stanje
//! tagova (snapshot), albumi (grupe) sa omotom po albumu, aktivni album i "dirty".
//! UI delovi samo slušaju signale: `files-changed`, `tags-changed`,
//! `cover-changed`, `active-changed` i `notify::dirty`.
//!
//! Lista može da ima više albuma (ceo folder izvođača, dva CUE-a "priča prva/druga").
//! Album = grupa numera određena pri dodavanju (`group_key`: naziv albuma + izvođač
//! albuma, bez taga — folder) i NE menja se kad se tagovi promene. Aktivni album
//! (izbor u listi / prekidač u kartici) je onaj čiji se omot i podaci prikazuju i
//! na koji se alati primenjuju; Save upisuje svakom albumu njegov omot.

mod imp;

use crate::models::audio_file::{effective_track_artist, AudioFile};
use gtk::glib;
use gtk::glib::prelude::*;
use gtk::glib::subclass::prelude::*;
use std::cell::Ref;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

glib::wrapper! {
    pub struct AlbumSession(ObjectSubclass<imp::AlbumSession>);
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

impl Default for AlbumSession {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl AlbumSession {
    pub fn new() -> Self {
        Self::default()
    }

    // ── Čitanje ──────────────────────────────────────────────────────────────

    pub fn files(&self) -> Ref<'_, Vec<AudioFile>> {
        self.imp().files.borrow()
    }

    pub fn is_empty(&self) -> bool {
        self.imp().files.borrow().is_empty()
    }

    /// Putanje fajlova na disku (CUE numere dele jednu).
    pub fn paths(&self) -> HashSet<PathBuf> {
        self.imp().files.borrow().iter().map(|f| f.path.clone()).collect()
    }

    /// Folderi albuma (`album_key`) — da li novo dodavanje pripada ovom albumu.
    pub fn album_keys(&self) -> HashSet<PathBuf> {
        use crate::models::audio_file::album_key;
        self.imp().files.borrow().iter().map(|f| album_key(&f.path)).collect()
    }

    pub fn is_cue(&self) -> bool {
        self.imp().files.borrow().iter().any(|f| f.cue_track.is_some())
    }

    /// Omot aktivnog albuma.
    pub fn cover(&self) -> CoverSource {
        self.cover_of(self.imp().active.get())
    }

    pub fn cover_of(&self, group: u32) -> CoverSource {
        self.imp().covers.borrow().get(&group).cloned().unwrap_or_default()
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
        let imp = self.imp();
        let files = imp.files.borrow();
        let group_of = imp.group_of.borrow();
        let mut out: Vec<AlbumGroup> = Vec::new();
        for f in files.iter() {
            let Some(&g) = group_of.get(&f.id) else { continue };
            match out.iter_mut().find(|a| a.id == g) {
                Some(a) => a.ids.push(f.id),
                None => out.push(AlbumGroup { id: g, ids: vec![f.id] }),
            }
        }
        out
    }

    pub fn group_of(&self, file_id: u64) -> Option<u32> {
        self.imp().group_of.borrow().get(&file_id).copied()
    }

    /// Aktivni album (0 = prazna lista).
    pub fn active_group(&self) -> u32 {
        self.imp().active.get()
    }

    /// Numere aktivnog albuma.
    pub fn active_files(&self) -> Vec<AudioFile> {
        self.files_of(self.active_group())
    }

    pub fn files_of(&self, group: u32) -> Vec<AudioFile> {
        let imp = self.imp();
        let group_of = imp.group_of.borrow();
        imp.files
            .borrow()
            .iter()
            .filter(|f| group_of.get(&f.id) == Some(&group))
            .cloned()
            .collect()
    }

    /// Izaberi aktivni album (izbor numere u listi, prekidač u kartici).
    pub fn set_active_group(&self, group: u32) {
        let exists = self.imp().group_keys.borrow().iter().any(|(g, _)| *g == group);
        if exists && self.imp().active.replace(group) != group {
            self.emit_by_name::<()>("active-changed", &[]);
            self.emit_by_name::<()>("cover-changed", &[]);
        }
    }

    pub fn original_names(&self) -> Vec<PathBuf> {
        self.imp().original_names.borrow().clone()
    }

    pub fn is_dirty(&self) -> bool {
        self.imp().dirty.get()
    }

    /// Zašto numeru treba konvertovati pre tagovanja (vidi `AudioFile::conversion_reason`).
    pub fn conversion_reason(&self, f: &AudioFile) -> Option<&'static str> {
        f.conversion_reason(self.imp().require_hires.get())
    }

    /// Tagovanje je zaključano dok se ne konvertuje (bar jedna numera nije u ciljnom
    /// formatu: CUE, WAV/AIFF, APE/WavPack, Hi-Res FLAC).
    pub fn needs_conversion(&self) -> bool {
        self.imp().files.borrow().iter().any(|f| self.conversion_reason(f).is_some())
    }

    /// Tekst za banner zaključanog albuma (`None` = tagovanje je dozvoljeno).
    pub fn lock_message(&self) -> Option<String> {
        let files = self.imp().files.borrow();
        let reasons: Vec<&str> = files.iter().filter_map(|f| self.conversion_reason(f)).collect();
        let first = *reasons.first()?;
        if first == "CUE image" {
            return Some(
                "This album is a CUE image — convert it to split the tracks and enable tagging"
                    .into(),
            );
        }
        let (n, total) = (reasons.len(), files.len());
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
    pub fn set_require_hires(&self, on: bool) {
        if self.imp().require_hires.replace(on) != on {
            self.emit_by_name::<()>("files-changed", &[]);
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

    // ── Izmene ───────────────────────────────────────────────────────────────

    /// Dodaje numere u album (bez duplikata: putanja + CUE početak). Vraća broj
    /// stvarno dodatih. Novi album: prvo `clear()`.
    pub fn add(&self, new_files: Vec<AudioFile>) -> usize {
        let imp = self.imp();
        let key = |f: &AudioFile| (f.path.clone(), f.cue_track.as_ref().map(|t| t.start_ms));
        let added = {
            let mut files = imp.files.borrow_mut();
            let mut snap = imp.snapshot.borrow_mut();
            let mut seen: HashSet<_> = files.iter().map(key).collect();
            let mut n = 0;
            for f in new_files {
                if seen.insert(key(&f)) {
                    snap.insert(f.id, f.clone());
                    files.push(f);
                    n += 1;
                }
            }
            if n > 0 {
                sort_files(&mut files);
            }
            n
        };
        if added == 0 {
            return 0;
        }

        // Imena pri učitavanju (Reset Names) — reload posle rename-a ih ne pregazi.
        if imp.preserve_names.replace(false) {
            // zadrži iskon
        } else {
            let paths = imp.files.borrow().iter().map(|f| f.path.clone()).collect();
            imp.original_names.replace(paths);
        }

        self.assign_groups();
        // Omot po albumu: novi album ga traži; dodavanje u album sa predlogom iz
        // foldera može doneti embedovan omot (on pobeđuje predlog). Ručni izbor ostaje.
        self.detect_covers();
        self.emit_by_name::<()>("files-changed", &[]);
        self.update_dirty();
        added
    }

    /// Novi album zamenjuje trenutni — jedan `files-changed` (bez treptanja praznog
    /// ekrana između). Vraća broj dodatih numera.
    pub fn replace(&self, new_files: Vec<AudioFile>) -> usize {
        let imp = self.imp();
        imp.files.borrow_mut().clear();
        imp.snapshot.borrow_mut().clear();
        self.reset_groups();
        let added = self.add(new_files);
        self.emit_by_name::<()>("cover-changed", &[]);
        if added == 0 {
            self.emit_by_name::<()>("files-changed", &[]);
            self.update_dirty();
        }
        added
    }

    /// Uklanja numere po id-u. Prazan album gubi i omot.
    pub fn remove(&self, ids: &HashSet<u64>) {
        let imp = self.imp();
        if ids.is_empty() {
            return;
        }
        let empty = {
            let mut files = imp.files.borrow_mut();
            let before = files.len();
            files.retain(|f| !ids.contains(&f.id));
            if files.len() == before {
                return;
            }
            let mut snap = imp.snapshot.borrow_mut();
            for id in ids {
                snap.remove(id);
            }
            files.is_empty()
        };
        if empty {
            self.reset_groups();
            self.emit_by_name::<()>("cover-changed", &[]);
        } else {
            self.prune_groups(ids);
        }
        self.emit_by_name::<()>("files-changed", &[]);
        self.update_dirty();
    }

    /// Prazni album (numere, snapshot, omot). `original_names` ostaje za Reset Names.
    pub fn clear(&self) {
        let imp = self.imp();
        imp.files.borrow_mut().clear();
        imp.snapshot.borrow_mut().clear();
        self.reset_groups();
        self.emit_by_name::<()>("cover-changed", &[]);
        self.emit_by_name::<()>("files-changed", &[]);
        self.update_dirty();
    }

    /// Sledeće dodavanje (reload posle rename-a) zadržava imena pri učitavanju.
    pub fn preserve_names_on_next_add(&self) {
        self.imp().preserve_names.set(true);
    }

    /// Izmena tagova (pending do Save). Zatvaranje dobija sve numere.
    pub fn edit<R>(&self, f: impl FnOnce(&mut Vec<AudioFile>) -> R) -> R {
        let r = f(&mut self.imp().files.borrow_mut());
        self.emit_by_name::<()>("tags-changed", &[]);
        self.update_dirty();
        r
    }

    /// Odbacuje sve nesačuvane izmene: tagove i omot.
    pub fn revert(&self) {
        let imp = self.imp();
        let saved = imp.saved_covers.borrow().clone();
        if *imp.covers.borrow() != saved {
            imp.covers.replace(saved);
            self.emit_by_name::<()>("cover-changed", &[]);
        }
        self.revert_tags();
    }

    /// Vraća tagove na sačuvano stanje (omot se ne dira).
    pub fn revert_tags(&self) {
        let imp = self.imp();
        {
            let snap = imp.snapshot.borrow();
            let mut files = imp.files.borrow_mut();
            for f in files.iter_mut() {
                if let Some(o) = snap.get(&f.id) {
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
        }
        self.emit_by_name::<()>("tags-changed", &[]);
        self.update_dirty();
    }

    /// Posle uspešnog upisa: trenutno stanje postaje sačuvano. ARTIST u snapshot-u je
    /// EFEKTIVNA vrednost (ono što je upisano: za ne-VA = album artist), dok
    /// `f.artist` u memoriji ostaje prazan da i dalje prati album artist.
    pub fn mark_saved(&self, wrote_cover: &HashSet<u32>) {
        let imp = self.imp();
        {
            let files = imp.files.borrow();
            let mut snap = imp.snapshot.borrow_mut();
            snap.clear();
            for f in files.iter() {
                let mut entry = f.clone();
                entry.artist = effective_track_artist(f);
                snap.insert(f.id, entry);
            }
        }
        // Upisan omot je sada embedovan u numere tog albuma.
        let before = self.cover();
        for g in self.groups().into_iter().filter(|g| wrote_cover.contains(&g.id)) {
            let first = imp.files.borrow().iter().find(|f| f.id == g.ids[0]).map(|f| f.path.clone());
            if let Some(p) = first {
                imp.covers.borrow_mut().insert(g.id, CoverSource::Embedded(p));
            }
        }
        imp.saved_covers.replace(imp.covers.borrow().clone());
        if self.cover() != before {
            self.emit_by_name::<()>("cover-changed", &[]);
        }
        self.update_dirty();
    }

    /// Omot sa diska za AKTIVNI album (pending do Save). Ručni izbor pobeđuje
    /// embedovan omot.
    pub fn set_cover(&self, path: PathBuf) {
        self.set_cover_for(self.active_group(), path);
    }

    /// Omot sa diska za album `group` (pending do Save).
    pub fn set_cover_for(&self, group: u32, path: PathBuf) {
        if group == 0 {
            return;
        }
        let cover = CoverSource::Staged(path);
        let changed = self.imp().covers.borrow().get(&group) != Some(&cover);
        if changed {
            self.imp().covers.borrow_mut().insert(group, cover);
            if group == self.active_group() {
                self.emit_by_name::<()>("cover-changed", &[]);
            }
        }
        self.update_dirty();
    }

    /// Spaja albume u jedan (prvi po redu u listi) — npr. MusicBrainz "All Albums as
    /// Discs": albumi su bili diskovi jednog izdanja. Omot: prvi album koji ga ima.
    /// Revert vraća tagove, ali albumi ostaju spojeni.
    pub fn merge_groups(&self, which: &HashSet<u32>) {
        let imp = self.imp();
        let order: Vec<u32> = self.groups().into_iter().map(|g| g.id).filter(|g| which.contains(g)).collect();
        let Some((&target, others)) = order.split_first() else { return };
        if others.is_empty() {
            return;
        }
        for v in imp.group_of.borrow_mut().values_mut() {
            if others.contains(v) {
                *v = target;
            }
        }
        {
            let mut keys = imp.group_keys.borrow_mut();
            for (g, _) in keys.iter_mut() {
                if others.contains(g) {
                    *g = target;
                }
            }
            let mut seen = HashSet::new();
            keys.retain(|k| seen.insert(k.clone()));
        }
        for map in [&imp.covers, &imp.saved_covers] {
            let mut m = map.borrow_mut();
            let cover = order.iter().filter_map(|g| m.get(g)).find(|c| c.is_some()).cloned();
            for g in others {
                m.remove(g);
            }
            match cover {
                Some(c) => m.insert(target, c),
                None => m.remove(&target),
            };
        }
        if others.contains(&imp.active.get()) {
            imp.active.set(target);
        }
        sort_files(&mut imp.files.borrow_mut());
        self.emit_by_name::<()>("active-changed", &[]);
        self.emit_by_name::<()>("cover-changed", &[]);
        self.emit_by_name::<()>("files-changed", &[]);
        self.update_dirty();
    }

    // ── Interno ──────────────────────────────────────────────────────────────

    fn reset_groups(&self) {
        let imp = self.imp();
        imp.group_of.borrow_mut().clear();
        imp.group_keys.borrow_mut().clear();
        imp.covers.borrow_mut().clear();
        imp.saved_covers.borrow_mut().clear();
        imp.active.set(0);
    }

    /// Nove numere u album: postojeći album istog ključa ili novi. Bez aktivnog →
    /// prvi album u listi.
    fn assign_groups(&self) {
        let imp = self.imp();
        {
            let files = imp.files.borrow();
            let mut group_of = imp.group_of.borrow_mut();
            let mut keys = imp.group_keys.borrow_mut();
            let new: Vec<&AudioFile> = files.iter().filter(|f| !group_of.contains_key(&f.id)).collect();
            for f in new {
                let mine = group_keys(f);
                let g = match keys.iter().find(|(_, k)| mine.contains(k)) {
                    Some((g, _)) => *g,
                    None => {
                        let g = imp.next_group.get() + 1;
                        imp.next_group.set(g);
                        g
                    }
                };
                for k in mine {
                    if !keys.iter().any(|(kg, kk)| *kg == g && *kk == k) {
                        keys.push((g, k));
                    }
                }
                group_of.insert(f.id, g);
            }
        }
        let active = imp.active.get();
        if active == 0 || !self.groups().iter().any(|g| g.id == active) {
            if let Some(first) = self.groups().first() {
                imp.active.set(first.id);
                self.emit_by_name::<()>("active-changed", &[]);
            }
        }
    }

    /// Uklonjene numere: prazni albumi nestaju (sa omotom); aktivni → prvi preostali.
    fn prune_groups(&self, removed: &HashSet<u64>) {
        let imp = self.imp();
        {
            let mut group_of = imp.group_of.borrow_mut();
            for id in removed {
                group_of.remove(id);
            }
        }
        let alive: HashSet<u32> = self.groups().iter().map(|g| g.id).collect();
        imp.group_keys.borrow_mut().retain(|(g, _)| alive.contains(g));
        imp.covers.borrow_mut().retain(|g, _| alive.contains(g));
        imp.saved_covers.borrow_mut().retain(|g, _| alive.contains(g));
        if !alive.contains(&imp.active.get()) {
            if let Some(first) = self.groups().first() {
                imp.active.set(first.id);
                self.emit_by_name::<()>("active-changed", &[]);
                self.emit_by_name::<()>("cover-changed", &[]);
            }
        }
    }

    /// Omot za albume bez njega (i bez ručnog izbora): embedovan u numeru albuma →
    /// slika iz foldera (`folder_covers`). Predlog — postaje i sačuvano stanje.
    fn detect_covers(&self) {
        let imp = self.imp();
        let before = self.cover();
        let mut need: Vec<(u32, PathBuf)> = Vec::new();
        for g in self.groups() {
            let cur = self.cover_of(g.id);
            let saved = imp.saved_covers.borrow().get(&g.id).cloned().unwrap_or_default();
            if cur != saved || matches!(cur, CoverSource::Embedded(_)) {
                continue;
            }
            let files = self.files_of(g.id);
            if let Some(src) = files.iter().find(|f| f.has_embedded_cover) {
                let c = CoverSource::Embedded(src.path.clone());
                imp.covers.borrow_mut().insert(g.id, c.clone());
                imp.saved_covers.borrow_mut().insert(g.id, c);
            } else if !cur.is_some() {
                if let Some(dir) = files.first().and_then(|f| f.path.parent().map(Path::to_path_buf)) {
                    need.push((g.id, dir));
                }
            }
        }
        for (g, img) in folder_covers(&need) {
            let c = CoverSource::Folder(img);
            imp.covers.borrow_mut().insert(g, c.clone());
            imp.saved_covers.borrow_mut().insert(g, c);
        }
        if self.cover() != before {
            self.emit_by_name::<()>("cover-changed", &[]);
        }
    }

    fn update_dirty(&self) {
        let dirty = self.compute_dirty();
        if self.imp().dirty.replace(dirty) != dirty {
            self.notify("dirty");
        }
    }

    /// Ima li izmena za upis: tagovi vs snapshot, ili omot koji je izabrao korisnik.
    fn compute_dirty(&self) -> bool {
        let imp = self.imp();
        if *imp.covers.borrow() != *imp.saved_covers.borrow() {
            return true;
        }
        let files = imp.files.borrow();
        let snap = imp.snapshot.borrow();
        let norm = |o: &Option<String>| {
            o.as_ref()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        };
        files.iter().any(|f| {
            let Some(o) = snap.get(&f.id) else {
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

    // ── Signali ──────────────────────────────────────────────────────────────

    pub fn connect_files_changed<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("files-changed", false, move |args| {
            f(&args[0].get::<Self>().unwrap());
            None
        })
    }

    pub fn connect_tags_changed<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("tags-changed", false, move |args| {
            f(&args[0].get::<Self>().unwrap());
            None
        })
    }

    pub fn connect_cover_changed<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("cover-changed", false, move |args| {
            f(&args[0].get::<Self>().unwrap());
            None
        })
    }

    pub fn connect_active_changed<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("active-changed", false, move |args| {
            f(&args[0].get::<Self>().unwrap());
            None
        })
    }

    pub fn connect_dirty_notify<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_notify_local(Some("dirty"), move |s, _| f(s))
    }
}

/// Redosled: folder, pa disk, numera i ime fajla (prirodno) — pesme dodate jedna
/// po jedna stoje po redu albuma, a više foldera ne meša numere.
fn sort_files(files: &mut [AudioFile]) {
    use crate::models::album_parts::{album_of, album_titles};
    use crate::sidebar::file_types::natural_cmp;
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
        crate::sidebar::file_types::natural_cmp(&a.to_string_lossy(), &b.to_string_lossy())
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
        let s = AlbumSession::new();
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
        let s = AlbumSession::new();
        let (a, b) = (track("x", 2, "B"), track("x", 1, "A"));
        assert_eq!(s.add(vec![a.clone(), b]), 2);
        assert_eq!(s.files()[0].track_number, Some(1));
        // Ista putanja = duplikat, čak i sa drugim id-em.
        assert_eq!(s.add(vec![track("x", 2, "B")]), 0);
        assert!(!s.is_dirty());
    }

    #[test]
    fn edit_revert_save() {
        let s = AlbumSession::new();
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
        let s = AlbumSession::new();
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
        let s = AlbumSession::new();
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
        let s = AlbumSession::new();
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
        let s = AlbumSession::new();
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
        let s = AlbumSession::new();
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
        let s = AlbumSession::new();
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
        let s = AlbumSession::new();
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
