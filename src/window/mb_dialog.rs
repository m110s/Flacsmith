//! MusicBrainz… — pretraga, lista izdanja, pregled izdanja i Apply (logika uparivanja
//! je u `crate::mb_apply`). Sam dijalog se gradi u `dialogs.rs`.

use super::*;
use crate::models::AudioFile;
use gtk::subclass::prelude::*;
use gtk::{glib, prelude::*};
use libadwaita as adw;
use libadwaita::prelude::*;

impl FlacsmithWindow {
    /// Popuni Album/Artist polja iz učitanog albuma i očisti prethodne rezultate.
    pub(super) fn mb_prefill(&self) {
        let imp = self.imp();
        let op = match imp.online_panel.borrow().clone() {
            Some(p) => p,
            None => return,
        };
        self.mb_show_part(&op, true);
        self.mb_clear_results(&op);
        op.status_label.set_text("Enter album and artist, then Search.");
    }

    /// Očisti listu izdanja i izabrano izdanje (Apply neaktivan).
    fn mb_clear_results(&self, op: &imp::OnlineLookupPanel) {
        let imp = self.imp();
        while let Some(c) = op.results_list.first_child() {
            op.results_list.remove(&c);
        }
        imp.mb_results.borrow_mut().clear();
        imp.mb_detail.replace(None);
        op.apply_btn.set_sensitive(false);
    }

    /// Izabrani deo ("Your Album"); `None` kad dela nema ili je izabran ceo album.
    fn mb_selected_part(op: &imp::OnlineLookupPanel) -> Option<(usize, imp::MbPart)> {
        let row = op.part_combo.as_ref()?;
        let i = row.selected() as usize;
        op.parts.get(i).map(|p| (i, p.clone()))
    }

    /// Numere izabranog dela albuma ("Your Album"); ceo album kad izbora nema.
    pub(super) fn mb_scope_files(&self) -> Vec<AudioFile> {
        let op = self.imp().online_panel.borrow().clone();
        let ids = op.as_ref().and_then(Self::mb_selected_part).and_then(|(_, p)| p.ids);
        self.imp()
            .session
            .files()
            .iter()
            .filter(|f| ids.as_ref().is_none_or(|s| s.contains(&f.id)))
            .cloned()
            .collect()
    }

    /// Albumi dela "All Albums as Discs" redom kao u listi (numere svakog).
    pub(super) fn mb_albums_of(&self, part: &imp::MbPart) -> Vec<Vec<AudioFile>> {
        let session = &self.imp().session;
        let ids = part.ids.clone().unwrap_or_default();
        session
            .groups()
            .into_iter()
            .map(|g| session.files_of(g.id).into_iter().filter(|f| ids.contains(&f.id)).collect::<Vec<_>>())
            .filter(|a| !a.is_empty())
            .collect()
    }

    /// Izabran je "All Albums as Discs" → njegovi albumi.
    fn mb_selected_as_discs(&self) -> Option<Vec<Vec<AudioFile>>> {
        let op = self.imp().online_panel.borrow().clone()?;
        let (_, part) = Self::mb_selected_part(&op).filter(|(_, p)| p.as_discs)?;
        Some(self.mb_albums_of(&part))
    }

    /// Numere izabranog dela kako ih Apply vidi za ovo izdanje: "All Albums as Discs"
    /// → svaki album kao svoj disk izdanja (`None` = ne zna se koji album je koji
    /// disk); inače numere dela takve kakve su.
    fn mb_files_for(&self, detail: &crate::musicbrainz::MbReleaseDetail) -> Option<Vec<AudioFile>> {
        match self.mb_selected_as_discs() {
            Some(albums) => {
                let discs =
                    crate::mb_apply::albums_as_discs(&albums, &detail.release.disc_tracks, &detail.tracks)?;
                Some(crate::mb_apply::as_discs(&albums, &discs))
            }
            None => Some(self.mb_scope_files()),
        }
    }

    /// "Your Album" (izvođač · godina · N tracks) iz izabranog dela; `fill_search` =
    /// i polja pretrage (Album / Artist).
    fn mb_show_part(&self, op: &imp::OnlineLookupPanel, fill_search: bool) {
        let files = self.mb_scope_files();
        let Some(first) = files.first() else { return };
        if fill_search {
            let album = match self.mb_selected_as_discs() {
                Some(albums) => search_title_for_discs(&albums),
                None => {
                    let title = first.album.clone().unwrap_or_default();
                    if crate::models::disc_detect::album_disc_marker(&title).is_some() {
                        // "CD1 - The Original Album" je naziv diska, ne albuma: traži
                        // po svim diskovima albuma (zajednički naziv / folder).
                        let mut by_disc: Vec<Vec<AudioFile>> = Vec::new();
                        let files = self.imp().session.files_of(self.imp().session.group_of(first.id).unwrap_or(0));
                        for f in files {
                            match by_disc.iter_mut().find(|d| d[0].disc_number == f.disc_number) {
                                Some(d) => d.push(f),
                                None => by_disc.push(vec![f]),
                            }
                        }
                        Some(search_title_for_discs(&by_disc)).filter(|t| !t.is_empty()).unwrap_or(title)
                    } else {
                        title
                    }
                }
            };
            op.album_row.set_text(&album);
            op.artist_row.set_text(
                &first.album_artist.clone().or_else(|| first.artist.clone()).unwrap_or_default(),
            );
        }
        if let Some(r) = &op.ours_row {
            r.set_subtitle(&album_summary(&files));
        }
        // Više delova: podnaslov combo-a daje njegov izraz (`mb_part_combo`); ovde samo ✓
        // kad je izabrani deo već urađen.
        if let (Some(ok), Some((i, _))) = (&op.part_ok, Self::mb_selected_part(op)) {
            ok.set_visible(op.parts_done.borrow().get(i) == Some(&true));
        }
    }

