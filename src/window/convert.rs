//! Convert… dijalog: format + kvalitet (jedan red), izbor numera, procena izlaza,
//! brisanje originala. Format u kome je ceo album već — ne nudi se.

use super::{format_file_size, FlacsmithWindow};
use crate::models::conversion_profile::FORMATS;
use gtk::gio;
use crate::models::{AudioFile, ConversionProfile};
use crate::settings::AppSettings;
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Formati koje ima smisla ponuditi: bar jedna numera nije već u tom formatu.
fn offered_formats(files: &[AudioFile]) -> Vec<ConversionProfile> {
    FORMATS
        .iter()
        .copied()
        .filter(|p| files.iter().any(|f| !p.already_in(f)))
        .collect()
}

/// Svi potomci widgeta (dubinski), uključujući one iz template-a (npr. popover liste).
fn descendants(root: &gtk::Widget) -> Vec<gtk::Widget> {
    let mut out = Vec::new();
    let mut child = root.first_child();
    while let Some(w) = child {
        out.extend(descendants(&w));
        child = w.next_sibling();
        out.push(w);
    }
    out
}

/// Prvi `GtkLabel` sa datim tekstom u stablu widgeta (npr. naslov `AdwPreferencesGroup`).
fn find_label(root: &gtk::Widget, text: &str) -> Option<gtk::Label> {
    let mut child = root.first_child();
    while let Some(w) = child {
        if let Some(l) = w.downcast_ref::<gtk::Label>() {
            if l.label() == text {
                return Some(l.clone());
            }
        }
        if let Some(found) = find_label(&w, text) {
            return Some(found);
        }
        child = w.next_sibling();
    }
    None
}

/// Red "Format": jedan `AdwComboRow` sa svim ponuđenim kombinacijama format + kvalitet.
/// Lista je po sekcijama (zaglavlje FLAC / Opus / MP3, stavke "512 kbps"… sa ✓ —
/// podrazumevana fabrika), a sam red prikazuje "Opus · 512 kbps". Vraća red i
/// kombinacije redom kao u listi (indeks = `selected`).
fn format_combo_row(offered: &[ConversionProfile]) -> (adw::ComboRow, Vec<ConversionProfile>) {
    // Svaki format = jedna sekcija (`FlattenListModel` daje sekcije po pod-modelu).
    let sections = gio::ListStore::new::<gio::ListStore>();
    let mut items: Vec<(gtk::StringObject, ConversionProfile)> = Vec::new();
    for format in offered {
        let section = gio::ListStore::new::<gtk::StringObject>();
        for q in format.qualities() {
            let obj = gtk::StringObject::new(&q.quality_name());
            section.append(&obj);
            items.push((obj, q));
        }
        sections.append(&section);
    }
    let choices: Vec<ConversionProfile> = items.iter().map(|(_, p)| *p).collect();
    let items = Rc::new(items);
    let profile_of = {
        let items = items.clone();
        move |obj: Option<glib::Object>| -> Option<ConversionProfile> {
            let obj = obj?;
            items.iter().find(|(o, _)| o.upcast_ref::<glib::Object>() == &obj).map(|(_, p)| *p)
        }
    };

    let row = adw::ComboRow::new();
    row.set_title("Format");
    row.set_model(Some(&gtk::FlattenListModel::new(Some(sections))));

    // Lista koja se otvara: tekst stavke centriran; ✓ desno uvek zauzima mesto (samo je
    // providan kad stavka nije izabrana), a levo je prazno mesto iste širine — tako je
    // tekst tačno na sredini i ne pomera se kad dobije ✓.
    let list = gtk::SignalListItemFactory::new();
    list.connect_setup(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else { return };
        let label = gtk::Label::new(None);
        let check = gtk::Image::from_icon_name("object-select-symbolic");
        let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        spacer.set_size_request(16, -1);
        let center = gtk::CenterBox::new();
        center.set_start_widget(Some(&spacer));
        center.set_center_widget(Some(&label));
        center.set_end_widget(Some(&check));
        check.set_margin_start(6);
        spacer.set_margin_end(6);
        check.set_opacity(if item.is_selected() { 1.0 } else { 0.0 });
        item.connect_selected_notify(move |it| {
            check.set_opacity(if it.is_selected() { 1.0 } else { 0.0 });
        });
        item.set_child(Some(&center));
    });
    list.connect_bind(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else { return };
        let text = item
            .item()
            .and_downcast::<gtk::StringObject>()
            .map(|s| s.string().to_string())
            .unwrap_or_default();
        if let Some(label) = item
            .child()
            .and_downcast::<gtk::CenterBox>()
            .and_then(|c| c.center_widget())
            .and_downcast::<gtk::Label>()
        {
            label.set_label(&text);
        }
    });
    row.set_list_factory(Some(&list));

    // Sam red: "Format · kvalitet".
    let selected = gtk::SignalListItemFactory::new();
    selected.connect_setup(|_, item| {
        if let Some(item) = item.downcast_ref::<gtk::ListItem>() {
            item.set_child(Some(&gtk::Label::new(None)));
        }
    });
    let profile_of_sel = profile_of.clone();
    selected.connect_bind(move |_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else { return };
        let text = profile_of_sel(item.item())
            .map(|p| format!("{} · {}", p.format_name(), p.quality_name()))
            .unwrap_or_default();
        if let Some(label) = item.child().and_downcast::<gtk::Label>() {
            label.set_label(&text);
        }
    });
    row.set_factory(Some(&selected));

    // Zaglavlje sekcije: naziv formata.
    let headers = gtk::SignalListItemFactory::new();
    headers.connect_setup(|_, header| {
        if let Some(header) = header.downcast_ref::<gtk::ListHeader>() {
            let label = gtk::Label::new(None);
            label.set_hexpand(true);
            label.set_xalign(0.5);
            label.add_css_class("heading");
            label.add_css_class("dim-label");
            header.set_child(Some(&label));
        }
    });
    headers.connect_bind(move |_, header| {
        let Some(header) = header.downcast_ref::<gtk::ListHeader>() else { return };
        let name = profile_of(header.item()).map(|p| p.format_name()).unwrap_or_default();
        if let Some(label) = header.child().and_downcast::<gtk::Label>() {
            label.set_label(name);
        }
    });
    row.set_header_factory(Some(&headers));

    // Lista sva tri formata (12 stavki + 3 zaglavlja) je viša od Adw ograničenja liste
    // (400 px) — skrolovala bi se i sakrila zaglavlje "FLAC". Dovoljno visoko za sve.
    for w in descendants(row.upcast_ref()) {
        if let Some(sw) = w.downcast_ref::<gtk::ScrolledWindow>() {
            sw.set_max_content_height(sw.max_content_height().max(560));
        }
    }

    (row, choices)
}

