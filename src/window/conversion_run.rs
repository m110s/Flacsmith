//! Pokretanje konverzije (originali u `Original/`, izlaz u folder albuma), napredak,
//! povratak albuma u listu posle konverzije i brisanje originala (kanta u headerbaru).

use super::*;
use crate::album_session::CoverSource;
use crate::conversion::ConversionEngine;
use crate::models::{AudioFile, ConversionProfile};
use crate::settings::AppSettings;
use gtk::subclass::prelude::*;
use gtk::{glib, prelude::*};
use libadwaita as adw;
use libadwaita::prelude::*;
use std::path::PathBuf;

impl FlacsmithWindow {
    /// Konverzija izabranih numera (iz Convert dijaloga) u dati profil.
    pub(super) fn start_conversion(&self, selected: Vec<AudioFile>, selected_profile: ConversionProfile) {
        // Originali se premeštaju u Original/ — ne puštaj fajl koji se pomera.
        self.player_stop();
        if selected.is_empty() {
            return;
        }
        let settings = AppSettings::load();
        let imp = self.imp();
        imp.selected_profile.replace(selected_profile);
        self.set_converting(true);

        // Omot za izlaz, po albumu (više albuma u listi → svaki svoj):
        // 1. Eksplicitno postavljen fajl (cover.jpg, DnD) → koristimo direktno.
        // 2. Embedded cover → izvučemo u temp fajl jednom pre konverzije
        //    (ffmpeg bi bio spor čitajući ceo veliki FLAC za svaku numeru).
        // 3. Ništa → bez cover-a u izlazu.
        let mut covers: std::collections::HashMap<u64, PathBuf> = Default::default();
        for g in imp.session.groups() {
            let path = match imp.session.cover_of(g.id) {
                CoverSource::Staged(p) | CoverSource::Folder(p) => Some(p),
                CoverSource::Embedded(src) => AudioFile::read_embedded_cover(&src).and_then(|bytes| {
                    let ext = if bytes.starts_with(&[0x89, b'P', b'N', b'G']) { "png" } else { "jpg" };
                    let tmp = std::env::temp_dir().join(format!("flacsmith_cover_{}.{}", g.id, ext));
                    std::fs::write(&tmp, &bytes).ok()?;
                    Some(tmp)
                }),
                CoverSource::None => None,
            };
            if let Some(p) = path {
                covers.extend(g.ids.iter().map(|id| (*id, p.clone())));
            }
        }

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
                self.set_converting(false);
                let toast = adw::Toast::new(
                    "An 'Original' folder already exists — move or remove it before converting.",
                );
                toast.set_timeout(5);
                imp.toast_overlay.add_toast(toast);
                return;
            }
        }

        // Više albuma u ISTOM folderu (dva CUE-a "priča prva/druga") → svaki u svoj
        // podfolder. Po folderu, ne po listi: drugi album u listi (drugi folder, drugi
        // izvođač) ne sme da pošalje CUE album u podfolder.
        let separate_dirs: HashSet<PathBuf> = {
            let mut by_dir: HashMap<PathBuf, HashSet<u32>> = HashMap::new();
            for f in imp.session.files().iter() {
                if let (Some(dir), Some(g)) = (f.path.parent(), imp.session.group_of(f.id)) {
                    by_dir.entry(dir.to_path_buf()).or_default().insert(g);
                }
            }
            by_dir.into_iter().filter(|(_, g)| g.len() > 1).map(|(d, _)| d).collect()
        };
        let separate = |af: &AudioFile| af.path.parent().is_some_and(|d| separate_dirs.contains(d));

        // Izlazni fajlovi ne smeju da pregaze postojeće (osim izvora, koji se pre
        // konverzije premeštaju u `Original/`) ni jedan drugi.
        {
            let sources: HashSet<&Path> = selected.iter().map(|f| f.path.as_path()).collect();
            let mut outputs: HashSet<PathBuf> = HashSet::new();
            for af in &selected {
                let out = af.output_dir(separate(af)).join(format!("{}.{}", af.output_stem(), ext));
                let taken = (out.exists() && !sources.contains(out.as_path())) || !outputs.insert(out.clone());
                if taken {
                    self.set_converting(false);
                    let toast = adw::Toast::new(&format!(
                        "“{}” already exists — move or rename it before converting.",
                        out.strip_prefix(af.path.parent().unwrap_or(Path::new("."))).unwrap_or(&out).display()
                    ));
                    toast.set_timeout(6);
                    imp.toast_overlay.add_toast(toast);
                    return;
                }
            }
        }

        // Putanje nekonvertovanih fajlova (nečekirani / već u formatu) — vraćaju se u
        // listu posle konverzije: album ostaje ceo (npr. CD1 već FLAC, konvertuje se CD2).
        let selected_ids: HashSet<u64> = selected.iter().map(|f| f.id).collect();
        let unconverted: Vec<PathBuf> = imp
            .session
            .files()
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
            let out_dir = af.output_dir(separate(&af));
            if let Err(e) = std::fs::create_dir_all(&out_dir) {
                move_error = Some(format!("Failed to create {}: {}", out_dir.display(), e));
                break 'outer;
            }
            let output = out_dir.join(format!("{}.{}", af.output_stem(), ext));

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
            self.set_converting(false);
            let toast = adw::Toast::new(&err);
            toast.set_timeout(6);
            imp.toast_overlay.add_toast(toast);
            return;
        }

        // Izabran omot (po albumu) se ugrađuje samo u konvertovane numere — ako deo
        // albuma nije konvertovan, posle reload-a ostaje nesačuvana izmena (Save ga
        // upisuje i u ostale). Album se posle reload-a prepoznaje po putanjama numera.
        {
            let outputs: HashMap<u64, PathBuf> = tasks.iter().map(|(f, out)| (f.id, out.clone())).collect();
            let files = imp.session.files().clone();
            let pending = imp
                .session
                .groups()
                .into_iter()
                .filter_map(|g| match imp.session.cover_of(g.id) {
                    CoverSource::Staged(p) => {
                        let paths = files
                            .iter()
                            .filter(|f| g.ids.contains(&f.id))
                            .map(|f| outputs.get(&f.id).cloned().unwrap_or_else(|| f.path.clone()))
                            .collect();
                        Some((paths, p))
                    }
                    _ => None,
                })
                .collect();
            imp.pending_cover.replace(pending);
        }

        // Zapamti stanje za monitor (reload + brisanje originala).
        imp.pending_original_dirs
            .replace(roots.iter().map(|r| r.join("Original")).collect());
        imp.pending_unconverted.replace(unconverted);

        let engine = ConversionEngine::new_in_place(
            tasks,
            selected_profile,
            covers,
            settings.clean_foreign_tags,
            settings.preserve_prefixes(),
        );
        engine.start(settings.thread_count);
        imp.conversion_engine.replace(Some(engine));
        self.monitor_conversion_progress();
    }

    pub(super) fn monitor_conversion_progress(&self) {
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

                            let settings = AppSettings::load();
                            window.set_converting(false);

                            // `Original/`: automatski obriši (Convert dijalog → "Delete
                            // originals"); inače ostaje, a brisanje nudi dugme u headerbaru.
                            let orig_dirs = imp.pending_original_dirs.take();
                            if settings.delete_originals {
                                for d in &orig_dirs {
                                    if let Err(e) = std::fs::remove_dir_all(d) {
                                        eprintln!("Failed to delete {:?}: {}", d, e);
                                    }
                                }
                            }

                            // Album posle konverzije: konvertovane numere + one koje nisu
                            // konvertovane (album ostaje ceo).
                            let unconverted: Vec<PathBuf> = imp
                                .pending_unconverted
                                .take()
                                .into_iter()
                                .filter(|p| p.exists())
                                .collect();
                            if success_count == 0 {
                                imp.pending_cover.borrow_mut().clear();
                            }
                            if success_count > 0 {
                                let mut reload = engine.get_successful_output_paths();
                                // Izabran omot je ugrađen samo u konvertovane — ako je
                                // sve konvertovano, nema šta da ostane izmena.
                                if unconverted.is_empty() {
                                    imp.pending_cover.borrow_mut().clear();
                                }
                                reload.extend(unconverted);
                                window.reload_after_conversion(reload);
                            }

                            // Show toast notifications
                            if success_count > 0 {
                                let message = format!(
                                    "Converted {} track{} in {}",
                                    success_count,
                                    if success_count == 1 { "" } else { "s" },
                                    elapsed
                                );
                                // Samo obaveštenje — brisanje originala je dugme u headerbaru.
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
    pub(super) fn reload_after_conversion(&self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        self.add_files(paths, true);
    }

    /// `Original/` folderi albuma: tu konverzija ostavlja originale (pored konvertovanih
    /// numera). Važi i posle ponovnog otvaranja albuma, ne samo odmah posle konverzije.
    pub(super) fn original_dirs(&self) -> Vec<PathBuf> {
        // Po folderu numera (ne po numeri — CUE se čita, a poziva se često).
        let mut seen: std::collections::HashSet<PathBuf> = Default::default();
        let mut dirs: Vec<PathBuf> = Vec::new();
        for f in self.imp().session.files().iter() {
            if !f.path.parent().is_some_and(|p| seen.insert(p.to_path_buf())) {
                continue;
            }
            for d in crate::models::audio_file::original_dirs_for(&f.path) {
                if !dirs.contains(&d) {
                    dirs.push(d);
                }
            }
        }
        dirs
    }

    /// Potvrda brisanja `Original/` foldera: spisak TAČNO onoga što se briše (fajl,
    /// folder, veličina) + ukupno. Stvaran gubitak podataka → destructive.
    pub(super) fn show_delete_originals_dialog(&self) {
        let dirs = self.original_dirs();
        if dirs.is_empty() {
            return;
        }
        let files: Vec<(PathBuf, u64)> = dirs.iter().flat_map(|d| files_in_tree(d)).collect();
        let total: u64 = files.iter().map(|(_, s)| s).sum();
        let n = files.len();
        // Folder za prikaz: relativno prema roditelju albuma ("CD1/Original").
        let folder_of = |path: &std::path::Path| -> String {
            dirs.iter()
                .find(|d| path.starts_with(d))
                .and_then(|d| {
                    let album = d.parent()?;
                    path.parent()?.strip_prefix(album.parent().unwrap_or(album)).ok()
                })
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default()
        };
        // Jedan folder → u tekstu; više (CD1, CD2…) → zaglavlje grupe u listi.
        let single_folder = files.first().map(|(p, _)| folder_of(p)).filter(|_| dirs.len() == 1);
        let dialog = adw::AlertDialog::new(
            Some("Delete Original Files?"),
            Some(&format!(
                "{n} file{} ({}) kept by the conversion{} will be permanently deleted. \
                 The converted tracks are not affected.",
                if n == 1 { "" } else { "s" },
                crate::sidebar::file_browser::format_size(total),
                single_folder.as_deref().map(|f| format!(" in “{f}”")).unwrap_or_default(),
            )),
        );


        // Spisak fajlova: kompaktni redovi (ime + veličina) — staje ~10 pesama, a
        // dijalog ostaje niži od minimalne visine prozora (640).
        let list = gtk::ListBox::new();
        list.set_selection_mode(gtk::SelectionMode::None);
        list.add_css_class("boxed-list");
        let mut last_folder = String::new();
        for (path, size) in &files {
            let folder = folder_of(path);
            if single_folder.is_none() && folder != last_folder {
                let header = gtk::Label::new(Some(&folder));
                header.set_xalign(0.0);
                header.add_css_class("caption-heading");
                header.add_css_class("dim-label");
                header.set_margin_top(10);
                header.set_margin_bottom(4);
                header.set_margin_start(12);
                let row = gtk::ListBoxRow::new();
                row.set_activatable(false);
                row.set_child(Some(&header));
                list.append(&row);
                last_folder = folder;
            }
            let name = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            line.set_margin_top(9);
            line.set_margin_bottom(9);
            line.set_margin_start(12);
            line.set_margin_end(12);
            let name_label = gtk::Label::new(Some(&name));
            name_label.set_xalign(0.0);
            name_label.set_hexpand(true);
            name_label.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
            name_label.set_tooltip_text(Some(&name));
            let size_label = gtk::Label::new(Some(&crate::sidebar::file_browser::format_size(*size)));
            size_label.add_css_class("dim-label");
            size_label.add_css_class("numeric");
            line.append(&name_label);
            line.append(&size_label);
            let row = gtk::ListBoxRow::new();
            row.set_activatable(false);
            row.set_child(Some(&line));
            list.append(&row);
        }
        if files.is_empty() {
            let row = adw::ActionRow::new();
            row.set_title("Empty folder");
            list.append(&row);
        }
        let scroll = gtk::ScrolledWindow::new();
        scroll.set_hscrollbar_policy(gtk::PolicyType::Never);
        scroll.set_propagate_natural_height(true);
        scroll.set_max_content_height(380);
        // Širi dijalog (AlertDialog je inače ~370 px) — sredina između uskog i širokog.
        scroll.set_size_request(420, -1);
        scroll.set_child(Some(&list));
        dialog.set_extra_child(Some(&scroll));

        dialog.add_response("cancel", "_Cancel");
        dialog.add_response("delete", "_Delete");
        dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        dialog.connect_response(
            Some("delete"),
            glib::clone!(
                #[weak(rename_to = window)]
                self,
                move |_, _| window.delete_original_dirs(&dirs)
            ),
        );
        dialog.present(Some(self));
    }

    /// Briše date `Original/` foldere (one prikazane u potvrdi).
    pub(super) fn delete_original_dirs(&self, dirs: &[PathBuf]) {
        let imp = self.imp();
        let mut failed: Option<String> = None;
        for d in dirs {
            if let Err(e) = std::fs::remove_dir_all(d) {
                failed = Some(format!("Couldn't delete “{}”: {}", d.display(), e));
            }
        }
        self.update_actions();
        let toast = adw::Toast::new(failed.as_deref().unwrap_or("Original files deleted"));
        toast.set_timeout(if failed.is_some() { 6 } else { 3 });
        imp.toast_overlay.add_toast(toast);
    }

    /// Tokom konverzije: traka napretka, akcije isključene.
    pub(super) fn set_converting(&self, on: bool) {
        let imp = self.imp();
        imp.progress_box.set_visible(on);
        if on {
            imp.progress_bar.set_fraction(0.0);
            imp.progress_bar.set_text(None);
            imp.current_file_label.set_label("Converting…");
        }
        self.update_actions();
    }
}

/// Pravi `GdkTexture` iz bytes-a slike (npr. embedovan omot). GTK sam čita PNG / JPEG
/// / TIFF, a ostale formate (WebP…) preko gdk-pixbuf loader-a.
/// Svi fajlovi u folderu (rekurzivno) sa veličinom, sortirani po putanji.
pub(super) fn files_in_tree(dir: &std::path::Path) -> Vec<(PathBuf, u64)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let Ok(meta) = e.metadata() else { continue };
            if meta.is_dir() {
                stack.push(e.path());
            } else {
                out.push((e.path(), meta.len()));
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

pub(super) fn format_duration(duration: std::time::Duration) -> String {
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