    /// Promenjen deo ("Your Album"). Ručno: polja pretrage prate deo, a ✓ u izdanjima
    /// se računaju za njega (rezultati ostaju). Iz koda (`mb_part_programmatic`): samo
    /// podnaslov — pozivalac sam sređuje ostalo.
    pub(super) fn mb_part_changed(&self) {
        let Some(op) = self.imp().online_panel.borrow().clone() else { return };
        let manual = !self.imp().mb_part_programmatic.get();
        self.mb_show_part(&op, manual);
        if !manual {
            return;
        }
        if self.imp().mb_results.borrow().is_empty() {
            op.status_label.set_text("Enter album and artist, then Search.");
        } else {
            self.mb_render_results(&op);
        }
    }

    /// Izaberi deo iz koda (bez prepisivanja polja pretrage).
    fn mb_select_part(&self, op: &imp::OnlineLookupPanel, i: usize) {
        let Some(row) = &op.part_combo else { return };
        let imp = self.imp();
        imp.mb_part_programmatic.set(true);
        row.set_selected(i as u32);
        imp.mb_part_programmatic.set(false);
    }

    /// Otvoreno izdanje ne pripada izabranom delu (nijedan isti naslov numere), a
    /// pripada drugom, neurađenom → izaberi taj deo (vidljivo u "Your Album").
    /// Izabrano "All Discs" + izdanje od jednog diska → disk po naslovima.
    fn mb_auto_part(&self, detail: &crate::musicbrainz::MbReleaseDetail) {
        use crate::models::album_parts::title_hits;
        let Some(op) = self.imp().online_panel.borrow().clone() else { return };
        let Some((cur, cur_part)) = Self::mb_selected_part(&op) else { return };
        let titles: Vec<String> = detail.tracks.iter().map(|t| t.title.clone()).collect();
        let best = {
            let files = self.imp().session.files();
            let hits = |p: &imp::MbPart| {
                title_hits(
                    files.iter().filter(|f| p.ids.as_ref().is_none_or(|s| s.contains(&f.id))),
                    &titles,
                )
            };
            if cur_part.ids.is_none() || cur_part.as_discs {
                if detail.disc_count > 1 {
                    return;
                }
            } else if hits(&cur_part) > 0 {
                return;
            }
            let done = op.parts_done.borrow();
            op.parts
                .iter()
                .enumerate()
                .filter(|(i, p)| *i != cur && p.ids.is_some() && !p.as_discs && !done[*i])
                .map(|(i, p)| (hits(p), i))
                .filter(|(h, _)| *h > 0)
                .max_by_key(|(h, _)| *h)
                .map(|(_, i)| i)
        };
        if let Some(i) = best {
            self.mb_select_part(&op, i);
        }
    }

    /// Pokreni MusicBrainz pretragu u pozadinskom thread-u.
    pub(super) fn mb_search(&self) {
        let imp = self.imp();
        let op = match imp.online_panel.borrow().clone() {
            Some(p) => p,
            None => return,
        };
        let album = op.album_row.text().to_string();
        let artist = op.artist_row.text().to_string();
        if album.trim().is_empty() {
            op.status_label.set_text("Enter an album title to search.");
            return;
        }

        // Resetuj prethodno stanje.
        while let Some(c) = op.results_list.first_child() {
            op.results_list.remove(&c);
        }
        imp.mb_results.borrow_mut().clear();
        imp.mb_detail.replace(None);
        imp.mb_detail_cache.borrow_mut().clear();
        op.apply_btn.set_sensitive(false);
        op.status_label.set_text("Searching MusicBrainz…");
        op.search_btn.set_sensitive(false);

        let result = std::sync::Arc::new(std::sync::Mutex::new(None));
        let result2 = result.clone();
        std::thread::spawn(move || {
            let r = crate::musicbrainz::search_releases(&album, &artist, 25);
            *result2.lock().unwrap() = Some(r);
        });

        let win_weak = self.downgrade();
        glib::timeout_add_local(std::time::Duration::from_millis(100), move || {
            let done = result.lock().unwrap().take();
            match done {
                Some(r) => {
                    if let Some(win) = win_weak.upgrade() {
                        win.mb_on_search_done(r);
                    }
                    glib::ControlFlow::Break
                }
                None => glib::ControlFlow::Continue,
            }
        });
    }

