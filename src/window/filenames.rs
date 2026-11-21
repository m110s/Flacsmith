//! Tags from Filenames… — pregled i primena plana iz imena fajlova (logika parsiranja
//! je u `crate::filename_tags`). Sam dijalog se gradi u `dialogs.rs`.

use super::*;
use crate::models::AudioFile;
use gtk::subclass::prelude::*;
use gtk::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;

impl FlacsmithWindow {
    /// Tags from Filenames: pregled = tačno ono što će Apply uraditi (`plan_from_filenames`),
    /// sažetak iznad liste, Apply aktivan samo kad ima stvarnih izmena.
    pub(super) fn update_lookup_preview(&self) {
        let imp = self.imp();
        let Some(lp) = imp.lookup_panel.borrow().clone() else {
            return;
        };
        let only_empty = lp.only_empty_switch.is_active();
        let pattern = lookup_selected_pattern(&lp);
        let plans = plan_from_filenames(&lookup_files(&lp, &imp.session.files()), &pattern, only_empty);

        while let Some(child) = lp.preview_list.first_child() {
            lp.preview_list.remove(&child);
        }
        for plan in &plans {
            let row = adw::ActionRow::new();
            row.set_use_markup(false);
            row.set_title(&plan.filename);
            if !plan.changes.is_empty() {
                row.set_subtitle(&plan.changes.join(" · "));
            } else if !plan.blocked.is_empty() {
                row.set_subtitle(&format!(
                    "Kept — already tagged ({})",
                    plan.blocked.join(" · ")
                ));
                row.add_css_class("dim-label");
            } else {
                row.set_subtitle("No changes");
                row.add_css_class("dim-label");
            }
            lp.preview_list.append(&row);
        }

        let changing = plans.iter().filter(|p| !p.changes.is_empty()).count();
        let kept = plans
            .iter()
            .filter(|p| p.changes.is_empty() && !p.blocked.is_empty())
            .count();
        let tracks = |n: usize| format!("{n} track{}", if n == 1 { "" } else { "s" });
        let status = if changing > 0 {
            let mut t = format!("{} will change", tracks(changing));
            if kept > 0 {
                t.push_str(&format!(" · {} kept because already tagged", tracks(kept)));
            }
            t
        } else if kept > 0 {
            format!(
                "Nothing to change — {} already tagged. Turn off “Only Fill Empty Tags” to replace their tags.",
                tracks(kept)
            )
        } else {
            "Nothing to change — the file names already match the tags, or don't fit this pattern."
                .to_string()
        };
        lp.status_label.set_text(&status);
        lp.apply_btn.set_sensitive(changing > 0);
    }

    /// Primeni plan iz imena fajlova (pending do Save).
    pub(super) fn apply_lookup_from_filenames(&self) {
        let imp = self.imp();
        let Some(lp) = imp.lookup_panel.borrow().clone() else {
            return;
        };
        let only_empty = lp.only_empty_switch.is_active();
        let pattern = lookup_selected_pattern(&lp);
        let plans = plan_from_filenames(&lookup_files(&lp, &imp.session.files()), &pattern, only_empty);
        let changed = plans.iter().filter(|p| !p.changes.is_empty()).count();
        if changed > 0 {
            imp.session.edit(|files| {
                for plan in &plans {
                    if let Some(f) = files.iter_mut().find(|f| f.id == plan.id) {
                        let set = &plan.set;
                        if set.disc_number.is_some() {
                            f.disc_number = set.disc_number;
                        }
                        if set.track_number.is_some() {
                            f.track_number = set.track_number;
                        }
                        if set.artist.is_some() {
                            f.artist = set.artist.clone();
                        }
                        if set.title.is_some() {
                            f.title = set.title.clone();
                        }
                    }
                }
            });
        }
        lp.dialog.close();
    }
}

/// Vrati izabrani string iz combo-a paterna (ili "Auto-detect" ako nije postavljen).
/// Numere na koje se odnosi Tags from Filenames: sve, ili samo izabrani disk.
pub(super) fn lookup_files(lp: &imp::LookupPanel, files: &[AudioFile]) -> Vec<AudioFile> {
    let part = selected_part(lp.part_combo.as_ref());
    files.iter().filter(|f| part.contains(f)).cloned().collect()
}

pub(super) fn lookup_selected_pattern(lp: &imp::LookupPanel) -> String {
    lp.pattern_combo
        .selected_item()
        .and_then(|o| o.downcast::<gtk::StringObject>().ok())
        .map(|s| s.string().to_string())
        .unwrap_or_else(|| "Auto-detect".to_string())
}

/// Izabrani deo albuma u combo redu (`Part::All` kad reda nema).
pub(super) fn selected_part(
    combo: Option<&(adw::ComboRow, Vec<crate::models::album_parts::Part>)>,
) -> crate::models::album_parts::Part {
    combo
        .and_then(|(row, parts)| parts.get(row.selected() as usize).cloned())
        .unwrap_or(crate::models::album_parts::Part::All)
}
