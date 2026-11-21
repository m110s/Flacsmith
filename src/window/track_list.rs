//! Lista numera albuma — površina za uređivanje. Naslov se menja u samom redu
//! (dvoklik / Enter → polje; Enter potvrđuje, Esc odustaje, ↑/↓ prelaze na
//! prethodnu/sledeću numeru). Sve izmene idu u `AlbumSession` (pending do Save).
//!
//! Redovi se grade iznova samo kad se promeni skup numera; izmena tagova
//! osvežava postojeće redove na mestu (fokus i polje za izmenu ostaju).

use super::FlacsmithWindow;
use crate::models::AudioFile;
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

/// Widgeti jednog reda.
#[derive(Debug, Clone)]
pub struct TrackRowUi {
    pub id: u64,
    pub row: gtk::ListBoxRow,
    num: gtk::Label,
    title: gtk::Label,
    subtitle: gtk::Label,
    duration: gtk::Label,
    stack: gtk::Stack,
    entry: gtk::Entry,
}

/// Kako se završava izmena naslova.
#[derive(Debug, Clone, Copy, PartialEq)]
enum EditEnd {
    /// Enter — potvrdi, fokus na red.
    Commit,
    /// Esc — odustani, fokus na red.
    Cancel,
    /// Fokus je otišao drugde — potvrdi, fokus ne diraj.
    Leave,
    /// ↑/↓ — potvrdi i pređi na susednu numeru.
    Move(isize),
}