    /// Obradi rezultat pretrage: popuni listu rezultata ili prikaži poruku.
    pub(super) fn mb_on_search_done(&self, result: Result<Vec<crate::musicbrainz::MbRelease>, String>) {
        let imp = self.imp();
        let op = match imp.online_panel.borrow().clone() {
            Some(p) => p,
            None => return,
        };
        op.search_btn.set_sensitive(true);
        match result {
            Err(e) => op.status_label.set_text(&e),
            Ok(list) if list.is_empty() => {
                op.status_label.set_text("No matching releases found.");
            }
            Ok(list) => {
                imp.mb_results.replace(list);
                self.mb_render_results(&op);
            }
        }
    }

    /// Lista izdanja iz `mb_results`; izdanja koja se slažu sa izabranim delom albuma
    /// (ceo deo ili jedan njegov disk) dobijaju ✓.
    fn mb_render_results(&self, op: &imp::OnlineLookupPanel) {
        use crate::musicbrainz::Fit;
        while let Some(c) = op.results_list.first_child() {
            op.results_list.remove(&c);
        }
        let list = self.imp().mb_results.borrow().clone();
        let groups = crate::mb_apply::disc_groups(&self.mb_scope_files());
        let ours: u32 = groups.values().sum();
        let as_discs = self.mb_selected_as_discs();
        // Zašto se izdanje slaže sa izabranim delom (✓ + tooltip); `None` = ne slaže se.
        let why_fits = |r: &crate::musicbrainz::MbRelease| -> Option<String> {
            if let Some(albums) = &as_discs {
                // Svaki album = jedan disk izdanja, sa istim brojem numera.
                let discs = crate::mb_apply::albums_as_discs(albums, &r.disc_tracks, &[])?;
                let same = albums
                    .iter()
                    .zip(&discs)
                    .all(|(a, d)| r.disc_tracks.get(*d as usize - 1).is_some_and(|n| *n as usize == a.len()));
                return same.then(|| {
                    format!("Each of your {} albums is a disc of this release (same number of tracks)", albums.len())
                });
            }
            match r.fit(&groups) {
                Fit::Whole => Some("Same number of tracks as your album".to_string()),
                Fit::Disc(d) => Some(format!(
                    "Disc {d} of this release has the same number of tracks as your album"
                )),
                Fit::DiscUnknown => Some(format!(
                    "A disc of this release has {ours} tracks — set the disc number in Edit Album so the right one is used"
                )),
                Fit::No => None,
            }
        };
        let matching = list.iter().filter(|r| why_fits(r).is_some()).count();
        op.status_label.set_text(&match &as_discs {
            Some(albums) => format!(
                "{} release{} · {} have your {} albums as discs ({} tracks) ✓. Double-click to preview.",
                list.len(),
                if list.len() == 1 { "" } else { "s" },
                matching,
                albums.len(),
                ours
            ),
            None => format!(
                "{} release{} · {} match your album ({} tracks) ✓. Double-click to preview.",
                list.len(),
                if list.len() == 1 { "" } else { "s" },
                matching,
                ours
            ),
        });
        for (i, r) in list.iter().enumerate() {
            let row = adw::ActionRow::new();
            row.set_title(&glib::markup_escape_text(&r.title));
            row.set_subtitle(&glib::markup_escape_text(&r.summary()));
            row.set_activatable(true);
            let why = why_fits(r);
            if let Some(why) = why {
                let ok = gtk::Image::from_icon_name("object-select-symbolic");
                ok.add_css_class("success");
                ok.set_tooltip_text(Some(&why));
                row.add_suffix(&ok);
            }

            // Suffix: dugme za pregled svih tagova izdanja (popup).
            let preview_btn = gtk::Button::from_icon_name("view-reveal-symbolic");
            preview_btn.set_valign(gtk::Align::Center);
            preview_btn.add_css_class("flat");
            preview_btn.set_tooltip_text(Some("Preview all tags"));
            preview_btn.connect_clicked(glib::clone!(
                #[weak(rename_to = window)]
                self,
                move |_| { window.mb_open(i); }
            ));
            row.add_suffix(&preview_btn);

            op.results_list.append(&row);
        }
    }

    /// Korisnik izabrao izdanje → preuzmi detalje (numere) u pozadini.
    /// Selektuj album u listi i otvori njegov preview (dupli klik ILI Preview dugme).
    /// Oba postupka daju isti rezultat: selekcija ostaje + učitavanje + preview.
    pub(super) fn mb_open(&self, index: usize) {
        let imp = self.imp();
        if let Some(op) = imp.online_panel.borrow().clone() {
            if let Some(row) = op.results_list.row_at_index(index as i32) {
                op.results_list.select_row(Some(&row));
            }
        }
        self.mb_show_preview(index);
    }

