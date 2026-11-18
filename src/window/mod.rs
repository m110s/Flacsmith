mod imp;

use crate::conversion::ConversionEngine;
use crate::file_row::FileRow;
use crate::models::AudioFile;
use crate::models::ConversionProfile;
use crate::settings::AppSettings;
use gtk::subclass::prelude::*;
use gtk::{gio, glib, prelude::*};
use libadwaita as adw;
use libadwaita::prelude::*;
use std::path::PathBuf;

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
        let imp = self.imp();

        // Choose Files button clicked
        imp.choose_files_button.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| {
                window.open_files_chooser();
            }
        ));

        // Choose Folder button clicked
        imp.choose_folder_button.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| {
                window.open_folder_chooser();
            }
        ));

        // Remove Files button clicked
        imp.remove_files_button.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| {
                window.remove_all_files();
            }
        ));

        // Delete Originals button (sidebar headerbar, levo)
        imp.delete_originals_button.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| {
                window.show_delete_originals_dialog();
            }
        ));

        // Convert button clicked
        imp.convert_button.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| {
                window.start_conversion();
            }
        ));

        // Write Tags button clicked (headerbar + sidebar kopija)
        imp.write_tags_button.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| {
                window.write_tags_to_originals();
            }
        ));
        imp.write_tags_button_bottom.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| {
                window.write_tags_to_originals();
            }
        ));

        // Donje desno dugme prati aktivni tab: Conversion → Convert Files, Tags → Write Tags.
        imp.sidebar_view_stack.connect_visible_child_name_notify(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| {
                window.update_bottom_action_button();
            }
        ));
        self.update_bottom_action_button();

        // Tag Tools — connect_row_activated na listbox (isti pattern kao Conversion Profile)
        imp.tag_edit_list.connect_row_activated(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_, _| {
                window.toggle_panel("tag-edit");
            }
        ));

        imp.file_edit_list.connect_row_activated(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_, _| {
                window.toggle_panel("file-edit");
            }
        ));

        imp.tags_from_files_list.connect_row_activated(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_, _| {
                window.toggle_panel("tags-from-files");
            }
        ));

        imp.online_lookup_list.connect_row_activated(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_, _| {
                window.toggle_panel("online-lookup");
            }
        ));

        // Setup Drag and Drop
        self.setup_drag_and_drop();
        self.setup_album_header_dnd();
        self.setup_files_tab();
        self.setup_cover();
        self.setup_editor_panel();

        // Setup profile selection
        self.setup_profile_selection();

        // Select CD profile by default
        imp.profile_cd_list
            .select_row(imp.profile_cd_list.row_at_index(0).as_ref());
    }

    fn open_files_chooser(&self) {
        let file_chooser = gtk::FileChooserNative::new(
            Some("Choose Audio Files"),
            Some(self),
            gtk::FileChooserAction::Open,
            Some("Select"),
            Some("Cancel"),
        );

        file_chooser.set_select_multiple(true);

        // Audio / CUE filter — sve podržane ekstenzije (case-insensitive pattern).
        let audio_filter = gtk::FileFilter::new();
        audio_filter.set_name(Some("Audio Files / CUE Sheets"));
        audio_filter.add_mime_type("audio/*");
        for ext in crate::models::audio_file::AUDIO_EXTENSIONS {
            audio_filter.add_pattern(&format!("*.{}", ext));
            audio_filter.add_pattern(&format!("*.{}", ext.to_uppercase()));
        }
        audio_filter.add_pattern("*.cue");
        audio_filter.add_pattern("*.CUE");

        file_chooser.add_filter(&audio_filter);
        file_chooser.set_filter(&audio_filter);

        file_chooser.connect_response(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |dialog, response| {
                if response == gtk::ResponseType::Accept {
                    let files = dialog.files();
                    window.add_files_from_list(&files);
                }
            }
        ));

        file_chooser.show();
    }

    fn open_folder_chooser(&self) {
        let file_chooser = gtk::FileChooserNative::new(
            Some("Choose Folder with Audio Files"),
            Some(self),
            gtk::FileChooserAction::SelectFolder,
            Some("Select"),
            Some("Cancel"),
        );

        file_chooser.connect_response(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |dialog, response| {
                if response == gtk::ResponseType::Accept {
                    let files = dialog.files();
                    window.add_files_from_list(&files);
                }
            }
        ));

        file_chooser.show();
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

        let replace = {
            let loaded = imp.audio_files.borrow();
            !loaded.is_empty() && (force_replace || {
                use crate::models::audio_file::album_key;
                let current: std::collections::HashSet<PathBuf> =
                    loaded.iter().map(|f| album_key(&f.path)).collect();
                !audio_files.iter().any(|p| current.contains(&album_key(p)))
            })
        };

        if replace && self.has_unsaved_tag_changes() {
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

    fn add_files_from_list(&self, files: &gio::ListModel) {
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

    fn add_files_from_directory(&self, dir: &PathBuf, flac_files: &mut Vec<PathBuf>) {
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
    fn add_files(&self, files: Vec<PathBuf>, replace: bool) {
        let imp = self.imp();
        println!("Processing {} files", files.len());
        if files.is_empty() {
            return;
        }

        // Čitanje metapodataka (lofty I/O po fajlu) ide u pozadinski thread da UI ne
        // zamrzne kod velikih albuma (npr. 200+ MP3). Widgete gradimo na glavnom
        // threadu kad podaci stignu (GTK widgeti nisu Send).
        let n = files.len();
        imp.choose_files_button.set_sensitive(false);
        imp.choose_folder_button.set_sensitive(false);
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
                            if replace {
                                window.remove_all_files();
                            }
                            window.finish_add_files(all);
                            let imp = window.imp();
                            imp.choose_files_button.set_sensitive(true);
                            imp.choose_folder_button.set_sensitive(true);
                            glib::ControlFlow::Break
                        }
                    }
                }
            ),
        );
    }

    /// Gradi UI redove iz već pročitanih (u pozadini) AudioFile-ova i osvežava panele.
    fn finish_add_files(&self, expanded_all: Vec<AudioFile>) {
        let imp = self.imp();
        if expanded_all.is_empty() {
            return;
        }

        // Bez duplikata: fajl (ili CUE numera) koji je već u listi se preskače.
        let key = |f: &AudioFile| (f.path.clone(), f.cue_track.as_ref().map(|t| t.start_ms));
        let total = expanded_all.len();
        let expanded_all: Vec<AudioFile> = {
            let mut seen: std::collections::HashSet<_> =
                imp.audio_files.borrow().iter().map(key).collect();
            expanded_all.into_iter().filter(|f| seen.insert(key(f))).collect()
        };
        if expanded_all.is_empty() {
            let msg = if total == 1 { "Already in the list" } else { "All already in the list" };
            let toast = adw::Toast::new(msg);
            toast.set_timeout(2);
            imp.toast_overlay.add_toast(toast);
            return;
        }

        {
            let tag_mode = imp.tag_view_mode.get();
            let mut audio_files = imp.audio_files.borrow_mut();
            for audio_file in expanded_all {
                let file_row = FileRow::new(&audio_file, tag_mode);

                let file_row_clone = file_row.clone();
                file_row.imp().remove_button.connect_clicked(glib::clone!(
                    #[weak(rename_to = window)]
                    self,
                    move |_| {
                        window.remove_file_row(&file_row_clone);
                    }
                ));

                file_row.imp().checkbox.connect_toggled(glib::clone!(
                    #[weak(rename_to = window)]
                    self,
                    move |_| {
                        window.update_button_states();
                        window.update_conversion_info();
                    }
                ));

                imp.file_list.append(&file_row);
                imp.original_files
                    .borrow_mut()
                    .insert(audio_file.id, audio_file.clone());
                audio_files.push(audio_file);
            }
        } // ← audio_files borrow_mut se oslobađa OVDE

        self.sort_file_list();
        self.sync_browser_loaded();
        imp.content_stack.set_visible_child_name("files");
        imp.write_tags_button.set_sensitive(true);
        imp.tag_edit_row.set_sensitive(true);

        // Kod CUE albuma numere su virtuelne — na disku je jedan fizički fajl.
        // File Edit, Tags from Files i Online Lookup ne mogu da rade na CUE albumima.
        let is_cue = imp
            .audio_files
            .borrow()
            .iter()
            .any(|f| f.cue_track.is_some());
        let cue_tooltip = "Unavailable for CUE albums (virtual tracks, single physical file)";
        imp.file_edit_row.set_sensitive(!is_cue);
        imp.file_edit_row.set_tooltip_text(Some(if is_cue {
            cue_tooltip
        } else {
            "Rename files by tag pattern"
        }));
        imp.tags_from_files_row.set_sensitive(!is_cue);
        imp.tags_from_files_row.set_tooltip_text(Some(if is_cue {
            cue_tooltip
        } else {
            "Fill tags by parsing track filenames"
        }));
        imp.online_lookup_row.set_sensitive(!is_cue);
        imp.online_lookup_row.set_tooltip_text(Some(if is_cue {
            cue_tooltip
        } else {
            "Search MusicBrainz for album tags"
        }));

        // Snapshot originalnih imena za "Reset Names" — preskoči ako je ovo reload
        // posle rename/reset (preserve_names), da se iskon ne pregazi.
        if imp.preserve_names.get() {
            imp.preserve_names.set(false);
        } else {
            let paths: Vec<_> = imp
                .audio_files
                .borrow()
                .iter()
                .map(|f| f.path.clone())
                .collect();
            imp.original_names.replace(paths);
        }

        self.update_button_states();
        self.update_album_header();
        self.update_conversion_info();
        self.update_write_tags_state();

        // Prati foldere učitanih fajlova — obrisan fajl nestaje iz liste.
        self.setup_file_monitors();

        // Odložena potvrda (rename/reset) — prikaži je posle "Reading…" toasta reload-a.
        if let Some(msg) = imp.pending_toast.borrow_mut().take() {
            let toast = adw::Toast::new(&msg);
            toast.set_timeout(3);
            imp.toast_overlay.add_toast(toast);
        }
    }

    fn remove_all_files(&self) {
        let imp = self.imp();

        // Zaustavi praćenje foldera (lista se prazni / puni iznova).
        imp.dir_monitors.borrow_mut().clear();

        // Clear audio files vector
        imp.audio_files.borrow_mut().clear();
        imp.original_files.borrow_mut().clear();

        // Remove all rows from list
        while let Some(row) = imp.file_list.first_child() {
            imp.file_list.remove(&row);
        }

        // Reset cover (staged za prethodni album)
        imp.cover_path.replace(None);
        imp.cover_embedded_src.replace(None);
        self.update_cover_display();

        // Switch back to empty state
        imp.content_stack.set_visible_child_name("empty");
        self.sync_browser_loaded();

        // Disable buttons
        imp.remove_files_button.set_sensitive(false);
        imp.convert_button.set_sensitive(false);
        imp.write_tags_button.set_sensitive(false);
        imp.write_tags_button_bottom.set_sensitive(false);
        imp.file_edit_row.set_sensitive(false);
        imp.tag_edit_row.set_sensitive(false);
        imp.tags_from_files_row.set_sensitive(false);
        imp.online_lookup_row.set_sensitive(false);

        // Reset conversion info
        self.update_conversion_info();
    }

    fn start_conversion(&self) {
        let selected = self.get_selected_files();

        if selected.is_empty() {
            println!("No files selected");
            return;
        }

        println!("Starting conversion for {} selected files", selected.len());

        // Load settings
        let settings = AppSettings::load();

        // Show progress box
        let imp = self.imp();
        imp.progress_box.set_visible(true);
        imp.progress_bar.set_fraction(0.0);
        imp.current_file_label.set_label("Preparing conversion...");

        // Disable buttons during conversion
        imp.convert_button.set_sensitive(false);
        imp.remove_files_button.set_sensitive(false);

        // Get selected profile
        let selected_profile = *imp.selected_profile.borrow();

        // Efektivni cover za output:
        // 1. Eksplicitno postavljen fajl (cover.jpg, DnD) → koristimo direktno.
        // 2. Embedded cover u FLAC-u → izvučemo u temp fajl jednom pre konverzije
        //    (ffmpeg bi bio spor čitajući ceo veliki FLAC za svaku numeru).
        // 3. Ništa → bez cover-a u izlazu.
        let effective_cover = if let Some(p) = imp.cover_path.borrow().clone() {
            Some(p)
        } else if let Some(src) = imp.cover_embedded_src.borrow().clone() {
            crate::models::AudioFile::read_embedded_cover(&src)
                .and_then(|bytes| {
                    let ext = if bytes.starts_with(&[0x89, b'P', b'N', b'G']) { "png" } else { "jpg" };
                    let tmp = std::env::temp_dir().join(format!("flacsmith_cover.{}", ext));
                    std::fs::write(&tmp, &bytes).ok()?;
                    Some(tmp)
                })
        } else {
            None
        };

        // ── IN-PLACE tok (jedini) ─────────────────────────────────────────────
        // Originali se MOVE-uju u `root/Original/`, konverzija piše u prazan root,
        // pa se konvertovani fajlovi automatski učitaju za tagovanje.
        use std::collections::{HashMap, HashSet};
        use std::path::Path;

        let ext = selected_profile.output_extension();

        // Uključeni root folderi (izabrani fajlovi mogu biti iz više foldera).
        let mut roots: Vec<PathBuf> = Vec::new();
        for af in &selected {
            let parent = af.path.parent().unwrap_or(Path::new(".")).to_path_buf();
            if !roots.contains(&parent) {
                roots.push(parent);
            }
        }

        // Provera: ako `Original/` već postoji u nekom root-u → prekid + toast.
        for root in &roots {
            if root.join("Original").exists() {
                imp.progress_box.set_visible(false);
                imp.convert_button.set_sensitive(true);
                imp.remove_files_button.set_sensitive(true);
                let toast = adw::Toast::new(
                    "An 'Original' folder already exists — move or remove it before converting.",
                );
                toast.set_timeout(5);
                imp.toast_overlay.add_toast(toast);
                return;
            }
        }

        // Putanje nekonvertovanih (nečekiranih) fajlova — za opcioni reload (pre move-a).
        let selected_ids: HashSet<u64> = selected.iter().map(|f| f.id).collect();
        let unconverted: Vec<PathBuf> = imp
            .audio_files
            .borrow()
            .iter()
            .filter(|f| !selected_ids.contains(&f.id))
            .map(|f| f.path.clone())
            .collect();

        // Zaustavi praćenje foldera pre move-a (naš MOVE originala bi inače okinuo
        // prune → prazan ekran usred konverzije). Reload posle konverzije ih ponovo postavlja.
        imp.dir_monitors.borrow_mut().clear();

        // Move originala u `Original/` (svaki fizički fajl jednom — CUE numere dele `path`),
        // izračunaj izlaze i sagradi taskove sa AŽURIRANIM path-om (Original/…).
        let mut moved: HashMap<PathBuf, PathBuf> = HashMap::new();
        let mut tasks: Vec<(AudioFile, PathBuf)> = Vec::new();
        let mut move_error: Option<String> = None;

        'outer: for af in selected {
            let root = af.path.parent().unwrap_or(Path::new(".")).to_path_buf();
            let output = root.join(format!("{}.{}", af.output_stem(), ext));

            let new_path = if let Some(p) = moved.get(&af.path) {
                p.clone()
            } else {
                let original_dir = root.join("Original");
                if let Err(e) = std::fs::create_dir_all(&original_dir) {
                    move_error = Some(format!("Failed to create Original folder: {}", e));
                    break 'outer;
                }
                let dest = original_dir.join(af.path.file_name().unwrap());
                if let Err(e) = std::fs::rename(&af.path, &dest) {
                    move_error = Some(format!("Failed to move original file: {}", e));
                    break 'outer;
                }
                // `.cue` iz kog je album razdvojen (pored fajla ili u podfolderu, npr.
                // `cue/`) — pomeri ga uz original da `Original/` bude kompletan i da
                // reload ne re-splituje album. Multi-file CUE se pomera samo jednom.
                if let Some(cue_src) = af.cue_track.as_ref().and_then(|t| t.cue_path.clone()) {
                    if cue_src.is_file() {
                        if let Some(name) = cue_src.file_name() {
                            let _ = std::fs::rename(&cue_src, original_dir.join(name));
                        }
                    }
                }
                moved.insert(af.path.clone(), dest.clone());
                dest
            };

            let mut moved_af = af;
            moved_af.path = new_path;
            tasks.push((moved_af, output));
        }

        if let Some(err) = move_error {
            eprintln!("{}", err);
            imp.progress_box.set_visible(false);
            imp.convert_button.set_sensitive(true);
            imp.remove_files_button.set_sensitive(true);
            let toast = adw::Toast::new(&err);
            toast.set_timeout(6);
            imp.toast_overlay.add_toast(toast);
            return;
        }

        // Zapamti stanje za monitor (reload + brisanje originala).
        imp.pending_original_dirs
            .replace(roots.iter().map(|r| r.join("Original")).collect());
        imp.pending_unconverted.replace(unconverted);

        let engine = ConversionEngine::new_in_place(
            tasks,
            selected_profile,
            effective_cover,
            settings.clean_foreign_tags,
            settings.preserve_prefixes(),
        );
        engine.start(settings.thread_count);
        imp.conversion_engine.replace(Some(engine));
        self.monitor_conversion_progress();
    }

    fn monitor_conversion_progress(&self) {
        glib::timeout_add_local(
            std::time::Duration::from_millis(250),
            glib::clone!(
                #[weak(rename_to = window)]
                self,
                #[upgrade_or]
                glib::ControlFlow::Break,
                move || {
                    let imp = window.imp();

                    // Clone engine to avoid borrow issues
                    let engine_opt = imp.conversion_engine.borrow().clone();

                    if let Some(engine) = engine_opt {
                        let (completed, total) = engine.get_progress();
                        let progress = completed as f64 / total as f64;

                        imp.progress_bar.set_fraction(progress);
                        imp.progress_bar
                            .set_text(Some(&format!("{}/{}", completed, total)));

                        if completed >= total {
                            // Conversion complete - get results
                            let (success_count, failed_count) = engine.get_results();
                            let elapsed = engine
                                .get_elapsed_time()
                                .map(|d| format_duration(d))
                                .unwrap_or_else(|| "unknown time".to_string());

                            println!(
                                "Conversion complete! Success: {}, Failed: {}, Elapsed: {}",
                                success_count, failed_count, elapsed
                            );

                            let settings = AppSettings::load();

                            // Hide progress
                            imp.progress_box.set_visible(false);
                            imp.current_file_label.set_label("");

                            // Re-enable buttons
                            imp.convert_button.set_sensitive(true);
                            imp.remove_files_button.set_sensitive(true);

                            let orig_dirs = imp.pending_original_dirs.borrow().clone();
                            if settings.delete_originals {
                                // Auto-briši `Original/` — ručno dugme ostaje neaktivno.
                                for d in &orig_dirs {
                                    if let Err(e) = std::fs::remove_dir_all(d) {
                                        eprintln!("Failed to delete {:?}: {}", d, e);
                                    }
                                }
                                imp.pending_original_dirs.borrow_mut().clear();
                                imp.delete_originals_button.set_sensitive(false);
                            } else {
                                // Ručno brisanje — aktiviraj dugme u sidebar headerbaru.
                                imp.delete_originals_button
                                    .set_sensitive(orig_dirs.iter().any(|d| d.exists()));
                            }

                            // Auto-reload konvertovanih (+ opciono nekonvertovanih).
                            if success_count > 0 {
                                let mut reload = engine.get_successful_output_paths();
                                if settings.keep_unconverted_in_list {
                                    for p in imp.pending_unconverted.borrow().iter() {
                                        if p.exists() {
                                            reload.push(p.clone());
                                        }
                                    }
                                }
                                imp.pending_unconverted.borrow_mut().clear();
                                window.reload_after_conversion(reload);
                            }

                            // Show toast notifications
                            if success_count > 0 {
                                let message = format!(
                                    "Converted {} file{} in {}",
                                    success_count,
                                    if success_count == 1 { "" } else { "s" },
                                    elapsed
                                );
                                let toast = adw::Toast::new(&message);
                                toast.set_timeout(5);
                                imp.toast_overlay.add_toast(toast);
                            }

                            if failed_count > 0 {
                                let message = format!(
                                    "Failed to convert {} file{}",
                                    failed_count,
                                    if failed_count == 1 { "" } else { "s" }
                                );
                                let toast = adw::Toast::new(&message);
                                toast.set_timeout(7);
                                imp.toast_overlay.add_toast(toast);
                            }

                            return glib::ControlFlow::Break;
                        }

                        glib::ControlFlow::Continue
                    } else {
                        glib::ControlFlow::Break
                    }
                }
            ),
        );
    }

    /// Posle in-place konverzije: očisti trenutnu listu i učitaj date (konvertovane)
    /// fajlove za tagovanje. Dugme za brisanje originala (sidebar) ostaje netaknuto.
    fn reload_after_conversion(&self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        self.remove_all_files();
        self.add_files(paths, false);
    }

    /// (Re)postavi FileMonitor-e na sve roditeljske foldere učitanih fajlova. Kad neki
    /// fajl nestane sa diska, red se uklanja; kad svi nestanu → povratak na empty ekran.
    fn setup_file_monitors(&self) {
        let imp = self.imp();
        imp.dir_monitors.borrow_mut().clear();

        // Jedinstveni roditeljski folderi učitanih fajlova.
        let mut dirs: Vec<PathBuf> = Vec::new();
        for af in imp.audio_files.borrow().iter() {
            if let Some(parent) = af.path.parent() {
                let p = parent.to_path_buf();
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
                        }
                    ));
                    monitors.push(monitor);
                }
                Err(e) => eprintln!("Failed to monitor {:?}: {}", dir, e),
            }
        }
    }

    /// Ukloni iz liste sve fajlove kojih više nema na disku; ako ne ostane nijedan,
    /// `remove_file_row` automatski vraća na empty ekran.
    fn prune_missing_files(&self) {
        let imp = self.imp();

        // Id-jevi fajlova čija putanja više ne postoji (CUE numere dele putanju → sve nestaju).
        let missing: std::collections::HashSet<u64> = imp
            .audio_files
            .borrow()
            .iter()
            .filter(|af| !af.path.exists())
            .map(|af| af.id)
            .collect();

        if missing.is_empty() {
            return;
        }

        // Skupi redove za uklanjanje pre nego što diramo listu (izbegni invalidaciju iteracije).
        let mut to_remove: Vec<FileRow> = Vec::new();
        let mut child = imp.file_list.first_child();
        while let Some(row) = child {
            if let Some(fr_widget) = row.first_child() {
                if let Some(file_row) = fr_widget.downcast_ref::<FileRow>() {
                    if missing.contains(&file_row.id()) {
                        to_remove.push(file_row.clone());
                    }
                }
            }
            child = row.next_sibling();
        }

        for fr in &to_remove {
            self.remove_file_row(fr);
        }
    }

    /// Popup (isti obrazac kao MB preview): spisak fajlova u `Original/` folderu(ima)
    /// koji će biti obrisani, sa Cancel/Delete dugmadima.
    fn show_delete_originals_dialog(&self) {
        let imp = self.imp();
        let dirs = imp.pending_original_dirs.borrow().clone();
        if dirs.is_empty() {
            return;
        }

        // Skupi imena fajlova u Original/ folderima.
        let mut entries: Vec<String> = Vec::new();
        for d in &dirs {
            if let Ok(rd) = std::fs::read_dir(d) {
                for e in rd.flatten() {
                    if e.path().is_file() {
                        entries.push(e.file_name().to_string_lossy().to_string());
                    }
                }
            }
        }
        entries.sort();

        let dialog = adw::Dialog::new();
        dialog.set_title("Delete Originals");
        dialog.set_content_width(560);
        dialog.set_content_height(600);

        let tv = adw::ToolbarView::new();
        let header = adw::HeaderBar::new();
        header.set_show_end_title_buttons(false);
        header.set_title_widget(Some(&adw::WindowTitle::new("Delete Originals", "")));
        tv.add_top_bar(&header);

        let body = gtk::Box::new(gtk::Orientation::Vertical, 10);
        body.set_margin_top(16);
        body.set_margin_bottom(16);
        body.set_margin_start(16);
        body.set_margin_end(16);

        let heading = gtk::Label::new(Some(&format!(
            "These {} file{} will be permanently deleted:",
            entries.len(),
            if entries.len() == 1 { "" } else { "s" }
        )));
        heading.set_halign(gtk::Align::Start);
        heading.set_xalign(0.0);
        heading.set_wrap(true);
        heading.add_css_class("heading");
        body.append(&heading);

        let list = gtk::ListBox::new();
        list.set_selection_mode(gtk::SelectionMode::None);
        list.set_show_separators(false);
        list.add_css_class("background");
        for name in &entries {
            let row = gtk::ListBoxRow::new();
            row.set_selectable(false);
            row.set_activatable(false);
            let lbl = gtk::Label::new(Some(name));
            lbl.set_halign(gtk::Align::Start);
            lbl.set_xalign(0.0);
            lbl.set_margin_top(6);
            lbl.set_margin_bottom(6);
            lbl.set_margin_start(8);
            lbl.set_margin_end(8);
            row.set_child(Some(&lbl));
            list.append(&row);
        }

        let scroll = gtk::ScrolledWindow::new();
        scroll.set_hscrollbar_policy(gtk::PolicyType::Never);
        scroll.set_vexpand(true);
        scroll.set_child(Some(&list));

        let frame = gtk::Frame::new(None);
        frame.set_vexpand(true);
        frame.add_css_class("card");
        frame.add_css_class("view");
        frame.set_child(Some(&scroll));
        body.append(&frame);

        tv.set_content(Some(&body));

        // Donja traka: Cancel + Delete (destructive).
        let bottom = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        bottom.set_homogeneous(true);
        bottom.set_margin_top(12);
        bottom.set_margin_bottom(12);
        bottom.set_margin_start(12);
        bottom.set_margin_end(12);
        let cancel_btn = gtk::Button::with_label("Cancel");
        let delete_btn = gtk::Button::with_label("Delete");
        delete_btn.add_css_class("destructive-action");
        bottom.append(&cancel_btn);
        bottom.append(&delete_btn);
        tv.add_bottom_bar(&bottom);

        dialog.set_child(Some(&tv));

        cancel_btn.connect_clicked(glib::clone!(
            #[weak]
            dialog,
            move |_| {
                dialog.close();
            }
        ));
        delete_btn.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[weak]
            dialog,
            move |_| {
                window.delete_original_dirs();
                dialog.close();
            }
        ));

        dialog.present(Some(self));
    }

    /// Obriši `Original/` folder(e) tekuće sesije i deaktiviraj dugme.
    fn delete_original_dirs(&self) {
        let imp = self.imp();
        let dirs = imp.pending_original_dirs.borrow().clone();
        let mut ok = 0;
        for d in &dirs {
            match std::fs::remove_dir_all(d) {
                Ok(_) => ok += 1,
                Err(e) => eprintln!("Failed to delete {:?}: {}", d, e),
            }
        }
        imp.pending_original_dirs.borrow_mut().clear();
        imp.delete_originals_button.set_sensitive(false);
        if ok > 0 {
            let toast = adw::Toast::new("Original files deleted");
            toast.set_timeout(4);
            imp.toast_overlay.add_toast(toast);
        }
    }

    #[allow(dead_code)]
    fn show_conversion_complete(&self, count: usize) {
        let toast = adw::Toast::new(&format!("Successfully converted {} files!", count));
        toast.set_timeout(3);

        // Trebamo AdwToastOverlay u window.ui da bi ovo radilo
        // Za sada samo print
        println!("✅ Successfully converted {} files!", count);
    }

    fn remove_file_row(&self, file_row: &FileRow) {
        let imp = self.imp();

        // Find and remove from audio_files vector (po jedinstvenom id-u —
        // CUE numere dele putanju pa se po njoj ne mogu razlikovati)
        let id = file_row.id();
        {
            let mut audio_files = imp.audio_files.borrow_mut();
            audio_files.retain(|af| af.id != id);
        }
        imp.original_files.borrow_mut().remove(&id);

        // Find the parent row in the ListBox and remove it
        if let Some(parent) = file_row.parent() {
            imp.file_list.remove(&parent);
        }

        self.sync_browser_loaded();

        // Check if list is empty
        if imp.file_list.first_child().is_none() {
            imp.content_stack.set_visible_child_name("empty");
            imp.remove_files_button.set_sensitive(false);
            imp.convert_button.set_sensitive(false);
            imp.write_tags_button.set_sensitive(false);
            imp.write_tags_button_bottom.set_sensitive(false);
            imp.tag_edit_row.set_sensitive(false);
            imp.file_edit_row.set_sensitive(false);
            imp.tags_from_files_row.set_sensitive(false);
        imp.online_lookup_row.set_sensitive(false);
        } else {
            self.update_button_states();
        }

        // Update conversion info
        self.update_conversion_info();
    }

    fn update_button_states(&self) {
        let imp = self.imp();

        let mut has_files = false;
        let mut has_selected = false;

        let mut child = imp.file_list.first_child();
        while let Some(row) = child {
            has_files = true;

            // ListBox wraps our FileRow in a GtkListBoxRow
            // We need to get the first child of the wrapper
            if let Some(file_row_widget) = row.first_child() {
                if let Some(file_row) = file_row_widget.downcast_ref::<FileRow>() {
                    if file_row.is_selected() {
                        has_selected = true;
                        break;
                    }
                }
            }

            child = row.next_sibling();
        }

        println!(
            "Update button states: has_files={}, has_selected={}",
            has_files, has_selected
        );

        imp.remove_files_button.set_sensitive(has_files);
        imp.convert_button.set_sensitive(has_selected);
    }

    fn get_selected_files(&self) -> Vec<AudioFile> {
        let imp = self.imp();
        let mut selected = Vec::new();

        let mut child = imp.file_list.first_child();
        while let Some(row) = child {
            // ListBox wraps our FileRow in a GtkListBoxRow
            if let Some(file_row_widget) = row.first_child() {
                if let Some(file_row) = file_row_widget.downcast_ref::<FileRow>() {
                    if file_row.is_selected() {
                        let id = file_row.id();
                        let audio_files: &Vec<AudioFile> = &imp.audio_files.borrow();
                        if let Some(audio_file) = audio_files.iter().find(|af| af.id == id) {
                            selected.push(audio_file.clone());
                        }
                    }
                }
            }
            child = row.next_sibling();
        }

        println!("Found {} selected files", selected.len());
        selected
    }

    /// Da li ima izmena koje se mogu upisati u originale (tagovi vs snapshot, ili nov cover).
    fn has_unsaved_tag_changes(&self) -> bool {
        let imp = self.imp();
        // Nov cover iz fajla/foldera (embedded izvor se ne računa — već je u fajlu).
        if imp.cover_path.borrow().is_some() {
            return true;
        }
        let files = imp.audio_files.borrow();
        let snapshot = imp.original_files.borrow();
        for f in files.iter() {
            let orig = match snapshot.get(&f.id) {
                Some(o) => o,
                None => continue,
            };
            if f.album != orig.album
                || f.album_artist != orig.album_artist
                || f.year != orig.year
                || f.genre != orig.genre
                || f.total_tracks != orig.total_tracks
                || f.disc_number != orig.disc_number
                || f.disc_total != orig.disc_total
                || f.compilation != orig.compilation
            {
                return true;
            }
            // Per-track se piše samo za pojedinačne fajlove (CUE = jedan fajl).
            // ARTIST poredimo preko effective_track_artist: za ne-VA album sa
            // popunjenim Album Artist a praznim ARTIST, upis bi popunio ARTIST →
            // to je nesnimljena izmena (player bi inače pokazivao "Unknown Artist").
            let norm = |o: &Option<String>| {
                o.as_ref()
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_string())
            };
            if f.cue_track.is_none()
                && (f.title != orig.title
                    || f.track_number != orig.track_number
                    || norm(&effective_track_artist(f)) != norm(&orig.artist))
            {
                return true;
            }
        }
        false
    }

    /// Zeleno + aktivno kad ima šta da se upiše u original; inače sivo i isključeno.
    /// Sinhronizuje obe Write Tags kopije (headerbar + donja traka).
    fn update_write_tags_state(&self) {
        let imp = self.imp();
        let dirty = self.has_unsaved_tag_changes();
        // Oba (headerbar + donje): flat dugme sa suptilnim zelenim tintom kad ima izmena.
        for btn in [
            imp.write_tags_button.get(),
            imp.write_tags_button_bottom.get(),
        ] {
            btn.set_sensitive(dirty);
            if dirty {
                btn.add_css_class("write-tags-dirty");
            } else {
                btn.remove_css_class("write-tags-dirty");
            }
        }
    }

    /// Reaguj na promenu sidebar taba: kontekstualno donje dugme + prikaz glavne liste.
    /// Conversion → Convert Files + imena fajlova; Tags → Write Tags + tagovi.
    fn update_bottom_action_button(&self) {
        let imp = self.imp();
        let on_tags = imp
            .sidebar_view_stack
            .visible_child_name()
            .map(|n| n == "tags")
            .unwrap_or(false);
        imp.convert_button.set_visible(!on_tags);
        imp.write_tags_button_bottom.set_visible(on_tags);

        // Naslov u header baru prati mod.
        imp.content_page
            .set_title(if on_tags { "Tagger" } else { "Converter" });

        // Glavna lista: Tags tab prikazuje tagove, Conversion imena fajlova.
        if imp.tag_view_mode.get() != on_tags {
            imp.tag_view_mode.set(on_tags);
            self.refresh_file_list_display();
        }
    }

    /// Upiše trenutne (Apply-ovane) tagove + cover u ORIGINALNE FLAC fajlove.
    /// Radi u pozadini (može pisati cover u više fajlova) + toast po završetku.
    fn write_tags_to_originals(&self) {
        let imp = self.imp();
        let files: Vec<AudioFile> = imp.audio_files.borrow().clone();
        if files.is_empty() {
            return;
        }

        // Razreši cover bajtove (fajl ili embedovan izvor).
        let cover: Option<Vec<u8>> = if let Some(p) = imp.cover_path.borrow().clone() {
            std::fs::read(&p).ok()
        } else if let Some(src) = imp.cover_embedded_src.borrow().clone() {
            AudioFile::read_embedded_cover(&src)
        } else {
            None
        };

        let wrote_cover = cover.is_some();
        imp.write_tags_button.set_sensitive(false);
        imp.write_tags_button_bottom.set_sensitive(false);
        let toast = adw::Toast::new("Writing tags…");
        toast.set_timeout(2);
        imp.toast_overlay.add_toast(toast);

        let settings = AppSettings::load();
        let clean = settings.clean_foreign_tags;
        let preserve = settings.preserve_prefixes();
        let result = std::sync::Arc::new(std::sync::Mutex::new(None));
        let result_thread = std::sync::Arc::clone(&result);
        std::thread::spawn(move || {
            let r = write_album_tags(files, cover, clean, preserve);
            *result_thread.lock().unwrap() = Some(r);
        });

        glib::timeout_add_local(
            std::time::Duration::from_millis(150),
            glib::clone!(
                #[weak(rename_to = window)]
                self,
                #[upgrade_or]
                glib::ControlFlow::Break,
                move || {
                    let res = result.lock().unwrap().take();
                    match res {
                        None => glib::ControlFlow::Continue,
                        Some(r) => {
                            let imp = window.imp();
                            imp.write_tags_button.set_sensitive(true);
                            imp.write_tags_button_bottom.set_sensitive(true);
                            let msg = match r {
                                Ok(n) => {
                                    // Originali sad sadrže staged tagove+cover → osveži baseline
                                    // (dugme prestaje da bude zeleno). ARTIST u snapshot mora biti
                                    // EFFECTIVE vrednost (ono što je upisano: za ne-VA = album_artist),
                                    // dok in-memory f.artist ostaje prazan da i dalje prati album_artist.
                                    {
                                        let files = imp.audio_files.borrow();
                                        let mut snap = imp.original_files.borrow_mut();
                                        snap.clear();
                                        for f in files.iter() {
                                            let mut entry = f.clone();
                                            entry.artist = effective_track_artist(f);
                                            snap.insert(f.id, entry);
                                        }
                                    }
                                    if wrote_cover {
                                        let first =
                                            imp.audio_files.borrow().first().map(|f| f.path.clone());
                                        imp.cover_path.replace(None);
                                        imp.cover_embedded_src.replace(first);
                                        window.update_cover_display();
                                    }
                                    window.update_write_tags_state();
                                    format!(
                                        "Wrote tags to {} file{}",
                                        n,
                                        if n == 1 { "" } else { "s" }
                                    )
                                }
                                Err(e) => format!("Failed to write tags — {}", e),
                            };
                            let toast = adw::Toast::new(&msg);
                            toast.set_timeout(4);
                            imp.toast_overlay.add_toast(toast);
                            glib::ControlFlow::Break
                        }
                    }
                }
            ),
        );
    }

    /// Prazan ekran: spuštanje fajlova/foldera na isprekidanu drop zonu.
    /// `GdkFileList` prima i Nautilus (text/uri-list) i Files tab.
    fn setup_drag_and_drop(&self) {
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
    fn setup_album_header_dnd(&self) {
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
    fn setup_files_tab(&self) {
        let imp = self.imp();
        let start = AppSettings::load().browser_path.map(PathBuf::from);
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
                if window.imp().audio_files.borrow().is_empty() {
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
    fn sync_browser_loaded(&self) {
        let imp = self.imp();
        let loaded: std::collections::HashSet<PathBuf> =
            imp.audio_files.borrow().iter().map(|f| f.path.clone()).collect();
        if let Some(tab) = imp.files_tab.borrow().as_ref() {
            tab.browser.set_loaded(loaded);
        }
    }

    /// Lista po folderu, pa disku, numeri i imenu fajla — pesme dodate jedna po
    /// jedna (Files tab) stoje po redu albuma, a više albuma ne meša numere.
    fn sort_file_list(&self) {
        use crate::sidebar::file_types::natural_cmp;
        let imp = self.imp();

        imp.audio_files.borrow_mut().sort_by(|a, b| {
            let da = a.path.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
            let db = b.path.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
            natural_cmp(&da, &db)
                .then(a.disc_number.unwrap_or(0).cmp(&b.disc_number.unwrap_or(0)))
                .then(a.track_number.unwrap_or(0).cmp(&b.track_number.unwrap_or(0)))
                .then_with(|| natural_cmp(&a.filename, &b.filename))
        });

        // Preuredi postojeće redove (widgeti i njihovi signali ostaju isti).
        let mut rows: std::collections::HashMap<u64, FileRow> = std::collections::HashMap::new();
        while let Some(row) = imp.file_list.first_child() {
            if let Some(list_row) = row.downcast_ref::<gtk::ListBoxRow>() {
                if let Some(file_row) = list_row.child().and_downcast::<FileRow>() {
                    list_row.set_child(None::<&gtk::Widget>);
                    rows.insert(file_row.id(), file_row);
                }
            }
            imp.file_list.remove(&row);
        }
        for f in imp.audio_files.borrow().iter() {
            if let Some(file_row) = rows.remove(&f.id) {
                imp.file_list.append(&file_row);
            }
        }
    }

    fn update_album_header(&self) {
        let imp = self.imp();

        let (album, artist, format, count, album_dir) = {
            let audio_files = imp.audio_files.borrow();

            if audio_files.is_empty() {
                imp.album_header_box.set_visible(false);
                return;
            }

            let first = audio_files.first().unwrap();
            let artist = first
                .album_artist
                .clone()
                .or_else(|| first.artist.clone())
                .unwrap_or_else(|| "Unknown Artist".to_string());
            let album = first
                .album
                .clone()
                .unwrap_or_else(|| "Unknown Album".to_string());
            let format = format!("{} · {}", first.quality_string(), first.codec);
            let count = audio_files.len();
            let album_dir = first.path.parent().map(|p| p.to_path_buf());
            (album, artist, format, count, album_dir)
        };

        // Album naslov gore (krupno), artist ispod, treća linija: broj numera + format.
        imp.album_title_label.set_label(&album);
        imp.album_artist_label.set_label(&artist);
        let tracks_word = if count == 1 { "track" } else { "tracks" };
        imp.album_meta_label
            .set_label(&format!("{} {} · {}", count, tracks_word, format));

        imp.album_header_box.set_visible(true);

        // Cover prioritet: embedovan u FLAC-u → cover.jpg u folderu → placeholder.
        // (Ručni izbor korisnika postavlja cover_path i pobeđuje sve.)
        if imp.cover_path.borrow().is_none() && imp.cover_embedded_src.borrow().is_none() {
            if let Some(src) = self.find_embedded_cover_source() {
                imp.cover_embedded_src.replace(Some(src));
            } else if let Some(dir) = album_dir {
                self.auto_detect_cover(&dir);
            }
        }
        self.update_cover_display();
    }

    /// Prvi učitani FLAC koji ima embedovan cover (dedup po putanji).
    fn find_embedded_cover_source(&self) -> Option<PathBuf> {
        let audio_files = self.imp().audio_files.borrow();
        let mut seen = std::collections::HashSet::new();
        for af in audio_files.iter() {
            if !seen.insert(af.path.clone()) {
                continue;
            }
            if af.has_embedded_cover {
                return Some(af.path.clone());
            }
        }
        None
    }

    fn update_conversion_info(&self) {
        let imp = self.imp();

        // INPUT = sve dodate pesme (ne menja se selekcijom).
        // OUTPUT = samo selektovane pesme (broj + procenjena veličina).
        let selected = self.get_selected_files();
        let all = imp.audio_files.borrow();

        let all_count = all.len();
        let selected_count = selected.len();

        if all_count == 0 {
            // Ništa nije učitano — sve resetuj.
            imp.input_tracks_row.set_title("Input: 0 tracks");
            imp.input_tracks_row.set_subtitle("—");
            imp.input_duration_row.set_subtitle("—");
            imp.input_size_row.set_subtitle("—");
            imp.output_tracks_row.set_title("Output: 0 tracks");
            imp.output_size_row.set_subtitle("—");
            imp.output_ratio_row.set_subtitle("—");
            return;
        }

        // ---- INPUT (sve pesme) ----
        let input_total_size: u64 = all.iter().map(|f| f.file_size).sum();

        // Estimate duration (rough estimate: 10MB per minute for Hi-Res FLAC)
        let estimated_duration_mins = (input_total_size as f64 / (10.0 * 1024.0 * 1024.0)) as u64;
        let duration_text = if estimated_duration_mins < 60 {
            format!("{} min", estimated_duration_mins)
        } else {
            let hours = estimated_duration_mins / 60;
            let mins = estimated_duration_mins % 60;
            format!("{}h {}min", hours, mins)
        };

        let tracks_text = if all_count == 1 {
            "Input: 1 track".to_string()
        } else {
            format!("Input: {} tracks", all_count)
        };
        imp.input_tracks_row.set_title(&tracks_text);

        // Format info from first file (assume all files have same format)
        if let Some(first_file) = all.first() {
            let format_text =
                format!("{} {}", first_file.quality_string(), first_file.codec);
            imp.input_tracks_row.set_subtitle(&format_text);
            let codec_text = format!(
                "{} ({})",
                if first_file.lossless { "Lossless" } else { "Lossy" },
                first_file.codec
            );
            imp.input_codec_row.set_subtitle(&codec_text);
        } else {
            imp.input_tracks_row.set_subtitle("—");
            imp.input_codec_row.set_subtitle("—");
        }

        imp.input_duration_row.set_subtitle(&duration_text);
        imp.input_size_row
            .set_subtitle(&Self::format_file_size(input_total_size));

        // ---- OUTPUT (samo selektovane pesme) ----
        let selected_profile = *imp.selected_profile.borrow();

        let output_tracks_text = if selected_count == 1 {
            "Output: 1 track".to_string()
        } else {
            format!("Output: {} tracks", selected_count)
        };
        imp.output_tracks_row.set_title(&output_tracks_text);
        imp.output_tracks_row
            .set_subtitle(selected_profile.description());

        if selected_count == 0 {
            // Ništa nije selektovano — nema izlaza.
            imp.output_size_row.set_subtitle("—");
            imp.output_ratio_row.set_subtitle("—");
        } else {
            let selected_total_size: u64 = selected.iter().map(|f| f.file_size).sum();

            // Estimate output size based on profile and input format
            let (avg_bit_depth, avg_sample_rate) = if let Some(first_file) = selected.first() {
                (first_file.bit_depth as u32, first_file.sample_rate)
            } else {
                (24, 96000) // Default to Hi-Res if unknown
            };
            let estimated_output_size = Self::estimate_output_size(
                selected_total_size,
                selected_profile,
                avg_bit_depth,
                avg_sample_rate,
            );
            imp.output_size_row.set_subtitle(&format!(
                "~{}",
                Self::format_file_size(estimated_output_size)
            ));

            // Compression ratio: selektovani izlaz vs selektovani ulaz
            let ratio = if selected_total_size > 0 {
                ((selected_total_size as f64 - estimated_output_size as f64)
                    / selected_total_size as f64)
                    * 100.0
            } else {
                0.0
            };
            let ratio_text = if ratio > 0.0 {
                format!("↓ {:.0}% smaller", ratio)
            } else {
                format!("↑ {:.0}% larger", -ratio)
            };
            imp.output_ratio_row.set_subtitle(&ratio_text);
        }

        // Output codec type
        let codec_type = match selected_profile {
            ConversionProfile::CdQualityFlac => "Lossless (FLAC)",
            ConversionProfile::StandardMp3 => "Lossy (MP3)",
            ConversionProfile::HighQualityOpus => "Lossy (Opus)",
        };
        imp.output_codec_row.set_subtitle(codec_type);
    }

    fn format_file_size(bytes: u64) -> String {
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

    fn estimate_output_size(
        input_size: u64,
        profile: ConversionProfile,
        input_bit_depth: u32,
        input_sample_rate: u32,
    ) -> u64 {
        // Check if input is already CD quality (16-bit/44.1kHz)
        let is_cd_quality = input_bit_depth <= 16 && input_sample_rate <= 44100;

        // Estimate input MB per minute based on format
        // CD FLAC (16/44.1) ≈ 10 MB/min, Hi-Res (24/96) ≈ 25-30 MB/min
        let input_mb_per_min: f64 = if is_cd_quality { 10.0 } else { 25.0 };

        // Estimate duration in minutes
        let estimated_minutes = (input_size as f64) / (input_mb_per_min * 1024.0 * 1024.0);

        match profile {
            ConversionProfile::CdQualityFlac => {
                if is_cd_quality {
                    // Already CD quality - output will be roughly same size
                    input_size
                } else {
                    // Hi-Res to CD: ~10 MB/min for CD FLAC
                    (estimated_minutes * 10.0 * 1024.0 * 1024.0) as u64
                }
            }
            ConversionProfile::StandardMp3 => {
                // MP3 320kbps = 320/8 KB/s = 40 KB/s = 2.4 MB/min
                // Output size depends only on duration, not input quality
                (estimated_minutes * 2.4 * 1024.0 * 1024.0) as u64
            }
            ConversionProfile::HighQualityOpus => {
                // Opus 512kbps = 512/8 KB/s = 64 KB/s = 3.84 MB/min
                // Output size depends only on duration, not input quality
                (estimated_minutes * 3.84 * 1024.0 * 1024.0) as u64
            }
        }
    }

    /// Cover thumbnail: klik za izbor slike + drop slike. Stage-uje cover u memoriji.
    fn setup_cover(&self) {
        let imp = self.imp();

        // Klik → izbor slike
        imp.cover_button.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| {
                window.open_cover_chooser();
            }
        ));

        // Drop slike na cover
        let drop_target =
            gtk::DropTarget::new(gio::File::static_type(), gtk::gdk::DragAction::COPY);

        let cover_btn = imp.cover_button.clone();
        drop_target.connect_accept(move |_target, _drop| {
            cover_btn.add_css_class("drop-active");
            true
        });

        let cover_btn_leave = imp.cover_button.clone();
        drop_target.connect_leave(move |_target| {
            cover_btn_leave.remove_css_class("drop-active");
        });

        let cover_btn_drop = imp.cover_button.clone();
        drop_target.connect_drop(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[upgrade_or]
            false,
            move |_target, value, _x, _y| {
                cover_btn_drop.remove_css_class("drop-active");
                if let Ok(file) = value.get::<gio::File>() {
                    if let Some(path) = file.path() {
                        if is_image_file(&path) {
                            window.set_cover(path);
                            return true;
                        }
                    }
                }
                false
            }
        ));

        imp.cover_button.add_controller(drop_target);

    }

    /// Pravi slide-in panel koji sadrži dve stranice: "tag-edit" i "file-edit".
    fn setup_editor_panel(&self) {
        let imp = self.imp();

        let overlay = adw::OverlaySplitView::new();
        overlay.set_sidebar_position(gtk::PackType::End);
        overlay.set_collapsed(true);
        overlay.set_show_sidebar(false);
        overlay.set_sidebar_width_fraction(1.0);
        overlay.set_min_sidebar_width(360.0);
        overlay.set_max_sidebar_width(100000.0);

        let toast = imp.toast_overlay.get();
        if let Some(page) = toast.parent().and_downcast::<adw::NavigationPage>() {
            page.set_child(None::<&gtk::Widget>);
            overlay.set_content(Some(&toast));
            page.set_child(Some(&overlay));
        }

        // GtkStack kao sidebar — prebacuje između tag-edit i file-edit stranica.
        let panel_stack = gtk::Stack::new();
        panel_stack.set_transition_type(gtk::StackTransitionType::None);

        // ── TAG EDIT stranica ──────────────────────────────────────────────────
        let tag_toolbar = adw::ToolbarView::new();
        let tag_header = adw::HeaderBar::new();
        tag_header.set_show_end_title_buttons(false);
        tag_header.set_show_start_title_buttons(false);
        tag_header.set_title_widget(Some(&adw::WindowTitle::new("Tag Edit", "")));
        let tag_close_btn = gtk::Button::with_label("Close");
        tag_close_btn.add_css_class("flat");
        tag_close_btn.add_css_class("close-edit-btn");
        tag_close_btn.set_tooltip_text(Some("Close editor"));
        tag_header.pack_end(&tag_close_btn);
        tag_toolbar.add_top_bar(&tag_header);

        let body = gtk::Box::new(gtk::Orientation::Vertical, 18);
        body.set_margin_top(18);
        body.set_margin_bottom(18);
        body.set_margin_start(18);
        body.set_margin_end(18);

        let album_group = adw::PreferencesGroup::new();
        album_group.set_title("Album");
        let album_row = adw::EntryRow::new();
        album_row.set_title("Album");
        let artist_row = adw::EntryRow::new();
        artist_row.set_title("Album Artist");
        let year_row = adw::EntryRow::new();
        year_row.set_title("Year");
        let genre_row = adw::EntryRow::new();
        genre_row.set_title("Genre");
        let total_tracks_row = adw::EntryRow::new();
        total_tracks_row.set_title("Total tracks");
        total_tracks_row.set_input_purpose(gtk::InputPurpose::Digits);
        let disc_total_row = adw::EntryRow::new();
        disc_total_row.set_title("Total discs");
        disc_total_row.set_input_purpose(gtk::InputPurpose::Digits);
        album_group.add(&album_row);
        album_group.add(&artist_row);
        album_group.add(&year_row);
        album_group.add(&genre_row);
        album_group.add(&total_tracks_row);
        album_group.add(&disc_total_row);
        for row in [
            &album_row,
            &artist_row,
            &year_row,
            &genre_row,
            &total_tracks_row,
            &disc_total_row,
        ] {
            add_select_all_on_focus(row);
        }

        let va_switch = adw::SwitchRow::new();
        va_switch.set_title("Various Artists");
        va_switch.set_subtitle("Compilation — set per-track artists below");
        album_group.add(&va_switch);

        let clean_tags_switch = adw::SwitchRow::new();
        clean_tags_switch.set_title("Remove all other tags");
        clean_tags_switch.set_subtitle(
            "On write, keep only standard tags (delete composer, comment, encoder…)",
        );
        clean_tags_switch.set_active(AppSettings::load().clean_foreign_tags);
        album_group.add(&clean_tags_switch);
        clean_tags_switch.connect_active_notify(|sw| {
            let mut s = AppSettings::load();
            s.clean_foreign_tags = sw.is_active();
            let _ = s.save();
        });

        let tracks_heading = gtk::Label::new(Some("Tracks"));
        tracks_heading.set_halign(gtk::Align::Start);
        tracks_heading.add_css_class("heading");

        let tracks_list = gtk::ListBox::new();
        tracks_list.set_selection_mode(gtk::SelectionMode::None);
        tracks_list.set_show_separators(true);

        let tracks_scroll = gtk::ScrolledWindow::new();
        tracks_scroll.set_hscrollbar_policy(gtk::PolicyType::Never);
        tracks_scroll.set_vexpand(true);
        tracks_scroll.set_child(Some(&tracks_list));

        let tracks_frame = gtk::Frame::new(None);
        tracks_frame.add_css_class("card");
        tracks_frame.add_css_class("view");
        tracks_frame.set_vexpand(true);
        tracks_frame.set_child(Some(&tracks_scroll));

        body.append(&album_group);
        body.append(&tracks_heading);
        body.append(&tracks_frame);
        tag_toolbar.set_content(Some(&body));

        let tag_bottom = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        tag_bottom.set_margin_top(12);
        tag_bottom.set_margin_bottom(12);
        tag_bottom.set_margin_start(12);
        tag_bottom.set_margin_end(12);
        tag_bottom.set_homogeneous(true);
        let reset_btn = gtk::Button::with_label("Reset Tags");
        reset_btn.add_css_class("destructive-action");
        let apply_btn = gtk::Button::with_label("Apply Tags");
        apply_btn.add_css_class("suggested-action");
        tag_bottom.append(&reset_btn);
        tag_bottom.append(&apply_btn);
        tag_toolbar.add_bottom_bar(&tag_bottom);

        panel_stack.add_named(&tag_toolbar, Some("tag-edit"));

        // ── FILE EDIT stranica ─────────────────────────────────────────────────
        let file_toolbar = adw::ToolbarView::new();
        let file_header = adw::HeaderBar::new();
        file_header.set_show_end_title_buttons(false);
        file_header.set_show_start_title_buttons(false);
        file_header.set_title_widget(Some(&adw::WindowTitle::new("File Edit", "")));
        let file_close_btn = gtk::Button::with_label("Close");
        file_close_btn.add_css_class("flat");
        file_close_btn.add_css_class("close-edit-btn");
        file_close_btn.set_tooltip_text(Some("Close editor"));
        file_header.pack_end(&file_close_btn);
        file_toolbar.add_top_bar(&file_header);

        let file_body = gtk::Box::new(gtk::Orientation::Vertical, 18);
        file_body.set_margin_top(18);
        file_body.set_margin_bottom(18);
        file_body.set_margin_start(18);
        file_body.set_margin_end(18);

        // Pattern sekcija.
        let pattern_group = adw::PreferencesGroup::new();
        pattern_group.set_title("File Name Pattern");
        pattern_group.set_description(Some(
            "%n = track number  •  %t = title  •  %a = artist  •  %d = disc",
        ));

        let pattern_strings = gtk::StringList::new(&[
            "%n - %t",
            "%n. %t",
            "%n - %a - %t",
            "%n. %a - %t",
            "%t",
            "%d-%n - %t",
            "%d.%n. %t",
            "%d.%n. %a - %t",
        ]);
        let pattern_combo = adw::ComboRow::new();
        pattern_combo.set_title("Pattern");
        pattern_combo.set_model(Some(&pattern_strings));
        pattern_group.add(&pattern_combo);

        // Preview heading + lista — kako će UČITANE pesme izgledati nakon preimenovanja.
        // Bez card/separatora: pesme jedna ispod druge na pozadini panela.
        let preview_heading = gtk::Label::new(Some("Preview"));
        preview_heading.set_halign(gtk::Align::Start);
        preview_heading.add_css_class("heading");

        let preview_list = gtk::ListBox::new();
        preview_list.set_selection_mode(gtk::SelectionMode::None);
        preview_list.set_show_separators(false);
        preview_list.add_css_class("background");

        let preview_scroll = gtk::ScrolledWindow::new();
        preview_scroll.set_hscrollbar_policy(gtk::PolicyType::Never);
        preview_scroll.set_vexpand(true);
        preview_scroll.set_child(Some(&preview_list));

        file_body.append(&pattern_group);
        file_body.append(&preview_heading);
        file_body.append(&preview_scroll);
        file_toolbar.set_content(Some(&file_body));

        // Dno: Reset Names (levo) + Rename Files (desno) — isti format kao Reset/Apply Tags.
        let file_bottom = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        file_bottom.set_margin_top(12);
        file_bottom.set_margin_bottom(12);
        file_bottom.set_margin_start(12);
        file_bottom.set_margin_end(12);
        file_bottom.set_homogeneous(true);
        let reset_names_btn = gtk::Button::with_label("Reset Names");
        reset_names_btn.add_css_class("destructive-action");
        let rename_btn = gtk::Button::with_label("Rename Files");
        rename_btn.add_css_class("suggested-action");
        file_bottom.append(&reset_names_btn);
        file_bottom.append(&rename_btn);
        file_toolbar.add_bottom_bar(&file_bottom);

        panel_stack.add_named(&file_toolbar, Some("file-edit"));

        // ── TAGS FROM FILES stranica ──────────────────────────────────────────
        let lookup_toolbar = adw::ToolbarView::new();
        let lookup_header = adw::HeaderBar::new();
        lookup_header.set_show_end_title_buttons(false);
        lookup_header.set_show_start_title_buttons(false);
        lookup_header.set_title_widget(Some(&adw::WindowTitle::new("Tags from Files", "")));
        let lookup_close_btn = gtk::Button::with_label("Close");
        lookup_close_btn.add_css_class("flat");
        lookup_close_btn.add_css_class("close-edit-btn");
        lookup_close_btn.set_tooltip_text(Some("Close panel"));
        lookup_header.pack_end(&lookup_close_btn);
        lookup_toolbar.add_top_bar(&lookup_header);

        let lookup_body = gtk::Box::new(gtk::Orientation::Vertical, 18);
        lookup_body.set_margin_top(18);
        lookup_body.set_margin_bottom(18);
        lookup_body.set_margin_start(18);
        lookup_body.set_margin_end(18);

        // "Fill from filenames" sekcija.
        let lookup_group = adw::PreferencesGroup::new();
        lookup_group.set_title("Fill from Filenames");
        lookup_group.set_description(Some(
            "%n = track number  •  %t = title  •  %a = artist  •  %d = disc.  \
             Auto-detect tries common formats.",
        ));

        // Izbor obrasca imena fajla.
        let lookup_pattern_strings = gtk::StringList::new(&[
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
        ]);
        let lookup_pattern_combo = adw::ComboRow::new();
        lookup_pattern_combo.set_title("Filename pattern");
        lookup_pattern_combo.set_model(Some(&lookup_pattern_strings));
        lookup_group.add(&lookup_pattern_combo);

        // Switch: popuni samo prazna polja (default on).
        let only_empty_switch = adw::SwitchRow::new();
        only_empty_switch.set_title("Only fill empty tags");
        only_empty_switch.set_active(true);
        lookup_group.add(&only_empty_switch);

        // Preview lista — prikazuje šta bi se popunilo za svaki fajl.
        let lookup_preview_heading = gtk::Label::new(Some("Preview"));
        lookup_preview_heading.set_halign(gtk::Align::Start);
        lookup_preview_heading.add_css_class("heading");

        let lookup_preview_list = gtk::ListBox::new();
        lookup_preview_list.set_selection_mode(gtk::SelectionMode::None);
        lookup_preview_list.set_show_separators(false);
        lookup_preview_list.add_css_class("background");

        let lookup_preview_scroll = gtk::ScrolledWindow::new();
        lookup_preview_scroll.set_hscrollbar_policy(gtk::PolicyType::Never);
        lookup_preview_scroll.set_vexpand(true);
        lookup_preview_scroll.set_child(Some(&lookup_preview_list));

        lookup_body.append(&lookup_group);
        lookup_body.append(&lookup_preview_heading);
        lookup_body.append(&lookup_preview_scroll);
        lookup_toolbar.set_content(Some(&lookup_body));

        let lookup_bottom = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        lookup_bottom.set_margin_top(12);
        lookup_bottom.set_margin_bottom(12);
        lookup_bottom.set_margin_start(12);
        lookup_bottom.set_margin_end(12);
        let apply_lookup_btn = gtk::Button::with_label("Apply to Tags");
        apply_lookup_btn.add_css_class("suggested-action");
        lookup_bottom.append(&apply_lookup_btn);
        lookup_toolbar.add_bottom_bar(&lookup_bottom);

        panel_stack.add_named(&lookup_toolbar, Some("tags-from-files"));

        // ── ONLINE LOOKUP stranica (MusicBrainz) ──────────────────────────────
        let online_toolbar = adw::ToolbarView::new();
        let online_header = adw::HeaderBar::new();
        online_header.set_show_end_title_buttons(false);
        online_header.set_show_start_title_buttons(false);
        online_header.set_title_widget(Some(&adw::WindowTitle::new("Online Lookup", "")));
        let online_close_btn = gtk::Button::with_label("Close");
        online_close_btn.add_css_class("flat");
        online_close_btn.add_css_class("close-edit-btn");
        online_header.pack_end(&online_close_btn);
        online_toolbar.add_top_bar(&online_header);

        let online_body = gtk::Box::new(gtk::Orientation::Vertical, 18);
        online_body.set_margin_top(18);
        online_body.set_margin_bottom(18);
        online_body.set_margin_start(18);
        online_body.set_margin_end(18);

        // Pretraga: album + izvođač.
        let mb_search_group = adw::PreferencesGroup::new();
        mb_search_group.set_title("Search MusicBrainz");
        mb_search_group.set_description(Some("Find this album in the open MusicBrainz database."));
        let mb_album_row = adw::EntryRow::new();
        mb_album_row.set_title("Album");
        let mb_artist_row = adw::EntryRow::new();
        mb_artist_row.set_title("Artist");
        mb_search_group.add(&mb_album_row);
        mb_search_group.add(&mb_artist_row);

        // Gore: Reset Search (levo) + Search (desno) — isti format kao Reset/Apply.
        let mb_search_bar = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        mb_search_bar.set_homogeneous(true);
        let mb_reset_search_btn = gtk::Button::with_label("Reset Search");
        mb_reset_search_btn.add_css_class("destructive-action");
        let mb_search_btn = gtk::Button::with_label("Search");
        mb_search_btn.add_css_class("suggested-action");
        mb_search_bar.append(&mb_reset_search_btn);
        mb_search_bar.append(&mb_search_btn);

        // Opcije primene.
        let mb_opts_group = adw::PreferencesGroup::new();
        let mb_settings = AppSettings::load();
        let mb_only_empty = adw::SwitchRow::new();
        mb_only_empty.set_title("Only fill empty tags");
        mb_only_empty.set_active(mb_settings.mb_only_fill_empty);
        let mb_titles = adw::SwitchRow::new();
        mb_titles.set_title("Set track titles");
        mb_titles.set_subtitle("Match titles by track number");
        mb_titles.set_active(mb_settings.mb_set_track_titles);
        mb_opts_group.add(&mb_only_empty);
        mb_opts_group.add(&mb_titles);

        // Zapamti poslednje stanje slidera (load→modify→save).
        mb_only_empty.connect_active_notify(|sw| {
            let mut s = AppSettings::load();
            s.mb_only_fill_empty = sw.is_active();
            let _ = s.save();
        });
        mb_titles.connect_active_notify(|sw| {
            let mut s = AppSettings::load();
            s.mb_set_track_titles = sw.is_active();
            let _ = s.save();
        });

        let mb_status = gtk::Label::new(Some("Enter album and artist, then Search."));
        mb_status.set_halign(gtk::Align::Start);
        mb_status.set_xalign(0.0);
        mb_status.set_wrap(true);
        mb_status.add_css_class("dim-label");
        mb_status.add_css_class("caption");

        let mb_results_heading = gtk::Label::new(Some("Results"));
        mb_results_heading.set_halign(gtk::Align::Start);
        mb_results_heading.add_css_class("heading");

        let mb_results_list = gtk::ListBox::new();
        mb_results_list.set_selection_mode(gtk::SelectionMode::Single);
        mb_results_list.set_valign(gtk::Align::Start);
        mb_results_list.set_show_separators(true);
        // Jedan klik samo selektuje (highlight); dupli klik (row-activated) otvara preview.
        mb_results_list.set_activate_on_single_click(false);
        let mb_results_placeholder = gtk::Label::new(Some("Search results will appear here."));
        mb_results_placeholder.add_css_class("dim-label");
        mb_results_placeholder.set_margin_top(18);
        mb_results_placeholder.set_margin_bottom(18);
        mb_results_list.set_placeholder(Some(&mb_results_placeholder));

        let mb_results_scroll = gtk::ScrolledWindow::new();
        mb_results_scroll.set_hscrollbar_policy(gtk::PolicyType::Never);
        mb_results_scroll.set_vexpand(true);
        mb_results_scroll.set_child(Some(&mb_results_list));

        // Isti widget/klase kao lista pesama na glavnom prozoru (uniformno).
        let mb_results_frame = gtk::Frame::new(None);
        mb_results_frame.set_vexpand(true);
        mb_results_frame.add_css_class("card");
        mb_results_frame.add_css_class("view");
        mb_results_frame.set_child(Some(&mb_results_scroll));

        online_body.append(&mb_search_group);
        online_body.append(&mb_search_bar);
        online_body.append(&mb_opts_group);
        online_body.append(&mb_status);
        online_body.append(&mb_results_heading);
        online_body.append(&mb_results_frame);
        online_toolbar.set_content(Some(&online_body));

        let online_bottom = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        online_bottom.set_margin_top(12);
        online_bottom.set_margin_bottom(12);
        online_bottom.set_margin_start(12);
        online_bottom.set_margin_end(12);
        online_bottom.set_homogeneous(true);
        let mb_reset_tags_btn = gtk::Button::with_label("Reset Tags");
        mb_reset_tags_btn.add_css_class("destructive-action");
        let mb_apply_btn = gtk::Button::with_label("Apply Tags");
        mb_apply_btn.add_css_class("suggested-action");
        mb_apply_btn.set_sensitive(false);
        online_bottom.append(&mb_reset_tags_btn);
        online_bottom.append(&mb_apply_btn);
        online_toolbar.add_bottom_bar(&online_bottom);

        online_close_btn.connect_clicked(glib::clone!(
            #[weak]
            overlay,
            move |_| { overlay.set_show_sidebar(false); }
        ));

        panel_stack.add_named(&online_toolbar, Some("online-lookup"));

        overlay.set_sidebar(Some(&panel_stack));

        // Klik na levi sidebar zatvara panel + dim levog sidebara dok je panel otvoren.
        if let Some(split) = self.content().and_downcast::<adw::NavigationSplitView>() {
            if let Some(sidebar_page) = split.sidebar() {
                let click = gtk::GestureClick::new();
                click.set_propagation_phase(gtk::PropagationPhase::Capture);
                click.connect_pressed(glib::clone!(
                    #[weak]
                    overlay,
                    move |_, _, _, _| {
                        if overlay.shows_sidebar() {
                            overlay.set_show_sidebar(false);
                        }
                    }
                ));
                sidebar_page.add_controller(click);

                // Dim levog sidebara kad se panel otvori (standardni overlay scrim osećaj).
                overlay.connect_show_sidebar_notify(glib::clone!(
                    #[weak]
                    sidebar_page,
                    #[weak(rename_to = window)]
                    self,
                    move |ov| {
                        if ov.shows_sidebar() {
                            sidebar_page.add_css_class("dimmed");
                        } else {
                            sidebar_page.remove_css_class("dimmed");
                            window.deselect_tool_rows();
                        }
                    }
                ));
            }
        }

        imp.editor.replace(Some(imp::EditorPanel {
            split: overlay.clone(),
            album_row,
            artist_row,
            year_row,
            genre_row,
            total_tracks_row,
            disc_total_row,
            va_switch,
            clean_tags_switch,
            tracks_list,
        }));

        imp.file_editor.replace(Some(imp::FileEditPanel {
            pattern_combo: pattern_combo.clone(),
            preview_list: preview_list.clone(),
        }));

        imp.lookup_panel.replace(Some(imp::LookupPanel {
            pattern_combo: lookup_pattern_combo.clone(),
            preview_list: lookup_preview_list.clone(),
            only_empty_switch: only_empty_switch.clone(),
        }));

        imp.online_panel.replace(Some(imp::OnlineLookupPanel {
            album_row: mb_album_row.clone(),
            artist_row: mb_artist_row.clone(),
            search_btn: mb_search_btn.clone(),
            results_list: mb_results_list.clone(),
            status_label: mb_status.clone(),
            only_empty_switch: mb_only_empty.clone(),
            titles_switch: mb_titles.clone(),
            apply_btn: mb_apply_btn.clone(),
        }));

        imp.panel_stack.replace(Some(panel_stack));

        // Online Lookup signali.
        mb_search_btn.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| { window.mb_search(); }
        ));
        mb_reset_search_btn.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| { window.mb_prefill(); }
        ));
        mb_reset_tags_btn.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| { window.reset_editor_tags(); }
        ));
        mb_album_row.connect_entry_activated(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| { window.mb_search(); }
        ));
        mb_artist_row.connect_entry_activated(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| { window.mb_search(); }
        ));
        mb_results_list.connect_row_activated(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_, row| { window.mb_open(row.index() as usize); }
        ));
        mb_apply_btn.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| { window.mb_apply(); }
        ));

        // VA switch signali.
        if let Some(editor) = imp.editor.borrow().clone() {
            editor.va_switch.connect_active_notify(glib::clone!(
                #[weak(rename_to = window)]
                self,
                move |sw| {
                    let artist_row = window
                        .imp()
                        .editor
                        .borrow()
                        .as_ref()
                        .map(|e| e.artist_row.clone());
                    if let Some(artist_row) = artist_row {
                        if sw.is_active()
                            && !artist_row.text().trim().eq_ignore_ascii_case("various artists")
                        {
                            artist_row.set_text("Various Artists");
                        }
                    }
                    window.update_editor_track_visibility();
                }
            ));
            editor.disc_total_row.connect_changed(glib::clone!(
                #[weak(rename_to = window)]
                self,
                move |_| {
                    window.update_editor_track_visibility();
                }
            ));
        }

        // Pattern combo promjena → osvježi preview.
        pattern_combo.connect_selected_notify(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| {
                window.update_rename_preview();
            }
        ));

        tag_close_btn.connect_clicked(glib::clone!(
            #[weak]
            overlay,
            move |_| {
                overlay.set_show_sidebar(false);
            }
        ));
        file_close_btn.connect_clicked(glib::clone!(
            #[weak]
            overlay,
            move |_| {
                overlay.set_show_sidebar(false);
            }
        ));

        apply_btn.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| {
                window.apply_editor();
            }
        ));
        reset_btn.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| {
                window.reset_editor_tags();
            }
        ));
        rename_btn.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| {
                window.rename_files();
            }
        ));
        reset_names_btn.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| {
                window.reset_names();
            }
        ));
        lookup_close_btn.connect_clicked(glib::clone!(
            #[weak]
            overlay,
            move |_| {
                overlay.set_show_sidebar(false);
            }
        ));
        apply_lookup_btn.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| {
                window.apply_lookup_from_filenames();
            }
        ));
        only_empty_switch.connect_active_notify(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| {
                window.update_lookup_preview();
            }
        ));
        lookup_pattern_combo.connect_selected_notify(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| {
                window.update_lookup_preview();
            }
        ));
    }

    /// Otvori panel na zadatoj stranici, ili zatvori ako je već otvorena.
    /// Skida selekciju sa sva tri tool listboxa (poziva se pri zatvaranju panela).
    fn deselect_tool_rows(&self) {
        let imp = self.imp();
        imp.tag_edit_list.unselect_all();
        imp.file_edit_list.unselect_all();
        imp.tags_from_files_list.unselect_all();
        imp.online_lookup_list.unselect_all();
    }

    fn toggle_panel(&self, page: &str) {
        let imp = self.imp();
        let editor = match imp.editor.borrow().clone() {
            Some(e) => e,
            None => return,
        };
        if imp.audio_files.borrow().is_empty() {
            return;
        }

        let already_showing = editor.split.shows_sidebar()
            && imp
                .panel_stack
                .borrow()
                .as_ref()
                .and_then(|s| s.visible_child_name())
                .as_deref()
                == Some(page);

        // Uvek: unselect_all na sve, pa re-select ako otvaramo (isti pattern kao select_profile).
        self.deselect_tool_rows();

        if already_showing {
            editor.split.set_show_sidebar(false);
            return;
        }

        // Eksplicitno selektuj odgovarajući red.
        match page {
            "tag-edit" => { imp.tag_edit_list.select_row(imp.tag_edit_list.row_at_index(0).as_ref()); }
            "file-edit" => { imp.file_edit_list.select_row(imp.file_edit_list.row_at_index(0).as_ref()); }
            "tags-from-files" => { imp.tags_from_files_list.select_row(imp.tags_from_files_list.row_at_index(0).as_ref()); }
            "online-lookup" => { imp.online_lookup_list.select_row(imp.online_lookup_list.row_at_index(0).as_ref()); }
            _ => {}
        }

        if let Some(stack) = imp.panel_stack.borrow().clone() {
            stack.set_visible_child_name(page);
        }

        if page == "tag-edit" {
            self.populate_editor(&editor);
        } else if page == "file-edit" {
            self.update_rename_preview();
        } else if page == "tags-from-files" {
            self.update_lookup_preview();
        } else if page == "online-lookup" {
            self.mb_prefill();
        }

        editor.split.set_show_sidebar(true);
    }

    /// Popuni album polja (iz prvog fajla) + (re)gradi per-track redove.
    fn populate_editor(&self, editor: &imp::EditorPanel) {
        let imp = self.imp();

        // Album polja iz prvog fajla.
        {
            let files = imp.audio_files.borrow();
            if let Some(first) = files.first() {
                editor
                    .album_row
                    .set_text(&first.album.clone().unwrap_or_default());
                editor.artist_row.set_text(
                    &first
                        .album_artist
                        .clone()
                        .or_else(|| first.artist.clone())
                        .unwrap_or_default(),
                );
                editor
                    .year_row
                    .set_text(&first.year.clone().unwrap_or_default());
                editor
                    .genre_row
                    .set_text(&first.genre.clone().unwrap_or_default());
                // Ukupan broj numera: iz taga ako postoji, inače broj učitanih fajlova.
                let total = first.total_tracks.unwrap_or(files.len() as u32);
                editor.total_tracks_row.set_text(&total.to_string());
                // Disc info + kompilacija.
                editor.disc_total_row.set_text(
                    &first.disc_total.map(|d| d.to_string()).unwrap_or_default(),
                );
                editor.va_switch.set_active(first.compilation);
            }
        }

        // Ukloni stare redove (flat redove ili disk-ekspandere) iz liste.
        while let Some(child) = editor.tracks_list.first_child() {
            editor.tracks_list.remove(&child);
        }
        imp.editor_track_rows.borrow_mut().clear();

        let files = imp.audio_files.borrow();

        // Grupisanje po diskovima: samo ako numere stvarno pokrivaju 2+ diska.
        let mut distinct_discs = std::collections::BTreeSet::new();
        for f in files.iter() {
            distinct_discs.insert(f.disc_number.unwrap_or(1));
        }
        let grouped = distinct_discs.len() > 1;
        imp.editor_grouped.set(grouped);

        // Disk → njegovi (title) redovi, redom; ekspandere dodajemo posle.
        let mut rows_by_disc: std::collections::BTreeMap<u32, Vec<adw::EntryRow>> =
            std::collections::BTreeMap::new();

        let mut new_rows = Vec::with_capacity(files.len());
        for f in files.iter() {
            let row = adw::EntryRow::new();
            row.set_title("Title");
            row.set_text(&f.title.clone().unwrap_or_default());

            // Broj diska — mali prefiks levo (vidljiv samo na multi-disc albumima).
            let disc_entry = gtk::Entry::new();
            disc_entry.set_valign(gtk::Align::Center);
            disc_entry.set_width_chars(2);
            disc_entry.set_max_width_chars(2);
            gtk::prelude::EntryExt::set_alignment(&disc_entry, 0.5);
            disc_entry.set_tooltip_text(Some("Disc number"));
            disc_entry.set_input_purpose(gtk::InputPurpose::Digits);
            if let Some(d) = f.disc_number {
                disc_entry.set_text(&d.to_string());
            }
            row.add_prefix(&disc_entry);

            // Redni broj — obična forma unosa (kao i naziv), kratka.
            let num_entry = gtk::Entry::new();
            num_entry.set_valign(gtk::Align::Center);
            num_entry.set_width_chars(3);
            num_entry.set_max_width_chars(3);
            gtk::prelude::EntryExt::set_alignment(&num_entry, 0.5);
            num_entry.set_tooltip_text(Some("Track number"));
            num_entry.set_input_purpose(gtk::InputPurpose::Digits);
            if let Some(n) = f.track_number {
                num_entry.set_text(&n.to_string());
            }
            row.add_prefix(&num_entry);

            // Izvođač numere — suffiks desno (vidljiv samo kad je Various Artists ON).
            let artist_entry = gtk::Entry::new();
            artist_entry.set_valign(gtk::Align::Center);
            artist_entry.set_width_chars(16);
            artist_entry.set_placeholder_text(Some("Artist"));
            artist_entry.set_tooltip_text(Some("Track artist"));
            artist_entry.set_text(&f.artist.clone().unwrap_or_default());
            row.add_suffix(&artist_entry);

            add_select_all_on_focus(&row);
            add_select_all_on_focus(&disc_entry);
            add_select_all_on_focus(&num_entry);
            add_select_all_on_focus(&artist_entry);

            if grouped {
                // Grupisano: disk nosi ekspander, pa disc_entry drži vrednost (skriven)
                // da Apply ima tačan broj diska po numeri.
                let disc = f.disc_number.unwrap_or(1);
                disc_entry.set_text(&disc.to_string());
                rows_by_disc.entry(disc).or_default().push(row.clone());
            } else {
                editor.tracks_list.append(&row);
            }
            new_rows.push(imp::TrackRow {
                id: f.id,
                num_entry,
                disc_entry,
                artist_entry,
                title_row: row,
            });
        }

        // Multi-disc: po jedan AdwExpanderRow za svaki disk, sa numerama kao decom.
        if grouped {
            for (i, (disc, rows)) in rows_by_disc.iter().enumerate() {
                let exp = adw::ExpanderRow::new();
                exp.set_title(&format!("Disc {}", disc));
                let n = rows.len();
                exp.set_subtitle(&format!("{} track{}", n, if n == 1 { "" } else { "s" }));
                for r in rows {
                    exp.add_row(r);
                }
                exp.set_expanded(i == 0); // prvi disk otvoren, ostali zatvoreni
                editor.tracks_list.append(&exp);
            }
        }

        imp.editor_track_rows.replace(new_rows);
        self.update_editor_track_visibility();
    }

    /// Otkriva/sakriva per-track disc# (multi-disc) i Artist (Various Artists) polja,
    /// na osnovu trenutnog stanja "Total discs" polja i "Various Artists" prekidača.
    fn update_editor_track_visibility(&self) {
        let imp = self.imp();
        let editor = match imp.editor.borrow().clone() {
            Some(e) => e,
            None => return,
        };
        let multi_disc = editor
            .disc_total_row
            .text()
            .trim()
            .parse::<u32>()
            .map(|n| n > 1)
            .unwrap_or(false);
        let va = editor.va_switch.is_active();
        // Kad su numere grupisane po diskovima, disk se vidi iz ekspandera — pa
        // per-track disc_entry ostaje skriven (drži samo vrednost za Apply).
        let grouped = imp.editor_grouped.get();
        for tr in imp.editor_track_rows.borrow().iter() {
            tr.disc_entry.set_visible(multi_disc && !grouped);
            tr.artist_entry.set_visible(va);
        }
    }

    /// "Reset Tags" — odbaci sve izmene i vrati originalne vrednosti tagova
    /// (snapshot napravljen pri učitavanju). Cover se ne dira. Panel ostaje otvoren.
    fn reset_editor_tags(&self) {
        let imp = self.imp();

        {
            let snapshot = imp.original_files.borrow();
            let mut files = imp.audio_files.borrow_mut();
            for f in files.iter_mut() {
                if let Some(orig) = snapshot.get(&f.id) {
                    f.title = orig.title.clone();
                    f.track_number = orig.track_number;
                    f.artist = orig.artist.clone();
                    f.album = orig.album.clone();
                    f.album_artist = orig.album_artist.clone();
                    f.year = orig.year.clone();
                    f.genre = orig.genre.clone();
                    f.total_tracks = orig.total_tracks;
                    f.disc_number = orig.disc_number;
                    f.disc_total = orig.disc_total;
                    f.compilation = orig.compilation;
                    f.cue_track = orig.cue_track.clone();
                }
            }
        }

        if let Some(editor) = imp.editor.borrow().clone() {
            self.populate_editor(&editor);
        }
        self.refresh_file_list_display();
        self.update_album_header();
        self.update_write_tags_state();
    }

    /// Primeni editovane tagove na sve fajlove (album-level) + po pesmi (broj/naziv).
    fn apply_editor(&self) {
        let imp = self.imp();
        let editor = match imp.editor.borrow().clone() {
            Some(e) => e,
            None => return,
        };

        let to_opt = |s: String| {
            let t = s.trim().to_string();
            if t.is_empty() {
                None
            } else {
                Some(t)
            }
        };
        let album = to_opt(editor.album_row.text().to_string());
        let compilation = editor.va_switch.is_active();
        // Various Artists uključen a Album Artist prazan → "Various Artists".
        let album_artist = to_opt(editor.artist_row.text().to_string())
            .or_else(|| compilation.then(|| "Various Artists".to_string()));
        let year = to_opt(editor.year_row.text().to_string());
        let genre = to_opt(editor.genre_row.text().to_string());
        // Ukupan broj numera: prazno → None, neparsabilno → zadrži postojeće (niže).
        let total_text = editor.total_tracks_row.text().to_string();
        let total_trim = total_text.trim();
        let total_tracks_parsed: Option<u32> = if total_trim.is_empty() {
            None
        } else {
            total_trim.parse::<u32>().ok()
        };
        let total_cleared = total_trim.is_empty();
        // Ukupan broj diskova: prazno → None, neparsabilno → zadrži postojeće.
        let disc_total_text = editor.disc_total_row.text().to_string();
        let disc_total_trim = disc_total_text.trim();
        let disc_total_parsed: Option<u32> = if disc_total_trim.is_empty() {
            None
        } else {
            disc_total_trim.parse::<u32>().ok()
        };
        let disc_total_cleared = disc_total_trim.is_empty();

        {
            let rows = imp.editor_track_rows.borrow();
            let mut files = imp.audio_files.borrow_mut();

            // Album-level → svi.
            for f in files.iter_mut() {
                f.album = album.clone();
                // Ne-VA album: izvođač numere prati izvođača albuma (prazan, stari
                // album artist ili ista osoba drugačije napisana). Inače bi ARTIST tag
                // zadržao staru vrednost, a plejeri prikazuju baš ARTIST.
                if !compilation
                    && crate::models::audio_file::track_artist_follows_album(
                        f.artist.as_deref(),
                        f.album_artist.as_deref(),
                        album_artist.as_deref(),
                    )
                {
                    f.artist = album_artist.clone();
                    if let Some(ct) = f.cue_track.as_mut() {
                        ct.performer = album_artist.clone();
                    }
                }
                f.album_artist = album_artist.clone();
                f.year = year.clone();
                f.genre = genre.clone();
                f.compilation = compilation;
                if total_cleared {
                    f.total_tracks = None;
                } else if let Some(n) = total_tracks_parsed {
                    f.total_tracks = Some(n);
                }
                if disc_total_cleared {
                    f.disc_total = None;
                } else if let Some(n) = disc_total_parsed {
                    f.disc_total = Some(n);
                }
            }

            // Per-track po id-u.
            for tr in rows.iter() {
                if let Some(f) = files.iter_mut().find(|f| f.id == tr.id) {
                    // Broj: prazno → None; neparsabilno → zadrži postojeće.
                    let num_text = tr.num_entry.text();
                    let num_trim = num_text.trim();
                    if num_trim.is_empty() {
                        f.track_number = None;
                    } else if let Ok(n) = num_trim.parse::<u32>() {
                        f.track_number = Some(n);
                    }
                    // Broj diska: prazno → None; neparsabilno → zadrži postojeće.
                    let disc_text = tr.disc_entry.text();
                    let disc_trim = disc_text.trim();
                    if disc_trim.is_empty() {
                        f.disc_number = None;
                    } else if let Ok(d) = disc_trim.parse::<u32>() {
                        f.disc_number = Some(d);
                    }
                    // Izvođač numere (samo kad je VA aktivan — inače zadrži postojeće).
                    if compilation {
                        f.artist = to_opt(tr.artist_entry.text().to_string());
                    }
                    let title = to_opt(tr.title_row.text().to_string());
                    f.title = title.clone();
                    if let Some(ct) = f.cue_track.as_mut() {
                        if let Some(n) = f.track_number {
                            ct.number = n;
                        }
                        if let Some(t) = &title {
                            ct.title = t.clone();
                        }
                        // VA: per-track performer prati editovan artist (konverzija ga
                        // čita iz CUE performer-a sa prioritetom nad audio_file.artist).
                        if compilation {
                            ct.performer = f.artist.clone();
                        }
                    }
                }
            }
        }

        self.refresh_file_list_display();
        self.update_album_header();
        self.update_write_tags_state();
        editor.split.set_show_sidebar(false);
    }

    /// Osveži prikaz redova u listi fajlova (npr. CUE naziv/broj posle editovanja).
    fn refresh_file_list_display(&self) {
        let imp = self.imp();
        let files = imp.audio_files.borrow();
        let tag_mode = imp.tag_view_mode.get();

        let mut child = imp.file_list.first_child();
        while let Some(row) = child {
            if let Some(widget) = row.first_child() {
                if let Some(file_row) = widget.downcast_ref::<FileRow>() {
                    let id = file_row.id();
                    if let Some(af) = files.iter().find(|f| f.id == id) {
                        file_row.refresh(af, tag_mode);
                    }
                }
            }
            child = row.next_sibling();
        }
    }

    fn open_cover_chooser(&self) {
        let file_chooser = gtk::FileChooserNative::new(
            Some("Choose Cover Image"),
            Some(self),
            gtk::FileChooserAction::Open,
            Some("Select"),
            Some("Cancel"),
        );

        let filter = gtk::FileFilter::new();
        filter.set_name(Some("Images"));
        filter.add_mime_type("image/*");
        for p in ["*.jpg", "*.jpeg", "*.png", "*.webp", "*.bmp", "*.gif"] {
            filter.add_pattern(p);
        }
        file_chooser.add_filter(&filter);
        file_chooser.set_filter(&filter);

        // Otvori u folderu iz koga su učitane pesme.
        if let Some(first) = self.imp().audio_files.borrow().first() {
            if let Some(parent) = first.path.parent() {
                let _ = file_chooser.set_current_folder(Some(&gio::File::for_path(parent)));
            }
        }

        file_chooser.connect_response(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |dialog, response| {
                if response == gtk::ResponseType::Accept {
                    if let Some(file) = dialog.file() {
                        if let Some(path) = file.path() {
                            window.set_cover(path);
                        }
                    }
                }
            }
        ));

        file_chooser.show();
    }

    /// Postavlja cover sliku (staged u memoriji) i prikazuje thumbnail.
    fn set_cover(&self, path: PathBuf) {
        let imp = self.imp();
        match gtk::gdk::Texture::from_file(&gio::File::for_path(&path)) {
            Ok(texture) => {
                imp.cover_picture.set_paintable(Some(&texture));
                imp.cover_path.replace(Some(path));
                // Ručni izbor pobeđuje embedovan cover.
                imp.cover_embedded_src.replace(None);
                self.update_write_tags_state();
            }
            Err(e) => {
                let toast = adw::Toast::new(&format!("Could not load image: {}", e));
                toast.set_timeout(4);
                imp.toast_overlay.add_toast(toast);
            }
        }
    }

    /// Osvežava prikaz covera: učitana slika ili placeholder ikona.
    fn update_cover_display(&self) {
        let imp = self.imp();

        // 1. Ručno izabrana slika (fajl)
        if let Some(p) = imp.cover_path.borrow().clone() {
            if let Ok(texture) = gtk::gdk::Texture::from_file(&gio::File::for_path(&p)) {
                imp.cover_picture.set_paintable(Some(&texture));
                return;
            }
        }

        // 2. Embedovan cover iz FLAC-a
        if let Some(src) = imp.cover_embedded_src.borrow().clone() {
            if let Some(bytes) = AudioFile::read_embedded_cover(&src) {
                if let Some(texture) = texture_from_bytes(bytes) {
                    imp.cover_picture.set_paintable(Some(&texture));
                    return;
                }
            }
        }

        // 3. Default placeholder
        self.set_cover_placeholder();
    }

    fn set_cover_placeholder(&self) {
        let imp = self.imp();
        let texture = gtk::gdk::Texture::from_resource(
            "/org/flacsmith/Flacsmith/cover-placeholder.png",
        );
        imp.cover_picture.set_paintable(Some(&texture));
    }

    /// Traži cover sliku u folderu albuma (cover.jpg / folder.jpg / front.jpg ...).
    fn auto_detect_cover(&self, dir: &std::path::Path) {
        const NAMES: [&str; 4] = ["cover", "folder", "front", "album"];
        const EXTS: [&str; 4] = ["jpg", "jpeg", "png", "webp"];

        if let Ok(entries) = std::fs::read_dir(dir) {
            // Sakupljamo imena malim slovima radi case-insensitive poređenja.
            let files: Vec<(std::path::PathBuf, String, String)> = entries
                .flatten()
                .filter_map(|e| {
                    let p = e.path();
                    let stem = p.file_stem()?.to_str()?.to_lowercase();
                    let ext = p.extension()?.to_str()?.to_lowercase();
                    Some((p, stem, ext))
                })
                .collect();

            for name in NAMES {
                for ext in EXTS {
                    if let Some((p, _, _)) =
                        files.iter().find(|(_, s, e)| s == name && e == ext)
                    {
                        self.set_cover(p.clone());
                        return;
                    }
                }
            }
        }
    }

    /// Osvježi preview listu — kako će svaka UČITANA pesma izgledati nakon preimenovanja.
    fn update_rename_preview(&self) {
        let imp = self.imp();
        let fe = match imp.file_editor.borrow().clone() {
            Some(fe) => fe,
            None => return,
        };
        let pattern = match fe.pattern_combo.selected_item() {
            Some(obj) => obj
                .downcast::<gtk::StringObject>()
                .map(|s| s.string().to_string())
                .unwrap_or_default(),
            None => return,
        };

        // Očisti listu pa dodaj red po fajlu.
        while let Some(child) = fe.preview_list.first_child() {
            fe.preview_list.remove(&child);
        }

        let files = imp.audio_files.borrow();
        for file in files.iter() {
            let new_stem = apply_rename_pattern(&pattern, file);
            let ext = file
                .path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or_default();
            let new_name = format!("{}.{}", new_stem, ext);

            let label = gtk::Label::new(Some(&new_name));
            label.set_halign(gtk::Align::Start);
            label.set_xalign(0.0);
            label.set_ellipsize(gtk::pango::EllipsizeMode::End);
            label.set_margin_top(8);
            label.set_margin_bottom(8);
            label.set_margin_start(12);
            label.set_margin_end(12);

            let row = gtk::ListBoxRow::new();
            row.set_selectable(false);
            row.set_activatable(false);
            row.set_child(Some(&label));
            fe.preview_list.append(&row);
        }
    }

    /// Osvježi preview listu u Lookup panelu — prikazuje šta bi parse_filename_tags izvukao.
    fn update_lookup_preview(&self) {
        let imp = self.imp();
        let lp = match imp.lookup_panel.borrow().clone() {
            Some(lp) => lp,
            None => return,
        };
        let only_empty = lp.only_empty_switch.is_active();
        let pattern = lookup_selected_pattern(&lp);

        while let Some(child) = lp.preview_list.first_child() {
            lp.preview_list.remove(&child);
        }

        let files = imp.audio_files.borrow();
        for file in files.iter() {
            let stem = file
                .path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("");
            let parsed = parse_filename_for(&pattern, stem);

            // Prikaži samo fajlove gdje nešto možemo popuniti.
            let will_fill_track = parsed.track_number.is_some()
                && (!only_empty || file.track_number.is_none());
            let will_fill_artist = parsed.artist.is_some()
                && (!only_empty || file.artist.as_ref().map(|s| s.is_empty()).unwrap_or(true));
            let will_fill_title = parsed.title.is_some()
                && (!only_empty || file.title.as_ref().map(|s| s.is_empty()).unwrap_or(true));
            let will_fill_disc = parsed.disc_number.is_some()
                && (!only_empty || file.disc_number.is_none());

            let mut parts: Vec<String> = Vec::new();
            if will_fill_disc {
                parts.push(format!("disc {}", parsed.disc_number.unwrap()));
            }
            if will_fill_track {
                parts.push(format!("track {}", parsed.track_number.unwrap()));
            }
            if will_fill_artist {
                parts.push(format!("artist: {}", parsed.artist.as_deref().unwrap_or("")));
            }
            if will_fill_title {
                parts.push(format!("title: {}", parsed.title.as_deref().unwrap_or("")));
            }

            let text = if parts.is_empty() {
                format!("{} — no changes", file.filename)
            } else {
                format!("{}\n  → {}", file.filename, parts.join(", "))
            };

            let label = gtk::Label::new(Some(&text));
            label.set_halign(gtk::Align::Start);
            label.set_xalign(0.0);
            label.set_wrap(true);
            label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
            label.set_margin_top(8);
            label.set_margin_bottom(8);
            label.set_margin_start(12);
            label.set_margin_end(12);

            let row = gtk::ListBoxRow::new();
            row.set_selectable(false);
            row.set_activatable(false);
            row.set_child(Some(&label));
            lp.preview_list.append(&row);
        }
    }

    /// Primjeni tagove parsirane iz imena fajlova na sve učitane fajlove.
    fn apply_lookup_from_filenames(&self) {
        let imp = self.imp();
        let lp = match imp.lookup_panel.borrow().clone() {
            Some(lp) => lp,
            None => return,
        };
        let only_empty = lp.only_empty_switch.is_active();
        let pattern = lookup_selected_pattern(&lp);

        let mut changed = 0u32;
        let mut files = imp.audio_files.borrow_mut();
        for file in files.iter_mut() {
            let stem = file
                .path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("");
            let parsed = parse_filename_for(&pattern, stem);
            let mut any = false;

            if let Some(v) = parsed.disc_number {
                if !only_empty || file.disc_number.is_none() {
                    file.disc_number = Some(v);
                    any = true;
                }
            }
            if let Some(v) = parsed.track_number {
                if !only_empty || file.track_number.is_none() {
                    file.track_number = Some(v);
                    any = true;
                }
            }
            if let Some(v) = parsed.artist.clone() {
                if !only_empty || file.artist.as_ref().map(|s| s.is_empty()).unwrap_or(true) {
                    file.artist = Some(v);
                    any = true;
                }
            }
            if let Some(v) = parsed.title.clone() {
                if !only_empty || file.title.as_ref().map(|s| s.is_empty()).unwrap_or(true) {
                    file.title = Some(v);
                    any = true;
                }
            }
            if any {
                changed += 1;
            }
        }
        drop(files);

        // Zatvori panel, prikaži toast.
        if let Some(e) = imp.editor.borrow().clone() {
            e.split.set_show_sidebar(false);
        }
        let msg = format!("Filled tags for {} file(s) from filenames", changed);
        let toast = adw::Toast::new(&msg);
        toast.set_timeout(3);
        imp.toast_overlay.add_toast(toast);

        // Osveži header, listu (Tags mod) i stanje Write Tags.
        self.update_album_header();
        self.refresh_file_list_display();
        self.update_write_tags_state();
    }

    // ── MusicBrainz Online Lookup ─────────────────────────────────────────────

    /// Popuni Album/Artist polja iz učitanog albuma i očisti prethodne rezultate.
    fn mb_prefill(&self) {
        let imp = self.imp();
        let op = match imp.online_panel.borrow().clone() {
            Some(p) => p,
            None => return,
        };
        let (album, artist) = {
            let files = imp.audio_files.borrow();
            let first = files.first();
            (
                first.and_then(|f| f.album.clone()).unwrap_or_default(),
                first
                    .and_then(|f| f.album_artist.clone().or_else(|| f.artist.clone()))
                    .unwrap_or_default(),
            )
        };
        op.album_row.set_text(&album);
        op.artist_row.set_text(&artist);

        while let Some(c) = op.results_list.first_child() {
            op.results_list.remove(&c);
        }
        imp.mb_results.borrow_mut().clear();
        imp.mb_detail.replace(None);
        op.apply_btn.set_sensitive(false);
        op.status_label.set_text("Enter album and artist, then Search.");
    }

    /// Pokreni MusicBrainz pretragu u pozadinskom thread-u.
    fn mb_search(&self) {
        let imp = self.imp();
        let op = match imp.online_panel.borrow().clone() {
            Some(p) => p,
            None => return,
        };
        let album = op.album_row.text().to_string();
        let artist = op.artist_row.text().to_string();
        if album.trim().is_empty() {
            op.status_label.set_text("Enter an album title to search.");
            return;
        }

        // Resetuj prethodno stanje.
        while let Some(c) = op.results_list.first_child() {
            op.results_list.remove(&c);
        }
        imp.mb_results.borrow_mut().clear();
        imp.mb_detail.replace(None);
        imp.mb_detail_cache.borrow_mut().clear();
        op.apply_btn.set_sensitive(false);
        op.status_label.set_text("Searching MusicBrainz…");
        op.search_btn.set_sensitive(false);

        let result = std::sync::Arc::new(std::sync::Mutex::new(None));
        let result2 = result.clone();
        std::thread::spawn(move || {
            let r = crate::musicbrainz::search_releases(&album, &artist, 25);
            *result2.lock().unwrap() = Some(r);
        });

        let win_weak = self.downgrade();
        glib::timeout_add_local(std::time::Duration::from_millis(100), move || {
            let done = result.lock().unwrap().take();
            match done {
                Some(r) => {
                    if let Some(win) = win_weak.upgrade() {
                        win.mb_on_search_done(r);
                    }
                    glib::ControlFlow::Break
                }
                None => glib::ControlFlow::Continue,
            }
        });
    }

    /// Obradi rezultat pretrage: popuni listu rezultata ili prikaži poruku.
    fn mb_on_search_done(&self, result: Result<Vec<crate::musicbrainz::MbRelease>, String>) {
        let imp = self.imp();
        let op = match imp.online_panel.borrow().clone() {
            Some(p) => p,
            None => return,
        };
        op.search_btn.set_sensitive(true);
        match result {
            Err(e) => op.status_label.set_text(&e),
            Ok(list) if list.is_empty() => {
                op.status_label.set_text("No matching releases found.");
            }
            Ok(list) => {
                op.status_label
                    .set_text(&format!("{} result(s). Select one to load tracks.", list.len()));
                for (i, r) in list.iter().enumerate() {
                    let row = adw::ActionRow::new();
                    row.set_title(&glib::markup_escape_text(&r.title));
                    row.set_subtitle(&glib::markup_escape_text(&r.summary()));
                    row.set_activatable(true);

                    // Suffix: dugme za pregled svih tagova izdanja (popup).
                    let preview_btn = gtk::Button::from_icon_name("view-reveal-symbolic");
                    preview_btn.set_valign(gtk::Align::Center);
                    preview_btn.add_css_class("flat");
                    preview_btn.set_tooltip_text(Some("Preview all tags"));
                    preview_btn.connect_clicked(glib::clone!(
                        #[weak(rename_to = window)]
                        self,
                        move |_| { window.mb_open(i); }
                    ));
                    row.add_suffix(&preview_btn);

                    op.results_list.append(&row);
                }
                imp.mb_results.replace(list);
            }
        }
    }

    /// Korisnik izabrao izdanje → preuzmi detalje (numere) u pozadini.
    /// Selektuj album u listi i otvori njegov preview (dupli klik ILI Preview dugme).
    /// Oba postupka daju isti rezultat: selekcija ostaje + učitavanje + preview.
    fn mb_open(&self, index: usize) {
        let imp = self.imp();
        if let Some(op) = imp.online_panel.borrow().clone() {
            if let Some(row) = op.results_list.row_at_index(index as i32) {
                op.results_list.select_row(Some(&row));
            }
        }
        self.mb_show_preview(index);
    }

    /// Obradi preuzeto izdanje: keširaj detalje i omogući Apply.
    fn mb_on_detail_done(&self, result: Result<crate::musicbrainz::MbReleaseDetail, String>) {
        let imp = self.imp();
        let op = match imp.online_panel.borrow().clone() {
            Some(p) => p,
            None => return,
        };
        match result {
            Err(e) => {
                op.status_label.set_text(&e);
                imp.mb_detail.replace(None);
                op.apply_btn.set_sensitive(false);
            }
            Ok(detail) => {
                let n = detail.tracks.len();
                op.status_label.set_text(&format!(
                    "Loaded “{}” — {} tracks. Apply to fill tags.",
                    detail.release.title, n
                ));
                imp.mb_detail.replace(Some(detail));
                op.apply_btn.set_sensitive(true);
            }
        }
    }

    /// Primeni keširano izdanje na učitane fajlove (album-level + naslovi po numeri).
    fn mb_apply(&self) {
        let imp = self.imp();
        let op = match imp.online_panel.borrow().clone() {
            Some(p) => p,
            None => return,
        };
        let detail = match imp.mb_detail.borrow().clone() {
            Some(d) => d,
            None => return,
        };
        let only_empty = op.only_empty_switch.is_active();
        let set_titles = op.titles_switch.is_active();

        let album = detail.release.title.clone();
        let album_artist = detail.release.artist.clone();
        let year = detail.release.year();
        let total = detail.release.track_count;

        let is_empty = |o: &Option<String>| o.as_ref().map(|s| s.trim().is_empty()).unwrap_or(true);

        let mut changed = 0u32;
        {
            let mut files = imp.audio_files.borrow_mut();
            for f in files.iter_mut() {
                let mut any = false;

                if !only_empty || is_empty(&f.album) {
                    if f.album.as_deref() != Some(album.as_str()) {
                        f.album = Some(album.clone());
                        any = true;
                    }
                }
                // Numera iz MB izdanja (po broju numere + disku ako je poznat).
                let mb_track = f.track_number.and_then(|tn| {
                    detail.tracks.iter().find(|t| {
                        t.position == tn && f.disc_number.map(|d| d == t.disc).unwrap_or(true)
                    })
                });

                // Izvođač numere (ARTIST — ono što plejeri prikazuju). Uparena numera
                // dobija MB izvođača numere (fallback: izvođač izdanja); neuparena samo
                // ako je prazna / prati izvođača albuma (ne-VA) — vidi
                // `track_artist_follows_album`. Mora pre izmene album_artist-a.
                if !only_empty || is_empty(&f.artist) {
                    let target = match mb_track {
                        Some(t) => Some(t.artist.clone().unwrap_or_else(|| album_artist.clone())),
                        None if !f.compilation
                            && crate::models::audio_file::track_artist_follows_album(
                                f.artist.as_deref(),
                                f.album_artist.as_deref(),
                                Some(album_artist.as_str()),
                            ) =>
                        {
                            Some(album_artist.clone())
                        }
                        None => None,
                    };
                    if let Some(a) = target.filter(|a| !a.trim().is_empty()) {
                        if f.artist.as_deref() != Some(a.as_str()) {
                            f.artist = Some(a.clone());
                            if let Some(ct) = f.cue_track.as_mut() {
                                ct.performer = Some(a);
                            }
                            any = true;
                        }
                    }
                }

                if !only_empty || is_empty(&f.album_artist) {
                    if f.album_artist.as_deref() != Some(album_artist.as_str()) {
                        f.album_artist = Some(album_artist.clone());
                        any = true;
                    }
                }
                if let Some(y) = &year {
                    if !only_empty || is_empty(&f.year) {
                        if f.year.as_deref() != Some(y.as_str()) {
                            f.year = Some(y.clone());
                            any = true;
                        }
                    }
                }
                if let Some(t) = total {
                    if !only_empty || f.total_tracks.is_none() {
                        if f.total_tracks != Some(t) {
                            f.total_tracks = Some(t);
                            any = true;
                        }
                    }
                }

                // Naslovi: poklopi po broju numere (+ disku ako je poznat).
                if set_titles {
                    if let Some(mb) = mb_track {
                        if (!only_empty || is_empty(&f.title)) && !mb.title.is_empty() {
                            if f.title.as_deref() != Some(mb.title.as_str()) {
                                f.title = Some(mb.title.clone());
                                if let Some(ct) = f.cue_track.as_mut() {
                                    ct.title = mb.title.clone();
                                }
                                any = true;
                            }
                        }
                    }
                }

                if any {
                    changed += 1;
                }
            }
        }

        if let Some(e) = imp.editor.borrow().clone() {
            e.split.set_show_sidebar(false);
        }
        let msg = format!("Filled tags for {} file(s) from MusicBrainz", changed);
        let toast = adw::Toast::new(&msg);
        toast.set_timeout(3);
        imp.toast_overlay.add_toast(toast);

        self.update_album_header();
        self.refresh_file_list_display();
        self.update_write_tags_state();
    }

    /// Preuzmi detalje izabranog izdanja, keširaj ih (mb_detail + Apply) i otvori preview.
    /// Jedan mrežni poziv pokriva i selekciju (za Apply) i preview dijalog.
    fn mb_show_preview(&self, index: usize) {
        let imp = self.imp();
        let op = match imp.online_panel.borrow().clone() {
            Some(p) => p,
            None => return,
        };
        let mbid = match imp.mb_results.borrow().get(index) {
            Some(r) => r.id.clone(),
            None => return,
        };

        // Keš pogodak → instant, bez mreže.
        if let Some(detail) = imp.mb_detail_cache.borrow().get(&mbid).cloned() {
            self.mb_on_detail_done(Ok(detail.clone()));
            self.mb_present_dialog(detail);
            return;
        }

        op.status_label.set_text("Loading tracks…");
        op.apply_btn.set_sensitive(false);

        let result = std::sync::Arc::new(std::sync::Mutex::new(None));
        let result2 = result.clone();
        std::thread::spawn(move || {
            *result2.lock().unwrap() = Some(crate::musicbrainz::fetch_release(&mbid));
        });

        let win_weak = self.downgrade();
        glib::timeout_add_local(std::time::Duration::from_millis(100), move || {
            let done = result.lock().unwrap().take();
            match done {
                Some(r) => {
                    if let Some(win) = win_weak.upgrade() {
                        // Keširaj uspešan rezultat za sledeće otvaranje.
                        if let Ok(detail) = &r {
                            win.imp()
                                .mb_detail_cache
                                .borrow_mut()
                                .insert(detail.release.id.clone(), detail.clone());
                        }
                        // Stanje (mb_detail + Apply + status), pa otvori dijalog ako je OK.
                        win.mb_on_detail_done(r.clone());
                        if let Ok(detail) = r {
                            win.mb_present_dialog(detail);
                        }
                    }
                    glib::ControlFlow::Break
                }
                None => glib::ControlFlow::Continue,
            }
        });
    }

    /// Sagradi i prikaži AdwDialog sa side-by-side poređenjem (MusicBrainz vs lokalni).
    fn mb_present_dialog(&self, detail: crate::musicbrainz::MbReleaseDetail) {
        let imp = self.imp();

        let dialog = adw::Dialog::new();
        dialog.set_title(&detail.release.title);
        dialog.set_content_width(880);
        dialog.set_content_height(920);

        let tv = adw::ToolbarView::new();
        let header = adw::HeaderBar::new();
        header.set_show_end_title_buttons(false);
        header.set_title_widget(Some(&adw::WindowTitle::new(
            &detail.release.title,
            &detail.release.artist,
        )));
        let close = gtk::Button::with_label("Close");
        close.add_css_class("flat");
        close.add_css_class("close-edit-btn");
        header.pack_end(&close);
        tv.add_top_bar(&header);

        let body = gtk::Box::new(gtk::Orientation::Vertical, 10);
        body.set_margin_top(16);
        body.set_margin_bottom(16);
        body.set_margin_start(16);
        body.set_margin_end(16);

        // Kompaktan "Release" blok — ključne info o izdanju (bold ključevi, wrap).
        let rel_head = gtk::Label::new(Some("Release"));
        rel_head.set_halign(gtk::Align::Start);
        rel_head.add_css_class("heading");
        body.append(&rel_head);

        let mut rel_parts: Vec<String> = Vec::new();
        let esc = |s: &str| glib::markup_escape_text(s).to_string();
        if let Some(y) = detail.release.year() {
            rel_parts.push(format!("<b>Year:</b> {}", esc(&y)));
        }
        if let Some(d) = &detail.release.date {
            rel_parts.push(format!("<b>Date:</b> {}", esc(d)));
        }
        if let Some(c) = &detail.release.country {
            rel_parts.push(format!("<b>Country:</b> {}", esc(c)));
        }
        if let Some(l) = &detail.release.label {
            rel_parts.push(format!("<b>Label:</b> {}", esc(l)));
        }
        if detail.disc_count > 1 {
            rel_parts.push(format!("<b>Discs:</b> {}", detail.disc_count));
        }
        if !rel_parts.is_empty() {
            let rel = gtk::Label::new(None);
            rel.set_use_markup(true);
            rel.set_markup(&rel_parts.join("      "));
            rel.set_halign(gtk::Align::Start);
            rel.set_xalign(0.0);
            rel.set_wrap(true);
            body.append(&rel);
        }

        // Podaci za poređenje.
        let multi = detail.disc_count > 1;
        let mb_rows: Vec<(String, String)> = detail
            .tracks
            .iter()
            .map(|t| {
                let num = if multi {
                    format!("{}-{:02}", t.disc, t.position)
                } else {
                    format!("{:02}", t.position)
                };
                (num, t.title.clone())
            })
            .collect();
        let locals: Vec<(String, Option<String>)> = imp
            .audio_files
            .borrow()
            .iter()
            .map(|f| (f.filename.clone(), f.title.clone()))
            .collect();

        let mb_count = mb_rows.len();
        let local_count = locals.len();

        // Red sa brojevima numera (zeleno ako se poklapa, narandžasto ako ne).
        let count = gtk::Label::new(None);
        count.set_halign(gtk::Align::Start);
        count.set_use_markup(true);
        let counts_match = mb_count == local_count;
        count.set_markup(&format!(
            "MusicBrainz: <b>{}</b> tracks    ·    Your files: <b>{}</b> tracks{}",
            mb_count,
            local_count,
            if counts_match { "" } else { "    —  counts differ" }
        ));
        count.add_css_class(if counts_match { "count-ok" } else { "count-warn" });
        body.append(&count);

        // Zaglavlje kolona + toggle (Filenames / Tags).
        let mode_btn = gtk::Button::with_label("Show tags");
        mode_btn.add_css_class("flat");
        mode_btn.set_valign(gtk::Align::Center);

        // Zaglavlje: dve homogene polovine (fiksno 50/50) — levo MB, desno originali.
        let head = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        head.set_homogeneous(true);
        head.set_margin_top(4);
        head.set_margin_start(12);
        head.set_margin_end(12);

        let head_left = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let hnum = gtk::Label::new(Some("#"));
        hnum.set_width_chars(3);
        hnum.set_xalign(0.0);
        hnum.add_css_class("heading");
        let hmb = gtk::Label::new(Some(&format!("MusicBrainz ({})", mb_count)));
        hmb.set_xalign(0.0);
        hmb.set_hexpand(true);
        hmb.add_css_class("heading");
        head_left.append(&hnum);
        head_left.append(&hmb);

        let head_right = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let hloc_lbl = gtk::Label::new(Some(&format!("Your files ({})", local_count)));
        hloc_lbl.set_xalign(0.0);
        hloc_lbl.set_hexpand(true);
        hloc_lbl.add_css_class("heading");
        head_right.append(&hloc_lbl);
        head_right.append(&mode_btn);

        head.append(&head_left);
        head.append(&head_right);
        body.append(&head);

        // Lista poređenja u card frame-u (uniformno).
        let list = gtk::ListBox::new();
        list.set_selection_mode(gtk::SelectionMode::None);
        list.set_show_separators(true);
        let scroll = gtk::ScrolledWindow::new();
        scroll.set_hscrollbar_policy(gtk::PolicyType::Never);
        scroll.set_vexpand(true);
        scroll.set_child(Some(&list));
        let frame = gtk::Frame::new(None);
        frame.set_vexpand(true);
        frame.add_css_class("card");
        frame.add_css_class("view");
        frame.set_child(Some(&scroll));
        body.append(&frame);

        // Builder redova — poziva se inicijalno i na toggle.
        let rebuild = std::rc::Rc::new({
            let list = list.clone();
            move |show_tags: bool| {
                while let Some(c) = list.first_child() {
                    list.remove(&c);
                }
                let n = mb_rows.len().max(locals.len());
                for i in 0..n {
                    let num = mb_rows
                        .get(i)
                        .map(|(num, _)| num.clone())
                        .unwrap_or_else(|| format!("{:02}", i + 1));
                    let (mb_title, mb_present) = match mb_rows.get(i) {
                        Some((_, t)) => (t.clone(), true),
                        None => ("—".to_string(), false),
                    };
                    let (local, local_present) = match locals.get(i) {
                        Some((fname, title)) => {
                            let v = if show_tags {
                                title
                                    .clone()
                                    .filter(|s| !s.trim().is_empty())
                                    .unwrap_or_else(|| "(no title)".to_string())
                            } else {
                                fname.clone()
                            };
                            (v, true)
                        }
                        None => ("—".to_string(), false),
                    };

                    // Dve homogene polovine (fiksno 50/50): levo broj+MB, desno original.
                    let row_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
                    row_box.set_homogeneous(true);
                    row_box.set_margin_top(6);
                    row_box.set_margin_bottom(6);
                    row_box.set_margin_start(12);
                    row_box.set_margin_end(12);

                    let left = gtk::Box::new(gtk::Orientation::Horizontal, 12);
                    let lnum = gtk::Label::new(Some(&num));
                    lnum.set_width_chars(3);
                    lnum.set_xalign(0.0);
                    lnum.add_css_class("dim-label");
                    let lmb = gtk::Label::new(Some(&mb_title));
                    lmb.set_xalign(0.0);
                    lmb.set_hexpand(true);
                    lmb.set_ellipsize(gtk::pango::EllipsizeMode::End);
                    if !mb_present {
                        lmb.add_css_class("dim-label");
                    }
                    left.append(&lnum);
                    left.append(&lmb);

                    let right = gtk::Box::new(gtk::Orientation::Horizontal, 0);
                    let lloc = gtk::Label::new(Some(&local));
                    lloc.set_xalign(0.0);
                    lloc.set_hexpand(true);
                    lloc.set_ellipsize(gtk::pango::EllipsizeMode::End);
                    if !local_present {
                        lloc.add_css_class("dim-label");
                    }
                    right.append(&lloc);

                    row_box.append(&left);
                    row_box.append(&right);

                    let row = gtk::ListBoxRow::new();
                    row.set_selectable(false);
                    row.set_activatable(false);
                    row.set_child(Some(&row_box));
                    list.append(&row);
                }
            }
        });
        rebuild(false);

        // Toggle Filenames ↔ Tags.
        let show_tags = std::rc::Rc::new(std::cell::Cell::new(false));
        mode_btn.connect_clicked(glib::clone!(
            #[strong]
            show_tags,
            #[strong]
            rebuild,
            #[weak]
            mode_btn,
            move |_| {
                let v = !show_tags.get();
                show_tags.set(v);
                rebuild(v);
                mode_btn.set_label(if v { "Show filenames" } else { "Show tags" });
            }
        ));

        tv.set_content(Some(&body));
        dialog.set_child(Some(&tv));

        close.connect_clicked(glib::clone!(
            #[weak]
            dialog,
            move |_| {
                dialog.close();
            }
        ));
        dialog.present(Some(self));
    }

    /// Vrati fajlove na originalna imena (snapshot iz `original_names`).
    fn reset_names(&self) {
        let imp = self.imp();

        let originals = imp.original_names.borrow().clone();
        let current: Vec<_> = imp
            .audio_files
            .borrow()
            .iter()
            .map(|f| f.path.clone())
            .collect();

        if originals.is_empty() || originals.len() != current.len() {
            let toast = adw::Toast::new("No original names to restore");
            imp.toast_overlay.add_toast(toast);
            return;
        }

        let mut restored = 0u32;
        let mut errors = 0u32;
        for (cur, orig) in current.iter().zip(originals.iter()) {
            if cur == orig {
                continue;
            }
            if cur.exists() {
                match std::fs::rename(cur, orig) {
                    Ok(_) => restored += 1,
                    Err(e) => {
                        eprintln!("Reset name error {}: {}", cur.display(), e);
                        errors += 1;
                    }
                }
            }
        }

        let msg = if errors == 0 {
            format!("Restored {} name(s)", restored)
        } else {
            format!("Restored {}, {} error(s)", restored, errors)
        };

        if restored > 0 {
            // Zatvori panel da toast (iza panela) bude vidljiv.
            if let Some(e) = imp.editor.borrow().clone() {
                e.split.set_show_sidebar(false);
            }
            // Potvrda se prikazuje posle reload-a (da je "Reading…" toast ne pregazi).
            imp.pending_toast.replace(Some(msg));
            imp.preserve_names.set(true);
            self.clear_all_files();
            self.add_files(originals, false);
        } else {
            imp.toast_overlay.add_toast(adw::Toast::new(&msg));
        }
    }

    /// Preimenuje sve učitane fajlove prema odabranom patternu.
    fn rename_files(&self) {
        let imp = self.imp();
        let fe = match imp.file_editor.borrow().clone() {
            Some(fe) => fe,
            None => return,
        };
        let pattern = match fe.pattern_combo.selected_item() {
            Some(obj) => obj
                .downcast::<gtk::StringObject>()
                .map(|s| s.string().to_string())
                .unwrap_or_default(),
            None => return,
        };

        let mut renamed = 0u32;
        let mut errors = 0u32;

        let files: Vec<_> = imp.audio_files.borrow().clone();
        for file in &files {
            let new_stem = apply_rename_pattern(&pattern, file);
            let path = &file.path;
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or_default();
            let new_name = format!("{}.{}", new_stem, ext);
            let new_path = path.with_file_name(&new_name);

            if new_path == *path {
                continue;
            }
            match std::fs::rename(path, &new_path) {
                Ok(_) => renamed += 1,
                Err(e) => {
                    eprintln!("Rename error {}: {}", path.display(), e);
                    errors += 1;
                }
            }
        }

        let msg = if errors == 0 {
            format!("Renamed {} file(s)", renamed)
        } else {
            format!("Renamed {}, {} error(s)", renamed, errors)
        };

        // Ponovo učitaj fajlove sa novim imenima.
        if renamed > 0 {
            let new_paths: Vec<_> = files
                .iter()
                .map(|f| {
                    let new_stem = apply_rename_pattern(&pattern, f);
                    let ext = f
                        .path
                        .extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or_default();
                    f.path.with_file_name(format!("{}.{}", new_stem, ext))
                })
                .filter(|p| p.exists())
                .collect();
            // Zatvori panel da toast (iza panela) bude vidljiv.
            if let Some(e) = imp.editor.borrow().clone() {
                e.split.set_show_sidebar(false);
            }
            // Potvrda se prikazuje posle reload-a (da je "Reading…" toast ne pregazi).
            // Snapshot originalnih imena ostaje netaknut (Reset Names i dalje vraća iskon).
            imp.pending_toast.replace(Some(msg));
            imp.preserve_names.set(true);
            self.clear_all_files();
            self.add_files(new_paths, false);
        } else {
            imp.toast_overlay.add_toast(adw::Toast::new(&msg));
        }
    }

    fn clear_all_files(&self) {
        let imp = self.imp();

        // Clear audio files vector
        imp.audio_files.borrow_mut().clear();
        imp.original_files.borrow_mut().clear();

        // Clear UI list
        while let Some(child) = imp.file_list.first_child() {
            imp.file_list.remove(&child);
        }

        // Hide album header
        imp.album_header_box.set_visible(false);
        self.sync_browser_loaded();

        // Reset cover staged za prethodni album (sledeći album radi auto-detekciju)
        imp.cover_path.replace(None);
        imp.cover_embedded_src.replace(None);
        self.update_cover_display();

        // Update buttons
        self.update_button_states();

        // Switch to empty view if no files
        if imp.audio_files.borrow().is_empty() {
            imp.content_stack.set_visible_child_name("empty");
            imp.write_tags_button.set_sensitive(false);
            imp.write_tags_button_bottom.set_sensitive(false);
            imp.file_edit_row.set_sensitive(false);
            imp.tag_edit_row.set_sensitive(false);
            imp.tags_from_files_row.set_sensitive(false);
        imp.online_lookup_row.set_sensitive(false);
        }
    }

    fn setup_profile_selection(&self) {
        let imp = self.imp();

        // CD Quality profile
        imp.profile_cd_list.connect_row_activated(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_, _| {
                window.select_profile(ConversionProfile::CdQualityFlac);
            }
        ));

        // MP3 profile
        imp.profile_mp3_list.connect_row_activated(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_, _| {
                window.select_profile(ConversionProfile::StandardMp3);
            }
        ));

        // Opus profile
        imp.profile_opus_list.connect_row_activated(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_, _| {
                window.select_profile(ConversionProfile::HighQualityOpus);
            }
        ));
    }

    fn select_profile(&self, profile: ConversionProfile) {
        let imp = self.imp();

        // Update selected profile
        imp.selected_profile.replace(profile);

        // Deselect all profiles
        imp.profile_cd_list.unselect_all();
        imp.profile_mp3_list.unselect_all();
        imp.profile_opus_list.unselect_all();

        // Select the clicked profile
        match profile {
            ConversionProfile::CdQualityFlac => {
                imp.profile_cd_list
                    .select_row(imp.profile_cd_list.row_at_index(0).as_ref());
            }
            ConversionProfile::StandardMp3 => {
                imp.profile_mp3_list
                    .select_row(imp.profile_mp3_list.row_at_index(0).as_ref());
            }
            ConversionProfile::HighQualityOpus => {
                imp.profile_opus_list
                    .select_row(imp.profile_opus_list.row_at_index(0).as_ref());
            }
        }

        // Update output info based on selected profile
        self.update_conversion_info();
    }
}
/// Upisuje staged tagove + cover u originalne fajlove. FLAC ide preko `metaflac`
/// (precizan clean/preserve po vorbis ključevima), ostali formati preko `lofty`.
/// CUE: album-level + cover samo jednom po izvornom fajlu (per-track se preskače).
fn write_album_tags(
    files: Vec<AudioFile>,
    cover: Option<Vec<u8>>,
    clean: bool,
    preserve: Vec<String>,
) -> Result<usize, String> {
    use std::collections::HashSet;

    let cover_mime = cover.as_deref().map(detect_image_mime);
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut written = 0usize;

    for f in &files {
        let is_cue = f.cue_track.is_some();
        if is_cue && !seen.insert(f.path.clone()) {
            continue; // CUE album = jedan fajl, pišemo album-level samo jednom
        }

        let is_flac = f
            .path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("flac"))
            .unwrap_or(false);

        if is_flac {
            write_one_flac(f, is_cue, &cover, cover_mime, clean, &preserve)?;
        } else {
            write_one_lofty(f, is_cue, &cover, cover_mime, clean, &preserve)?;
        }
        written += 1;
    }

    Ok(written)
}