/// Početni izbor: poslednji korišćen profil ako je ponuđen, inače prvi ponuđen
/// format (FLAC → Opus → MP3) u podrazumevanom kvalitetu.
fn initial_profile(last: ConversionProfile, offered: &[ConversionProfile]) -> ConversionProfile {
    if offered.iter().any(|p| p.same_format(&last)) {
        last
    } else {
        offered.first().copied().unwrap_or_default()
    }
}

/// Procena veličine izlaza za numeru (iz trajanja; bez trajanja — iz veličine).
fn estimate_output(f: &AudioFile, profile: ConversionProfile) -> u64 {
    let secs = f.duration_ms() as f64 / 1000.0;
    if secs <= 0.0 {
        return f.file_size;
    }
    match profile {
        ConversionProfile::CdQualityFlac => {
            let raw_cd = secs * 176_400.0; // 16 bit × 2 kanala × 44.1 kHz
            // FLAC izvor: zadrži njegov stepen kompresije; ostalo: tipičnih ~60 %.
            let ratio = if f.codec == "FLAC" && f.bit_depth > 0 && f.sample_rate > 0 {
                let raw_src = secs * f.sample_rate as f64 * f.bit_depth as f64 / 8.0 * 2.0;
                (f.file_size as f64 / raw_src).clamp(0.3, 1.0)
            } else {
                0.6
            };
            (raw_cd * ratio) as u64
        }
        ConversionProfile::Mp3(kbps) | ConversionProfile::Opus(kbps) => {
            (secs * kbps as f64 * 1000.0 / 8.0) as u64
        }
    }
}

