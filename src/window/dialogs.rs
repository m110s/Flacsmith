//! Alati albuma kao `AdwDialog`-ovi: Edit Album…, Rename Files…, Tags from
//! Filenames…, MusicBrainz…. Svaki ima Cancel + jedno glavno dugme u headerbaru.
//! Tag alati samo pune pending izmene sesije (Save / Revert u glavnom prozoru);
//! Rename je eksplicitna operacija nad fajlovima.

use super::{add_select_all_on_focus, imp, FlacsmithWindow};
use crate::settings::AppSettings;
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;

/// Lista sa numerama unutar grupe (izgled kao boxed-list).
fn boxed_list() -> gtk::ListBox {
    let list = gtk::ListBox::new();
    list.set_selection_mode(gtk::SelectionMode::None);
    list.add_css_class("boxed-list");
    list
}

/// Stranica sa fiksnim grupama gore i listom (pregled, rezultati) koja se skroluje
/// unutar svog okvira i popunjava ostatak visine. Vraća (stranica, lista, red
/// naslova liste — za dugme ili status uz naslov, sekcija liste).
pub(super) fn framed_page(
    groups: &[&adw::PreferencesGroup],
    list_title: &str,
) -> (gtk::Widget, gtk::ListBox, gtk::Box, gtk::Box) {
    let body = gtk::Box::new(gtk::Orientation::Vertical, 24);
    body.set_margin_top(24);
    body.set_margin_bottom(24);
    body.set_margin_start(12);
    body.set_margin_end(12);
    for g in groups {
        body.append(*g);
    }

    let section = gtk::Box::new(gtk::Orientation::Vertical, 12);
    section.set_vexpand(true);
    let heading_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let heading = gtk::Label::new(Some(list_title));
    heading.set_xalign(0.0);
    heading.set_hexpand(true);
    heading.add_css_class("heading");
    heading_row.append(&heading);
    section.append(&heading_row);

    let list = gtk::ListBox::new();
    list.set_selection_mode(gtk::SelectionMode::None);
    list.set_show_separators(true);
    list.set_valign(gtk::Align::Start);
    list.add_css_class("frame-list");
    let scroll = gtk::ScrolledWindow::new();
    scroll.set_hscrollbar_policy(gtk::PolicyType::Never);
    scroll.set_vexpand(true);
    scroll.set_child(Some(&list));
    let frame = gtk::Frame::new(None);
    frame.add_css_class("card");
    frame.add_css_class("view");
    frame.set_vexpand(true);
    frame.set_child(Some(&scroll));
    section.append(&frame);
    body.append(&section);

    let clamp = adw::Clamp::new();
    clamp.set_maximum_size(600);
    clamp.set_child(Some(&body));
    (clamp.upcast(), list, heading_row, section)
}

impl FlacsmithWindow {
    /// Red za izbor dela albuma (All / album / disk — `album_parts::parts`) u grupi
    /// dijaloga; `None` kad je album jedan deo (red se ne prikazuje).
    pub(super) fn part_combo_row(
        &self,
        group: &adw::PreferencesGroup,
        with_discs: bool,
        title: &str,
    ) -> Option<(adw::ComboRow, Vec<crate::models::album_parts::Part>)> {
        use crate::models::album_parts::{parts, Part};
        let parts = parts(&self.imp().session.files(), with_discs);
        if parts.is_empty() {
            return None;
        }
        let all = if parts.iter().any(|p| matches!(p, Part::Album(_))) { "All Albums" } else { "All Discs" };
        let labels: Vec<String> = parts
            .iter()
            .map(|p| if *p == Part::All { all.to_string() } else { p.label() })
            .collect();
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        let row = adw::ComboRow::new();
        row.set_title(title);
        row.set_subtitle("The rest of the list is left unchanged");
        row.set_model(Some(&gtk::StringList::new(&labels)));
        group.add(&row);
        Some((row, parts))
    }