/// FLAC upis preko metaflac — clean/preserve radi tačno po vorbis ključevima.
fn write_one_flac(
    f: &AudioFile,
    is_cue: bool,
    cover: &Option<Vec<u8>>,
    cover_mime: Option<&'static str>,
    clean: bool,
    preserve: &[String],
) -> Result<(), String> {
    use crate::settings::key_matches_prefix;

    let mut tag = metaflac::Tag::read_from_path(&f.path)
        .map_err(|e| format!("{}: {}", f.filename, e))?;

    // Clean: obriši sve vorbis komentare OSIM onih iz izabranih kategorija za čuvanje.
    if clean {
        tag.vorbis_comments_mut()
            .comments
            .retain(|k, _| key_matches_prefix(k, preserve));
    }

    set_or_remove(&mut tag, "ALBUM", &f.album);
    set_or_remove(&mut tag, "ALBUMARTIST", &f.album_artist);
    set_or_remove(&mut tag, "DATE", &f.year);
    set_or_remove(&mut tag, "GENRE", &f.genre);
    match f.total_tracks {
        Some(t) => tag.set_vorbis("TRACKTOTAL", vec![t.to_string()]),
        None => tag.remove_vorbis("TRACKTOTAL"),
    }
    match f.disc_number {
        Some(d) => tag.set_vorbis("DISCNUMBER", vec![d.to_string()]),
        None => tag.remove_vorbis("DISCNUMBER"),
    }
    tag.remove_vorbis("TOTALDISCS"); // izbegni dupli variant uz DISCTOTAL
    match f.disc_total {
        Some(t) => tag.set_vorbis("DISCTOTAL", vec![t.to_string()]),
        None => tag.remove_vorbis("DISCTOTAL"),
    }
    if f.compilation {
        tag.set_vorbis("COMPILATION", vec!["1".to_string()]);
    } else {
        tag.remove_vorbis("COMPILATION");
    }

    if !is_cue {
        set_or_remove(&mut tag, "ARTIST", &effective_track_artist(f));
        set_or_remove(&mut tag, "TITLE", &f.title);
        match f.track_number {
            Some(n) => tag.set_vorbis("TRACKNUMBER", vec![n.to_string()]),
            None => tag.remove_vorbis("TRACKNUMBER"),
        }
    }

    if let (Some(bytes), Some(mime)) = (cover, cover_mime) {
        tag.remove_picture_type(metaflac::block::PictureType::CoverFront);
        tag.add_picture(mime, metaflac::block::PictureType::CoverFront, bytes.clone());
    }

    tag.save().map_err(|e| format!("{}: {}", f.filename, e))?;
    Ok(())
}