impl FlacsmithWindow {
    pub(super) fn show_convert_dialog(&self) {
        let imp = self.imp();
        let files: Vec<AudioFile> = imp.session.files().clone();
        if files.is_empty() {
            return;
        }
        let offered = offered_formats(&files);
        let profile = Rc::new(Cell::new(initial_profile(*imp.selected_profile.borrow(), &offered)));

        let dialog = adw::Dialog::new();
        dialog.set_title("Convert");
        let (w, h) = self.dialog_size();
        dialog.set_content_width(w);
        dialog.set_content_height(h);

        let toolbar = adw::ToolbarView::new();
        let header = adw::HeaderBar::new();
        header.set_show_start_title_buttons(false);
        header.set_show_end_title_buttons(false);
        let cancel = gtk::Button::with_mnemonic("_Cancel");
        let convert = gtk::Button::with_mnemonic("C_onvert");
        convert.add_css_class("suggested-action");
        header.pack_start(&cancel);
        header.pack_end(&convert);
        toolbar.add_top_bar(&header);

        let page = adw::PreferencesPage::new();

        // ── Izlaz: format + kvalitet u jednom redu, procena, brisanje originala ──
        let out_group = adw::PreferencesGroup::new();
        out_group.set_title("Output");
        // Objašnjenje kuda idu fajlovi — tooltip na naslovu, ne dva reda teksta.
        if let Some(title) = find_label(out_group.upcast_ref(), "Output") {
            title.set_tooltip_text(Some(
                "Converted files are written to the album folder; the originals are moved to an “Original” folder next to them.",
            ));
        }

        // Format + kvalitet: JEDAN AdwComboRow — lista po sekcijama (FLAC / Opus / MP3),
        // izbor sa ✓; red prikazuje "Opus · 512 kbps".
        let (format_row, choices) = format_combo_row(&offered);
        out_group.add(&format_row);

        let size_row = adw::ActionRow::new();
        size_row.set_title("Estimated Size");
        size_row.add_css_class("property");
        out_group.add(&size_row);
        let delete_row = adw::SwitchRow::new();
        delete_row.set_title("Delete Originals After Converting");
        delete_row.set_subtitle("Otherwise you can delete them later");
        delete_row.set_active(AppSettings::load().delete_originals);
        delete_row.connect_active_notify(|sw| {
            let mut s = AppSettings::load();
            s.delete_originals = sw.is_active();
            let _ = s.save();
        });
        out_group.add(&delete_row);
        page.add(&out_group);

        // ── Numere ──
        let tracks_group = adw::PreferencesGroup::new();
        tracks_group.set_title("Tracks");
        let toggle_all = gtk::Button::with_label("Select None");
        toggle_all.add_css_class("flat");
        toggle_all.set_valign(gtk::Align::Center);
        tracks_group.set_header_suffix(Some(&toggle_all));

        struct TrackCheck {
            check: gtk::CheckButton,
            row: adw::ActionRow,
            /// Podnaslov bez oznake "already …" (kodek, kvalitet, needs conversion).
            base: String,
            needs: bool,
            file: AudioFile,
        }
        let checks: Rc<RefCell<Vec<TrackCheck>>> = Rc::default();
        for f in &files {
            let row = adw::ActionRow::new();
            let num = f.cue_track.as_ref().map(|t| t.number).or(f.track_number);
            let title = f
                .cue_track
                .as_ref()
                .map(|t| t.title.clone())
                .or_else(|| f.title.clone())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| f.filename.clone());
            row.set_title(&glib::markup_escape_text(&match num {
                Some(n) => format!("{n:02}  {title}"),
                None => title,
            }));
            let needs = imp.session.conversion_reason(f).is_some();
            let mut base = format!("{} {}", f.codec, f.quality_string());
            if needs {
                base.push_str(" · needs conversion");
            }
            let check = gtk::CheckButton::new();
            check.set_valign(gtk::Align::Center);
            row.add_prefix(&check);
            row.set_activatable_widget(Some(&check));
            tracks_group.add(&row);
            checks.borrow_mut().push(TrackCheck { check, row, base, needs, file: f.clone() });
        }
        page.add(&tracks_group);

        toolbar.set_content(Some(&page));
        dialog.set_child(Some(&toolbar));