    /// Jedinstvena veličina svih dijaloga: širina 640, visina prati visinu prozora
    /// (kao AdwPreferencesDialog) — Adw ga dodatno smanji ako prozor nije dovoljan.
    pub(super) fn dialog_size(&self) -> (i32, i32) {
        (640, (self.height() - 48).max(360))
    }

    /// Okvir dijaloga alata: Cancel (levo) + glavno dugme (desno).
    fn tool_dialog(
        &self,
        title: &str,
        primary: &str,
        page: &impl IsA<gtk::Widget>,
    ) -> (adw::Dialog, gtk::Button) {
        let dialog = adw::Dialog::new();
        dialog.set_title(title);
        let (w, h) = self.dialog_size();
        dialog.set_content_width(w);
        dialog.set_content_height(h);

        let header = adw::HeaderBar::new();
        header.set_show_start_title_buttons(false);
        header.set_show_end_title_buttons(false);
        let cancel = gtk::Button::with_mnemonic("_Cancel");
        let ok = gtk::Button::with_mnemonic(primary);
        ok.add_css_class("suggested-action");
        header.pack_start(&cancel);
        header.pack_end(&ok);
        cancel.connect_clicked(glib::clone!(
            #[weak]
            dialog,
            move |_| {
                dialog.close();
            }
        ));

        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(page));
        dialog.set_child(Some(&toolbar));
        dialog.set_default_widget(Some(&ok));
        (dialog, ok)
    }

    // ── Edit Album… ──────────────────────────────────────────────────────────

    pub(super) fn show_edit_album_dialog(&self) {
        if self.imp().session.is_empty() {
            return;
        }
        let page = adw::PreferencesPage::new();

        let album_group = adw::PreferencesGroup::new();
        album_group.set_title("Album");
        // Više albuma u listi (npr. "priča prva" / "priča druga"): uređuje se jedan.
        let part_combo = self.part_combo_row(&album_group, false, "Apply To");
        let entry = |title: &str, digits: bool| {
            let row = adw::EntryRow::new();
            row.set_title(title);
            if digits {
                row.set_input_purpose(gtk::InputPurpose::Digits);
            }
            add_select_all_on_focus(&row);
            album_group.add(&row);
            row
        };
        let album_row = entry("Album", false);
        let artist_row = entry("Album Artist", false);
        let year_row = entry("Year", false);
        let genre_row = entry("Genre", false);
        let total_tracks_row = entry("Total Tracks", true);
        let disc_total_row = entry("Total Discs", true);

        let va_switch = adw::SwitchRow::new();
        va_switch.set_title("Various Artists");
        va_switch.set_subtitle("Compilation — set an artist for each track below");
        album_group.add(&va_switch);
        page.add(&album_group);

        let tracks_group = adw::PreferencesGroup::new();
        tracks_group.set_title("Tracks");
        let tracks_list = boxed_list();
        tracks_group.add(&tracks_list);
        page.add(&tracks_group);

        let write_group = adw::PreferencesGroup::new();
        let clean_tags_switch = adw::SwitchRow::new();
        clean_tags_switch.set_title("Remove All Other Tags");
        clean_tags_switch.set_subtitle(
            "When saving, keep only standard tags (removes composer, comment, encoder…)",
        );
        clean_tags_switch.set_active(AppSettings::load().clean_foreign_tags);
        clean_tags_switch.connect_active_notify(|sw| {
            let mut s = AppSettings::load();
            s.clean_foreign_tags = sw.is_active();
            let _ = s.save();
        });
        write_group.add(&clean_tags_switch);
        page.add(&write_group);

        let (dialog, apply) = self.tool_dialog("Edit Album", "_Apply", &page);
        let editor = imp::EditorPanel {
            dialog: dialog.clone(),
            album_row,
            artist_row,
            year_row,
            genre_row,
            total_tracks_row,
            disc_total_row,
            va_switch: va_switch.clone(),
            clean_tags_switch,
            tracks_list,
            part_combo: part_combo.clone(),
        };
        self.imp().editor.replace(Some(editor.clone()));
        if let Some((row, _)) = &part_combo {
            let ed = editor.clone();
            row.connect_selected_notify(glib::clone!(
                #[weak(rename_to = window)]
                self,
                move |_| window.populate_editor(&ed)
            ));
        }
        self.populate_editor(&editor);

        va_switch.connect_active_notify(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[weak(rename_to = artist_row)]
            editor.artist_row,
            move |sw| {
                if sw.is_active()
                    && !artist_row.text().trim().eq_ignore_ascii_case("various artists")
                {
                    artist_row.set_text("Various Artists");
                }
                window.update_editor_track_visibility();
            }
        ));
        editor.disc_total_row.connect_changed(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| window.update_editor_track_visibility()
        ));
        apply.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| window.apply_editor()
        ));
        dialog.connect_closed(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| {
                window.imp().editor.replace(None);
                window.imp().editor_track_rows.borrow_mut().clear();
            }
        ));
        dialog.present(Some(self));
    }

    // ── Rename Files… ────────────────────────────────────────────────────────

    /// Rename čita iz fajlova posle preimenovanja (reload) — nesačuvane izmene bi
    /// nestale, a imena bi već bila iz njih. Zato: prvo Save.
    pub(super) fn show_rename_dialog(&self) {
        // Zaključan album se ne snima (izmene idu u konverziju).
        let session = &self.imp().session;
        if !session.is_dirty() || session.needs_conversion() {
            self.show_rename_dialog_now();
            return;
        }
        let dialog = adw::AlertDialog::new(
            Some("Save Changes First?"),
            Some("Files are renamed from their tags. Save the album's unsaved changes before renaming."),
        );
        dialog.add_response("cancel", "_Cancel");
        dialog.add_response("save", "_Save and Rename");
        dialog.set_response_appearance("save", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("save"));
        dialog.set_close_response("cancel");
        dialog.connect_response(
            Some("save"),
            glib::clone!(
                #[weak(rename_to = window)]
                self,
                move |_, _| window.save_then(|w| w.show_rename_dialog_now())
            ),
        );
        dialog.present(Some(self));
    }

    fn show_rename_dialog_now(&self) {
        if self.imp().session.is_empty() {
            return;
        }

        let pattern_group = adw::PreferencesGroup::new();
        pattern_group.set_title("File Name Pattern");
        pattern_group.set_description(Some(
            "%n = track number  •  %t = title  •  %a = artist  •  %d = disc",
        ));
        let pattern_combo = adw::ComboRow::new();
        pattern_combo.set_title("Pattern");
        pattern_combo.set_model(Some(&gtk::StringList::new(&[
            "%n - %t",
            "%n. %t",
            "%n - %a - %t",
            "%n. %a - %t",
            "%t",
            "%d-%n - %t",
            "%d.%n. %t",
            "%d.%n. %a - %t",
        ])));
        pattern_group.add(&pattern_combo);

        // Vraćanje imena kakva su bila pri učitavanju albuma (uz naslov liste).
        let (page, preview_list, heading_row, _) = framed_page(&[&pattern_group], "New Names");
        let restore = gtk::Button::with_label("Restore Original Names");
        restore.add_css_class("flat");
        restore.set_valign(gtk::Align::Center);
        let current: Vec<_> = self.imp().session.files().iter().map(|f| f.path.clone()).collect();
        restore.set_sensitive(self.imp().session.original_names() != current);
        heading_row.append(&restore);

        let (dialog, rename) = self.tool_dialog("Rename Files", "_Rename", &page);
        self.imp().file_editor.replace(Some(imp::FileEditPanel {
            dialog: dialog.clone(),
            pattern_combo: pattern_combo.clone(),
            preview_list,
        }));
        self.update_rename_preview();

        pattern_combo.connect_selected_notify(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| window.update_rename_preview()
        ));
        rename.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| window.rename_files()
        ));
        restore.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| window.reset_names()
        ));
        dialog.connect_closed(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| {
                window.imp().file_editor.replace(None);
            }
        ));
        dialog.present(Some(self));
    }

    // ── Tags from Filenames… ─────────────────────────────────────────────────

    pub(super) fn show_tags_from_filenames_dialog(&self) {
        if self.imp().session.is_empty() {
            return;
        }

        let group = adw::PreferencesGroup::new();
        group.set_title("File Name Pattern");
        group.set_description(Some(
            "%n = track number  •  %t = title  •  %a = artist  •  %d = disc. \
             Auto-detect tries common formats.",
        ));
        let pattern_combo = adw::ComboRow::new();
        pattern_combo.set_title("Pattern");
        pattern_combo.set_model(Some(&gtk::StringList::new(&[
            "Auto-detect",
            "%n_%t",
            "%n - %t",
            "%n. %t",
            "%n %t",
            "%a - %t",
            "%n - %a - %t",
            "%n_%a_%t",
            "%t",
            "%d-%n - %t",
            "%d.%n. %t",
        ])));
        group.add(&pattern_combo);
        let only_empty_switch = adw::SwitchRow::new();
        only_empty_switch.set_title("Only Fill Empty Tags");
        only_empty_switch.set_subtitle("Off: replace existing tags with values from the file names");
        only_empty_switch.set_active(AppSettings::load().names_only_fill_empty);
        only_empty_switch.connect_active_notify(|sw| {
            let mut s = AppSettings::load();
            s.names_only_fill_empty = sw.is_active();
            let _ = s.save();
        });
        group.add(&only_empty_switch);

        // Više albuma / diskova: imena fajlova samo za izabrani deo (npr. CD1 je već
        // sređen, CD2 iz imena) — ostali se ne diraju.
        let disc_combo = self.part_combo_row(&group, true, "Apply To");

        let (page, preview_list, _, section) = framed_page(&[&group], "Preview");
        // Sažetak ispod naslova liste: koliko se menja, ili zašto ništa.
        let status_label = gtk::Label::new(None);
        status_label.set_xalign(0.0);
        status_label.set_wrap(true);
        status_label.add_css_class("dim-label");
        status_label.add_css_class("caption");
        section.insert_child_after(&status_label, section.first_child().as_ref());

        let (dialog, apply) = self.tool_dialog("Tags from Filenames", "_Apply", &page);
        self.imp().lookup_panel.replace(Some(imp::LookupPanel {
            dialog: dialog.clone(),
            status_label,
            apply_btn: apply.clone(),
            pattern_combo: pattern_combo.clone(),
            preview_list,
            only_empty_switch: only_empty_switch.clone(),
            part_combo: disc_combo.clone(),
        }));
        self.update_lookup_preview();

        if let Some((row, _)) = &disc_combo {
            row.connect_selected_notify(glib::clone!(
                #[weak(rename_to = window)]
                self,
                move |_| window.update_lookup_preview()
            ));
        }

        pattern_combo.connect_selected_notify(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| window.update_lookup_preview()
        ));
        only_empty_switch.connect_active_notify(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| window.update_lookup_preview()
        ));
        apply.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| window.apply_lookup_from_filenames()
        ));
        dialog.connect_closed(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| {
                window.imp().lookup_panel.replace(None);
            }
        ));
        dialog.present(Some(self));
    }

    // ── MusicBrainz… ─────────────────────────────────────────────────────────

    pub(super) fn show_musicbrainz_dialog(&self) {
        if self.imp().session.is_empty() {
            return;
        }

        let search_group = adw::PreferencesGroup::new();
        search_group.set_title("Search MusicBrainz");
        search_group.set_description(Some("Find this album in the open MusicBrainz database."));
        let search_btn = gtk::Button::with_label("Search");
        search_btn.set_valign(gtk::Align::Center);
        search_group.set_header_suffix(Some(&search_btn));
        let album_row = adw::EntryRow::new();
        album_row.set_title("Album");
        let artist_row = adw::EntryRow::new();
        artist_row.set_title("Artist");
        search_group.add(&album_row);
        search_group.add(&artist_row);

        let settings = AppSettings::load();
        let opts_group = adw::PreferencesGroup::new();
        let only_empty_switch = adw::SwitchRow::new();
        only_empty_switch.set_title("Only Fill Empty Tags");
        only_empty_switch.set_active(settings.mb_only_fill_empty);
        let titles_switch = adw::SwitchRow::new();
        titles_switch.set_title("Set Track Titles");
        titles_switch.set_subtitle("Match titles by track number");
        titles_switch.set_active(settings.mb_set_track_titles);
        // Više albuma / diskova: izdanje ide na jedan deo (bira se i sam, po naslovima).
        let part_combo = self.part_combo_row(&opts_group, true, "Apply To");
        opts_group.add(&only_empty_switch);
        opts_group.add(&titles_switch);
        only_empty_switch.connect_active_notify(|sw| {
            let mut s = AppSettings::load();
            s.mb_only_fill_empty = sw.is_active();
            let _ = s.save();
        });
        titles_switch.connect_active_notify(|sw| {
            let mut s = AppSettings::load();
            s.mb_set_track_titles = sw.is_active();
            let _ = s.save();
        });

        // Naš album (za poređenje sa izdanjima) — treći red pretrage, samo prikaz,
        // isti izgled kao polja iznad (mali natpis, vrednost ispod).
        let ours = adw::ActionRow::new();
        ours.set_use_markup(false);
        ours.add_css_class("property");
        ours.set_title("Your Album");
        search_group.add(&ours);

        // Izdanja: okvir sa unutrašnjim skrolom; status ispod naslova.
        let (page, results_list, _, section) =
            framed_page(&[&search_group, &opts_group], "Releases");
        let status_label = gtk::Label::new(None);
        status_label.set_xalign(0.0);
        status_label.set_wrap(true);
        status_label.add_css_class("dim-label");
        status_label.add_css_class("caption");
        section.insert_child_after(&status_label, section.first_child().as_ref());
        results_list.set_selection_mode(gtk::SelectionMode::Single);
        // Jedan klik bira izdanje; dvoklik (ili dugme oka) otvara pregled.
        results_list.set_activate_on_single_click(false);

        let (dialog, apply_btn) = self.tool_dialog("MusicBrainz", "_Apply", &page);
        apply_btn.set_sensitive(false);
        // Enter u poljima pokreće pretragu, ne Apply.
        dialog.set_default_widget(None::<&gtk::Widget>);

        self.imp().online_panel.replace(Some(imp::OnlineLookupPanel {
            dialog: dialog.clone(),
            album_row: album_row.clone(),
            artist_row: artist_row.clone(),
            search_btn: search_btn.clone(),
            results_list: results_list.clone(),
            status_label,
            only_empty_switch,
            titles_switch,
            apply_btn: apply_btn.clone(),
            ours_row: ours,
            part_combo: part_combo.clone(),
        }));
        self.mb_prefill();
        if let Some((row, _)) = &part_combo {
            row.connect_selected_notify(glib::clone!(
                #[weak(rename_to = window)]
                self,
                move |_| window.mb_part_changed()
            ));
        }

        search_btn.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| window.mb_search()
        ));
        for row in [&album_row, &artist_row] {
            row.connect_entry_activated(glib::clone!(
                #[weak(rename_to = window)]
                self,
                move |_| window.mb_search()
            ));
        }
        results_list.connect_row_activated(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_, row| window.mb_open(row.index() as usize)
        ));
        apply_btn.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| window.mb_apply()
        ));
        dialog.connect_closed(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| {
                window.imp().online_panel.replace(None);
            }
        ));
        dialog.present(Some(self));
    }

    /// Zatvara otvoren dijalog alata (npr. kad album nestane).
    pub(super) fn close_tool_dialogs(&self) {
        let imp = self.imp();
        let dialogs: Vec<adw::Dialog> = [
            imp.editor.borrow().as_ref().map(|p| p.dialog.clone()),
            imp.file_editor.borrow().as_ref().map(|p| p.dialog.clone()),
            imp.lookup_panel.borrow().as_ref().map(|p| p.dialog.clone()),
            imp.online_panel.borrow().as_ref().map(|p| p.dialog.clone()),
        ]
        .into_iter()
        .flatten()
        .collect();
        for d in dialogs {
            d.close();
        }
    }
}
