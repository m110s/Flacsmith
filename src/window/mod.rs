mod imp;

use crate::conversion::ConversionEngine;
use crate::file_row::FileRow;
use crate::models::AudioFile;
use crate::models::ConversionProfile;
use crate::settings::AppSettings;
use gtk::subclass::prelude::*;
use gtk::{gio, glib, prelude::*};
use libadwaita as adw;
use libadwaita::prelude::{ActionRowExt, PreferencesRowExt};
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

        // Convert button clicked
        imp.convert_button.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| {
                window.start_conversion();
            }
        ));

        // Setup Drag and Drop
        self.setup_drag_and_drop();
        self.setup_album_header_dnd();
        self.setup_cover();

        // Setup profile selection
        self.setup_profile_selection();

        // Select CD profile by default
        imp.profile_cd_list
            .select_row(imp.profile_cd_list.row_at_index(0).as_ref());
    }

    fn open_files_chooser(&self) {
        let file_chooser = gtk::FileChooserNative::new(
            Some("Choose FLAC Files"),
            Some(self),
            gtk::FileChooserAction::Open,
            Some("Select"),
            Some("Cancel"),
        );

        file_chooser.set_select_multiple(true);

        // Create FLAC / CUE filter
        let flac_filter = gtk::FileFilter::new();
        flac_filter.set_name(Some("FLAC Audio / CUE Sheets"));
        flac_filter.add_mime_type("audio/flac");
        flac_filter.add_pattern("*.flac");
        flac_filter.add_pattern("*.FLAC");
        flac_filter.add_pattern("*.cue");
        flac_filter.add_pattern("*.CUE");

        file_chooser.add_filter(&flac_filter);
        file_chooser.set_filter(&flac_filter);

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
            Some("Choose Folder with FLAC Files"),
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
            self.add_files(flac_files);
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
                } else if path.extension().and_then(|s| s.to_str()) == Some("flac") {
                    flac_files.push(path);
                }
            }
        }
    }

    fn add_files(&self, mut files: Vec<PathBuf>) {
        let imp = self.imp();
        println!("Processing {} FLAC files", files.len());

        // Sort files by filename
        files.sort_by(|a, b| {
            let a_name = a.file_name().and_then(|s| s.to_str()).unwrap_or("");
            let b_name = b.file_name().and_then(|s| s.to_str()).unwrap_or("");
            a_name.cmp(b_name)
        });

        {
            let mut audio_files = imp.audio_files.borrow_mut();

            for file_path in files {
                // Svaka putanja daje 1 AudioFile (obična pesma) ili N (CUE album razdvojen na numere)
                let expanded = AudioFile::collect_from_path(file_path.clone());

                if expanded.is_empty() {
                    eprintln!("Failed to read audio file: {:?}", file_path);
                    continue;
                }

                for audio_file in expanded {
                    // Create custom row widget
                    let file_row = FileRow::new(&audio_file);

                    // Connect remove button
                    let file_row_clone = file_row.clone();
                    file_row.imp().remove_button.connect_clicked(glib::clone!(
                        #[weak(rename_to = window)]
                        self,
                        move |_| {
                            window.remove_file_row(&file_row_clone);
                        }
                    ));

                    // Connect checkbox toggle
                    file_row.imp().checkbox.connect_toggled(glib::clone!(
                        #[weak(rename_to = window)]
                        self,
                        move |_| {
                            window.update_button_states();
                            window.update_conversion_info();
                        }
                    ));

                    imp.file_list.append(&file_row);
                    audio_files.push(audio_file);
                }
            }
        } // ← audio_files borrow_mut se oslobađa OVDE

        // Switch to files view
        imp.content_stack.set_visible_child_name("files");

        // Update button states
        self.update_button_states();

        // Update album header POSLE što se borrow oslobodi
        self.update_album_header();

        // Update conversion info
        self.update_conversion_info();
    }

    fn remove_all_files(&self) {
        let imp = self.imp();

        // Clear audio files vector
        imp.audio_files.borrow_mut().clear();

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

        // Disable buttons
        imp.remove_files_button.set_sensitive(false);
        imp.convert_button.set_sensitive(false);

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

        // Create conversion engine
        let engine = ConversionEngine::new(
            selected,
            selected_profile,
            settings.output_directory_path(),
            settings.delete_originals,
        );

        // Start conversion
        engine.start(settings.thread_count);

        // Store engine reference
        imp.conversion_engine.replace(Some(engine.clone()));

        // Start progress monitoring
        self.monitor_conversion_progress();
    }

    fn monitor_conversion_progress(&self) {
        // Load settings to check delete_originals option
        let settings = AppSettings::load();
        let delete_originals = settings.delete_originals;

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

                            // Delete originals if enabled and there were successful conversions
                            if delete_originals && success_count > 0 {
                                let paths_to_delete = engine.get_successful_original_paths();
                                let mut deleted_count = 0;
                                for path in &paths_to_delete {
                                    match std::fs::remove_file(path) {
                                        Ok(_) => {
                                            deleted_count += 1;
                                            println!("Deleted original: {:?}", path);
                                        }
                                        Err(e) => {
                                            eprintln!("Failed to delete {:?}: {}", path, e);
                                        }
                                    }
                                }
                                if deleted_count > 0 {
                                    println!("Deleted {} original files", deleted_count);
                                }
                            }

                            // Hide progress
                            imp.progress_box.set_visible(false);
                            imp.current_file_label.set_label("");

                            // Re-enable buttons
                            imp.convert_button.set_sensitive(true);
                            imp.remove_files_button.set_sensitive(true);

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

        // Find the parent row in the ListBox and remove it
        if let Some(parent) = file_row.parent() {
            imp.file_list.remove(&parent);
        }

        // Check if list is empty
        if imp.file_list.first_child().is_none() {
            imp.content_stack.set_visible_child_name("empty");
            imp.remove_files_button.set_sensitive(false);
            imp.convert_button.set_sensitive(false);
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

    fn setup_drag_and_drop(&self) {
        let imp = self.imp();

        // Create drop target for text/uri-list (standard file drop format)
        let drop_target = gtk::DropTarget::new(glib::Type::STRING, gtk::gdk::DragAction::COPY);

        // When files are dropped
        drop_target.connect_drop(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[upgrade_or]
            false,
            move |_, value, _, _| {
                if let Ok(uris) = value.get::<String>() {
                    println!("Dropped URIs: {}", uris);

                    let files = gio::ListStore::new::<gio::File>();

                    // Split by newlines (standard URI list format)
                    for uri in uris.lines() {
                        let uri = uri.trim();
                        if !uri.is_empty() {
                            // Handle both file:// URIs and plain paths
                            let file = if uri.starts_with("file://") {
                                gio::File::for_uri(uri)
                            } else {
                                gio::File::for_path(uri)
                            };

                            files.append(&file);
                            println!("Added file: {:?}", file.path());
                        }
                    }

                    if files.n_items() > 0 {
                        window.add_files_from_list(files.upcast_ref::<gio::ListModel>());
                        return true;
                    }
                }

                false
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

        // Add drop target to the drop area
        imp.drop_area.add_controller(drop_target);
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
                .artist
                .clone()
                .unwrap_or_else(|| "Unknown Artist".to_string());
            let album = first
                .album
                .clone()
                .unwrap_or_else(|| "Unknown Album".to_string());
            let format = format!(
                "{}-bit / {:.1} kHz",
                first.bit_depth,
                first.sample_rate as f64 / 1000.0
            );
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
            let format_text = format!(
                "{}-bit / {:.1} kHz FLAC",
                first_file.bit_depth,
                first_file.sample_rate as f64 / 1000.0
            );
            imp.input_tracks_row.set_subtitle(&format_text);
        } else {
            imp.input_tracks_row.set_subtitle("—");
        }

        imp.input_duration_row.set_subtitle(&duration_text);
        imp.input_size_row
            .set_subtitle(&Self::format_file_size(input_total_size));
        imp.input_codec_row.set_subtitle("Lossless (FLAC)");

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

    fn setup_album_header_dnd(&self) {
        let imp = self.imp();

        let drop_target =
            gtk::DropTarget::new(gio::File::static_type(), gtk::gdk::DragAction::COPY);

        // Drop-zona za NOV album je samo info deo (desno od covera); cover ima svoj image-drop.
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

                if let Ok(file) = value.get::<gio::File>() {
                    let path = file.path().unwrap();

                    // Clear existing files first
                    window.clear_all_files();

                    // Add new files
                    if path.is_dir() {
                        let mut flac_files = Vec::new();
                        window.add_files_from_directory(&path, &mut flac_files);
                        window.add_files(flac_files);
                    } else if is_supported_input(&path) {
                        window.add_files(vec![path]);
                    }

                    return true;
                }
                false
            }
        ));

        imp.album_info_box.add_controller(drop_target);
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

        // Edit dugme — dialog dolazi u Fazi 2.
        imp.album_edit_button.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| {
                let toast = adw::Toast::new("Album tag editing coming soon");
                toast.set_timeout(3);
                window.imp().toast_overlay.add_toast(toast);
            }
        ));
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

    fn clear_all_files(&self) {
        let imp = self.imp();

        // Clear audio files vector
        imp.audio_files.borrow_mut().clear();

        // Clear UI list
        while let Some(child) = imp.file_list.first_child() {
            imp.file_list.remove(&child);
        }

        // Hide album header
        imp.album_header_box.set_visible(false);

        // Reset cover staged za prethodni album (sledeći album radi auto-detekciju)
        imp.cover_path.replace(None);
        imp.cover_embedded_src.replace(None);
        self.update_cover_display();

        // Update buttons
        self.update_button_states();

        // Switch to empty view if no files
        if imp.audio_files.borrow().is_empty() {
            imp.content_stack.set_visible_child_name("empty");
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
/// `true` za fajlove koje umemo da dodamo direktno (FLAC ili CUE sheet).
fn is_supported_input(path: &std::path::Path) -> bool {
    matches!(
        path.extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_lowercase())
            .as_deref(),
        Some("flac") | Some("cue")
    )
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
