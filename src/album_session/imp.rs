use super::CoverSource;
use crate::models::AudioFile;
use gtk::glib;
use gtk::glib::prelude::*;
use gtk::glib::subclass::prelude::*;
use gtk::glib::subclass::Signal;
use gtk::glib::ParamSpec;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::OnceLock;

#[derive(Debug, Default)]
pub struct AlbumSession {
    /// Numere albuma (redosled = prikaz: folder → disk → numera → ime).
    pub files: RefCell<Vec<AudioFile>>,
    /// Sačuvano stanje tagova po id-u (ono što je na disku) — za dirty i Revert.
    pub snapshot: RefCell<HashMap<u64, AudioFile>>,
    /// Imena fajlova pri učitavanju albuma — za "Reset Names".
    pub original_names: RefCell<Vec<PathBuf>>,
    /// Sledeće dodavanje ne pregazi `original_names` (reload posle rename-a).
    pub preserve_names: Cell<bool>,
    /// Album (grupa) svake numere po id-u — određuje se pri dodavanju i ne menja se
    /// izmenom tagova (MusicBrainz / Edit Album ne "rasturaju" album).
    pub group_of: RefCell<HashMap<u64, u32>>,
    /// Ključ albuma (naziv + izvođač albuma pri učitavanju) po id-u grupe, redom
    /// nastanka — nove numere istog albuma idu u postojeću grupu.
    pub group_keys: RefCell<Vec<(u32, String)>>,
    pub next_group: Cell<u32>,
    /// Aktivni album (kartica, omot, alati); 0 = nijedan.
    pub active: Cell<u32>,
    /// Omot po albumu.
    pub covers: RefCell<HashMap<u32, CoverSource>>,
    /// Omot kakav je u fajlovima / predlog iz foldera — Revert vraća na njega.
    pub saved_covers: RefCell<HashMap<u32, CoverSource>>,
    pub dirty: Cell<bool>,
    /// Preferences: Hi-Res FLAC se taguje tek posle konverzije.
    pub require_hires: Cell<bool>,
}

#[glib::object_subclass]
impl ObjectSubclass for AlbumSession {
    const NAME: &'static str = "FlacsmithAlbumSession";
    type Type = super::AlbumSession;
}

impl ObjectImpl for AlbumSession {
    fn signals() -> &'static [Signal] {
        static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
        SIGNALS.get_or_init(|| {
            vec![
                // Skup numera se promenio (dodavanje, uklanjanje, novi album, redosled).
                Signal::builder("files-changed").build(),
                // Vrednosti tagova su se promenile (izmena, Revert, Save).
                Signal::builder("tags-changed").build(),
                // Omot (aktivnog albuma) se promenio.
                Signal::builder("cover-changed").build(),
                // Aktivni album se promenio (kartica, omot, alati).
                Signal::builder("active-changed").build(),
            ]
        })
    }

    fn properties() -> &'static [ParamSpec] {
        static PROPS: OnceLock<Vec<ParamSpec>> = OnceLock::new();
        PROPS.get_or_init(|| {
            vec![glib::ParamSpecBoolean::builder("dirty")
                .blurb("Has changes not yet written to the files")
                .read_only()
                .build()]
        })
    }

    fn property(&self, _id: usize, pspec: &ParamSpec) -> glib::Value {
        match pspec.name() {
            "dirty" => self.dirty.get().to_value(),
            _ => unimplemented!(),
        }
    }
}