    /// Obradi preuzeto izdanje: keširaj detalje i omogući Apply.
    pub(super) fn mb_on_detail_done(&self, result: Result<crate::musicbrainz::MbReleaseDetail, String>) {
        let imp = self.imp();
        let op = match imp.online_panel.borrow().clone() {
            Some(p) => p,
            None => return,
        };
        match result {
            Err(e) => {
                op.status_label.set_text(&e);
                imp.mb_detail.replace(None);
                op.apply_btn.set_sensitive(false);
            }
            Ok(detail) => {
                self.mb_auto_part(&detail);
                let n = detail.tracks.len();
                op.status_label.set_text(&format!(
                    "Loaded “{}” — {} tracks. Apply to fill tags.",
                    detail.release.title, n
                ));
                imp.mb_detail.replace(Some(detail));
                op.apply_btn.set_sensitive(true);
            }
        }
    }

    /// Primeni keširano izdanje na učitane fajlove (album-level + naslovi po numeri).
    pub(super) fn mb_apply(&self) {
        let imp = self.imp();
        let op = match imp.online_panel.borrow().clone() {
            Some(p) => p,
            None => return,
        };
        let detail = match imp.mb_detail.borrow().clone() {
            Some(d) => d,
            None => return,
        };
        let only_empty = op.only_empty_switch.is_active();
        let set_titles = op.titles_switch.is_active();
        let selected = Self::mb_selected_part(&op);

        // Izdanje od jednog diska ne ide preko više diskova odjednom (svi bi dobili
        // iste naslove) — mora se izabrati disk.
        let as_discs = selected.as_ref().is_some_and(|(_, p)| p.as_discs);
        if detail.disc_count <= 1 && selected.as_ref().is_some_and(|(_, p)| p.ids.is_none() || p.as_discs) {
            let toast = adw::Toast::new(if as_discs {
                "This release is a single disc — choose one of your albums in “Your Album”"
            } else {
                "This release is a single disc — choose which disc it is for in “Your Album”"
            });
            toast.set_timeout(6);
            imp.toast_overlay.add_toast(toast);
            return;
        }

        // Numere izabranog dela (ostale se ne diraju); "All Albums as Discs": svaki
        // album sa brojem svog diska u izdanju.
        let Some(prepared) = self.mb_files_for(&detail) else {
            let toast = adw::Toast::new(
                "Can’t tell which of your albums is which disc of this release — set disc numbers in Edit Album",
            );
            toast.set_timeout(8);
            imp.toast_overlay.add_toast(toast);
            return;
        };
        let scope: std::collections::HashSet<u64> = prepared.iter().map(|f| f.id).collect();
        let merge: std::collections::HashSet<u32> = if as_discs {
            scope.iter().filter_map(|id| imp.session.group_of(*id)).collect()
        } else {
            Default::default()
        };
        let outcome = imp.session.edit(|files| {
            let mut sub = prepared;
            let o = crate::mb_apply::apply_release(&mut sub, &detail, only_empty, set_titles);
            for s in sub {
                if let Some(f) = files.iter_mut().find(|f| f.id == s.id) {
                    *f = s;
                }
            }
            o
        });
        let (changed, unknown_disc) = (outcome.changed, outcome.unknown_disc);
        // Albumi su bili diskovi jednog izdanja → od sada jedan album (zaglavlja
        // "Disc N", jedan omot, alati na celom).
        if merge.len() > 1 {
            imp.session.merge_groups(&merge);
        }

        // Više delova: ✓ za ovaj, pa sledeći neurađeni (polja pretrage za njega,
        // rezultati očišćeni — čeka Search). Poslednji / ceo album / svi albumi kao
        // diskovi → zatvori.
        let next = selected.and_then(|(cur, part)| {
            let mut done = op.parts_done.borrow_mut();
            done[cur] = true;
            if part.ids.is_none() || part.as_discs {
                return None;
            }
            (0..op.parts.len())
                .find(|i| op.parts[*i].ids.is_some() && !op.parts[*i].as_discs && !done[*i])
                .map(|i| (cur, i))
        });
        match next {
            None => {
                op.dialog.close();
            }
            Some((cur, i)) => {
                // Poseban album nosi novi naziv (iz izdanja), disk ostaje "Disc N".
                if op.parts[cur].is_album {
                    if let Some(album) = self.mb_scope_files().first().and_then(|f| f.album.clone()) {
                        op.parts[cur].label.replace(album);
                    }
                }
                if let Some(row) = &op.part_combo {
                    if let Some(model) = row.model().and_downcast::<gtk::StringList>() {
                        // Nova stavka → iscrta se iznova (✓, naziv).
                        let label = op.parts[cur].label.borrow().clone();
                        imp.mb_part_programmatic.set(true);
                        model.splice(cur as u32, 1, &[label.as_str()]);
                        imp.mb_part_programmatic.set(false);
                    }
                }
                self.mb_select_part(&op, i);
                self.mb_show_part(&op, true);
                self.mb_clear_results(&op);
                op.status_label.set_text(&format!(
                    "Now “{}” — adjust the search if needed, then Search.",
                    op.parts[i].label.borrow()
                ));
                // Primenjeno ostaje (nesačuvana izmena) — Cancel više nije "odustani".
                op.cancel_btn.set_label("_Close");
                op.album_row.grab_focus();
            }
        }
        if unknown_disc > 0 {
            // Izdanje ima više diskova, a za ove numere ne znamo koji je njihov.
            let toast = adw::Toast::new(&format!(
                "Titles not filled for {} track{} — disc number unknown. Set it in Edit Album, then apply again.",
                unknown_disc,
                if unknown_disc == 1 { "" } else { "s" }
            ));
            toast.set_timeout(8);
            self.imp().toast_overlay.add_toast(toast);
        } else if changed == 0 {
            // Bez izmena — reci zašto, umesto "Filled tags for 0 tracks".
            let toast = adw::Toast::new(if only_empty {
                "No tags changed — the album is already tagged (turn off “Only Fill Empty Tags” to replace)"
            } else {
                "No tags changed — the album already has these tags"
            });
            toast.set_timeout(6);
            self.imp().toast_overlay.add_toast(toast);
        }
    }

