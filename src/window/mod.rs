mod action_bar;
mod album_header;
mod conversion_run;
mod convert;
mod dialogs;
mod edit_album;
mod files;
mod filenames;
mod imp;
mod mb_dialog;
mod player;
mod rename;
mod save;
mod shortcuts;
mod track_list;

use files::is_image_file;
use crate::filename_tags::*;

use crate::settings::AppSettings;
use gtk::subclass::prelude::*;
use gtk::{gio, glib, prelude::*};
use libadwaita as adw;
use libadwaita::prelude::*;

glib::wrapper! {
    pub struct FlacsmithWindow(ObjectSubclass<imp::FlacsmithWindow>)
        @extends adw::ApplicationWindow, gtk::ApplicationWindow, gtk::Window, gtk::Widget,
        @implements gio::ActionGroup, gio::ActionMap, gtk::Accessible, gtk::Buildable,
                    gtk::ConstraintTarget, gtk::Native, gtk::Root, gtk::ShortcutManager;
}

impl FlacsmithWindow {
    pub fn new(app: &adw::Application) -> Self {
        glib::Object::builder().property("application", app).build()
    }

    fn setup_callbacks(&self) {
        self.setup_actions();
        self.setup_action_bar();
        self.imp()
            .session
            .set_require_hires(AppSettings::load().require_hires_conversion);
        self.setup_session();
        self.setup_track_list();
        self.setup_drag_and_drop();
        self.setup_album_header_dnd();
        self.setup_files_tab();
        self.setup_cover();
        self.setup_album_switcher();
        self.on_files_changed();
        self.update_cover_display();
    }

    /// Sve komande prozora su `win.*` akcije — dugmad, meniji i prečice ih samo
    /// pozivaju; dostupnost se menja na jednom mestu (`update_actions`).
    fn setup_actions(&self) {
        let action = |name: &str, f: fn(&Self)| {
            let a = gio::SimpleAction::new(name, None);
            a.connect_activate(glib::clone!(
                #[weak(rename_to = window)]
                self,
                move |_, _| f(&window)
            ));
            self.add_action(&a);
        };
        action("open-folder", Self::open_folder_chooser);
        action("open-files", Self::open_files_chooser);
        action("convert", Self::show_convert_dialog);
        action("save", Self::save);
        action("revert", |w| w.imp().session.revert());
        action("edit-album", Self::show_edit_album_dialog);
        action("musicbrainz", Self::show_musicbrainz_dialog);
        action("rename", Self::show_rename_dialog);
        action("tags-from-filenames", Self::show_tags_from_filenames_dialog);
        action("close-album", Self::close_album);
        action("delete-originals", Self::show_delete_originals_dialog);
        action("shortcuts", Self::show_shortcuts_dialog);
        // Prečice (Ctrl+O, Ctrl+S…) se registruju u `application.rs` (startup): ovde
        // prozor još nema aplikaciju, pa bi se tiho preskočile.
    }

    fn set_action_enabled(&self, name: &str, enabled: bool) {
        if let Some(a) = self.lookup_action(name).and_downcast::<gio::SimpleAction>() {
            a.set_enabled(enabled);
        }
    }

