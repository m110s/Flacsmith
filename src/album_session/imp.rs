use flacsmith_core::album::Album;
use gtk::glib;
use gtk::glib::prelude::*;
use gtk::glib::subclass::prelude::*;
use gtk::glib::subclass::Signal;
use gtk::glib::ParamSpec;
use std::cell::RefCell;
use std::sync::OnceLock;

#[derive(Debug, Default)]
pub struct AlbumSession {
    /// Model albuma (flacsmith-core); događaji iz njega postaju signali.
    pub album: RefCell<Album>,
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
            "dirty" => self.album.borrow().is_dirty().to_value(),
            _ => unimplemented!(),
        }
    }
}
