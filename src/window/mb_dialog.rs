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
        self.mb_show_part(&op);

        while let Some(c) = op.results_list.first_child() {
            op.results_list.remove(&c);
        }
        imp.mb_results.borrow_mut().clear();
        imp.mb_detail.replace(None);
        op.apply_btn.set_sensitive(false);
        op.status_label.set_text("Enter album and artist, then Search.");
    }

    /// Numere izabranog dela albuma ("Apply To"); ceo album kad izbora nema.
    pub(super) fn mb_scope_files(&self) -> Vec<AudioFile> {
        let op = self.imp().online_panel.borrow().clone();
        let part = super::filenames::selected_part(op.as_ref().and_then(|o| o.part_combo.as_ref()));
        self.imp().session.files().iter().filter(|f| part.contains(f)).cloned().collect()
    }

    /// Album / izvođač za pretragu i "Your Album" iz izabranog dela.
    fn mb_show_part(&self, op: &imp::OnlineLookupPanel) {
        let files = self.mb_scope_files();
        let Some(first) = files.first() else { return };
        let nonempty = |o: &Option<String>| o.clone().filter(|s| !s.trim().is_empty());
        op.album_row.set_text(&first.album.clone().unwrap_or_default());
        op.artist_row.set_text(
            &first.album_artist.clone().or_else(|| first.artist.clone()).unwrap_or_default(),
        );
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
        op.ours_row.set_subtitle(&sub.join(" · "));
    }

    /// Promenjen deo ("Apply To"): pretraga i "Your Album" prate izabrani deo; rezultati
    /// ostaju (pregled i Apply se računaju za novi deo).
    pub(super) fn mb_part_changed(&self) {
        if let Some(op) = self.imp().online_panel.borrow().clone() {
            self.mb_show_part(&op);
        }
    }

    /// Izdanje otvoreno dok je izabrano "All", a lista ima više delova: izaberi deo čiji
    /// se naslovi numera poklapaju sa izdanjem (npr. "priča druga" → taj album).
    fn mb_auto_part(&self, detail: &crate::musicbrainz::MbReleaseDetail) {
        use crate::models::album_parts::{best_part_for_titles, Part};
        let Some(op) = self.imp().online_panel.borrow().clone() else { return };
        let Some((row, parts)) = &op.part_combo else { return };
        if parts.get(row.selected() as usize) != Some(&Part::All) {
            return;
        }
        let titles: Vec<String> = detail.tracks.iter().map(|t| t.title.clone()).collect();
        let best = best_part_for_titles(&self.imp().session.files(), parts, &titles);
        if let Some(i) = best.and_then(|b| parts.iter().position(|p| *p == b)) {
            row.set_selected(i as u32);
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
                // Izdanja koja se slažu sa našim albumom (ceo album ili jedan njegov
                // disk) dobijaju ✓.
                use crate::musicbrainz::Fit;
                let groups = crate::mb_apply::disc_groups(&self.mb_scope_files());
                let ours: u32 = groups.values().sum();
                let matching = list.iter().filter(|r| r.fit(&groups) != Fit::No).count();
                op.status_label.set_text(&format!(
                    "{} release{} · {} match your album ({} tracks) ✓. Double-click to preview.",
                    list.len(),
                    if list.len() == 1 { "" } else { "s" },
                    matching,
                    ours
                ));
                for (i, r) in list.iter().enumerate() {
                    let row = adw::ActionRow::new();
                    row.set_title(&glib::markup_escape_text(&r.title));
                    row.set_subtitle(&glib::markup_escape_text(&r.summary()));
                    row.set_activatable(true);
                    let why = match r.fit(&groups) {
                        Fit::Whole => Some("Same number of tracks as your album".to_string()),
                        Fit::Disc(d) => Some(format!(
                            "Disc {d} of this release has the same number of tracks as your album"
                        )),
                        Fit::DiscUnknown => Some(format!(
                            "A disc of this release has {ours} tracks — set the disc number in Edit Album so the right one is used"
                        )),
                        Fit::No => None,
                    };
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
                imp.mb_results.replace(list);
            }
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
        let part = super::filenames::selected_part(op.part_combo.as_ref());

        // Izdanje od jednog diska ne ide preko više albuma / diskova odjednom (svi bi
        // dobili iste naslove) — mora se izabrati deo.
        if detail.disc_count <= 1
            && part == crate::models::album_parts::Part::All
            && op.part_combo.is_some()
        {
            let toast = adw::Toast::new(
                "This release is a single album — choose which one it is for in “Apply To”",
            );
            toast.set_timeout(6);
            imp.toast_overlay.add_toast(toast);
            return;
        }

        // Samo numere izabranog dela; ostale se ne diraju.
        let outcome = imp.session.edit(|files| {
            let mut sub: Vec<AudioFile> = files.iter().filter(|f| part.contains(f)).cloned().collect();
            let o = crate::mb_apply::apply_release(&mut sub, &detail, only_empty, set_titles);
            for s in sub {
                if let Some(f) = files.iter_mut().find(|f| f.id == s.id) {
                    *f = s;
                }
            }
            o
        });
        let (changed, unknown_disc) = (outcome.changed, outcome.unknown_disc);

        op.dialog.close();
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
        // Naše numere: izabrani deo ("Apply To"), isto kao Apply.
        let scope = self.mb_scope_files();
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
