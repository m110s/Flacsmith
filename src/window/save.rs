//! Save: upis nesačuvanih izmena (tagovi + omot) u fajlove, u pozadini.

use super::*;
use crate::models::AudioFile;
use crate::settings::AppSettings;
use gtk::subclass::prelude::*;
use gtk::glib;
use libadwaita as adw;

impl FlacsmithWindow {
    pub(super) fn save(&self) {
        self.save_then(|_| {});
    }

    /// Save: upisuje sve nesačuvane izmene (tagovi + omot) u fajlove, u pozadini;
    /// `then` se poziva posle uspešnog upisa.
    pub(super) fn save_then(&self, then: impl Fn(&Self) + 'static) {
        let imp = self.imp();
        // Zaključan format (WAV, CUE, Hi-Res…) se ne taguje — samo konverzija.
        if imp.saving.get() || imp.session.needs_conversion() {
            return;
        }
        let files: Vec<AudioFile> = imp.session.files().clone();
        if files.is_empty() {
            return;
        }
        let cover = imp.session.cover_bytes();
        let wrote_cover = cover.is_some();
        imp.saving.set(true);
        self.update_actions();

        let settings = AppSettings::load();
        let clean = settings.clean_foreign_tags;
        let preserve = settings.preserve_prefixes();
        let result = std::sync::Arc::new(std::sync::Mutex::new(None));
        let result_thread = std::sync::Arc::clone(&result);
        std::thread::spawn(move || {
            let r = crate::tag_writer::write_album_tags(files, cover, clean, preserve);
            *result_thread.lock().unwrap() = Some(r);
        });

        glib::timeout_add_local(
            std::time::Duration::from_millis(100),
            glib::clone!(
                #[weak(rename_to = window)]
                self,
                #[upgrade_or]
                glib::ControlFlow::Break,
                move || {
                    let Some(r) = result.lock().unwrap().take() else {
                        return glib::ControlFlow::Continue;
                    };
                    let imp = window.imp();
                    imp.saving.set(false);
                    match r {
                        Ok(_) => {
                            // Fajlovi sad sadrže tagove + omot → novo sačuvano stanje.
                            imp.session.mark_saved(wrote_cover);
                            window.update_actions();
                            let toast = adw::Toast::new("Changes saved");
                            toast.set_timeout(2);
                            imp.toast_overlay.add_toast(toast);
                            then(&window);
                        }
                        Err(e) => {
                            window.update_actions();
                            let toast = adw::Toast::new(&format!("Could not save — {}", e));
                            toast.set_timeout(6);
                            imp.toast_overlay.add_toast(toast);
                        }
                    }
                    glib::ControlFlow::Break
                }
            ),
        );
    }
}
