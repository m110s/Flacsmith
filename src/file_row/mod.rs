mod imp;

use crate::models::AudioFile;
use gtk::subclass::prelude::*; // ← DODATO
use gtk::{glib, prelude::*};

glib::wrapper! {
    pub struct FileRow(ObjectSubclass<imp::FileRow>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl FileRow {
    pub fn new(audio_file: &AudioFile, tag_mode: bool) -> Self {
        let row: Self = glib::Object::builder().build();
        row.setup_ui(audio_file, tag_mode);
        row
    }

    fn setup_ui(&self, audio_file: &AudioFile, tag_mode: bool) {
        let imp = self.imp();

        // Set checkbox state
        imp.checkbox.set_active(audio_file.selected);

        // Glavni label (ime fajla ili tag) + meta linija zavise od moda.
        self.apply_name(audio_file, tag_mode);
        self.apply_meta(audio_file, tag_mode);

        // Store path + jedinstveni id za kasnije
        imp.path.replace(Some(audio_file.path.clone()));
        imp.id.set(audio_file.id);
    }

    /// Meta linija: Conversion → kvalitet + veličina; Tags → originalno ime fajla
    /// (vidiš ime na disku — korisno za File Edit / rename dok gledaš naslove).
    fn apply_meta(&self, audio_file: &AudioFile, tag_mode: bool) {
        let imp = self.imp();
        if tag_mode {
            imp.quality_label.set_label(&audio_file.filename);
            imp.quality_label
                .set_ellipsize(gtk::pango::EllipsizeMode::End);
            imp.quality_label.set_hexpand(true);
            imp.size_label.set_visible(false);
        } else {
            imp.quality_label.set_label(&audio_file.format_quality());
            imp.quality_label
                .set_ellipsize(gtk::pango::EllipsizeMode::None);
            imp.quality_label.set_hexpand(false);
            imp.size_label.set_visible(true);
            imp.size_label.set_label(&audio_file.format_size());
        }
    }

    /// Postavi glavni label prema modu: Conversion → ime fajla, Tags → "NN. Naslov".
    /// Netagovan red (bez naslova) u Tags modu dobija `.untagged-row` (dim + kurziv).
    fn apply_name(&self, audio_file: &AudioFile, tag_mode: bool) {
        let imp = self.imp();
        if tag_mode {
            let (text, untagged) = audio_file.tag_display_name();
            imp.filename_label.set_label(&text);
            if untagged {
                imp.filename_label.add_css_class("untagged-row");
            } else {
                imp.filename_label.remove_css_class("untagged-row");
            }
        } else {
            imp.filename_label.set_label(&audio_file.display_name());
            imp.filename_label.remove_css_class("untagged-row");
        }
    }

    pub fn is_selected(&self) -> bool {
        self.imp().checkbox.is_active()
    }

    pub fn set_selected(&self, selected: bool) {
        self.imp().checkbox.set_active(selected);
    }

    pub fn path(&self) -> Option<std::path::PathBuf> {
        self.imp().path.borrow().clone()
    }

    pub fn id(&self) -> u64 {
        self.imp().id.get()
    }

    /// Osveži labele iz ažuriranog `AudioFile` (npr. posle editovanja tagova).
    /// Ne dira checkbox (selekciju) ni id/path. `tag_mode` bira prikaz glavnog labela.
    pub fn refresh(&self, audio_file: &AudioFile, tag_mode: bool) {
        self.apply_name(audio_file, tag_mode);
        self.apply_meta(audio_file, tag_mode);
    }
}