/// Upis u ne-FLAC formate (MP3, M4A, Opus, Vorbis, WAV…) preko lofty. Lofty mapira
/// standardne pojmove na format-specifične ključeve. Clean na ne-FLAC je grublji:
/// zadrži samo ReplayGain (ako je u preserve setu), ostalo obriši — fine-grained
/// preserve kategorije važe samo za FLAC.
fn write_one_lofty(
    f: &AudioFile,
    is_cue: bool,
    cover: &Option<Vec<u8>>,
    cover_mime: Option<&'static str>,
    clean: bool,
    preserve: &[String],
) -> Result<(), String> {
    use lofty::config::WriteOptions;
    use lofty::file::TaggedFileExt;
    use lofty::picture::{MimeType, Picture, PictureType};
    use lofty::prelude::{Accessor, ItemKey, TagExt};
    use lofty::tag::Tag;

    let mut tagged = lofty::read_from_path(&f.path)
        .map_err(|e| format!("{}: {}", f.filename, e))?;
    if tagged.primary_tag().is_none() {
        let tt = tagged.file_type().primary_tag_type();
        tagged.insert_tag(Tag::new(tt));
    }
    let tag = tagged
        .primary_tag_mut()
        .ok_or_else(|| format!("{}: no writable tag", f.filename))?;

    // Clean: zadrži samo ReplayGain (ako je tražen), obriši sve ostalo.
    if clean {
        let keep_rg = preserve.iter().any(|p| p.starts_with("REPLAYGAIN"));
        tag.retain(|item| {
            keep_rg
                && matches!(
                    item.key(),
                    ItemKey::ReplayGainTrackGain
                        | ItemKey::ReplayGainTrackPeak
                        | ItemKey::ReplayGainAlbumGain
                        | ItemKey::ReplayGainAlbumPeak
                )
        });
    }

    // Pomoćnik: postavi tekstualni ItemKey ako ima vrednost, inače ukloni.
    let set_text = |tag: &mut Tag, key: ItemKey, val: &Option<String>| match val {
        Some(v) if !v.trim().is_empty() => {
            tag.insert_text(key, v.clone());
        }
        _ => {
            tag.remove_key(&key);
        }
    };

    set_text(tag, ItemKey::AlbumTitle, &f.album);
    set_text(tag, ItemKey::AlbumArtist, &f.album_artist);
    set_text(tag, ItemKey::RecordingDate, &f.year);
    set_text(tag, ItemKey::Genre, &f.genre);
    match f.total_tracks {
        Some(t) => tag.set_track_total(t),
        None => tag.remove_track_total(),
    }
    match f.disc_number {
        Some(d) => tag.set_disk(d),
        None => tag.remove_disk(),
    }
    match f.disc_total {
        Some(t) => tag.set_disk_total(t),
        None => tag.remove_disk_total(),
    }
    if f.compilation {
        tag.insert_text(ItemKey::FlagCompilation, "1".to_string());
    } else {
        tag.remove_key(&ItemKey::FlagCompilation);
    }

    if !is_cue {
        set_text(tag, ItemKey::TrackArtist, &effective_track_artist(f));
        set_text(tag, ItemKey::TrackTitle, &f.title);
        match f.track_number {
            Some(n) => tag.set_track(n),
            None => tag.remove_track(),
        }
    }

    if let (Some(bytes), Some(mime)) = (cover, cover_mime) {
        tag.remove_picture_type(PictureType::CoverFront);
        let mime = if mime == "image/png" {
            MimeType::Png
        } else {
            MimeType::Jpeg
        };
        let pic =
            Picture::new_unchecked(PictureType::CoverFront, Some(mime), None, bytes.clone());
        tag.push_picture(pic);
    }

    tag.save_to_path(&f.path, WriteOptions::default())
        .map_err(|e| format!("{}: {}", f.filename, e))?;
    Ok(())
}