    /// Preuzmi detalje izabranog izdanja, keširaj ih (mb_detail + Apply) i otvori preview.
    /// Jedan mrežni poziv pokriva i selekciju (za Apply) i preview dijalog.
    pub(super) fn mb_show_preview(&self, index: usize) {
        let imp = self.imp();
        let op = match imp.online_panel.borrow().clone() {
            Some(p) => p,
            None => return,
        };
        let mbid = match imp.mb_results.borrow().get(index) {
            Some(r) => r.id.clone(),
            None => return,
        };

        // Keš pogodak → instant, bez mreže.
        if let Some(detail) = imp.mb_detail_cache.borrow().get(&mbid).cloned() {
            self.mb_on_detail_done(Ok(detail.clone()));
            self.mb_auto_part(&detail);
            self.mb_present_dialog(detail);
            return;
        }

        op.status_label.set_text("Loading tracks…");
        op.apply_btn.set_sensitive(false);

        let result = std::sync::Arc::new(std::sync::Mutex::new(None));
        let result2 = result.clone();
        std::thread::spawn(move || {
            *result2.lock().unwrap() = Some(crate::musicbrainz::fetch_release(&mbid));
        });

        let win_weak = self.downgrade();
        glib::timeout_add_local(std::time::Duration::from_millis(100), move || {
            let done = result.lock().unwrap().take();
            match done {
                Some(r) => {
                    if let Some(win) = win_weak.upgrade() {
                        // Keširaj uspešan rezultat za sledeće otvaranje.
                        if let Ok(detail) = &r {
                            win.imp()
                                .mb_detail_cache
                                .borrow_mut()
                                .insert(detail.release.id.clone(), detail.clone());
                        }
                        // Stanje (mb_detail + Apply + status), pa otvori dijalog ako je OK.
                        win.mb_on_detail_done(r.clone());
                        if let Ok(detail) = r {
                            win.mb_present_dialog(detail);
                        }
                    }
                    glib::ControlFlow::Break
                }
                None => glib::ControlFlow::Continue,
            }
        });
    }

