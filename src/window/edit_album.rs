//! Edit Album… — popunjavanje polja iz albuma i primena izmena (pending do Save).
//! Sam dijalog se gradi u `dialogs.rs`.

use super::*;
use crate::models::AudioFile;
use gtk::subclass::prelude::*;
use gtk::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;

impl FlacsmithWindow {
    /// Popuni album polja (iz prvog fajla) + (re)gradi per-track redove.
    /// Numere koje Edit Album uređuje: izabrani album ("Apply To") ili sve.
    fn editor_scope_files(&self, editor: &imp::EditorPanel) -> Vec<AudioFile> {
        let part = super::filenames::selected_part(editor.part_combo.as_ref());
        self.imp().session.files().iter().filter(|f| part.contains(f)).cloned().collect()
    }

    pub(super) fn populate_editor(&self, editor: &imp::EditorPanel) {
        let imp = self.imp();

        // Album polja iz prvog fajla (izabranog albuma).
        {
            let files = self.editor_scope_files(editor);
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

        let files = self.editor_scope_files(editor);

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
    pub(super) fn update_editor_track_visibility(&self) {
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

    /// Primeni editovane tagove na sve fajlove (album-level) + po pesmi (broj/naziv).
    pub(super) fn apply_editor(&self) {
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

        let part = super::filenames::selected_part(editor.part_combo.as_ref());
        imp.session.edit(|files| {
            let rows = imp.editor_track_rows.borrow();

            // Album-level → sve numere izabranog albuma (ostali albumi se ne diraju).
            for f in files.iter_mut().filter(|f| part.contains(f)) {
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
        });

        // Izmene su pending — Save traka na dnu to sama pokazuje.
        editor.dialog.close();
    }
}