/// Izvođač numere za UPIS. Za ne-VA albume prazno ARTIST polje nasleđuje
/// Album Artist — mnogi playeri prikazuju per-track ARTIST, ne ALBUMARTIST,
/// pa bi inače stajalo "Unknown Artist". Za VA (kompilacije) ostaje per-track.
fn effective_track_artist(f: &AudioFile) -> Option<String> {
    if f.compilation {
        f.artist.clone()
    } else {
        match &f.artist {
            Some(a) if !a.trim().is_empty() => Some(a.clone()),
            _ => f.album_artist.clone(),
        }
    }
}

/// Postavi vorbis tag ako vrednost postoji, inače ukloni.
fn set_or_remove(tag: &mut metaflac::Tag, key: &str, val: &Option<String>) {
    match val {
        Some(v) if !v.trim().is_empty() => tag.set_vorbis(key, vec![v.clone()]),
        _ => tag.remove_vorbis(key),
    }
}

/// Detektuje MIME tip slike iz prvih bajtova.
fn detect_image_mime(data: &[u8]) -> &'static str {
    if data.starts_with(&[0xFF, 0xD8]) {
        "image/jpeg"
    } else if data.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png"
    } else {
        "image/jpeg"
    }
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

/// `true` za fajlove koje umemo da dodamo direktno (audio format ili CUE sheet).
fn is_supported_input(path: &std::path::Path) -> bool {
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

/// Pravi `GdkTexture` iz bytes-a slike (npr. embedovan cover) preko Pixbuf-a.
fn texture_from_bytes(data: Vec<u8>) -> Option<gtk::gdk::Texture> {
    let bytes = glib::Bytes::from_owned(data);
    let stream = gio::MemoryInputStream::from_bytes(&bytes);
    let pixbuf =
        gtk::gdk_pixbuf::Pixbuf::from_stream(&stream, gio::Cancellable::NONE).ok()?;
    Some(gtk::gdk::Texture::for_pixbuf(&pixbuf))
}

/// `true` za slike koje prihvatamo kao cover.
fn is_image_file(path: &std::path::Path) -> bool {
    matches!(
        path.extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_lowercase())
            .as_deref(),
        Some("jpg") | Some("jpeg") | Some("png") | Some("webp") | Some("bmp") | Some("gif")
    )
}