    /// Sagradi i prikaži AdwDialog sa side-by-side poređenjem (MusicBrainz vs lokalni).
    pub(super) fn mb_present_dialog(&self, detail: crate::musicbrainz::MbReleaseDetail) {

        let dialog = adw::Dialog::new();
        dialog.set_title(&detail.release.title);
        // Jedini širi dijalog: dve kolone (MusicBrainz | vaši fajlovi) — šira
        // od ostalih koliko prozor dozvoljava, iste visine.
        let (_, h) = self.dialog_size();
        dialog.set_content_width((self.width() - 48).clamp(640, 960));
        dialog.set_content_height(h);

        // Close (nazad na listu izdanja) levo, Apply (ovo izdanje) desno.
        let tv = adw::ToolbarView::new();
        let header = adw::HeaderBar::new();
        header.set_show_start_title_buttons(false);
        header.set_show_end_title_buttons(false);
        header.set_title_widget(Some(&adw::WindowTitle::new(
            &detail.release.title,
            &detail.release.artist,
        )));
        let close_btn = gtk::Button::with_mnemonic("_Close");
        let apply_btn = gtk::Button::with_mnemonic("_Apply");
        apply_btn.add_css_class("suggested-action");
        apply_btn.set_tooltip_text(Some("Fill the album's tags from this release"));
        header.pack_start(&close_btn);
        header.pack_end(&apply_btn);
        tv.add_top_bar(&header);
        close_btn.connect_clicked(glib::clone!(
            #[weak]
            dialog,
            move |_| {
                dialog.close();
            }
        ));
        // Apply: baš ovo izdanje → pending izmene; zatvara pregled i MusicBrainz dijalog.
        let applied = detail.clone();
        apply_btn.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[weak]
            dialog,
            move |_| {
                window.imp().mb_detail.replace(Some(applied.clone()));
                dialog.close();
                window.mb_apply();
            }
        ));

        let body = gtk::Box::new(gtk::Orientation::Vertical, 10);
        body.set_margin_top(16);
        body.set_margin_bottom(16);
        body.set_margin_start(16);
        body.set_margin_end(16);

        // Kompaktan "Release" blok — ključne info o izdanju (bold ključevi, wrap).
        let rel_head = gtk::Label::new(Some("Release"));
        rel_head.set_halign(gtk::Align::Start);
        rel_head.add_css_class("heading");
        body.append(&rel_head);

        let mut rel_parts: Vec<String> = Vec::new();
        let esc = |s: &str| glib::markup_escape_text(s).to_string();
        if let Some(y) = detail.release.year() {
            rel_parts.push(format!("<b>Year:</b> {}", esc(&y)));
        }
        if let Some(d) = &detail.release.date {
            rel_parts.push(format!("<b>Date:</b> {}", esc(d)));
        }
        if let Some(c) = &detail.release.country {
            rel_parts.push(format!("<b>Country:</b> {}", esc(c)));
        }
        if let Some(l) = &detail.release.label {
            rel_parts.push(format!("<b>Label:</b> {}", esc(l)));
        }
        if detail.disc_count > 1 {
            rel_parts.push(format!("<b>Discs:</b> {}", detail.disc_count));
        }
        if !rel_parts.is_empty() {
            let rel = gtk::Label::new(None);
            rel.set_use_markup(true);
            rel.set_markup(&rel_parts.join("      "));
            rel.set_halign(gtk::Align::Start);
            rel.set_xalign(0.0);
            rel.set_wrap(true);
            body.append(&rel);
        }

        // Podaci za poređenje.
        let multi = detail.disc_count > 1;
        let mb_rows: Vec<(String, String)> = detail
            .tracks
            .iter()
            .map(|t| {
                let num = if multi {
                    format!("{}-{:02}", t.disc, t.position)
                } else {
                    format!("{:02}", t.position)
                };
                (num, t.title.clone())
            })
            .collect();
        // Naše numere: izabrani deo ("Your Album"), isto kao Apply ("All Albums as
        // Discs": album po disk; ne zna se koji je koji → po postojećim brojevima).
        let as_discs = self.mb_selected_as_discs();
        let prepared = self.mb_files_for(&detail);
        if let Some(albums) = &as_discs {
            let text = match &prepared {
                Some(files) => {
                    let names: Vec<String> = albums
                        .iter()
                        .map(|a| {
                            let disc = files
                                .iter()
                                .find(|f| f.id == a[0].id)
                                .and_then(|f| f.disc_number)
                                .unwrap_or(0);
                            let name = a[0].album.clone().filter(|s| !s.trim().is_empty());
                            format!(
                                "“{}” → disc {disc}",
                                esc(&name.unwrap_or_else(|| "Unknown Album".into()))
                            )
                        })
                        .collect();
                    format!("<b>Your albums as discs:</b> {}", names.join("    ·    "))
                }
                None => "<b>Your albums as discs:</b> can’t tell which album is which disc — \
                         set disc numbers in Edit Album"
                    .to_string(),
            };
            let l = gtk::Label::new(None);
            l.set_use_markup(true);
            l.set_markup(&text);
            l.set_halign(gtk::Align::Start);
            l.set_xalign(0.0);
            l.set_wrap(true);
            l.add_css_class(if prepared.is_some() { "count-ok" } else { "count-warn" });
            body.append(&l);
        }
        let scope = prepared.unwrap_or_else(|| self.mb_scope_files());
        let locals: Vec<(String, Option<String>)> =
            scope.iter().map(|f| (f.filename.clone(), f.title.clone())).collect();
        // Redovi poređenja: MB numera ↔ naša numera po ISTOM pravilu kao Apply (disk +
        // broj numere), ne po redosledu. Naše neuparene numere idu na kraj.
        let pairs: Vec<(Option<usize>, Option<usize>)> = {
            let matches = crate::mb_apply::match_tracks(&scope, &detail);
            let mut v: Vec<(Option<usize>, Option<usize>)> = (0..mb_rows.len())
                .map(|k| (Some(k), matches.iter().position(|m| *m == Some(k))))
                .collect();
            v.extend(
                (0..locals.len())
                    .filter(|i| matches[*i].is_none())
                    .map(|i| (None, Some(i))),
            );
            v
        };

        let mb_count = mb_rows.len();
        let local_count = locals.len();

        // Red sa brojevima numera (zeleno ako se slaže, narandžasto ako ne). Više
        // diskova: i naš album od jednog diska se slaže sa svojim diskom izdanja.
        use crate::musicbrainz::Fit;
        let count = gtk::Label::new(None);
        count.set_halign(gtk::Align::Start);
        count.set_use_markup(true);
        count.set_wrap(true);
        count.set_xalign(0.0);
        let fit = detail.release.fit(&crate::mb_apply::disc_groups(&scope));
        let counts_match = matches!(fit, Fit::Whole | Fit::Disc(_));
        let mb_part = if multi {
            format!("<b>{}</b> tracks on {} discs", mb_count, detail.disc_count)
        } else {
            format!("<b>{}</b> tracks", mb_count)
        };
        let note = match fit {
            Fit::Whole => String::new(),
            Fit::Disc(d) => format!("    —  matches disc {d}; only disc {d} will be filled"),
            Fit::DiscUnknown => "    —  a disc matches, but your tracks have no disc number; \
                                 set it in Edit Album"
                .to_string(),
            Fit::No => "    —  counts differ".to_string(),
        };
        count.set_markup(&format!(
            "MusicBrainz: {}    ·    Your files: <b>{}</b> tracks{}",
            mb_part, local_count, note
        ));
        count.add_css_class(if counts_match { "count-ok" } else { "count-warn" });
        body.append(&count);

        // Zaglavlje kolona + toggle (Filenames / Tags).
        let mode_btn = gtk::Button::with_label("Show tags");
        mode_btn.add_css_class("flat");
        mode_btn.set_valign(gtk::Align::Center);

        // Zaglavlje: dve homogene polovine (fiksno 50/50) — levo MB, desno originali.
        let head = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        head.set_homogeneous(true);
        head.set_margin_top(4);
        head.set_margin_start(12);
        head.set_margin_end(12);

        let head_left = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let hnum = gtk::Label::new(Some("#"));
        hnum.set_width_chars(3);
        hnum.set_xalign(0.0);
        hnum.add_css_class("heading");
        let hmb = gtk::Label::new(Some(&format!("MusicBrainz ({})", mb_count)));
        hmb.set_xalign(0.0);
        hmb.set_hexpand(true);
        hmb.add_css_class("heading");
        head_left.append(&hnum);
        head_left.append(&hmb);

        let head_right = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let hloc_lbl = gtk::Label::new(Some(&format!("Your files ({})", local_count)));
        hloc_lbl.set_xalign(0.0);
        hloc_lbl.set_hexpand(true);
        hloc_lbl.add_css_class("heading");
        head_right.append(&hloc_lbl);
        head_right.append(&mode_btn);

        head.append(&head_left);
        head.append(&head_right);
        body.append(&head);

        // Lista poređenja u card frame-u (uniformno).
        let list = gtk::ListBox::new();
        list.set_selection_mode(gtk::SelectionMode::None);
        list.set_show_separators(true);
        let scroll = gtk::ScrolledWindow::new();
        scroll.set_hscrollbar_policy(gtk::PolicyType::Never);
        scroll.set_vexpand(true);
        scroll.set_child(Some(&list));
        let frame = gtk::Frame::new(None);
        frame.set_vexpand(true);
        frame.add_css_class("card");
        frame.add_css_class("view");
        frame.set_child(Some(&scroll));
        body.append(&frame);

        // Builder redova — poziva se inicijalno i na toggle.
        let rebuild = std::rc::Rc::new({
            let list = list.clone();
            move |show_tags: bool| {
                while let Some(c) = list.first_child() {
                    list.remove(&c);
                }
                for (mb_i, local_i) in pairs.iter().copied() {
                    let mb_row = mb_i.and_then(|k| mb_rows.get(k));
                    let num = mb_row.map(|(num, _)| num.clone()).unwrap_or_else(|| "—".into());
                    let (mb_title, mb_present) = match mb_row {
                        Some((_, t)) => (t.clone(), true),
                        None => ("—".to_string(), false),
                    };
                    let (local, local_present) = match local_i.and_then(|i| locals.get(i)) {
                        Some((fname, title)) => {
                            let v = if show_tags {
                                title
                                    .clone()
                                    .filter(|s| !s.trim().is_empty())
                                    .unwrap_or_else(|| "(no title)".to_string())
                            } else {
                                fname.clone()
                            };
                            (v, true)
                        }
                        None => ("—".to_string(), false),
                    };

                    // Dve homogene polovine (fiksno 50/50): levo broj+MB, desno original.
                    let row_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
                    row_box.set_homogeneous(true);
                    row_box.set_margin_top(6);
                    row_box.set_margin_bottom(6);
                    row_box.set_margin_start(12);
                    row_box.set_margin_end(12);

                    let left = gtk::Box::new(gtk::Orientation::Horizontal, 12);
                    let lnum = gtk::Label::new(Some(&num));
                    lnum.set_width_chars(3);
                    lnum.set_xalign(0.0);
                    lnum.add_css_class("dim-label");
                    let lmb = gtk::Label::new(Some(&mb_title));
                    lmb.set_xalign(0.0);
                    lmb.set_hexpand(true);
                    lmb.set_ellipsize(gtk::pango::EllipsizeMode::End);
                    if !mb_present {
                        lmb.add_css_class("dim-label");
                    }
                    left.append(&lnum);
                    left.append(&lmb);

                    let right = gtk::Box::new(gtk::Orientation::Horizontal, 0);
                    let lloc = gtk::Label::new(Some(&local));
                    lloc.set_xalign(0.0);
                    lloc.set_hexpand(true);
                    lloc.set_ellipsize(gtk::pango::EllipsizeMode::End);
                    if !local_present {
                        lloc.add_css_class("dim-label");
                    }
                    right.append(&lloc);

                    row_box.append(&left);
                    row_box.append(&right);

                    let row = gtk::ListBoxRow::new();
                    row.set_selectable(false);
                    row.set_activatable(false);
                    row.set_child(Some(&row_box));
                    list.append(&row);
                }
            }
        });
        rebuild(false);

        // Toggle Filenames ↔ Tags.
        let show_tags = std::rc::Rc::new(std::cell::Cell::new(false));
        mode_btn.connect_clicked(glib::clone!(
            #[strong]
            show_tags,
            #[strong]
            rebuild,
            #[weak]
            mode_btn,
            move |_| {
                let v = !show_tags.get();
                show_tags.set(v);
                rebuild(v);
                mode_btn.set_label(if v { "Show filenames" } else { "Show tags" });
            }
        ));

        tv.set_content(Some(&body));
        dialog.set_child(Some(&tv));

        dialog.present(Some(self));
    }
}

