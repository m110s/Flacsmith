//! Puštanje numere iz liste — provera "koja je koja" i da li je tag legao, ne plejer.
//! ▶ na mestu broja (hover), tanak klizač sa vremenom samo ispod numere koja svira.
//! Space pušta / pauzira, ←/→ premotava 5 s, Esc zaustavlja. Na kraju numere staje ili
//! prelazi na sledeću (Preferences → Playback).
//!
//! `gtk::MediaFile` (GStreamer je ugrađen u GTK). CUE numera je isečak jednog fajla:
//! pušta se od `start_ms` (skok posle `prepared`) do `end_ms`.

use super::track_list::PlayState;
use super::FlacsmithWindow;
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use libadwaita as adw;
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

/// Korak premotavanja (←/→).
pub(super) const SEEK_STEP_US: i64 = 5_000_000;

/// Numera koja se pušta.
#[derive(Debug)]
pub struct Playing {
    pub id: u64,
    path: PathBuf,
    media: gtk::MediaFile,
    /// Početak numere u fajlu (CUE), µs.
    start_us: i64,
    /// Trajanje numere, µs (0 = još nepoznato → iz `media.duration()`).
    len_us: i64,
    /// Kraj je već obrađen (kraj CUE numere i `ended` ne smeju oba).
    finished: Rc<Cell<bool>>,
}

impl Playing {
    fn len(&self) -> i64 {
        if self.len_us > 0 {
            self.len_us
        } else {
            (self.media.duration() - self.start_us).max(0)
        }
    }

    fn pos(&self) -> i64 {
        (self.media.timestamp() - self.start_us).clamp(0, self.len().max(0))
    }
}

impl FlacsmithWindow {
    /// ▶ / Space na numeri: ista numera → pauza / nastavak, druga → pusti nju.
    pub(super) fn player_toggle(&self, id: u64) {
        let cur = self.imp().player.borrow().as_ref().map(|p| (p.id, p.media.clone()));
        match cur {
            Some((pid, media)) if pid == id && !media.is_ended() => {
                media.set_playing(!media.is_playing());
            }
            _ => self.player_start(id),
        }
    }

    /// Stanje numere `id`: svira / pauzirana / stoji (druga numera ili ništa).
    pub(super) fn player_state(&self, id: u64) -> PlayState {
        match self.imp().player.borrow().as_ref() {
            Some(p) if p.id == id && p.media.is_playing() => PlayState::Playing,
            Some(p) if p.id == id => PlayState::Paused,
            _ => PlayState::Idle,
        }
    }

    /// Play: pauzirana numera nastavlja, inače kreće ispočetka.
    pub(super) fn player_play(&self, id: u64) {
        match self.player_state(id) {
            PlayState::Playing => {}
            PlayState::Paused => {
                if let Some(p) = self.imp().player.borrow().as_ref() {
                    p.media.play();
                }
            }
            PlayState::Idle => self.player_start(id),
        }
    }

    pub(super) fn player_pause(&self) {
        if let Some(p) = self.imp().player.borrow().as_ref() {
            p.media.pause();
        }
    }

    /// Da li je neka numera učitana za puštanje (svira ili je pauzirana).
    pub(super) fn player_active(&self) -> bool {
        self.imp().player.borrow().is_some()
    }