    /// Dostupnost akcija prema stanju albuma (prazan, CUE, izmene, konverzija u toku).
    fn update_actions(&self) {
        let imp = self.imp();
        let busy = imp.progress_box.is_visible() || imp.saving.get();
        let has = !imp.session.is_empty();
        let dirty = imp.session.is_dirty();
        let cue = imp.session.is_cue();
        // Tagovanje zaključano dok se ne konvertuje (banner objašnjava zašto).
        let locked = imp.session.needs_conversion();

        self.set_action_enabled("open-folder", !busy);
        self.set_action_enabled("open-files", !busy);
        self.set_action_enabled("convert", has && !busy);
        self.set_action_enabled("save", dirty && !busy && !locked);
        self.set_action_enabled("revert", dirty && !busy);
        self.set_action_enabled("edit-album", has && !busy && !locked);
        self.set_action_enabled("musicbrainz", has && !busy && !locked);
        self.set_action_enabled("tags-from-filenames", has && !busy && !locked);
        // CUE numere su virtuelne (jedan fizički fajl) — nema šta da se preimenuje.
        self.set_action_enabled("rename", has && !cue && !busy);
        self.set_action_enabled("close-album", has && !busy);
        // Kanta samo kad ima šta da se obriše (ne stalno neaktivna, bez konteksta).
        let originals = has && !busy && !self.original_dirs().is_empty();
        self.set_action_enabled("delete-originals", originals);
        imp.delete_originals_button.set_visible(originals);

        // Glavna akcija prati stanje albuma: format koji treba konvertovati →
        // Convert… je istaknut; inače je glavna akcija Save (donja traka).
        if has && locked {
            imp.convert_button.add_css_class("suggested-action");
        } else {
            imp.convert_button.remove_css_class("suggested-action");
        }
        // Zaključan album: izmene (npr. omot) se primenjuju konverzijom, ne Save-om.
        imp.save_label.set_label(if locked {
            "Unsaved Changes — applied when converting"
        } else {
            "Unsaved Changes"
        });
    }