/// Parsed tag data extracted from a filename stem.
#[derive(Debug, Default, Clone)]
struct FilenameTagResult {
    disc_number: Option<u32>,
    track_number: Option<u32>,
    artist: Option<String>,
    title: Option<String>,
}

/// Pokušava da parsira disc, track, artist i title iz stem-a fajla.
/// Testira obrasce od najspecifičnijeg ka najopštijem.
fn parse_filename_tags(stem: &str) -> FilenameTagResult {
    let s = stem.trim();

    // Pomoćna: pokušaj parse u32 od stringa koji može imati vodeće nule.
    fn to_u32(s: &str) -> Option<u32> {
        s.trim().parse().ok()
    }

    // d.n. a - t  →  "1.01. Artist - Title"
    if let Some(rest) = try_disc_track_dot(s) {
        if let Some((disc, track, remainder)) = rest {
            if let Some((artist, title)) = split_artist_title(remainder) {
                return FilenameTagResult { disc_number: Some(disc), track_number: Some(track), artist: Some(artist), title: Some(title) };
            }
            // d.n. t  →  "1.01. Title"
            return FilenameTagResult { disc_number: Some(disc), track_number: Some(track), title: Some(remainder.to_string()), ..Default::default() };
        }
    }

    // d-n - a - t  →  "1-01 - Artist - Title"
    if let Some((disc, track, remainder)) = try_disc_track_dash(s) {
        if let Some((artist, title)) = split_artist_title(remainder) {
            return FilenameTagResult { disc_number: Some(disc), track_number: Some(track), artist: Some(artist), title: Some(title) };
        }
        // d-n - t
        return FilenameTagResult { disc_number: Some(disc), track_number: Some(track), title: Some(remainder.to_string()), ..Default::default() };
    }

    // n - a - t  →  "01 - Artist - Title"
    // n. a - t   →  "01. Artist - Title"
    if let Some((track_str, remainder)) = try_track_prefix(s) {
        if let Some(track) = to_u32(track_str) {
            if let Some((artist, title)) = split_artist_title(remainder) {
                return FilenameTagResult { track_number: Some(track), artist: Some(artist), title: Some(title), ..Default::default() };
            }
            // n - t / n. t
            return FilenameTagResult { track_number: Some(track), title: Some(remainder.to_string()), ..Default::default() };
        }
    }

    // Samo naslov
    FilenameTagResult { title: Some(s.to_string()), ..Default::default() }
}

