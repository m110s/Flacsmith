//! Convert… dijalog: format + kvalitet (jedan red), izbor numera, procena izlaza,
//! brisanje originala. Format u kome je ceo album već — ne nudi se.

use super::{format_file_size, FlacsmithWindow};
use crate::models::conversion_profile::FORMATS;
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

/// Prikaz izabrane vrednosti (`GtkDropDown` / `AdwComboRow`) stalne širine — širina
/// najdužeg od `texts` — da se red ne pomera kad se vrednost promeni. Lista koja se
/// otvara zadržava podrazumevani izgled (sa ✓).
fn fixed_width_value(widget: &impl IsA<glib::Object>, texts: &[&str], xalign: f32) {
    let obj = widget.upcast_ref::<glib::Object>();
    let default = obj.property::<Option<gtk::ListItemFactory>>("factory");
    obj.set_property("list-factory", default.as_ref());

    let texts: Vec<String> = texts.iter().map(|s| s.to_string()).collect();
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(move |_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else { return };
        let label = gtk::Label::new(None);
        label.set_xalign(xalign);
        let width = texts
            .iter()
            .map(|t| label.create_pango_layout(Some(t)).pixel_size().0)
            .max()
            .unwrap_or(0);
        label.set_size_request(width, -1);
        item.set_child(Some(&label));
    });
    factory.connect_bind(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else { return };
        let text = item
            .item()
            .and_downcast::<gtk::StringObject>()
            .map(|s| s.string().to_string())
            .unwrap_or_default();
        if let Some(label) = item.child().and_downcast::<gtk::Label>() {
            label.set_label(&text);
        }
    });
    obj.set_property("factory", Some(factory.upcast_ref::<gtk::ListItemFactory>()));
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

        // Format: AdwComboRow (ceo red otvara listu, izbor sa ✓); kvalitet je ravan
        // padajući meni desno od izabranog formata, u istom redu. Obe vrednosti imaju
        // stalnu širinu (najduži tekst), pa se ništa ne pomera pri promeni formata.
        let names: Vec<&str> = offered.iter().map(|p| p.format_name()).collect();
        let all_formats: Vec<&str> = FORMATS.iter().map(|p| p.format_name()).collect();
        let all_qualities: Vec<String> =
            FORMATS.iter().flat_map(|p| p.qualities()).map(|q| q.quality_name()).collect();
        let all_qualities: Vec<&str> = all_qualities.iter().map(String::as_str).collect();
        let format_row = adw::ComboRow::new();
        format_row.set_title("Format");
        format_row.set_model(Some(&gtk::StringList::new(&names)));
        fixed_width_value(&format_row, &all_formats, 1.0);
        let format_dd = format_row.clone();
        let quality_dd = gtk::DropDown::from_strings(&[]);
        quality_dd.set_valign(gtk::Align::Center);
        quality_dd.add_css_class("flat");
        quality_dd.add_css_class("combo-value");
        quality_dd.set_tooltip_text(Some("Quality"));
        fixed_width_value(&quality_dd, &all_qualities, 0.0);
        format_row.add_suffix(&quality_dd);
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

        // Padajući meni kvaliteta prati format (FLAC ima samo jedan kvalitet).
        let syncing = Rc::new(Cell::new(false));
        let fill_quality = glib::clone!(
            #[strong]
            profile,
            #[strong]
            syncing,
            #[weak]
            quality_dd,
            move || {
                let p = profile.get();
                let qualities = p.qualities();
                let labels: Vec<String> = qualities.iter().map(|q| q.quality_name()).collect();
                let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
                syncing.set(true);
                quality_dd.set_model(Some(&gtk::StringList::new(&labels)));
                let idx = qualities.iter().position(|q| *q == p).unwrap_or(0);
                quality_dd.set_selected(idx as u32);
                quality_dd.set_sensitive(qualities.len() > 1);
                syncing.set(false);
            }
        );

        let start_idx = offered.iter().position(|p| p.same_format(&profile.get())).unwrap_or(0);
        format_dd.set_selected(start_idx as u32);
        fill_quality();
        apply_format();

        format_dd.connect_selected_notify(glib::clone!(
            #[strong]
            profile,
            #[strong]
            apply_format,
            move |dd| {
                let Some(p) = offered.get(dd.selected() as usize).copied() else { return };
                if !p.same_format(&profile.get()) {
                    profile.set(p);
                    fill_quality();
                    apply_format();
                }
            }
        ));
        quality_dd.connect_selected_notify(glib::clone!(
            #[strong]
            profile,
            #[strong]
            refresh,
            move |dd| {
                if syncing.get() {
                    return;
                }
                if let Some(q) = profile.get().qualities().get(dd.selected() as usize) {
                    profile.set(*q);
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