/// "Your Album" za "All Albums as Discs": "2 albums → discs of one release · 27 tracks".
pub(super) fn albums_summary(albums: &[Vec<AudioFile>]) -> String {
    let tracks: usize = albums.iter().map(Vec::len).sum();
    format!("{} albums → discs of one release · {tracks} tracks", albums.len())
}

/// Naziv za pretragu kad su albumi diskovi jednog izdanja: naziv bez oznake diska
/// ako je svima isti ("Layla CD1" / "Layla CD2" → "Layla"), zajednički početak, pa
/// naziv iz foldera albuma ("(2020) Artist - Album [Deluxe] [FLAC]" → "Album"),
/// inače naziv prvog albuma bez oznake diska.
fn search_title_for_discs(albums: &[Vec<AudioFile>]) -> String {
    use crate::models::audio_file::{album_key, fold_artist_name};
    use crate::models::disc_detect::album_disc_marker;
    let titles: Vec<String> = albums
        .iter()
        .filter_map(|a| a.first())
        .map(|f| {
            let t = f.album.clone().unwrap_or_default();
            album_disc_marker(&t).map(|(_, rest)| rest).unwrap_or(t)
        })
        .collect();
    let Some(first) = titles.first().cloned() else { return String::new() };
    if titles.iter().all(|t| fold_artist_name(t) == fold_artist_name(&first)) && !first.trim().is_empty() {
        return first;
    }
    // Zajednički početak po rečima.
    let words: Vec<Vec<&str>> = titles.iter().map(|t| t.split_whitespace().collect()).collect();
    let common: Vec<&str> = (0..words.iter().map(Vec::len).min().unwrap_or(0))
        .take_while(|i| words.iter().all(|w| w[*i].eq_ignore_ascii_case(words[0][*i])))
        .map(|i| words[0][i])
        .collect();
    let common = common.join(" ");
    let common = common.trim_matches(|c: char| !c.is_alphanumeric());
    if common.chars().count() >= 3 {
        return common.to_string();
    }
    // Folder albuma "(godina) Izvođač - Album [oznake]".
    let artist = albums
        .first()
        .and_then(|a| a.first())
        .and_then(|f| f.album_artist.clone().or_else(|| f.artist.clone()))
        .unwrap_or_default();
    if let Some(dir) = albums.first().and_then(|a| a.first()).map(|f| album_key(&f.path)) {
        let name = dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let mut clean = String::new();
        let mut depth = 0;
        for c in name.chars() {
            match c {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth = (depth - 1).max(0),
                c if depth == 0 => clean.push(c),
                _ => {}
            }
        }
        let parts: Vec<&str> = clean.split(" - ").map(str::trim).filter(|s| !s.is_empty()).collect();
        let title = match parts.as_slice() {
            [a, rest @ ..] if !rest.is_empty() && fold_artist_name(a) == fold_artist_name(&artist) => {
                Some(rest.join(" - "))
            }
            [_, b] => Some(b.to_string()),
            _ => None,
        };
        if let Some(t) = title.filter(|t| t.chars().count() >= 2) {
            return t;
        }
    }
    first
}

/// "Your Album": "naslov · izvođač · godina · N tracks [· D discs]".
pub(super) fn album_summary(files: &[AudioFile]) -> String {
    let Some(first) = files.first() else { return String::new() };
    let nonempty = |o: &Option<String>| o.clone().filter(|s| !s.trim().is_empty());
    let mut sub: Vec<String> = Vec::new();
    sub.push(nonempty(&first.album).unwrap_or_else(|| "Unknown Album".into()));
    sub.extend(nonempty(&first.album_artist).or_else(|| nonempty(&first.artist)));
    sub.extend(nonempty(&first.year));
    sub.push(format!("{} tracks", files.len()));
    let discs: std::collections::BTreeSet<u32> =
        files.iter().map(|f| f.disc_number.unwrap_or(1)).collect();
    if discs.len() > 1 {
        sub.push(format!("{} discs", discs.len()));
    }
    sub.join(" · ")
}
