//! Otvaranje albuma: dijalozi Open Files / Open Folder, CLI, explorer (Files tab), DnD na
//! prazan ekran i na karticu albuma, čitanje metapodataka u pozadini, praćenje foldera
//! (obrisan fajl nestaje iz liste).

use super::*;
use crate::models::AudioFile;
use crate::settings::AppSettings;
use gtk::subclass::prelude::*;
use gtk::{gio, glib, prelude::*};
use libadwaita as adw;
use libadwaita::prelude::*;
use std::path::PathBuf;

impl FlacsmithWindow {
    /// Početni folder za izbor fajlova: folder otvoren u sidebaru.
    pub(super) fn chooser_initial_folder(&self) -> Option<gio::File> {
        self.imp()
            .files_tab
            .borrow()
            .as_ref()
            .map(|t| gio::File::for_path(t.browser.current_path()))
    }

    pub(super) fn open_files_chooser(&self) {
        // Audio / CUE filter — sve podržane ekstenzije (case-insensitive pattern).
        let audio_filter = gtk::FileFilter::new();
        audio_filter.set_name(Some("Audio Files and CUE Sheets"));
        audio_filter.add_mime_type("audio/*");
        for ext in crate::models::audio_file::AUDIO_EXTENSIONS {
            audio_filter.add_pattern(&format!("*.{}", ext));
            audio_filter.add_pattern(&format!("*.{}", ext.to_uppercase()));
        }
        audio_filter.add_pattern("*.cue");
        audio_filter.add_pattern("*.CUE");
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&audio_filter);