        // Osvežavanje: procena, dugmad.
        let refresh = Rc::new(glib::clone!(
            #[strong]
            checks,
            #[strong]
            profile,
            #[weak]
            size_row,
            #[weak]
            convert,
            #[weak]
            toggle_all,
            move || {
                let checks = checks.borrow();
                let chosen: Vec<&AudioFile> =
                    checks.iter().filter(|t| t.check.is_active()).map(|t| &t.file).collect();
                let eligible = checks.iter().filter(|t| t.check.is_sensitive()).count();
                let n = chosen.len();
                // CUE numera: file_size je procena srazmerna trajanju.
                let input: u64 = chosen.iter().map(|f| f.file_size).sum();
                let output: u64 = chosen.iter().map(|f| estimate_output(f, profile.get())).sum();
                if n == 0 {
                    size_row.set_subtitle("No tracks selected");
                } else {
                    let change = if input > 0 {
                        let pct = (output as f64 / input as f64 - 1.0) * 100.0;
                        if pct <= 0.0 {
                            format!(" ({:.0} % smaller)", -pct)
                        } else {
                            format!(" ({:.0} % larger)", pct)
                        }
                    } else {
                        String::new()
                    };
                    size_row.set_subtitle(&format!(
                        "{} track{} · ~{}{}",
                        n,
                        if n == 1 { "" } else { "s" },
                        format_file_size(output),
                        change
                    ));
                }
                convert.set_sensitive(n > 0);
                toggle_all.set_sensitive(eligible > 0);
                toggle_all.set_label(if n == eligible { "Select None" } else { "Select All" });
            }
        ));

        // Promena formata: numere koje su već u njemu se isključuju (konverzija u
        // isto), ostale dobijaju podrazumevani izbor — one koje traže konverziju,
        // a ako takvih nema, sve.
        let apply_format = Rc::new(glib::clone!(
            #[strong]
            checks,
            #[strong]
            profile,
            #[strong]
            refresh,
            #[weak]
            format_row,
            move || {
                let p = profile.get();
                format_row.set_subtitle(p.format_hint());
                let checks = checks.borrow();
                let any_needs = checks.iter().any(|t| t.needs && !p.already_in(&t.file));
                for t in checks.iter() {
                    let already = p.already_in(&t.file);
                    t.check.set_sensitive(!already);
                    t.check.set_active(!already && (!any_needs || t.needs));
                    if already {
                        t.row.set_subtitle(&glib::markup_escape_text(&format!(
                            "{} · already {}",
                            t.base,
                            p.format_name()
                        )));
                    } else {
                        t.row.set_subtitle(&glib::markup_escape_text(&t.base));
                    }
                }
                drop(checks);
                refresh();
            }
        ));

        let start_idx = choices.iter().position(|p| *p == profile.get()).unwrap_or(0);
        format_row.set_selected(start_idx as u32);
        apply_format();

        // Drugi format → numere iznova (već u formatu / podrazumevani izbor); samo
        // drugi kvalitet → samo procena.
        format_row.connect_selected_notify(glib::clone!(
            #[strong]
            profile,
            #[strong]
            apply_format,
            #[strong]
            refresh,
            move |row| {
                let Some(p) = choices.get(row.selected() as usize).copied() else { return };
                let format_changed = !p.same_format(&profile.get());
                profile.set(p);
                if format_changed {
                    apply_format();
                } else {
                    refresh();
                }
            }
        ));

        for t in checks.borrow().iter() {
            let refresh = refresh.clone();
            t.check.connect_toggled(move |_| refresh());
        }
        toggle_all.connect_clicked(glib::clone!(
            #[strong]
            checks,
            move |_| {
                let checks = checks.borrow();
                let eligible = || checks.iter().filter(|t| t.check.is_sensitive());
                let all = eligible().all(|t| t.check.is_active());
                for t in eligible() {
                    t.check.set_active(!all);
                }
            }
        ));

        cancel.connect_clicked(glib::clone!(
            #[weak]
            dialog,
            move |_| {
                dialog.close();
            }
        ));
        convert.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[weak]
            dialog,
            #[strong]
            checks,
            #[strong]
            profile,
            move |_| {
                let chosen: Vec<AudioFile> = checks
                    .borrow()
                    .iter()
                    .filter(|t| t.check.is_active())
                    .map(|t| t.file.clone())
                    .collect();
                dialog.close();
                window.start_conversion(chosen, profile.get());
            }
        ));

        dialog.present(Some(self));
    }
}
