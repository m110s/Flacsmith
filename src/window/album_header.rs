//! Kartica albuma: naslov / izvođač / podaci i omot (izbor, DnD, prikaz).

use super::*;
use crate::album_session::CoverSource;
use crate::models::AudioFile;
use gtk::subclass::prelude::*;
use gtk::{gio, glib, prelude::*};
use libadwaita as adw;
use std::path::PathBuf;

impl FlacsmithWindow {
    /// Zaglavlje albuma: naslov, "izvođač · godina · žanr", "N numera · trajanje ·
    /// format · veličina" (+ naslov prozora).
    pub(super) fn update_album_header(&self) {
        let imp = self.imp();
        self.update_window_title();
        let Some((album, artist)) = imp.session.title_and_artist() else {
            return;
        };
        let (line2, line3) = {
            let files = imp.session.files();
            let first = &files[0];
            let mut l2 = vec![artist];
            l2.extend(first.year.clone().filter(|s| !s.trim().is_empty()));
            l2.extend(first.genre.clone().filter(|s| !s.trim().is_empty()));

            let n = files.len();
            let total_ms: u64 = files.iter().map(|f| f.duration_ms()).sum();
            // CUE numere dele fajl — veličina po fizičkom fajlu.
            let mut seen = std::collections::HashSet::new();
            let size: u64 = files
                .iter()
                .filter(|f| seen.insert(f.path.clone()))
                .map(|f| std::fs::metadata(&f.path).map(|m| m.len()).unwrap_or(f.file_size))
                .sum();
            let mut l3 = vec![format!("{} track{}", n, if n == 1 { "" } else { "s" })];
            // Više albuma u listi (npr. dva CUE-a "priča prva" / "priča druga").
            let albums = crate::models::album_parts::album_titles(&files).len();
            if albums > 1 {
                l3.insert(0, format!("{albums} albums"));
            }
            if total_ms > 0 {
                l3.push(format_total_duration(total_ms));
            }
            // Format: zajednički, ili "Mixed formats".
            let fmt = |f: &AudioFile| format!("{} {}", f.codec, f.quality_string());
            let first_fmt = fmt(first);
            l3.push(if files.iter().all(|f| fmt(f) == first_fmt) {
                first_fmt
            } else {
                "Mixed formats".to_string()
            });
            l3.push(format_file_size(size));
            (l2.join(" · "), l3.join(" · "))
        };
        imp.album_title_label.set_label(&album);
        imp.album_artist_label.set_label(&line2);
        imp.album_meta_label.set_label(&line3);
    }

    /// Cover thumbnail: klik za izbor slike + drop slike. Stage-uje cover u memoriji.
    pub(super) fn setup_cover(&self) {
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

    pub(super) fn open_cover_chooser(&self) {
        let filter = gtk::FileFilter::new();
        filter.set_name(Some("Images"));
        filter.add_mime_type("image/*");
        for p in ["*.jpg", "*.jpeg", "*.png", "*.webp", "*.bmp", "*.gif"] {
            filter.add_pattern(p);
        }
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&filter);

        let dialog = gtk::FileDialog::builder()
            .title("Choose Cover Image")
            .accept_label("Choose")
            .modal(true)
            .filters(&filters)
            .default_filter(&filter)
            .build();
        // Otvori u folderu albuma.
        let album_dir = self
            .imp()
            .session
            .files()
            .first()
            .and_then(|f| f.path.parent().map(gio::File::for_path));
        dialog.set_initial_folder(album_dir.as_ref());
        dialog.open(
            Some(self),
            gio::Cancellable::NONE,
            glib::clone!(
                #[weak(rename_to = window)]
                self,
                move |result| {
                    if let Some(path) = result.ok().and_then(|f| f.path()) {
                        window.set_cover(path);
                    }
                }
            ),
        );
    }

    /// Postavlja cover sliku (staged u memoriji) i prikazuje thumbnail.
    pub(super) fn set_cover(&self, path: PathBuf) {
        let imp = self.imp();
        // Proveri da je slika čitljiva pre nego što postane omot albuma.
        match gtk::gdk::Texture::from_file(&gio::File::for_path(&path)) {
            Ok(_) => imp.session.set_cover(path),
            Err(e) => {
                let toast = adw::Toast::new(&format!("Could not load image: {}", e));
                toast.set_timeout(4);
                imp.toast_overlay.add_toast(toast);
            }
        }
    }

    /// Prikaz omota iz sesije: slika sa diska, embedovan omot ili placeholder.
    pub(super) fn update_cover_display(&self) {
        let imp = self.imp();
        let texture = match imp.session.cover() {
            CoverSource::Staged(p) | CoverSource::Folder(p) => {
                gtk::gdk::Texture::from_file(&gio::File::for_path(&p)).ok()
            }
            CoverSource::Embedded(src) => {
                AudioFile::read_embedded_cover(&src).and_then(texture_from_bytes)
            }
            CoverSource::None => None,
        };
        match texture {
            Some(t) => imp.cover_picture.set_paintable(Some(&t)),
            None => imp.cover_picture.set_paintable(Some(&gtk::gdk::Texture::from_resource(
                "/org/flacsmith/Flacsmith/cover-placeholder.png",
            ))),
        }
    }
}

pub(super) fn texture_from_bytes(data: Vec<u8>) -> Option<gtk::gdk::Texture> {
    gtk::gdk::Texture::from_bytes(&glib::Bytes::from_owned(data)).ok()
}
