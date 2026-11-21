//! Lista numera albuma — površina za uređivanje. Naslov se menja u samom redu
//! (dvoklik / Enter → polje; Enter potvrđuje, Esc odustaje, ↑/↓ prelaze na
//! prethodnu/sledeću numeru). Sve izmene idu u `AlbumSession` (pending do Save).
//!
//! Redovi se grade iznova samo kad se promeni skup numera; izmena tagova
//! osvežava postojeće redove na mestu (fokus i polje za izmenu ostaju).
//!
//! Puštanje (`window::player`): ▶ na mestu broja (hover), klizač ispod numere koja svira.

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
    play_btn: gtk::Button,
    /// Drugi red ispod naslova: podnaslov ("sub") ↔ klizač ("progress") dok numera
    /// svira — na istom mestu, pa red ne menja visinu.
    line2: gtk::Stack,
    scale: gtk::Scale,
    /// "0:13 / 4:05" umesto trajanja dok numera svira.
    time: gtk::Label,
    /// Kuglica klizača (GTK joj daje `:active` dok se vuče).
    slider: Option<gtk::Widget>,
}

/// Stanje reda u odnosu na puštanje.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PlayState {
    Idle,
    Playing,
    Paused,
}

impl TrackRowUi {
    pub(super) fn set_play_state(&self, state: PlayState) {
        let active = state != PlayState::Idle;
        if active {
            self.row.add_css_class("playing");
        } else {
            self.row.remove_css_class("playing");
        }
        self.line2.set_visible_child_name(if active { "progress" } else { "sub" });
        self.line2.set_visible(active || !self.subtitle.label().is_empty());
        self.duration.set_visible(!active);
        self.time.set_visible(active);
        let (icon, tip) = if state == PlayState::Playing {
            ("media-playback-pause-symbolic", "Pause (Space)")
        } else {
            ("media-playback-start-symbolic", "Play (Space)")
        };
        self.play_btn.set_icon_name(icon);
        self.play_btn.set_tooltip_text(Some(tip));
    }

    /// Položaj i trajanje numere (µs).
    pub(super) fn set_progress(&self, pos: i64, len: i64) {
        let len_s = (len.max(1_000_000)) as f64 / 1e6;
        let adj = self.scale.adjustment();
        if (adj.upper() - len_s).abs() > 0.01 {
            adj.set_upper(len_s);
        }
        if !slider_held(self.slider.as_ref()) {
            self.scale.set_value(pos as f64 / 1e6);
            self.time.set_label(&format!("{} / {}", fmt_time(pos), fmt_time(len)));
        }
    }
}

/// Kuglica se drži (vuče ili klik na traku): GTK joj tada postavlja `:active`.
fn slider_held(slider: Option<&gtk::Widget>) -> bool {
    slider.is_some_and(|s| s.state_flags().contains(gtk::StateFlags::ACTIVE))
}

/// Potomak sa datim CSS imenom (npr. "slider" u `GtkScale`).
fn find_css_child(w: &gtk::Widget, name: &str) -> Option<gtk::Widget> {
    let mut c = w.first_child();
    while let Some(ch) = c {
        if ch.css_name() == name {
            return Some(ch);
        }
        if let Some(f) = find_css_child(&ch, name) {
            return Some(f);
        }
        c = ch.next_sibling();
    }
    None
}

/// Visina naslova + drugog reda (podnaslov / klizač) — svi redovi iste visine.
const TWO_LINES_PX: i32 = 40;