/// Vrati izabrani string iz combo-a paterna (ili "Auto-detect" ako nije postavljen).
fn lookup_selected_pattern(lp: &imp::LookupPanel) -> String {
    lp.pattern_combo
        .selected_item()
        .and_then(|o| o.downcast::<gtk::StringObject>().ok())
        .map(|s| s.string().to_string())
        .unwrap_or_else(|| "Auto-detect".to_string())
}

/// Parsiraj stem prema izabranom obrascu. "Auto-detect" koristi heuristiku;
/// inače se primenjuje konkretan pattern (npr. "%n_%t").
fn parse_filename_for(pattern_label: &str, stem: &str) -> FilenameTagResult {
    if pattern_label == "Auto-detect" {
        parse_filename_tags(stem)
    } else {
        parse_with_pattern(pattern_label, stem).unwrap_or_default()
    }
}

/// Token u obrascu imena fajla.
enum PatTok {
    /// `%n` (track) ili `%d` (disc) — cifre.
    Num(char),
    /// `%t` (title) ili `%a` (artist) — tekst.
    Txt(char),
    /// Literalni razdvajač (npr. "_", " - ", ". ").
    Lit(String),
}

/// Razloži pattern string na niz tokena (placeholderi + literali).
fn tokenize_pattern(pattern: &str) -> Vec<PatTok> {
    let mut toks = Vec::new();
    let mut lit = String::new();
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '%' {
            match chars.peek() {
                Some('n') | Some('d') => {
                    if !lit.is_empty() {
                        toks.push(PatTok::Lit(std::mem::take(&mut lit)));
                    }
                    toks.push(PatTok::Num(*chars.peek().unwrap()));
                    chars.next();
                }
                Some('t') | Some('a') => {
                    if !lit.is_empty() {
                        toks.push(PatTok::Lit(std::mem::take(&mut lit)));
                    }
                    toks.push(PatTok::Txt(*chars.peek().unwrap()));
                    chars.next();
                }
                _ => lit.push(c),
            }
        } else {
            lit.push(c);
        }
    }
    if !lit.is_empty() {
        toks.push(PatTok::Lit(lit));
    }
    toks
}

