//! Rename Files… — pregled novih imena po obrascu, preimenovanje i Reset Names.
//! Sam dijalog se gradi u `dialogs.rs`.

use super::*;
use gtk::subclass::prelude::*;
use gtk::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;

impl FlacsmithWindow {
    /// Osvježi preview listu — kako će svaka UČITANA pesma izgledati nakon preimenovanja.
    pub(super) fn update_rename_preview(&self) {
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

        let files = imp.session.files();
        for file in files.iter() {
            let new_stem = apply_rename_pattern(&pattern, file);
            let ext = file
                .path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or_default();
            let new_name = format!("{}.{}", new_stem, ext);

            // Novo ime; podnaslov = sadašnje ime (ili "Unchanged").
            let row = adw::ActionRow::new();
            row.set_use_markup(false);
            row.set_title(&new_name);
            if new_name == file.filename {
                row.set_subtitle("Unchanged");
                row.add_css_class("dim-label");
            } else {
                row.set_subtitle(&file.filename);
            }
            fe.preview_list.append(&row);
        }
    }

    /// Vrati fajlove na originalna imena (snapshot iz `original_names`).
    pub(super) fn reset_names(&self) {
        let imp = self.imp();

        let originals = imp.session.original_names();
        let current: Vec<_> = imp
            .session
            .files()
            .iter()
            .map(|f| f.path.clone())
            .collect();

        if originals.is_empty() || originals.len() != current.len() {
            let toast = adw::Toast::new("No original names to restore");
            imp.toast_overlay.add_toast(toast);
            return;
        }

        // Naš rename ne sme da okine prune (prazan ekran pre reload-a); reload
        // ponovo postavlja monitore.
        imp.dir_monitors.borrow_mut().clear();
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
            // Klon pre close(): `closed` sinhrono prazni `file_editor` (RefCell).
            let fe = imp.file_editor.borrow().clone();
            if let Some(fe) = fe {
                fe.dialog.close();
            }
            // Potvrda se prikazuje posle reload-a (da je "Reading…" toast ne pregazi).
            imp.pending_toast.replace(Some(msg));
            imp.session.preserve_names_on_next_add();
            self.add_files(originals, true);
        } else {
            imp.toast_overlay.add_toast(adw::Toast::new(&msg));
        }
    }

    /// Preimenuje sve učitane fajlove prema odabranom patternu.
    pub(super) fn rename_files(&self) {
        self.player_stop();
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

        imp.dir_monitors.borrow_mut().clear();
        let mut renamed = 0u32;
        let mut errors = 0u32;

        let files: Vec<_> = imp.session.files().clone();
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
            // Klon pre close(): `closed` sinhrono prazni `file_editor` (RefCell).
            let fe = imp.file_editor.borrow().clone();
            if let Some(fe) = fe {
                fe.dialog.close();
            }
            // Potvrda se prikazuje posle reload-a (da je "Reading…" toast ne pregazi).
            // Snapshot originalnih imena ostaje netaknut (Reset Names i dalje vraća iskon).
            imp.pending_toast.replace(Some(msg));
            imp.session.preserve_names_on_next_add();
            self.add_files(new_paths, true);
        } else {
            imp.toast_overlay.add_toast(adw::Toast::new(&msg));
        }
    }
}

/// Primijeni rename pattern na jedan fajl i vrati novi stem (bez ekstenzije).
/// %n = track number (00-padded), %t = title, %a = artist, %d = disc number
pub(super) fn apply_rename_pattern(pattern: &str, file: &crate::models::AudioFile) -> String {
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