/// µs → "M:SS".
fn fmt_time(us: i64) -> String {
    let s = us.max(0) / 1_000_000;
    format!("{}:{:02}", s / 60, s % 60)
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
        // Klik bira numeru (vidljiva selekcija; Space je pušta); dvoklik / Enter = izmena
        // naslova.
        self.imp().track_list.set_activate_on_single_click(false);
        // Izbor numere bira i aktivni album (kartica, omot, alati).
        self.imp().track_list.connect_row_selected(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_, row| {
                let Some(row) = row else { return };
                let id = window.imp().track_rows.borrow().iter().find(|r| &r.row == row).map(|r| r.id);
                if let Some(g) = id.and_then(|id| window.imp().session.group_of(id)) {
                    window.imp().session.set_active_group(g);
                }
            }
        ));

        // Zaglavlje ispred prve numere svakog albuma (više albuma u listi: naziv
        // albuma) / diska (album sa više diskova: "Disc N"). GTK4 prikazuje zaglavlje
        // samo ako ga postavi header funkcija liste — direktan `row.set_header` van nje
        // ostaje bez roditelja i ne vidi se.
        self.imp().track_list.set_header_func(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |row, before| {
                // Zaglavlje po albumu liste (grupa sesije), ne po trenutnom ALBUM tagu.
                let session = &window.imp().session;
                let files = session.files();
                let multi_album = session.groups().len() > 1;
                let key_at = |r: &gtk::ListBoxRow| {
                    files.get(r.index().max(0) as usize).map(|f| {
                        (if multi_album { session.group_of(f.id).unwrap_or(0) } else { 0 }, f.disc_number.unwrap_or(1))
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
                    (Some((album, d)), prev) if multi_album && prev.as_ref().map(|p| p.0) != Some(*album) => {
                        // Isti naziv kao u prekidaču albuma ("Izvođač — Album" kad
                        // su izvođači različiti).
                        let groups = session.groups();
                        let (labels, _) = window.album_choices();
                        let name = groups
                            .iter()
                            .position(|g| g.id == *album)
                            .and_then(|i| labels.get(i).map(|(l, _)| l.clone()))
                            .unwrap_or_else(|| "(No Album Title)".into());
                        Some(if multi_disc { format!("{name} · Disc {d}") } else { name })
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
                        // Dugačak naziv albuma ne sme da raširi listu (i ceo prozor).
                        header.set_ellipsize(gtk::pango::EllipsizeMode::End);
                        header.set_tooltip_text(Some(&text));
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
        // Novi redovi: ▶ / klizač za numeru koja se pušta.
        self.player_sync_rows();
    }

    /// Izabrana numera ne pripada aktivnom albumu (izbor u prekidaču) → izaberi prvu
    /// numeru aktivnog albuma i dovedi je u vidno polje.
    pub(super) fn select_active_album_in_list(&self) {
        let imp = self.imp();
        let active = imp.session.active_group();
        let selected = imp.track_list.selected_row();
        let rows = imp.track_rows.borrow();
        let selected_group = selected
            .as_ref()
            .and_then(|s| rows.iter().find(|r| &r.row == s))
            .and_then(|r| imp.session.group_of(r.id));
        if selected_group == Some(active) {
            return;
        }
        if let Some(first) = rows.iter().find(|r| imp.session.group_of(r.id) == Some(active)) {
            let row = first.row.clone();
            drop(rows);
            imp.track_list.select_row(Some(&row));
            row.grab_focus();
        }
    }

    pub(super) fn track_row(&self, id: u64) -> Option<TrackRowUi> {
        self.imp().track_rows.borrow().iter().find(|r| r.id == id).cloned()
    }

    /// Susedna numera (za ↑/↓ tokom izmene).
    pub(super) fn neighbor_track(&self, id: u64, step: isize) -> Option<u64> {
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

        // Broj ↔ ▶ na istom mestu (CSS: ▶ na hover reda i dok numera svira); razmak do
        // naslova veći nego između ostalih delova reda.
        let num = gtk::Label::new(None);
        num.set_width_chars(2);
        num.add_css_class("dim-label");
        num.add_css_class("numeric");
        num.add_css_class("track-num");
        let play_btn = gtk::Button::from_icon_name("media-playback-start-symbolic");
        play_btn.set_tooltip_text(Some("Play (Space)"));
        play_btn.set_halign(gtk::Align::Center);
        play_btn.set_valign(gtk::Align::Center);
        play_btn.set_focusable(false);
        play_btn.add_css_class("flat");
        play_btn.add_css_class("circular");
        play_btn.add_css_class("track-play");
        play_btn.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| window.player_toggle(id)
        ));
        let num_cell = gtk::Overlay::new();
        let base = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        base.set_size_request(30, 30);
        num_cell.set_child(Some(&base));
        num.set_halign(gtk::Align::Center);
        num.set_valign(gtk::Align::Center);
        num_cell.add_overlay(&num);
        num_cell.add_overlay(&play_btn);
        num_cell.set_valign(gtk::Align::Center);
        num_cell.set_margin_end(6);
        hbox.append(&num_cell);

        // Naslov (prikaz ↔ polje za izmenu).
        let title = gtk::Label::new(None);
        title.set_xalign(0.0);
        title.set_ellipsize(gtk::pango::EllipsizeMode::End);
        let subtitle = gtk::Label::new(None);
        subtitle.set_xalign(0.0);
        subtitle.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        subtitle.add_css_class("dim-label");
        subtitle.add_css_class("caption");
        // Klizač (numera koja svira) na mestu podnaslova; mala kuglica (`.track-progress`).
        let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 1.0);
        scale.set_draw_value(false);
        scale.set_hexpand(true);
        scale.set_focusable(false);
        scale.set_valign(gtk::Align::Center);
        scale.add_css_class("track-progress");
        let line2 = gtk::Stack::new();
        line2.set_hhomogeneous(false);
        line2.set_vhomogeneous(true);
        line2.add_named(&subtitle, Some("sub"));
        line2.add_named(&scale, Some("progress"));
        let view = gtk::Box::new(gtk::Orientation::Vertical, 2);
        view.set_valign(gtk::Align::Center);
        // Ista visina sa i bez drugog reda (numera bez podnaslova koja zasvira ne raste).
        view.set_size_request(-1, TWO_LINES_PX);
        view.append(&title);
        view.append(&line2);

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
        let time = gtk::Label::new(None);
        time.add_css_class("dim-label");
        time.add_css_class("numeric");
        time.set_visible(false);
        hbox.append(&time);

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

        // Klizač: dok se kuglica drži (vuče), plejer je ne pomera, a vreme prati kuglicu;
        // premotava se kad se kuglica pusti (ranije: seek na svaki pomeraj + plejer je
        // vraćao kuglicu → posle puštanja nije radilo). "Drži se" = GTK-ov `:active` na
        // kuglici — ne zavisi od redosleda događaja miša.
        let slider = find_css_child(scale.upcast_ref(), "slider");
        scale.connect_change_value(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[weak]
            time,
            #[strong]
            slider,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |sc, _, v| {
                if slider_held(slider.as_ref()) {
                    let upper = sc.adjustment().upper();
                    let v = v.clamp(0.0, upper);
                    time.set_label(&format!(
                        "{} / {}",
                        fmt_time((v * 1e6) as i64),
                        fmt_time((upper * 1e6) as i64)
                    ));
                } else {
                    window.player_seek_to(id, (v * 1e6) as i64);
                }
                glib::Propagation::Proceed
            }
        ));
        if let Some(sl) = &slider {
            sl.connect_state_flags_changed(glib::clone!(
                #[weak(rename_to = window)]
                self,
                #[weak]
                scale,
                move |sl, old| {
                    let was = old.contains(gtk::StateFlags::ACTIVE);
                    if was && !sl.state_flags().contains(gtk::StateFlags::ACTIVE) {
                        // Kuglica puštena → tek sada premotaj.
                        window.player_seek_to(id, (scale.value() * 1e6) as i64);
                    }
                }
            ));
        }

        // Puštanje sa tastature (samo kad je fokus na samom redu, ne u polju naslova ni
        // na dugmetu): Space ▶/⏸, ←/→ premotavanje, Esc stop. Capture — pre ListBox-ove
        // Space = aktivacija reda (izmena naslova).
        let play_keys = gtk::EventControllerKey::new();
        play_keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        play_keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[weak]
            row,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, state| {
                use gtk::gdk::{Key, ModifierType};
                let mods = ModifierType::CONTROL_MASK | ModifierType::ALT_MASK | ModifierType::SUPER_MASK;
                let focused = row
                    .root()
                    .and_then(|r| r.focus())
                    .is_some_and(|w| &w == row.upcast_ref::<gtk::Widget>());
                if state.intersects(mods) || !focused {
                    return glib::Propagation::Proceed;
                }
                match key {
                    Key::space => window.player_toggle(id),
                    Key::Left if window.player_active() => window.player_seek_by(-super::player::SEEK_STEP_US),
                    Key::Right if window.player_active() => window.player_seek_by(super::player::SEEK_STEP_US),
                    Key::Escape if window.player_active() => window.player_stop(),
                    _ => return glib::Propagation::Proceed,
                }
                glib::Propagation::Stop
            }
        ));
        row.add_controller(play_keys);

        // Desni klik: numera postaje izabrana + meni Play/Pause · Stop.
        let menu_click = gtk::GestureClick::new();
        menu_click.set_button(gtk::gdk::BUTTON_SECONDARY);
        // Capture: i iznad klizača / dugmadi (klizač inače preuzme desni klik).
        menu_click.set_propagation_phase(gtk::PropagationPhase::Capture);
        menu_click.connect_pressed(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[weak]
            row,
            move |g, _, x, y| {
                g.set_state(gtk::EventSequenceState::Claimed);
                window.show_track_menu(&row, id, x, y);
            }
        ));
        row.add_controller(menu_click);

        // Klik na ▶: numera odmah postaje izabrana i fokusirana (da prečice Space/←/→/Esc
        // rade bez dodatnog klika). Capture da radi pre aktivacije dugmeta.
        let play_click = gtk::GestureClick::new();
        play_click.set_button(gtk::gdk::BUTTON_PRIMARY);
        play_click.set_propagation_phase(gtk::PropagationPhase::Capture);
        play_click.connect_pressed(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[weak]
            row,
            #[weak]
            play_btn,
            move |g, _, x, y| {
                let over_btn = row
                    .compute_point(&play_btn, &gtk::graphene::Point::new(x as f32, y as f32))
                    .is_some_and(|p| play_btn.contains(p.x() as f64, p.y() as f64));
                if over_btn {
                    window.imp().track_list.select_row(Some(&row));
                    row.grab_focus();
                }
                g.set_state(gtk::EventSequenceState::None);
            }
        ));
        row.add_controller(play_click);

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

        TrackRowUi { id, row, num, title, subtitle, duration, stack, entry, play_btn, line2, scale, time, slider }
    }

    /// Meni numere (desni klik): uvek Play · Pause · Stop, dostupno prema stanju OVE
    /// numere — stoji: samo Play; svira: Pause i Stop; pauzirana: Play (nastavi) i Stop.
    pub(super) fn show_track_menu(&self, row: &gtk::ListBoxRow, id: u64, x: f64, y: f64) {
        self.imp().track_list.select_row(Some(row));
        row.grab_focus();
        let state = self.player_state(id);
        // Play | Pause · Stop (sekcije = linija ispod Play).
        let menu = gtk::gio::Menu::new();
        let item = |section: &gtk::gio::Menu, label: &str, action: &str, accel: &str| {
            let it = gtk::gio::MenuItem::new(Some(label), Some(action));
            it.set_attribute_value("accel", Some(&accel.to_variant()));
            section.append_item(&it);
        };
        let play_section = gtk::gio::Menu::new();
        item(&play_section, "_Play", "track.play", "space");
        let rest = gtk::gio::Menu::new();
        item(&rest, "P_ause", "track.pause", "space");
        item(&rest, "_Stop", "track.stop", "Escape");
        menu.append_section(None, &play_section);
        menu.append_section(None, &rest);

        let group = gtk::gio::SimpleActionGroup::new();
        let action = |name: &str, enabled: bool, f: fn(&FlacsmithWindow, u64)| {
            let a = gtk::gio::SimpleAction::new(name, None);
            a.set_enabled(enabled);
            a.connect_activate(glib::clone!(
                #[weak(rename_to = window)]
                self,
                move |_, _| f(&window, id)
            ));
            group.add_action(&a);
        };
        action("play", state != PlayState::Playing, |w, id| w.player_play(id));
        action("pause", state == PlayState::Playing, |w, _| w.player_pause());
        action("stop", state != PlayState::Idle, |w, _| w.player_stop());
        row.insert_action_group("track", Some(&group));

        let popover = gtk::PopoverMenu::from_model(Some(&menu));
        // Širina kao glavni meni → prečice desno, odmaknute od naziva (`.track-menu`).
        popover.add_css_class("track-menu");
        popover.set_parent(row);
        popover.set_has_arrow(false);
        popover.set_halign(gtk::Align::Start);
        popover.set_pointing_to(Some(&gtk::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        popover.connect_closed(|p| {
            // Ukloni posle obrade akcije iz menija.
            let p = p.clone();
            glib::idle_add_local_once(move || p.unparent());
        });
        popover.popup();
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
    // Drugi red: podnaslov, ili klizač dok numera svira (`set_play_state`).
    ui.line2.set_visible(!sub.is_empty() || ui.row.has_css_class("playing"));
    ui.duration.set_label(&f.format_duration());
}