/// Pokušaj da parsiraš stem prema eksplicitnom obrascu. Vraća None ako ne odgovara.
/// `%n`/`%d` = cifre; `%a`/`%t` = tekst do sledećeg literalnog razdvajača (ili do kraja).
fn parse_with_pattern(pattern: &str, stem: &str) -> Option<FilenameTagResult> {
    let toks = tokenize_pattern(pattern);
    let mut res = FilenameTagResult::default();
    let mut rest = stem.trim();

    for i in 0..toks.len() {
        match &toks[i] {
            PatTok::Lit(s) => {
                rest = rest.strip_prefix(s.as_str())?;
            }
            PatTok::Num(kind) => {
                let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
                if digits.is_empty() {
                    return None;
                }
                rest = &rest[digits.len()..];
                let val: u32 = digits.parse().ok()?;
                match kind {
                    'n' => res.track_number = Some(val),
                    'd' => res.disc_number = Some(val),
                    _ => {}
                }
            }
            PatTok::Txt(kind) => {
                // Granica je sledeći literal (prva pojava), inače kraj stringa.
                let end = match toks.get(i + 1) {
                    Some(PatTok::Lit(next)) => rest.find(next.as_str())?,
                    _ => rest.len(),
                };
                let val = rest[..end].trim().to_string();
                if val.is_empty() {
                    return None;
                }
                rest = &rest[end..];
                match kind {
                    't' => res.title = Some(val),
                    'a' => res.artist = Some(val),
                    _ => {}
                }
            }
        }
    }

    Some(res)
}