impl FlacsmithWindow {
    pub(super) fn setup_track_list(&self) {
        // Jedan klik ne radi ništa (nema selekcije); dvoklik / Enter = izmena naslova.
        self.imp().track_list.set_activate_on_single_click(false);

        // Zaglavlje ispred prve numere svakog albuma (više albuma u listi: naziv
        // albuma) / diska (album sa više diskova: "Disc N"). GTK4 prikazuje zaglavlje
        // samo ako ga postavi header funkcija liste — direktan `row.set_header` van nje
        // ostaje bez roditelja i ne vidi se.
        self.imp().track_list.set_header_func(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |row, before| {
                use crate::models::album_parts::{album_of, album_titles};
                let files = window.imp().session.files();
                let multi_album = album_titles(&files).len() > 1;
                let key_at = |r: &gtk::ListBoxRow| {
                    files.get(r.index().max(0) as usize).map(|f| {
                        (if multi_album { album_of(f) } else { String::new() }, f.disc_number.unwrap_or(1))
                    })
                };
                let multi_disc = {
                    let mut discs = files.iter().map(|f| f.disc_number.unwrap_or(1));
                    let first = discs.next();
                    discs.any(|d| Some(d) != first)
                };
                let key = key_at(row);
                let prev = before.and_then(key_at);
                let text = match (&key, &prev) {
                    (Some((album, d)), prev) if multi_album && prev.as_ref().map(|p| &p.0) != Some(album) => {
                        let name = if album.is_empty() { "(No Album Title)" } else { album.as_str() };
                        Some(if multi_disc { format!("{name} · Disc {d}") } else { name.to_string() })
                    }
                    (Some((_, d)), prev) if multi_disc && prev.as_ref().map(|p| p.1) != Some(*d) => {
                        Some(format!("Disc {d}"))
                    }
                    _ => None,
                };
                match text {
                    Some(text) => {
                        let header = gtk::Label::new(Some(&text));
                        header.set_xalign(0.0);
                        header.add_css_class("heading");
                        header.add_css_class("disc-header");
                        row.set_header(Some(&header));
                    }
                    _ => row.set_header(None::<&gtk::Widget>),
                }
            }
        ));
    }

    /// Usklađuje redove sa sesijom: isti skup numera → osveži na mestu, inače gradi.
    pub(super) fn rebuild_track_list(&self) {
        let imp = self.imp();
        let same = {
            let files = imp.session.files();
            let rows = imp.track_rows.borrow();
            files.len() == rows.len() && files.iter().zip(rows.iter()).all(|(f, r)| f.id == r.id)
        };
        if !same {
            let list = &imp.track_list;
            while let Some(child) = list.first_child() {
                list.remove(&child);
            }
            let rows: Vec<TrackRowUi> =
                imp.session.files().iter().map(|f| self.build_track_row(f.id)).collect();
            for ui in &rows {
                list.append(&ui.row);
            }
            imp.track_rows.replace(rows);
        }

        // Sadržaj redova + zaglavlja diskova (multi-disc).
        let files = imp.session.files();
        let rows = imp.track_rows.borrow();
        for (f, ui) in files.iter().zip(rows.iter()) {
            // Izmena spolja (Revert, Edit Album, MusicBrainz…) zatvara otvoreno polje —
            // inače bi Enter vratio zastareli tekst.
            ui.stack.set_visible_child_name("view");
            fill_track_row(ui, f, imp.session.conversion_reason(f));
        }
        drop(rows);
        drop(files);
        // Brojevi diska su se možda promenili (Edit Album, MusicBrainz) → zaglavlja iznova.
        imp.track_list.invalidate_headers();
    }

    fn track_row(&self, id: u64) -> Option<TrackRowUi> {
        self.imp().track_rows.borrow().iter().find(|r| r.id == id).cloned()
    }

    /// Susedna numera (za ↑/↓ tokom izmene).
    fn neighbor_track(&self, id: u64, step: isize) -> Option<u64> {
        let rows = self.imp().track_rows.borrow();
        let i = rows.iter().position(|r| r.id == id)? as isize + step;
        rows.get(usize::try_from(i).ok()?).map(|r| r.id)
    }

    fn build_track_row(&self, id: u64) -> TrackRowUi {
        let row = gtk::ListBoxRow::new();
        row.add_css_class("track-row");

        let hbox = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        hbox.set_margin_top(8);
        hbox.set_margin_bottom(8);
        hbox.set_margin_start(12);
        hbox.set_margin_end(6);

        let num = gtk::Label::new(None);
        num.set_width_chars(2);
        num.set_xalign(1.0);
        num.add_css_class("dim-label");
        num.add_css_class("numeric");
        hbox.append(&num);

        // Naslov (prikaz ↔ polje za izmenu).
        let title = gtk::Label::new(None);
        title.set_xalign(0.0);
        title.set_ellipsize(gtk::pango::EllipsizeMode::End);
        let subtitle = gtk::Label::new(None);
        subtitle.set_xalign(0.0);
        subtitle.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        subtitle.add_css_class("dim-label");
        subtitle.add_css_class("caption");
        let view = gtk::Box::new(gtk::Orientation::Vertical, 2);
        view.set_valign(gtk::Align::Center);
        view.append(&title);
        view.append(&subtitle);

        let entry = gtk::Entry::new();
        entry.set_valign(gtk::Align::Center);
        entry.set_placeholder_text(Some("Title"));

        let stack = gtk::Stack::new();
        stack.set_hexpand(true);
        stack.set_hhomogeneous(false);
        stack.set_vhomogeneous(false);
        stack.add_named(&view, Some("view"));
        stack.add_named(&entry, Some("edit"));
        hbox.append(&stack);

        let duration = gtk::Label::new(None);
        duration.add_css_class("dim-label");
        duration.add_css_class("numeric");
        hbox.append(&duration);

        // Ukloni iz liste (fajl ostaje na disku) — vidljivo na hover/fokus reda.
        let remove = gtk::Button::from_icon_name("window-close-symbolic");
        remove.set_valign(gtk::Align::Center);
        remove.set_tooltip_text(Some("Remove from List"));
        remove.add_css_class("flat");
        remove.add_css_class("circular");
        remove.add_css_class("track-remove");
        remove.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| window.imp().session.remove(&std::iter::once(id).collect())
        ));
        hbox.append(&remove);
        row.set_child(Some(&hbox));

        // Dvoklik / Enter na redu → izmena naslova.
        row.connect_activate(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| window.start_title_edit(id)
        ));

        entry.connect_activate(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| window.finish_title_edit(id, EditEnd::Commit)
        ));
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, _| {
                use gtk::gdk::Key;
                let end = match key {
                    Key::Escape => EditEnd::Cancel,
                    Key::Up => EditEnd::Move(-1),
                    Key::Down => EditEnd::Move(1),
                    _ => return glib::Propagation::Proceed,
                };
                window.finish_title_edit(id, end);
                glib::Propagation::Stop
            }
        ));
        entry.add_controller(keys);
        let focus = gtk::EventControllerFocus::new();
        focus.connect_leave(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| window.finish_title_edit(id, EditEnd::Leave)
        ));
        entry.add_controller(focus);

        TrackRowUi { id, row, num, title, subtitle, duration, stack, entry }
    }

    pub(super) fn start_title_edit(&self, id: u64) {
        let Some(ui) = self.track_row(id) else { return };
        if self.imp().session.needs_conversion() {
            // Zaključano (banner objašnjava) — ne otvaraj polje.
            return;
        }
        let current = self
            .imp()
            .session
            .files()
            .iter()
            .find(|f| f.id == id)
            .and_then(track_title)
            .unwrap_or_default();
        ui.entry.set_text(&current);
        ui.stack.set_visible_child_name("edit");
        ui.entry.grab_focus();
        ui.entry.select_region(0, -1);
    }

    fn finish_title_edit(&self, id: u64, end: EditEnd) {
        let Some(ui) = self.track_row(id) else { return };
        if ui.stack.visible_child_name().as_deref() != Some("edit") {
            return;
        }
        // Prvo zatvori polje (gubitak fokusa koji sledi ne sme ponovo da potvrdi).
        let refocus = matches!(end, EditEnd::Commit | EditEnd::Cancel);
        if refocus {
            ui.row.grab_focus();
        }
        ui.stack.set_visible_child_name("view");

        if end != EditEnd::Cancel {
            let text = ui.entry.text().trim().to_string();
            let new_title = (!text.is_empty()).then_some(text);
            let changed = self
                .imp()
                .session
                .files()
                .iter()
                .find(|f| f.id == id)
                .is_some_and(|f| track_title(f) != new_title);
            if changed {
                self.imp().session.edit(|files| {
                    if let Some(f) = files.iter_mut().find(|f| f.id == id) {
                        f.title = new_title.clone();
                        if let (Some(ct), Some(t)) = (f.cue_track.as_mut(), &new_title) {
                            ct.title = t.clone();
                        }
                    }
                });
            }
        }

        if let EditEnd::Move(step) = end {
            match self.neighbor_track(id, step) {
                Some(next) => self.start_title_edit(next),
                None => {
                    ui.row.grab_focus();
                }
            }
        }
    }
}