        let dialog = gtk::FileDialog::builder()
            .title("Open Audio Files")
            .accept_label("Open")
            .modal(true)
            .filters(&filters)
            .default_filter(&audio_filter)
            .build();
        dialog.set_initial_folder(self.chooser_initial_folder().as_ref());
        dialog.open_multiple(
            Some(self),
            gio::Cancellable::NONE,
            glib::clone!(
                #[weak(rename_to = window)]
                self,
                move |result| {
                    // Err = otkazano (ili greška portala) — ništa.
                    if let Ok(files) = result {
                        window.add_files_from_list(&files);
                    }
                }
            ),
        );
    }

    pub(super) fn open_folder_chooser(&self) {
        let dialog = gtk::FileDialog::builder()
            .title("Open Album Folder")
            .accept_label("Open")
            .modal(true)
            .build();
        dialog.set_initial_folder(self.chooser_initial_folder().as_ref());
        dialog.select_folder(
            Some(self),
            gio::Cancellable::NONE,
            glib::clone!(
                #[weak(rename_to = window)]
                self,
                move |result| {
                    if let Some(path) = result.ok().and_then(|f| f.path()) {
                        window.open_paths(vec![path]);
                    }
                }
            ),
        );
    }

    /// Jedini ulaz za dodavanje (Files tab, DnD, "Open With", komandna linija).
    /// Folderi se rekurzivno skeniraju. Pesme iz albuma koji je već u listi se
    /// DODAJU; drugi album ZAMENJUJE listu (uz pitanje ako ima nesačuvanih
    /// izmena tagova). `force_replace` = uvek zameni (drop na album header).
    pub fn open_paths_with(&self, paths: Vec<PathBuf>, force_replace: bool) {
        let imp = self.imp();
        if imp.progress_box.is_visible() {
            let toast = adw::Toast::new("Wait for the conversion to finish");
            toast.set_timeout(3);
            imp.toast_overlay.add_toast(toast);
            return;
        }

        let mut audio_files = Vec::new();
        for path in paths {
            if path.is_dir() {
                self.add_files_from_directory(&path, &mut audio_files);
            } else if is_supported_input(&path) {
                audio_files.push(path);
            }
        }
        if audio_files.is_empty() {
            return;
        }

        let replace = !imp.session.is_empty() && (force_replace || {
            use crate::models::audio_file::album_key;
            let current = imp.session.album_keys();
            !audio_files.iter().any(|p| current.contains(&album_key(p)))
        });

        if replace && imp.session.is_dirty() {
            let dialog = adw::AlertDialog::new(
                Some("Discard Unsaved Changes?"),
                Some("The current album has tag changes that weren't written to the files. Opening another album discards them."),
            );
            dialog.add_response("cancel", "Cancel");
            dialog.add_response("discard", "Discard");
            dialog.set_response_appearance("discard", adw::ResponseAppearance::Destructive);
            dialog.set_default_response(Some("cancel"));
            dialog.set_close_response("cancel");
            dialog.connect_response(
                Some("discard"),
                glib::clone!(
                    #[weak(rename_to = window)]
                    self,
                    move |_, _| {
                        window.add_files(audio_files.clone(), true);
                    }
                ),
            );
            dialog.present(Some(self));
            return;
        }
        self.add_files(audio_files, replace);
    }

    pub fn open_paths(&self, paths: Vec<PathBuf>) {
        self.open_paths_with(paths, false);
    }

    pub(super) fn add_files_from_list(&self, files: &gio::ListModel) {
        let mut flac_files = Vec::new();

        for i in 0..files.n_items() {
            if let Some(file) = files.item(i).and_downcast::<gio::File>() {
                if let Some(path) = file.path() {
                    // Check if it's a directory
                    if path.is_dir() {
                        // Recursively find FLAC files in directory
                        self.add_files_from_directory(&path, &mut flac_files);
                    } else if is_supported_input(&path) {
                        flac_files.push(path);
                    }
                }
            }
        }

        if !flac_files.is_empty() {
            self.add_files(flac_files, false);
        }
    }

    pub(super) fn add_files_from_directory(&self, dir: &PathBuf, flac_files: &mut Vec<PathBuf>) {
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();

                // Skip "Converted" and "Original" directories
                if path.is_dir() {
                    if let Some(dir_name) = path.file_name().and_then(|n| n.to_str()) {
                        if dir_name == "Converted" || dir_name == "Original" {
                            continue; // Skip these directories
                        }
                    }

                    self.add_files_from_directory(&path, flac_files);
                } else if path
                    .extension()
                    .and_then(|s| s.to_str())
                    .map(|e| crate::models::audio_file::is_audio_ext(&e.to_lowercase()))
                    .unwrap_or(false)
                {
                    flac_files.push(path);
                }
            }
        }
    }

    /// `replace` = lista se prazni tek kad novi fajlovi budu pročitani (bez
    /// treptanja praznog ekrana dok traje čitanje).
    pub(super) fn add_files(&self, files: Vec<PathBuf>, replace: bool) {
        let imp = self.imp();
        if files.is_empty() {
            return;
        }

        // Čitanje metapodataka (lofty I/O po fajlu) ide u pozadinski thread da UI ne
        // zamrzne kod velikih albuma (npr. 200+ MP3). Widgete gradimo na glavnom
        // threadu kad podaci stignu (GTK widgeti nisu Send).
        let n = files.len();
        let toast = adw::Toast::new(&format!(
            "Reading {} file{}…",
            n,
            if n == 1 { "" } else { "s" }
        ));
        toast.set_timeout(2);
        imp.toast_overlay.add_toast(toast);

        let result = std::sync::Arc::new(std::sync::Mutex::new(None));
        let result_thread = std::sync::Arc::clone(&result);
        std::thread::spawn(move || {
            let mut all: Vec<AudioFile> = Vec::new();
            for file_path in files {
                let expanded = AudioFile::collect_from_path(file_path.clone());
                if expanded.is_empty() {
                    eprintln!("Failed to read audio file: {:?}", file_path);
                    continue;
                }
                all.extend(expanded);
            }
            // Redosled: disk, pa broj numere, pa ime fajla (multi-disc albumi po redu).
            all.sort_by(|a, b| {
                a.disc_number
                    .unwrap_or(0)
                    .cmp(&b.disc_number.unwrap_or(0))
                    .then(a.track_number.unwrap_or(0).cmp(&b.track_number.unwrap_or(0)))
                    .then(a.filename.cmp(&b.filename))
            });
            *result_thread.lock().unwrap() = Some(all);
        });

        glib::timeout_add_local(
            std::time::Duration::from_millis(50),
            glib::clone!(
                #[weak(rename_to = window)]
                self,
                #[upgrade_or]
                glib::ControlFlow::Break,
                move || {
                    let taken = result.lock().unwrap().take();
                    match taken {
                        None => glib::ControlFlow::Continue,
                        Some(all) => {
                            window.finish_add_files(all, replace);
                            glib::ControlFlow::Break
                        }
                    }
                }
            ),
        );
    }

    /// Pročitani (u pozadini) fajlovi ulaze u sesiju; UI se osvežava iz njenih
    /// signala (`on_files_changed`). `replace` = novi album zamenjuje stari.
    pub(super) fn finish_add_files(&self, mut expanded_all: Vec<AudioFile>, replace: bool) {
        use crate::models::disc_detect::{assign_cue_discs, CueDiscs};
        if expanded_all.is_empty() {
            return;
        }
        // Više CUE image-a u folderu = više diskova. Redosled iz naziva ("prva/druga",
        // "CD1/CD2"…); kad se ne vidi iz naziva — pita korisnika pre ulaska u album.
        match assign_cue_discs(&mut expanded_all) {
            CueDiscs::Ambiguous(order) => {
                self.ask_disc_order(expanded_all, order, replace);
                return;
            }
            CueDiscs::Assigned => {
                let n = expanded_all.iter().filter_map(|f| f.disc_total).max().unwrap_or(0);
                let toast = adw::Toast::new(&format!("{n} disc images — numbered from their names"));
                toast.set_timeout(4);
                self.imp().toast_overlay.add_toast(toast);
            }
            CueDiscs::SeparateAlbums(n) => {
                let toast = adw::Toast::new(&format!(
                    "{n} albums in this folder — tools work on one album at a time"
                ));
                toast.set_timeout(5);
                self.imp().toast_overlay.add_toast(toast);
            }
            CueDiscs::NotMultiCue => {}
        }
        self.add_to_album(expanded_all, replace);
    }

    /// Album od više CUE image-a čiji se redosled ne vidi iz naziva: korisnik slaže
    /// diskove (gore/dole), pa numere ulaze u album sa brojevima diska.
    fn ask_disc_order(&self, files: Vec<AudioFile>, order: Vec<PathBuf>, replace: bool) {
        use crate::models::disc_detect::{apply_disc_order, disc_infos};
        let infos = disc_infos(&files, &order);
        let dialog = adw::AlertDialog::new(
            Some("Which Disc Comes First?"),
            Some(&format!(
                "This album has {} disc images, but their order can't be read from the \
                 names. Put them in order:",
                infos.len()
            )),
        );
        let list = gtk::ListBox::new();
        list.set_selection_mode(gtk::SelectionMode::None);
        list.add_css_class("boxed-list");
        // Šire od podrazumevanog AlertDialog-a (kao Delete Original Files).
        list.set_size_request(420, -1);
        dialog.set_extra_child(Some(&list));
        let order = std::rc::Rc::new(std::cell::RefCell::new(infos));

        // Redovi se grade iznova posle svakog pomeranja.
        fn rebuild(
            list: &gtk::ListBox,
            order: &std::rc::Rc<std::cell::RefCell<Vec<crate::models::disc_detect::DiscInfo>>>,
        ) {
            while let Some(c) = list.first_child() {
                list.remove(&c);
            }
            let n = order.borrow().len();
            for (i, d) in order.borrow().iter().enumerate() {
                let row = adw::ActionRow::new();
                row.set_title(&glib::markup_escape_text(&d.title));
                row.set_subtitle(&glib::markup_escape_text(&format!(
                    "{} tracks · {}…",
                    d.tracks,
                    d.first_titles.join(", ")
                )));
                let num = gtk::Label::new(Some(&format!("Disc {}", i + 1)));
                num.add_css_class("heading");
                row.add_prefix(&num);
                for (icon, delta, tip) in [("go-up-symbolic", -1isize, "Move Up"), ("go-down-symbolic", 1, "Move Down")] {
                    let b = gtk::Button::from_icon_name(icon);
                    b.add_css_class("flat");
                    b.set_valign(gtk::Align::Center);
                    b.set_tooltip_text(Some(tip));
                    let j = i as isize + delta;
                    b.set_sensitive(j >= 0 && (j as usize) < n);
                    b.connect_clicked(glib::clone!(
                        #[weak]
                        list,
                        #[strong]
                        order,
                        move |_| {
                            order.borrow_mut().swap(i, j as usize);
                            rebuild(&list, &order);
                        }
                    ));
                    row.add_suffix(&b);
                }
                list.append(&row);
            }
        }
        rebuild(&list, &order);

        dialog.add_response("ok", "_Use This Order");
        dialog.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("ok"));
        // Zatvaranje (Esc) = prihvati prikazani redosled — album se ionako učitava.
        dialog.set_close_response("ok");
        let files = std::cell::RefCell::new(Some(files));
        dialog.connect_response(
            None,
            glib::clone!(
                #[weak(rename_to = window)]
                self,
                #[strong]
                order,
                move |_, _| {
                    let Some(mut files) = files.borrow_mut().take() else { return };
                    let cues: Vec<PathBuf> = order.borrow().iter().map(|d| d.cue.clone()).collect();
                    apply_disc_order(&mut files, &cues);
                    window.add_to_album(files, replace);
                }
            ),
        );
        dialog.present(Some(self));
    }

    /// Numere ulaze u album (zamena ili dodavanje); poruke posle učitavanja.
    fn add_to_album(&self, expanded_all: Vec<AudioFile>, replace: bool) {
        let imp = self.imp();
        let total = expanded_all.len();
        let added = if replace {
            imp.session.replace(expanded_all)
        } else {
            imp.session.add(expanded_all)
        };
        if added == 0 {
            let msg = if total == 1 { "Already in the list" } else { "All already in the list" };
            let toast = adw::Toast::new(msg);
            toast.set_timeout(2);
            imp.toast_overlay.add_toast(toast);
            return;
        }

        // Posle konverzije dela albuma: izabran omot ostaje nesačuvana izmena.
        for (paths, cover) in imp.pending_cover.take() {
            let group = imp
                .session
                .files()
                .iter()
                .find(|f| paths.contains(&f.path))
                .and_then(|f| imp.session.group_of(f.id));
            if let (Some(g), true) = (group, cover.exists()) {
                imp.session.set_cover_for(g, cover);
            }
        }

        // Odložena potvrda (rename/reset) — prikaži je posle "Reading…" toasta reload-a.
        if let Some(msg) = imp.pending_toast.borrow_mut().take() {
            let toast = adw::Toast::new(&msg);
            toast.set_timeout(3);
            imp.toast_overlay.add_toast(toast);
        }
    }

    /// (Re)postavi FileMonitor-e na sve roditeljske foldere učitanih fajlova. Kad neki
    /// fajl nestane sa diska, red se uklanja; kad svi nestanu → povratak na empty ekran.
    pub(super) fn setup_file_monitors(&self) {
        let imp = self.imp();
        imp.dir_monitors.borrow_mut().clear();

        // Jedinstveni roditeljski folderi učitanih fajlova + folder albuma (iznad
        // `CD1/`, `CD2/`) + folderi u kojima je `Original/` (posebni albumi u
        // podfolderima — `original_dirs_for`), pa kanta prati njegovo brisanje.
        let mut dirs: Vec<PathBuf> = Vec::new();
        for af in imp.session.files().iter() {
            let album = crate::models::audio_file::album_key(&af.path);
            let originals = crate::models::audio_file::original_dirs_for(&af.path)
                .into_iter()
                .filter_map(|d| d.parent().map(PathBuf::from));
            for p in [af.path.parent().map(PathBuf::from), Some(album)].into_iter().flatten().chain(originals) {
                if !dirs.contains(&p) {
                    dirs.push(p);
                }
            }
        }

        let mut monitors = imp.dir_monitors.borrow_mut();
        for dir in dirs {
            let file = gio::File::for_path(&dir);
            match file.monitor_directory(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE)
            {
                Ok(monitor) => {
                    monitor.connect_changed(glib::clone!(
                        #[weak(rename_to = window)]
                        self,
                        move |_m, _f, _o, event| {
                            if matches!(
                                event,
                                gio::FileMonitorEvent::Deleted | gio::FileMonitorEvent::MovedOut
                            ) {
                                window.prune_missing_files();
                            }
                            // `Original/` obrisan/vraćen spolja → kanta u headerbaru prati.
                            if matches!(
                                event,
                                gio::FileMonitorEvent::Deleted
                                    | gio::FileMonitorEvent::MovedOut
                                    | gio::FileMonitorEvent::Created
                                    | gio::FileMonitorEvent::MovedIn
                            ) {
                                window.update_actions();
                            }
                        }
                    ));
                    monitors.push(monitor);
                }
                Err(e) => eprintln!("Failed to monitor {:?}: {}", dir, e),
            }
        }
    }

    /// Ukloni iz liste sve fajlove kojih više nema na disku (CUE numere dele
    /// putanju → sve nestaju); prazan album vraća na empty ekran.
    pub(super) fn prune_missing_files(&self) {
        let session = &self.imp().session;
        let missing: std::collections::HashSet<u64> = session
            .files()
            .iter()
            .filter(|af| !af.path.exists())
            .map(|af| af.id)
            .collect();
        session.remove(&missing);
    }

    /// Prazan ekran: spuštanje fajlova/foldera na isprekidanu drop zonu.
    /// `GdkFileList` prima i Nautilus (text/uri-list) i Files tab.
    pub(super) fn setup_drag_and_drop(&self) {
        let imp = self.imp();

        let drop_target =
            gtk::DropTarget::new(gtk::gdk::FileList::static_type(), gtk::gdk::DragAction::COPY);

        drop_target.connect_drop(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[upgrade_or]
            false,
            move |_, value, _, _| {
                window.imp().drop_area.remove_css_class("drop-active");
                let Ok(list) = value.get::<gtk::gdk::FileList>() else {
                    return false;
                };
                let paths: Vec<PathBuf> = list.files().iter().filter_map(|f| f.path()).collect();
                if paths.is_empty() {
                    return false;
                }
                window.open_paths(paths);
                true
            }
        ));

        // Visual feedback on drag enter
        drop_target.connect_enter(glib::clone!(
            #[weak]
            imp,
            #[upgrade_or]
            gtk::gdk::DragAction::empty(),
            move |_, _, _| {
                imp.drop_area.add_css_class("drop-active");
                gtk::gdk::DragAction::COPY
            }
        ));

        // Remove visual feedback on drag leave
        drop_target.connect_leave(glib::clone!(
            #[weak]
            imp,
            move |_| {
                imp.drop_area.remove_css_class("drop-active");
            }
        ));

        imp.drop_area.add_controller(drop_target);
    }

    /// Album header (desno od omota): spuštanje fajlova/foldera ZAMENJUJE album.
    pub(super) fn setup_album_header_dnd(&self) {
        let imp = self.imp();

        let drop_target =
            gtk::DropTarget::new(gtk::gdk::FileList::static_type(), gtk::gdk::DragAction::COPY);

        let header_box = imp.album_info_box.clone();
        drop_target.connect_accept(move |_target, _drop| {
            header_box.add_css_class("drop-active");
            true
        });

        let header_box_leave = imp.album_info_box.clone();
        drop_target.connect_leave(move |_target| {
            header_box_leave.remove_css_class("drop-active");
        });

        let header_box_drop = imp.album_info_box.clone();
        drop_target.connect_drop(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[upgrade_or]
            false,
            move |_target, value, _x, _y| {
                header_box_drop.remove_css_class("drop-active");
                let Ok(list) = value.get::<gtk::gdk::FileList>() else {
                    return false;
                };
                let paths: Vec<PathBuf> = list.files().iter().filter_map(|f| f.path()).collect();
                if paths.is_empty() {
                    return false;
                }
                window.open_paths_with(paths, true);
                true
            }
        ));

        imp.album_info_box.add_controller(drop_target);
    }

    /// Files tab: file browser + bookmarks u sidebaru. Klik na pesmu / Enter /
    /// više izabranih → dodaj u listu; dvoklik na sliku → omot.
    pub(super) fn setup_files_tab(&self) {
        let imp = self.imp();
        let start = AppSettings::load().startup_folder();
        let tab = crate::sidebar::create_files_tab(self, &imp.toast_overlay, start);
        imp.files_tab_box.append(&tab.widget);

        tab.browser.connect_add(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |paths| {
                window.open_paths(paths);
            }
        ));
        tab.browser.connect_cover(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |path| {
                if window.imp().session.is_empty() {
                    let toast = adw::Toast::new("Add songs first, then choose a cover");
                    toast.set_timeout(3);
                    window.imp().toast_overlay.add_toast(toast);
                } else {
                    window.set_cover(path);
                }
            }
        ));
        imp.files_tab.replace(Some(tab));
    }

    /// Files tab: oznaka ✓ na fajlovima koji su u listi.
    pub(super) fn sync_browser_loaded(&self) {
        let imp = self.imp();
        let loaded = imp.session.paths();
        if let Some(tab) = imp.files_tab.borrow().as_ref() {
            tab.browser.set_loaded(loaded);
        }
    }
}

/// `true` za fajlove koje umemo da dodamo direktno (audio format ili CUE sheet).
pub(super) fn is_supported_input(path: &std::path::Path) -> bool {
    match path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_lowercase())
        .as_deref()
    {
        Some("cue") => true,
        Some(e) => crate::models::audio_file::is_audio_ext(e),
        None => false,
    }
}

/// `true` za slike koje prihvatamo kao cover.
pub(super) fn is_image_file(path: &std::path::Path) -> bool {
    matches!(
        path.extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_lowercase())
            .as_deref(),
        Some("jpg") | Some("jpeg") | Some("png") | Some("webp") | Some("bmp") | Some("gif")
    )
}
