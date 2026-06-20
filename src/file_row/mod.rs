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
    pub fn new(audio_file: &AudioFile) -> Self {
        let row: Self = glib::Object::builder().build();
        row.setup_ui(audio_file);
        row
    }

    fn setup_ui(&self, audio_file: &AudioFile) {
        let imp = self.imp();

        // Set checkbox state
        imp.checkbox.set_active(audio_file.selected);

        // Set filename (CUE numera prikazuje "NN - Naslov")
        imp.filename_label.set_label(&audio_file.display_name());

        // Set quality info
        imp.quality_label.set_label(&audio_file.format_quality());

        // Set file size (CUE numera prikazuje trajanje)
        imp.size_label.set_label(&audio_file.format_size());

        // Store path + jedinstveni id za kasnije
        imp.path.replace(Some(audio_file.path.clone()));
        imp.id.set(audio_file.id);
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
    /// Ne dira checkbox (selekciju) ni id/path.
    pub fn refresh(&self, audio_file: &AudioFile) {
        let imp = self.imp();
        imp.filename_label.set_label(&audio_file.display_name());
        imp.quality_label.set_label(&audio_file.format_quality());
        imp.size_label.set_label(&audio_file.format_size());
    }
}