/// Naslov numere (CUE: naslov iz sheet-a), bez praznih.
fn track_title(f: &AudioFile) -> Option<String> {
    f.cue_track
        .as_ref()
        .map(|t| t.title.clone())
        .or_else(|| f.title.clone())
        .filter(|s| !s.trim().is_empty())
}

/// Popunjava red iz numere: broj, naslov (ili ime fajla kurzivom), podnaslov
/// (izvođač kod kompilacije · ime fajla · "WAV · needs conversion"), trajanje.
fn fill_track_row(ui: &TrackRowUi, f: &AudioFile, conversion: Option<&str>) {
    let num = f.cue_track.as_ref().map(|t| t.number).or(f.track_number);
    ui.num.set_label(&num.map(|n| format!("{n:02}")).unwrap_or_default());

    let title = track_title(f);
    ui.title.set_label(title.as_deref().unwrap_or(&f.filename));
    if title.is_none() {
        ui.title.add_css_class("untagged-row");
        ui.title.set_tooltip_text(Some("No title tag — showing the file name"));
    } else {
        ui.title.remove_css_class("untagged-row");
        ui.title.set_tooltip_text(None);
    }

    let mut sub = Vec::new();
    if f.compilation {
        sub.extend(f.artist.clone().filter(|s| !s.trim().is_empty()));
    }
    if f.cue_track.is_none() && title.is_some() {
        sub.push(f.filename.clone());
    }
    if let Some(format) = conversion {
        sub.push(format!("{format} · needs conversion"));
    }
    ui.subtitle.set_label(&sub.join(" · "));
    ui.subtitle.set_visible(!sub.is_empty());
    ui.duration.set_label(&f.format_duration());
}