    /// Zatvara album (lista prazna); nesačuvane izmene → pitanje.
    fn close_album(&self) {
        if !self.imp().session.is_dirty() {
            self.imp().session.clear();
            return;
        }
        let dialog = adw::AlertDialog::new(
            Some("Discard Unsaved Changes?"),
            Some("The album has tag changes that weren't written to the files."),
        );
        dialog.add_response("cancel", "_Cancel");
        dialog.add_response("discard", "_Discard");
        dialog.set_response_appearance("discard", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        dialog.connect_response(
            Some("discard"),
            glib::clone!(
                #[weak(rename_to = window)]
                self,
                move |_, _| window.imp().session.clear()
            ),
        );
        dialog.present(Some(self));
    }

    /// Zatvaranje prozora sa nesačuvanim izmenama: Save / Discard / Cancel.
    pub(crate) fn ask_save_before_close(&self) {
        let dialog = adw::AlertDialog::new(
            Some("Save Changes?"),
            Some("The album has tag changes that weren't written to the files. Changes which are not saved will be permanently lost."),
        );
        dialog.add_response("cancel", "_Cancel");
        dialog.add_response("discard", "_Discard");
        dialog.set_response_appearance("discard", adw::ResponseAppearance::Destructive);
        if self.imp().session.needs_conversion() {
            // Zaključan format se ne snima — izmene bi otišle samo u konverziju.
            dialog.set_body("The album has changes that are applied only when converting. They will be lost.");
            dialog.set_default_response(Some("cancel"));
        } else {
            dialog.add_response("save", "_Save");
            dialog.set_response_appearance("save", adw::ResponseAppearance::Suggested);
            dialog.set_default_response(Some("save"));
        }
        dialog.set_close_response("cancel");
        dialog.connect_response(
            None,
            glib::clone!(
                #[weak(rename_to = window)]
                self,
                move |_, response| match response {
                    "discard" => {
                        window.imp().force_close.set(true);
                        window.close();
                    }
                    "save" => window.save_then(|w| {
                        w.imp().force_close.set(true);
                        w.close();
                    }),
                    _ => {}
                }
            ),
        );
        dialog.present(Some(self));
    }

    /// Preferences su sačuvane — primeni ono što utiče na otvoren album.
    pub fn settings_changed(&self) {
        self.imp()
            .session
            .set_require_hires(AppSettings::load().require_hires_conversion);
    }

    /// Veže prozor za signale sesije — jedino mesto gde stanje albuma pokreće UI.
    fn setup_session(&self) {
        // Save traka: posle animacije sakrivanja skloni je (inače ostaje razmak ispod kartice).
        self.imp().save_revealer.connect_child_revealed_notify(|r| {
            if !r.is_child_revealed() && !r.reveals_child() {
                r.set_visible(false);
            }
        });
        let session = self.imp().session.clone();
        session.connect_files_changed(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| window.on_files_changed()
        ));
        session.connect_tags_changed(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| {
                window.rebuild_track_list();
                window.update_album_header();
            }
        ));
        session.connect_active_changed(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| window.on_active_album_changed()
        ));
        session.connect_cover_changed(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| window.update_cover_display()
        ));
        session.connect_dirty_notify(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| window.on_dirty_changed()
        ));
    }

    /// Skup numera se promenio: lista, prazan ekran, header, akcije, monitori.
    fn on_files_changed(&self) {
        let imp = self.imp();
        // Numera koja svira nestala / premeštena → stani.
        self.player_check_files();
        self.rebuild_track_list();
        self.sync_browser_loaded();
        let empty = imp.session.is_empty();
        imp.content_stack
            .set_visible_child_name(if empty { "empty" } else { "files" });
        if empty {
            self.close_tool_dialogs();
        }
        self.update_album_header();
        match imp.session.lock_message() {
            Some(msg) if !empty => {
                imp.lock_banner.set_title(&msg);
                imp.lock_banner.set_revealed(true);
            }
            _ => imp.lock_banner.set_revealed(false),
        }
        self.on_dirty_changed();
        // Prati foldere učitanih fajlova — obrisan fajl nestaje iz liste.
        self.setup_file_monitors();
    }

    /// Nesačuvane izmene: Save/Revert traka ispod kartice numera, "•" u naslovu, akcije.
    fn on_dirty_changed(&self) {
        let imp = self.imp();
        let dirty = imp.session.is_dirty();
        // Traka je u kontejneru kartica (razmak 12): vidljiva samo dok ima izmena ili
        // dok traje animacija sakrivanja (`setup_save_bar` je posle sakrije).
        if dirty {
            imp.save_revealer.set_visible(true);
        }
        imp.save_revealer.set_reveal_child(dirty);
        self.update_window_title();
        self.update_actions();
    }

    fn update_window_title(&self) {
        let imp = self.imp();
        match imp.session.title_and_artist() {
            Some((album, artist)) => {
                let title = if imp.session.is_dirty() { format!("• {album}") } else { album };
                imp.window_title.set_title(&title);
                imp.window_title.set_subtitle(&artist);
            }
            None => {
                imp.window_title.set_title("Flacsmith");
                imp.window_title.set_subtitle("");
            }
        }
    }

    // ── MusicBrainz Online Lookup ─────────────────────────────────────────────

}
/// Selektuje sav tekst u polju kad dobije fokus (klik/Tab).
fn add_select_all_on_focus<E>(editable: &E)
where
    E: IsA<gtk::Editable> + IsA<gtk::Widget> + Clone + 'static,
{
    let focus = gtk::EventControllerFocus::new();
    let weak = editable.downgrade();
    focus.connect_enter(move |_| {
        let weak = weak.clone();
        // Defer-ujemo: na fokus GTK sam pomera kursor, pa selekciju radimo posle.
        glib::idle_add_local_once(move || {
            if let Some(e) = weak.upgrade() {
                e.select_region(0, -1);
            }
        });
    });
    editable.add_controller(focus);
}

/// Ukupno trajanje albuma: "48 min" / "1 h 12 min".
fn format_total_duration(ms: u64) -> String {
    let mins = (ms + 30_000) / 60_000;
    if mins >= 60 {
        format!("{} h {} min", mins / 60, mins % 60)
    } else {
        format!("{} min", mins.max(1))
    }
}

pub(crate) fn format_file_size(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = KB * 1024;
    const GB: u64 = MB * 1024;
    if bytes >= GB {
        format!("{:.2} GB", bytes as f64 / GB as f64)
    } else if bytes >= MB {
        format!("{:.1} MB", bytes as f64 / MB as f64)
    } else if bytes >= KB {
        format!("{:.1} KB", bytes as f64 / KB as f64)
    } else {
        format!("{} B", bytes)
    }
}

