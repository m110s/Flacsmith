//! Convert… dijalog: format (profil), izbor numera, procena izlaza, brisanje originala.

use super::{format_file_size, FlacsmithWindow};
use crate::models::{AudioFile, ConversionProfile};
use crate::settings::AppSettings;
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const PROFILES: [ConversionProfile; 3] = [
    ConversionProfile::CdQualityFlac,
    ConversionProfile::StandardMp3,
    ConversionProfile::HighQualityOpus,
];

fn profile_title(p: ConversionProfile) -> &'static str {
    match p {
        ConversionProfile::CdQualityFlac => "CD Quality FLAC",
        ConversionProfile::StandardMp3 => "MP3",
        ConversionProfile::HighQualityOpus => "Opus",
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
        ConversionProfile::StandardMp3 => (secs * 40_000.0) as u64, // 320 kbps
        ConversionProfile::HighQualityOpus => (secs * 64_000.0) as u64, // 512 kbps
    }
}

impl FlacsmithWindow {
    pub(super) fn show_convert_dialog(&self) {
        let imp = self.imp();
        let files: Vec<AudioFile> = imp.session.files().clone();
        if files.is_empty() {
            return;
        }
        let profile = Rc::new(Cell::new(*imp.selected_profile.borrow()));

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

        // ── Format ──
        let format_group = adw::PreferencesGroup::new();
        format_group.set_title("Format");
        let mut group_leader: Option<gtk::CheckButton> = None;
        let mut profile_checks = Vec::new();
        for p in PROFILES {
            let row = adw::ActionRow::new();
            row.set_title(profile_title(p));
            row.set_subtitle(p.description());
            let check = gtk::CheckButton::new();
            check.set_valign(gtk::Align::Center);
            if let Some(leader) = &group_leader {
                check.set_group(Some(leader));
            } else {
                group_leader = Some(check.clone());
            }
            check.set_active(p == profile.get());
            row.add_prefix(&check);
            row.set_activatable_widget(Some(&check));
            format_group.add(&row);
            profile_checks.push((check, p));
        }
        page.add(&format_group);

        // ── Numere ──
        let tracks_group = adw::PreferencesGroup::new();
        tracks_group.set_title("Tracks");
        let toggle_all = gtk::Button::with_label("Select None");
        toggle_all.add_css_class("flat");
        toggle_all.set_valign(gtk::Align::Center);
        tracks_group.set_header_suffix(Some(&toggle_all));

        // Podrazumevano: numere koje traže konverziju; ako ih nema — sve.
        let reason = |f: &AudioFile| imp.session.conversion_reason(f);
        let any_needs = files.iter().any(|f| reason(f).is_some());
        let checks: Rc<RefCell<Vec<(gtk::CheckButton, AudioFile)>>> = Rc::default();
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
            let mut sub = format!("{} {}", f.codec, f.quality_string());
            if reason(f).is_some() {
                sub.push_str(" · needs conversion");
            }
            row.set_subtitle(&glib::markup_escape_text(&sub));
            let check = gtk::CheckButton::new();
            check.set_valign(gtk::Align::Center);
            check.set_active(!any_needs || reason(f).is_some());
            row.add_prefix(&check);
            row.set_activatable_widget(Some(&check));
            tracks_group.add(&row);
            checks.borrow_mut().push((check, f.clone()));
        }
        page.add(&tracks_group);

        // ── Izlaz ──
        let out_group = adw::PreferencesGroup::new();
        out_group.set_title("Output");
        out_group.set_description(Some(
            "Converted files are written to the album folder; the originals are moved to an “Original” folder next to them.",
        ));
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
                    checks.iter().filter(|(c, _)| c.is_active()).map(|(_, f)| f).collect();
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
                toggle_all.set_label(if n == checks.len() { "Select None" } else { "Select All" });
            }
        ));
        refresh();
        for (c, _) in checks.borrow().iter() {
            let refresh = refresh.clone();
            c.connect_toggled(move |_| refresh());
        }
        for (check, p) in profile_checks {
            let refresh = refresh.clone();
            let profile = profile.clone();
            check.connect_toggled(move |c| {
                if c.is_active() {
                    profile.set(p);
                    refresh();
                }
            });
        }
        toggle_all.connect_clicked(glib::clone!(
            #[strong]
            checks,
            move |_| {
                let checks = checks.borrow();
                let all = checks.iter().all(|(c, _)| c.is_active());
                for (c, _) in checks.iter() {
                    c.set_active(!all);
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
                    .filter(|(c, _)| c.is_active())
                    .map(|(_, f)| f.clone())
                    .collect();
                dialog.close();
                window.start_conversion(chosen, profile.get());
            }
        ));

        dialog.present(Some(self));
    }
}