    fn player_start(&self, id: u64) {
        self.player_stop();
        let Some(f) = self.imp().session.files().iter().find(|f| f.id == id).cloned() else {
            return;
        };
        let (start_us, len_us) = match &f.cue_track {
            Some(ct) => {
                let start = ct.start_ms as i64 * 1000;
                let len = ct.end_ms.map(|e| e as i64 * 1000 - start).unwrap_or(f.total_ms as i64 * 1000);
                (start, len)
            }
            None => (0, f.total_ms as i64 * 1000),
        };
        let end_us = f.cue_track.as_ref().and_then(|ct| ct.end_ms).map(|e| e as i64 * 1000);

        let media = gtk::MediaFile::for_filename(&f.path);
        let finished = Rc::new(Cell::new(false));
        if start_us > 0 {
            // CUE numera počinje usred fajla: pusti tek posle skoka na njen početak.
            media.connect_prepared_notify(move |m| {
                if m.is_prepared() {
                    m.seek(start_us);
                    m.play();
                }
            });
        } else {
            media.play();
        }
        media.connect_timestamp_notify(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[strong]
            finished,
            move |m| {
                if end_us.is_some_and(|end| m.timestamp() >= end) && !finished.replace(true) {
                    m.pause();
                    window.player_finished(id);
                    return;
                }
                window.player_progress();
            }
        ));
        media.connect_ended_notify(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[strong]
            finished,
            move |m| {
                if m.is_ended() && !finished.replace(true) {
                    window.player_finished(id);
                }
            }
        ));
        media.connect_playing_notify(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| window.player_sync_rows()
        ));
        media.connect_error_notify(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |m| {
                let Some(e) = m.error() else { return };
                let toast = adw::Toast::new(&format!("Can’t play this track: {}", e.message()));
                toast.set_timeout(6);
                window.imp().toast_overlay.add_toast(toast);
                // Ne uništavaj stream iz njegovog signala.
                glib::idle_add_local_once(glib::clone!(
                    #[weak]
                    window,
                    move || window.player_stop_if(id)
                ));
            }
        ));

        self.imp().player.replace(Some(Playing {
            id,
            path: f.path.clone(),
            media,
            start_us,
            len_us,
            finished,
        }));
        self.player_sync_rows();
    }

    /// Zaustavi puštanje (red se vraća na broj, klizač nestaje).
    pub(super) fn player_stop(&self) {
        if let Some(p) = self.imp().player.take() {
            p.media.pause();
        }
        self.player_sync_rows();
    }

    fn player_stop_if(&self, id: u64) {
        if self.imp().player.borrow().as_ref().is_some_and(|p| p.id == id) {
            self.player_stop();
        }
    }

    /// Kraj numere: stani, ili pusti sledeću (Preferences → Playback). Iz idle-a — ne
    /// uništavaj stream iz njegovog signala.
    fn player_finished(&self, id: u64) {
        glib::idle_add_local_once(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move || {
                if !window.imp().player.borrow().as_ref().is_some_and(|p| p.id == id) {
                    return;
                }
                let next = crate::settings::AppSettings::load()
                    .play_next_track
                    .then(|| window.neighbor_track(id, 1))
                    .flatten();
                match next {
                    Some(next) => window.player_start(next),
                    None => window.player_stop(),
                }
            }
        ));
    }

    /// Premotaj za `delta` µs (←/→).
    pub(super) fn player_seek_by(&self, delta: i64) {
        let target = self.imp().player.borrow().as_ref().map(|p| (p.id, p.pos() + delta));
        if let Some((id, pos)) = target {
            self.player_seek_to(id, pos);
        }
    }

    /// Skok na `pos` µs od početka numere (klizač).
    pub(super) fn player_seek_to(&self, id: u64, pos: i64) {
        let player = self.imp().player.borrow();
        let Some(p) = player.as_ref().filter(|p| p.id == id) else { return };
        let pos = pos.clamp(0, (p.len() - 1).max(0));
        p.finished.set(false);
        p.media.seek(p.start_us + pos);
        drop(player);
        self.player_progress();
    }

    /// Lista se promenila: numera nestala ili fajl premešten (Convert, Rename) → stani.
    pub(super) fn player_check_files(&self) {
        let gone = self.imp().player.borrow().as_ref().is_some_and(|p| {
            !self.imp().session.files().iter().any(|f| f.id == p.id && f.path == p.path)
        });
        if gone {
            self.player_stop();
        }
    }

    /// Stanje svih redova (▶ / ⏸, klizač samo kod numere koja se pušta).
    pub(super) fn player_sync_rows(&self) {
        let state = self
            .imp()
            .player
            .borrow()
            .as_ref()
            .map(|p| (p.id, p.media.is_playing()));
        for ui in self.imp().track_rows.borrow().iter() {
            ui.set_play_state(match state {
                Some((id, true)) if id == ui.id => PlayState::Playing,
                Some((id, false)) if id == ui.id => PlayState::Paused,
                _ => PlayState::Idle,
            });
        }
        self.player_progress();
    }

    fn player_progress(&self) {
        let player = self.imp().player.borrow();
        let Some(p) = player.as_ref() else { return };
        let (id, pos, len) = (p.id, p.pos(), p.len());
        drop(player);
        if let Some(ui) = self.track_row(id) {
            ui.set_progress(pos, len);
        }
    }
}
