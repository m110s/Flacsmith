//! Album operations of the window (Linux: window/files.rs, save.rs, mod.rs): opening
//! files and folders, reading them in the background, several CUE images (Which Disc
//! Comes First?), the folder watcher, cover, Save / Revert / Close Album and the
//! questions about unsaved changes.

use crate::fluent::{fluent, glyph, icon, s};
use crate::{AppView, notify, notify_error};
use flacsmith_core::album::Event;
use flacsmith_core::library;
use flacsmith_core::models::audio_file::album_key;
use flacsmith_core::models::disc_detect::{self, CueDiscs, DiscInfo};
use flacsmith_core::models::AudioFile;
use flacsmith_core::settings::AppSettings;
use gpui_kit::component::{
    Disableable as _, WindowExt as _,
    button::{Button, ButtonVariant, ButtonVariants as _},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc;

/// Watches the album folders (Linux: one GFileMonitor per folder)
pub struct AlbumWatch {
    _watcher: RecommendedWatcher,
    rx: mpsc::Receiver<()>,
}

impl AlbumWatch {
    /// Something changed since the last call
    pub fn changed(&self) -> bool {
        let mut changed = false;
        while self.rx.try_recv().is_ok() {
            changed = true;
        }
        changed
    }
}

impl AppView {
    // ── Open ───────────────────────────────────────────────────────────────

    /// Open Folder… (Ctrl+O): starts in the folder shown in the sidebar
    pub fn pick_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let start = self.files.read(cx).current_dir().to_path_buf();
        cx.spawn_in(window, async move |this, cx| {
            let picked = cx
                .background_spawn(async move { rfd::FileDialog::new().set_title("Open Folder").set_directory(start).pick_folder() })
                .await;
            if let Some(dir) = picked {
                this.update_in(cx, |this, window, cx| this.open_paths(vec![dir], false, window, cx)).ok();
            }
        })
        .detach();
    }

    /// Open Files… (Ctrl+Shift+O): songs and CUE sheets
    pub fn pick_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let start = self.files.read(cx).current_dir().to_path_buf();
        cx.spawn_in(window, async move |this, cx| {
            let picked = cx
                .background_spawn(async move {
                    let exts = [
                        "flac", "wav", "aiff", "aif", "ape", "wv", "mp3", "m4a", "opus", "ogg", "oga", "cue",
                    ];
                    rfd::FileDialog::new()
                        .set_title("Open Files")
                        .add_filter("Audio files and CUE sheets", &exts)
                        .set_directory(start)
                        .pick_files()
                })
                .await;
            if let Some(paths) = picked {
                this.update_in(cx, |this, window, cx| this.open_paths(paths, false, window, cx)).ok();
            }
        })
        .detach();
    }

    /// The only way in (sidebar, drag and drop, Open…, "Open with"). Songs of an album
    /// already in the list are added; another album replaces the list (`force_replace`:
    /// always replaces — drop on the album card).
    pub fn open_paths(&mut self, paths: Vec<PathBuf>, force_replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.conversion.is_some() {
            notify(window, cx, "Wait for the conversion to finish");
            return;
        }
        let inputs = library::collect_inputs(&paths);
        if inputs.is_empty() {
            // An image dropped on the album = cover
            if let [one] = paths.as_slice() {
                if library::is_image_file(one) && !self.album.is_empty() {
                    self.set_cover(one.clone(), window, cx);
                    return;
                }
            }
            notify(window, cx, "No songs or CUE sheets found");
            return;
        }
        let replace = !self.album.is_empty()
            && (force_replace || {
                let current = self.album.album_keys();
                !inputs.iter().any(|p| current.contains(&album_key(p)))
            });
        if replace && self.album.is_dirty() {
            let view = cx.entity().downgrade();
            crate::confirm::open(
                window,
                cx,
                crate::confirm::Confirm {
                    title: "Discard Unsaved Changes?".into(),
                    description: "The current album has tag changes that weren't written to the files. Opening another album discards them.".into(),
                    ok_text: "Discard".into(),
                    danger: true,
                    default: crate::confirm::Default::Cancel,
                },
                move |window, cx| {
                    let inputs = inputs.clone();
                    view.update(cx, |this, cx| this.read_files(inputs, true, window, cx)).ok();
                },
            );
            return;
        }
        self.read_files(inputs, replace, window, cx);
    }

    /// Reads the metadata in the background, then the tracks enter the album
    pub fn read_files(&mut self, paths: Vec<PathBuf>, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        let n = paths.len();
        if n > 8 {
            notify(window, cx, format!("Reading {n} files…"));
        }
        self.reading = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let files = cx.background_spawn(async move { library::read_audio_files(paths) }).await;
            this.update_in(cx, |this, window, cx| {
                this.reading = false;
                this.finish_read(files, replace, window, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Several CUE images in one folder = discs of one album (or separate albums)
    fn finish_read(&mut self, mut files: Vec<AudioFile>, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        if files.is_empty() {
            notify_error(window, cx, "Could not read the files");
            return;
        }
        match disc_detect::assign_cue_discs(&mut files) {
            CueDiscs::Ambiguous(order) => {
                self.ask_disc_order(files, order, replace, window, cx);
                return;
            }
            CueDiscs::Assigned => {
                let n = files.iter().filter_map(|f| f.disc_total).max().unwrap_or(0);
                notify(window, cx, format!("{n} disc images — numbered from their names"));
            }
            CueDiscs::SeparateAlbums(n) => {
                notify(window, cx, format!("{n} albums in this folder — tools work on one album at a time"));
            }
            CueDiscs::NotMultiCue => {}
        }
        self.add_to_album(files, replace, window, cx);
    }

    /// Tracks enter the album (replacing it or added to it)
    fn add_to_album(&mut self, files: Vec<AudioFile>, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        let total = files.len();
        let added = if replace { self.album.replace(files) } else { self.album.add(files) };
        if added == 0 {
            notify(window, cx, if total == 1 { "Already in the list" } else { "All already in the list" });
            return;
        }
        // After converting part of an album: the chosen cover stays an unsaved change
        for (paths, cover) in std::mem::take(&mut self.pending_cover) {
            let group = self.album.files().iter().find(|f| paths.contains(&f.path)).and_then(|f| self.album.group_of(f.id));
            if let (Some(g), true) = (group, cover.exists()) {
                self.album.set_cover_for(g, cover);
            }
        }
        if replace {
            self.selected_track = None;
        }
        self.sync(cx);
    }

    /// Album of several CUE images whose order can't be read from the names: the user
    /// puts the discs in order (Linux: AlertDialog with ↑ / ↓ per disc)
    fn ask_disc_order(
        &mut self,
        files: Vec<AudioFile>,
        order: Vec<PathBuf>,
        replace: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let infos = disc_detect::disc_infos(&files, &order);
        let order = std::rc::Rc::new(std::cell::RefCell::new(infos));
        let files = std::rc::Rc::new(std::cell::RefCell::new(Some(files)));
        let view = cx.entity().downgrade();
        let accept = {
            let (order, files, view) = (order.clone(), files.clone(), view.clone());
            std::rc::Rc::new(move |window: &mut Window, cx: &mut App| {
                let Some(mut files) = files.borrow_mut().take() else { return };
                let cues: Vec<PathBuf> = order.borrow().iter().map(|d: &DiscInfo| d.cue.clone()).collect();
                disc_detect::apply_disc_order(&mut files, &cues);
                view.update(cx, |this, cx| this.add_to_album(files, replace, window, cx)).ok();
            })
        };
        window.open_dialog(cx, move |dialog, _, cx| {
            let f = fluent(cx).clone();
            let n = order.borrow().len();
            let infos: Vec<DiscInfo> = order.borrow().clone();
            let rows = infos.iter().enumerate().map(|(i, d)| {
                let mover = |delta: isize, ch: char, tip: &'static str| {
                    let order = order.clone();
                    let j = i as isize + delta;
                    let enabled = j >= 0 && (j as usize) < n;
                    Button::new(SharedString::from(format!("disc-move-{i}-{delta}")))
                        .ghost()
                        .tooltip(tip)
                        .disabled(!enabled)
                        .child(glyph(ch))
                        .on_click(move |_, window, _| {
                            order.borrow_mut().swap(i, j as usize);
                            window.refresh();
                        })
                };
                div()
                    .min_h(s(56.))
                    .px(s(12.))
                    .flex()
                    .items_center()
                    .gap(s(12.))
                    .when(i > 0, |d| d.border_t_1().border_color(f.divider))
                    .child(div().w(s(52.)).flex_none().font_weight(FontWeight::BOLD).child(format!("Disc {}", i + 1)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .py(s(6.))
                            .flex()
                            .flex_col()
                            .child(div().truncate().child(d.title.clone()))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(f.text2)
                                    .truncate()
                                    .child(format!("{} tracks · {}…", d.tracks, d.first_titles.join(", "))),
                            ),
                    )
                    .child(mover(-1, icon::CHEVRON_UP, "Move Up"))
                    .child(mover(1, icon::CHEVRON_DOWN, "Move Down"))
            });
            let (accept_ok, accept_close) = (accept.clone(), accept.clone());
            dialog
                .bg(f.chrome_solid)
                .title("Which Disc Comes First?")
                .w(px(520.))
                // Closing (Esc) = accept the order shown — the album is loaded anyway
                .on_close(move |_, window, cx| accept_close(window, cx))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(s(12.))
                        .child(div().text_color(f.text2).child(format!(
                            "This album has {n} disc images, but their order can't be read from the names. Put them in order:"
                        )))
                        .child(crate::widgets::card(&f).overflow_hidden().children(rows)),
                )
                .footer(
                    div().w_full().flex().justify_end().child(
                        Button::new("disc-order-ok")
                            .primary()
                            .label("Use This Order")
                            .on_click(move |_, window, cx| {
                                accept_ok(window, cx);
                                window.close_dialog(cx);
                            }),
                    ),
                )
        });
    }

    // ── Album changes ──────────────────────────────────────────────────────

    /// After every change of the album: its events → UI (Linux: AlbumSession signals)
    pub fn sync(&mut self, cx: &mut Context<Self>) {
        let events = self.album.take_events();
        if events.contains(&Event::FilesChanged) {
            let paths = self.album.paths();
            self.files.update(cx, |f, cx| f.set_loaded(paths, cx));
            let ids: HashSet<u64> = self.album.files().iter().map(|f| f.id).collect();
            if self.selected_track.is_some_and(|id| !ids.contains(&id)) {
                self.selected_track = None;
            }
            self.player_check_files(cx);
            self.original_dirs = library::original_dirs(self.album.files());
            self.watch_album_folders();
        }
        if events.iter().any(|e| matches!(e, Event::FilesChanged | Event::TagsChanged)) {
            // A change from elsewhere (Revert, Edit Album, MusicBrainz…) closes the field
            self.editing = None;
        }
        cx.notify();
    }

    /// Watchers on the folders of the tracks, the album folder (above `CD1/`) and the
    /// folders that hold `Original/`
    pub fn watch_album_folders(&mut self) {
        self.album_watch = None;
        let mut dirs: Vec<PathBuf> = Vec::new();
        for f in self.album.files() {
            let originals = flacsmith_core::models::audio_file::original_dirs_for(&f.path)
                .into_iter()
                .filter_map(|d| d.parent().map(PathBuf::from));
            for p in [f.path.parent().map(PathBuf::from), Some(album_key(&f.path))].into_iter().flatten().chain(originals) {
                if !dirs.contains(&p) {
                    dirs.push(p);
                }
            }
        }
        if dirs.is_empty() {
            return;
        }
        let (tx, rx) = mpsc::channel::<()>();
        let Ok(mut watcher) = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            if let Ok(event) = res {
                use notify::EventKind::*;
                if matches!(event.kind, Create(_) | Remove(_) | Modify(notify::event::ModifyKind::Name(_))) {
                    let _ = tx.send(());
                }
            }
        }) else {
            return;
        };
        for d in &dirs {
            let _ = watcher.watch(d, RecursiveMode::NonRecursive);
        }
        self.album_watch = Some(AlbumWatch { _watcher: watcher, rx });
    }

    /// Something was deleted / moved in the album folders: tracks whose file is gone
    /// leave the list; `Original/` may have appeared or gone
    pub fn on_album_folders_changed(&mut self, cx: &mut Context<Self>) {
        // Our own move into Original/ must not empty the list mid-conversion
        if self.conversion.is_some() {
            return;
        }
        let missing: HashSet<u64> = self.album.files().iter().filter(|f| !f.path.exists()).map(|f| f.id).collect();
        if !missing.is_empty() {
            self.album.remove(&missing);
        }
        self.original_dirs = library::original_dirs(self.album.files());
        self.sync(cx);
    }

    /// Image as the cover of the active album (click, drop, double-click in the sidebar)
    pub fn set_cover(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if !library::is_image_file(&path) {
            notify(window, cx, "Not an image");
            return;
        }
        self.album.set_cover(path);
        self.sync(cx);
    }

    /// Cover click: choose an image (starts in the album folder)
    pub fn pick_cover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let start = self.album.active_files().first().and_then(|f| f.path.parent().map(PathBuf::from));
        cx.spawn_in(window, async move |this, cx| {
            let picked = cx
                .background_spawn(async move {
                    let mut d = rfd::FileDialog::new()
                        .set_title("Choose Cover")
                        .add_filter("Images", &["jpg", "jpeg", "png", "webp", "bmp", "gif"]);
                    if let Some(dir) = start {
                        d = d.set_directory(dir);
                    }
                    d.pick_file()
                })
                .await;
            if let Some(path) = picked {
                this.update_in(cx, |this, window, cx| this.set_cover(path, window, cx)).ok();
            }
        })
        .detach();
    }

    pub fn remove_tracks(&mut self, ids: HashSet<u64>, cx: &mut Context<Self>) {
        self.album.remove(&ids);
        self.sync(cx);
    }

    pub fn revert(&mut self, cx: &mut Context<Self>) {
        self.album.revert();
        self.sync(cx);
    }

    /// Close Album (Linux: eject in the content header); unsaved changes → ask first
    pub fn close_album(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.conversion.is_some() {
            return;
        }
        if !self.album.is_dirty() {
            self.do_close_album(cx);
            return;
        }
        let view = cx.entity().downgrade();
        crate::confirm::open(
            window,
            cx,
            crate::confirm::Confirm {
                title: "Discard Unsaved Changes?".into(),
                description: "The album has tag changes that weren't written to the files. Closing it discards them.".into(),
                ok_text: "Discard".into(),
                danger: true,
                default: crate::confirm::Default::Cancel,
            },
            move |_, cx| {
                view.update(cx, |this, cx| this.do_close_album(cx)).ok();
            },
        );
    }

    fn do_close_album(&mut self, cx: &mut Context<Self>) {
        self.player_stop(cx);
        self.album.clear();
        self.selected_track = None;
        self.sync(cx);
    }

    // ── Save ───────────────────────────────────────────────────────────────

    pub fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_then(window, cx, |_, _, _| {});
    }

    /// Writes all unsaved changes (tags + cover) in the background; `then` runs after
    /// a successful write. A locked album (WAV, CUE, Hi-Res…) is never saved.
    pub fn save_then(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if self.saving || self.conversion.is_some() || self.album.needs_conversion() || self.album.is_empty() {
            return;
        }
        // Each album with its own cover (several albums in the list)
        let files = self.album.files().clone();
        let jobs: Vec<(u32, Vec<AudioFile>, Option<Vec<u8>>)> = self
            .album
            .groups()
            .into_iter()
            .map(|g| {
                let group_files: Vec<AudioFile> = files.iter().filter(|f| g.ids.contains(&f.id)).cloned().collect();
                (g.id, group_files, self.album.cover_bytes_of(g.id))
            })
            .collect();
        let wrote_cover: HashSet<u32> = jobs.iter().filter(|(_, _, c)| c.is_some()).map(|(g, _, _)| *g).collect();
        self.saving = true;
        cx.notify();
        let settings = AppSettings::load();
        let (clean, preserve) = (settings.clean_foreign_tags, settings.preserve_prefixes());
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let mut total = 0;
                    for (_, group_files, cover) in jobs {
                        total += flacsmith_core::tag_writer::write_album_tags(group_files, cover, clean, preserve.clone())?;
                    }
                    Ok::<usize, String>(total)
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                this.saving = false;
                match result {
                    Ok(_) => {
                        this.album.mark_saved(&wrote_cover);
                        this.sync(cx);
                        notify(window, cx, "Changes saved");
                        then(this, window, cx);
                    }
                    Err(e) => {
                        notify_error(window, cx, format!("Could not save — {e}"));
                        cx.notify();
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    /// Closing the window with unsaved changes: Save / Discard / Cancel (a locked album
    /// can't be saved — only Discard / Cancel)
    pub fn ask_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let locked = self.album.needs_conversion();
        let view = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, cx| {
            let f = fluent(cx).clone();
            let (v_save, v_discard) = (view.clone(), view.clone());
            let footer = div()
                .w_full()
                .flex()
                .justify_end()
                .gap_2()
                .child(Button::new("close-cancel").label("Cancel").min_w(px(96.)).on_click(|_, window, cx| window.close_dialog(cx)))
                .child(
                    Button::new("close-discard")
                        .label("Discard")
                        .min_w(px(96.))
                        .with_variant(ButtonVariant::Danger)
                        .on_click(move |_, window, cx| {
                            window.close_dialog(cx);
                            v_discard
                                .update(cx, |this, _| this.force_close = true)
                                .ok();
                            window.remove_window();
                        }),
                )
                .when(!locked, |d| {
                    d.child(Button::new("close-save").primary().label("Save").min_w(px(96.)).on_click(move |_, window, cx| {
                        window.close_dialog(cx);
                        v_save
                            .update(cx, |this, cx| {
                                this.save_then(window, cx, |this, window, _| {
                                    this.force_close = true;
                                    window.remove_window();
                                })
                            })
                            .ok();
                    }))
                });
            alert
                .bg(f.card)
                .title("Save Changes?")
                .description(if locked {
                    "The album has unsaved changes. They are applied when converting — closing now discards them."
                } else {
                    "The album has tag changes that weren't written to the files."
                })
                .footer(footer)
        });
    }
}
