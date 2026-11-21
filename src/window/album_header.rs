//! Kartica albuma: naslov / izvođač / podaci i omot (izbor, DnD, prikaz).

use super::*;
use crate::album_session::CoverSource;
use crate::models::AudioFile;
use gtk::subclass::prelude::*;
use gtk::{gio, glib, prelude::*};
use libadwaita as adw;
use std::path::PathBuf;

impl FlacsmithWindow {
    /// Albumi liste za izbor u alatima i prekidaču: (naziv, id-evi numera) redom kao
    /// u listi + indeks aktivnog. Različiti izvođači albuma → "Izvođač — Album".
    pub(super) fn album_choices(&self) -> (Vec<(String, Vec<u64>)>, usize) {
        let session = &self.imp().session;
        let groups = session.groups();
        let files = session.files();
        let first_of = |ids: &[u64]| files.iter().find(|f| Some(&f.id) == ids.first()).cloned();
        let nonempty = |o: &Option<String>| o.clone().filter(|s| !s.trim().is_empty());
        let artist_of = |f: &AudioFile| nonempty(&f.album_artist).or_else(|| nonempty(&f.artist));
        let artists: std::collections::HashSet<String> = groups
            .iter()
            .filter_map(|g| first_of(&g.ids).and_then(|f| artist_of(&f)))
            .map(|a| crate::models::audio_file::fold_artist_name(&a))
            .collect();
        let with_artist = artists.len() > 1;
        let choices = groups
            .iter()
            .map(|g| {
                let first = first_of(&g.ids);
                let album = first.as_ref().and_then(|f| nonempty(&f.album)).unwrap_or_else(|| "Unknown Album".into());
                let label = match first.as_ref().and_then(artist_of) {
                    Some(a) if with_artist => format!("{a} — {album}"),
                    _ => album,
                };
                (label, g.ids.clone())
            })
            .collect();
        let active = groups.iter().position(|g| g.id == session.active_group()).unwrap_or(0);
        (choices, active)
    }

    /// Zaglavlje AKTIVNOG albuma: naslov, "izvođač · godina · žanr", "N numera ·
    /// trajanje · format · veličina" (+ naslov prozora i prekidač albuma).
    pub(super) fn update_album_header(&self) {
        let imp = self.imp();
        self.update_window_title();
        let Some((album, artist)) = imp.session.title_and_artist() else {
            return;
        };
        self.update_album_switcher();
        let (line2, line3) = {
            let files = imp.session.active_files();
            let Some(first) = files.first() else { return };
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

    /// Prekidač albuma gore desno u kartici ("Album 1 of 2 ▾") — vidljiv samo kad je u
    /// listi više albuma. Meni: albumi sa ✓ kod aktivnog; izbor menja aktivni album
    /// (kao i izbor numere u listi).
    pub(super) fn setup_album_switcher(&self) {
        let imp = self.imp();
        let button = &imp.album_switcher;
        button.add_css_class("flat");
        button.add_css_class("album-switcher");
        button.set_valign(gtk::Align::Start);
        button.set_halign(gtk::Align::End);
        button.set_tooltip_text(Some("Switch Album"));
        button.set_visible(false);
        let popover = gtk::Popover::new();
        popover.add_css_class("menu");
        button.set_popover(Some(&popover));
        // Spisak se gradi pri otvaranju (nazivi su se možda promenili).
        popover.connect_show(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |p| window.fill_album_switcher(p)
        ));
        // Gornji desni ugao podataka albuma, PREKO njih (overlay): tekst ima punu
        // širinu — podaci su centrirani po visini omota, pa ga prekidač ne pokriva.
        let info: gtk::Box = imp.album_info_box.get();
        if let Some(row) = info.parent().and_downcast::<gtk::Box>() {
            let overlay = gtk::Overlay::new();
            overlay.set_hexpand(true);
            row.insert_child_after(&overlay, info.prev_sibling().as_ref());
            row.remove(&info);
            overlay.set_child(Some(&info));
            overlay.add_overlay(button);
        }
    }

    fn fill_album_switcher(&self, popover: &gtk::Popover) {
        let (albums, active) = self.album_choices();
        let groups = self.imp().session.groups();
        let list = gtk::ListBox::new();
        list.set_selection_mode(gtk::SelectionMode::None);
        list.add_css_class("album-switcher-list");
        for (i, (label, ids)) in albums.iter().enumerate() {
            let row_box = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            row_box.set_margin_top(6);
            row_box.set_margin_bottom(6);
            row_box.set_margin_start(6);
            row_box.set_margin_end(6);
            let ok = gtk::Image::from_icon_name("object-select-symbolic");
            ok.set_opacity(if i == active { 1.0 } else { 0.0 });
            let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
            let title = gtk::Label::new(Some(label));
            title.set_xalign(0.0);
            title.set_ellipsize(gtk::pango::EllipsizeMode::End);
            title.set_max_width_chars(40);
            let sub = gtk::Label::new(Some(&format!(
                "{} track{}",
                ids.len(),
                if ids.len() == 1 { "" } else { "s" }
            )));
            sub.set_xalign(0.0);
            sub.add_css_class("dim-label");
            sub.add_css_class("caption");
            text.append(&title);
            text.append(&sub);
            row_box.append(&ok);
            row_box.append(&text);
            list.append(&row_box);
        }
        list.connect_row_activated(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[weak]
            popover,
            move |_, row| {
                if let Some(g) = groups.get(row.index() as usize) {
                    window.imp().session.set_active_group(g.id);
                }
                popover.popdown();
            }
        ));
        popover.set_child(Some(&list));
    }

    /// Prekidač: "Album N of M", vidljiv samo uz više albuma.
    fn update_album_switcher(&self) {
        let (albums, active) = self.album_choices();
        let button = &self.imp().album_switcher;
        button.set_visible(albums.len() > 1);
        button.set_label(&format!("Album {} of {}", active + 1, albums.len()));
    }

    /// Aktivni album se promenio (prekidač, izbor numere): kartica, omot, izbor u listi.
    pub(super) fn on_active_album_changed(&self) {
        self.update_album_header();
        self.update_cover_display();
        self.select_active_album_in_list();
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
        // Otvori u folderu aktivnog albuma.
        let album_dir = self
            .imp()
            .session
            .active_files()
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
