//! Stanje albuma koji se uređuje (model bez UI-ja): numere, sačuvano stanje
//! tagova (snapshot), omot i "dirty". UI delovi samo slušaju signale:
//! `files-changed`, `tags-changed`, `cover-changed` i `notify::dirty`.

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

    pub fn cover(&self) -> CoverSource {
        self.imp().cover.borrow().clone()
    }

    /// Bajtovi omota (slika sa diska ili embedovan omot).
    pub fn cover_bytes(&self) -> Option<Vec<u8>> {
        match self.cover() {
            CoverSource::None => None,
            CoverSource::Embedded(src) => AudioFile::read_embedded_cover(&src),
            CoverSource::Folder(p) | CoverSource::Staged(p) => std::fs::read(p).ok(),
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

    /// Naslov albuma i izvođač za prikaz (iz prve numere).
    pub fn title_and_artist(&self) -> Option<(String, String)> {
        let files = self.imp().files.borrow();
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

        // Omot: prvo dodavanje u prazan album ga traži; dodavanje u album sa predlogom
        // iz foldera može doneti embedovan omot (on pobeđuje predlog).
        let cover_untouched = *imp.cover.borrow() == *imp.saved_cover.borrow();
        if cover_untouched && !matches!(*imp.cover.borrow(), CoverSource::Embedded(_)) {
            self.detect_cover();
            imp.saved_cover.replace(imp.cover.borrow().clone());
        }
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
        let old_cover = imp.cover.replace(CoverSource::None);
        imp.saved_cover.replace(CoverSource::None);
        let added = self.add(new_files);
        // `add` javlja omot samo kad ga nađe; stari omot koji je nestao javljamo ovde.
        if old_cover != CoverSource::None && *imp.cover.borrow() == CoverSource::None {
            self.emit_by_name::<()>("cover-changed", &[]);
        }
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
            imp.saved_cover.replace(CoverSource::None);
            self.set_cover_source(CoverSource::None);
        }
        self.emit_by_name::<()>("files-changed", &[]);
        self.update_dirty();
    }

    /// Prazni album (numere, snapshot, omot). `original_names` ostaje za Reset Names.
    pub fn clear(&self) {
        let imp = self.imp();
        imp.files.borrow_mut().clear();
        imp.snapshot.borrow_mut().clear();
        imp.saved_cover.replace(CoverSource::None);
        self.set_cover_source(CoverSource::None);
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
        let saved = self.imp().saved_cover.borrow().clone();
        self.set_cover_source(saved);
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
    pub fn mark_saved(&self, wrote_cover: bool) {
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
        if wrote_cover {
            let first = imp.files.borrow().first().map(|f| f.path.clone());
            self.set_cover_source(first.map(CoverSource::Embedded).unwrap_or_default());
        }
        imp.saved_cover.replace(imp.cover.borrow().clone());
        self.update_dirty();
    }

    /// Omot sa diska (pending do Save). Ručni izbor pobeđuje embedovan omot.
    pub fn set_cover(&self, path: PathBuf) {
        self.set_cover_source(CoverSource::Staged(path));
        self.update_dirty();
    }

    // ── Interno ──────────────────────────────────────────────────────────────

    fn set_cover_source(&self, cover: CoverSource) {
        let changed = *self.imp().cover.borrow() != cover;
        if changed {
            self.imp().cover.replace(cover);
            self.emit_by_name::<()>("cover-changed", &[]);
        }
    }

    /// Omot novog albuma: embedovan u fajl → `cover.jpg`/`folder.jpg`… u folderu.
    fn detect_cover(&self) {
        let (embedded, dir) = {
            let files = self.imp().files.borrow();
            (
                files.iter().find(|f| f.has_embedded_cover).map(|f| f.path.clone()),
                files.first().and_then(|f| f.path.parent().map(Path::to_path_buf)),
            )
        };
        if let Some(src) = embedded {
            self.set_cover_source(CoverSource::Embedded(src));
        } else if let Some(img) = dir.as_deref().and_then(find_folder_cover) {
            self.set_cover_source(CoverSource::Folder(img));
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
        if *imp.cover.borrow() != *imp.saved_cover.borrow() {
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
        s.mark_saved(false);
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
        s.mark_saved(false);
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