/// `1.01. remainder` → Some((1, 1, "remainder"))
fn try_disc_track_dot(s: &str) -> Option<Option<(u32, u32, &str)>> {
    // Format: D.NN. remainder  (D = 1-2 cifre, NN = 1-3 cifre, tačka, razmak)
    let mut iter = s.splitn(2, '.');
    let disc_str = iter.next()?.trim();
    let rest = iter.next()?;
    let disc: u32 = disc_str.parse().ok()?;

    let mut iter2 = rest.splitn(2, '.');
    let track_str = iter2.next()?.trim();
    let remainder = iter2.next()?.trim();
    let track: u32 = track_str.parse().ok()?;

    Some(Some((disc, track, remainder)))
}

/// `1-01 - remainder` → Some((1, 1, "remainder"))
fn try_disc_track_dash(s: &str) -> Option<(u32, u32, &str)> {
    // Format: D-NN - remainder
    let (left, remainder) = s.split_once(" - ")?;
    let (disc_str, track_str) = left.split_once('-')?;
    let disc: u32 = disc_str.trim().parse().ok()?;
    let track: u32 = track_str.trim().parse().ok()?;
    Some((disc, track, remainder.trim()))
}

/// `01 - remainder`, `01. remainder`, `01_remainder` ili `01 remainder`
/// → Some(("01", "remainder"))
fn try_track_prefix(s: &str) -> Option<(&str, &str)> {
    // Format: NN - rest  ili  NN. rest
    if let Some((left, right)) = s.split_once(" - ") {
        let left = left.trim();
        if left.chars().all(|c| c.is_ascii_digit()) && !left.is_empty() {
            return Some((left, right.trim()));
        }
    }
    if let Some((left, right)) = s.split_once(". ") {
        let left = left.trim();
        if left.chars().all(|c| c.is_ascii_digit()) && !left.is_empty() {
            return Some((left, right.trim()));
        }
    }
    // NN_rest ili NN rest (donja crta / razmak bez crtice) — vodeće cifre = broj.
    let digits: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
    if !digits.is_empty() && digits.len() < s.len() {
        let rest = &s[digits.len()..];
        if let Some(after) = rest.strip_prefix('_').or_else(|| rest.strip_prefix(' ')) {
            let after = after.trim();
            if !after.is_empty() {
                return Some((&s[..digits.len()], after));
            }
        }
    }
    None
}

/// `"Artist - Title"` → Some(("Artist", "Title")), None ako nema " - ".
fn split_artist_title(s: &str) -> Option<(String, String)> {
    let (artist, title) = s.split_once(" - ")?;
    Some((artist.trim().to_string(), title.trim().to_string()))
}

/// Primijeni rename pattern na jedan fajl i vrati novi stem (bez ekstenzije).
/// %n = track number (00-padded), %t = title, %a = artist, %d = disc number
fn apply_rename_pattern(pattern: &str, file: &crate::models::AudioFile) -> String {
    let num = file
        .track_number
        .map(|n| format!("{:02}", n))
        .unwrap_or_default();
    let title = file.title.as_deref().unwrap_or("Unknown Title");
    let artist = file
        .artist
        .as_deref()
        .or(file.album_artist.as_deref())
        .unwrap_or("Unknown Artist");
    let disc = file
        .disc_number
        .map(|d| d.to_string())
        .unwrap_or_default();

    let result = pattern
        .replace("%n", &num)
        .replace("%t", title)
        .replace("%a", artist)
        .replace("%d", &disc);

    // Ukloni znakove koji su problematični u imenima fajlova.
    result
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            c => c,
        })
        .collect::<String>()
        .trim()
        .to_string()
}

fn format_duration(duration: std::time::Duration) -> String {
    let secs = duration.as_secs();
    if secs < 60 {
        format!("{} seconds", secs)
    } else if secs < 3600 {
        let mins = secs / 60;
        let secs = secs % 60;
        format!("{} min {} sec", mins, secs)
    } else {
        let hours = secs / 3600;
        let mins = (secs % 3600) / 60;
        format!("{} hr {} min", hours, mins)
    }
}
