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
    pub cover: RefCell<CoverSource>,
    /// Omot kakav je u fajlovima / predlog iz foldera — Revert vraća na njega.
    pub saved_cover: RefCell<CoverSource>,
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
                // Omot se promenio.
                Signal::builder("cover-changed").build(),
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
