//! Edit Album… (Linux: dialogs.rs `show_edit_album_dialog` + edit_album.rs): album
//! fields, Various Artists, tracks (number / disc / artist for VA / title), Remove All
//! Other Tags. Apply makes the changes pending (Save writes them). With more albums in
//! the list "Your Album" chooses which one is edited.

use crate::dialogs::{self, choice_row, footer, group_title, rows_card, switch_row};
use crate::fluent::{Fluent, fluent, s};
use crate::widgets::{row, text_input};
use crate::AppView;
use flacsmith_core::edit_album::{AlbumEdit, TrackEdit};
use flacsmith_core::settings::AppSettings;
use gpui_kit::component::{
    Sizable as _, WindowExt as _,
    input::{Input, InputEvent, InputState},
    scroll::ScrollableElement as _,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::HashSet;

struct TrackInputs {
    id: u64,
    number: Entity<InputState>,
    disc: Entity<InputState>,
    artist: Entity<InputState>,
    title: Entity<InputState>,
}

struct EditAlbumView {
    app: WeakEntity<AppView>,
    /// Tracks of the list when the dialog opened
    files: Vec<flacsmith_core::models::AudioFile>,
    /// Albums of the list ("Your Album"); empty = one album
    albums: Vec<(String, Vec<u64>)>,
    album_ix: usize,
    album: Entity<InputState>,
    album_artist: Entity<InputState>,
    year: Entity<InputState>,
    genre: Entity<InputState>,
    total_tracks: Entity<InputState>,
    disc_total: Entity<InputState>,
    compilation: bool,
    clean_tags: bool,
    tracks: Vec<TrackInputs>,
    scroll: ScrollHandle,
}

fn input(value: &str, window: &mut Window, cx: &mut Context<EditAlbumView>) -> Entity<InputState> {
    let state = cx.new(|cx| InputState::new(window, cx).default_value(value.to_string()));
    // Total Discs decides whether the disc column is shown
    cx.subscribe(&state, |_, _, e: &InputEvent, cx| {
        if matches!(e, InputEvent::Change) {
            cx.notify();
        }
    })
    .detach();
    state
}

impl EditAlbumView {
    fn new(app: &AppView, weak: WeakEntity<AppView>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (albums, active) = app.album.album_choices();
        let albums = if albums.len() > 1 { albums } else { Vec::new() };
        let mut this = Self {
            app: weak,
            files: app.album.files().clone(),
            albums,
            album_ix: active,
            album: input("", window, cx),
            album_artist: input("", window, cx),
            year: input("", window, cx),
            genre: input("", window, cx),
            total_tracks: input("", window, cx),
            disc_total: input("", window, cx),
            compilation: false,
            clean_tags: AppSettings::load().clean_foreign_tags,
            tracks: Vec::new(),
            scroll: ScrollHandle::new(),
        };
        this.populate(window, cx);
        this
    }

    /// Tracks of the chosen album (all when there is one album)
    fn scope(&self) -> Option<HashSet<u64>> {
        self.albums.get(self.album_ix).map(|(_, ids)| ids.iter().copied().collect())
    }

    /// Fields from the chosen album
    fn populate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let scope = self.scope();
        let files: Vec<_> = self.files.iter().filter(|f| scope.as_ref().is_none_or(|s| s.contains(&f.id))).cloned().collect();
        let e = AlbumEdit::from_files(&files);
        let set = |state: &Entity<InputState>, v: &str, window: &mut Window, cx: &mut Context<Self>| {
            state.update(cx, |s, cx| s.set_value(v.to_string(), window, cx));
        };
        set(&self.album, &e.album, window, cx);
        set(&self.album_artist, &e.album_artist, window, cx);
        set(&self.year, &e.year, window, cx);
        set(&self.genre, &e.genre, window, cx);
        set(&self.total_tracks, &e.total_tracks, window, cx);
        set(&self.disc_total, &e.disc_total, window, cx);
        self.compilation = e.compilation;
        self.tracks = e
            .tracks
            .iter()
            .map(|t| TrackInputs {
                id: t.id,
                number: input(&t.number, window, cx),
                disc: input(&t.disc, window, cx),
                artist: input(&t.artist, window, cx),
                title: input(&t.title, window, cx),
            })
            .collect();
        cx.notify();
    }

    fn edit(&self, cx: &App) -> AlbumEdit {
        let v = |s: &Entity<InputState>| s.read(cx).value().to_string();
        AlbumEdit {
            album: v(&self.album),
            album_artist: v(&self.album_artist),
            year: v(&self.year),
            genre: v(&self.genre),
            total_tracks: v(&self.total_tracks),
            disc_total: v(&self.disc_total),
            compilation: self.compilation,
            tracks: self
                .tracks
                .iter()
                .map(|t| TrackEdit { id: t.id, number: v(&t.number), disc: v(&t.disc), artist: v(&t.artist), title: v(&t.title) })
                .collect(),
        }
    }

    fn apply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let edit = self.edit(cx);
        let scope = self.scope();
        window.close_dialog(cx);
        self.app
            .update(cx, |app, cx| {
                app.album.edit(|files| edit.apply(files, |f| scope.as_ref().is_none_or(|s| s.contains(&f.id))));
                app.sync(cx);
            })
            .ok();
    }
}

/// Field row (Adwaita EntryRow): small title, the field under it
fn entry_row(f: &Fluent, title: &str, state: &Entity<InputState>) -> AnyElement {
    row()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .py(s(4.))
                .flex()
                .flex_col()
                .child(div().text_xs().text_color(f.text2).child(title.to_string()))
                .child(Input::new(state).appearance(false).px_0().text_base()),
        )
        .into_any_element()
}

impl Render for EditAlbumView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let f = fluent(cx).clone();
        let multi_disc = self.disc_total.read(cx).value().trim().parse::<u32>().is_ok_and(|n| n > 1);
        let va = self.compilation;

        let mut album_rows: Vec<AnyElement> = Vec::new();
        if !self.albums.is_empty() {
            let view = cx.entity().downgrade();
            album_rows.push(choice_row(
                &f,
                "edit-part",
                "Your Album",
                Some("Other albums are left unchanged"),
                self.albums.iter().map(|(l, _)| l.clone()).collect(),
                self.album_ix,
                move |i, window, cx| {
                    view.update(cx, |this, cx| {
                        this.album_ix = i;
                        this.populate(window, cx);
                    })
                    .ok();
                },
            ));
        }
        album_rows.push(entry_row(&f, "Album", &self.album));
        album_rows.push(entry_row(&f, "Album Artist", &self.album_artist));
        album_rows.push(entry_row(&f, "Year", &self.year));
        album_rows.push(entry_row(&f, "Genre", &self.genre));
        album_rows.push(entry_row(&f, "Total Tracks", &self.total_tracks));
        album_rows.push(entry_row(&f, "Total Discs", &self.disc_total));
        let view = cx.entity().downgrade();
        album_rows.push(switch_row(
            &f,
            "edit-va",
            "Various Artists",
            Some("Compilation — set an artist for each track below"),
            va,
            move |on, window, cx| {
                view.update(cx, |this, cx| {
                    this.compilation = on;
                    if on && !this.album_artist.read(cx).value().trim().eq_ignore_ascii_case("various artists") {
                        this.album_artist.update(cx, |s, cx| s.set_value("Various Artists", window, cx));
                    }
                    cx.notify();
                })
                .ok();
            },
        ));

        let track_rows: Vec<AnyElement> = self
            .tracks
            .iter()
            .map(|t| {
                div()
                    .px(s(12.))
                    .py(s(6.))
                    .flex()
                    .items_center()
                    .gap(s(8.))
                    .child(div().w(s(52.)).flex_none().child(text_input(&t.number, &f, window, cx).small()))
                    .when(multi_disc, |d| d.child(div().w(s(44.)).flex_none().child(text_input(&t.disc, &f, window, cx).small())))
                    .when(va, |d| d.child(div().w(s(160.)).flex_none().child(text_input(&t.artist, &f, window, cx).small())))
                    .child(div().flex_1().min_w_0().child(text_input(&t.title, &f, window, cx).small()))
                    .into_any_element()
            })
            .collect();
        let header = div()
            .px(s(12.))
            .py(s(6.))
            .flex()
            .gap(s(8.))
            .text_xs()
            .text_color(f.text2)
            .child(div().w(s(52.)).flex_none().child("No."))
            .when(multi_disc, |d| d.child(div().w(s(44.)).flex_none().child("Disc")))
            .when(va, |d| d.child(div().w(s(160.)).flex_none().child("Artist")))
            .child(div().flex_1().child("Title"));

        let view = cx.entity().downgrade();
        let clean_row = switch_row(
            &f,
            "edit-clean",
            "Remove All Other Tags",
            Some("When saving, keep only standard tags (removes composer, comment, encoder…)"),
            self.clean_tags,
            move |on, _, cx| {
                let mut s = AppSettings::load();
                s.clean_foreign_tags = on;
                let _ = s.save();
                view.update(cx, |this, cx| {
                    this.clean_tags = on;
                    cx.notify();
                })
                .ok();
            },
        );

        let mut tracks_card = vec![header.into_any_element()];
        tracks_card.extend(track_rows);
        dialogs::body(window)
            .child(
                div().flex_1().min_h_0().relative().child(
                    div()
                        .id("edit-scroll")
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(s(18.))
                                .pr(s(8.))
                                .child(div().flex().flex_col().gap(s(12.)).child(group_title("Album", None)).child(rows_card(&f, album_rows)))
                                .child(div().flex().flex_col().gap(s(12.)).child(group_title("Tracks", None)).child(rows_card(&f, tracks_card)))
                                .child(rows_card(&f, vec![clean_row])),
                        ),
                )
                .vertical_scrollbar(&self.scroll),
            )
            .child(footer("edit-apply", "Cancel", "Apply", true, cx.listener(|this, _, window, cx| this.apply(window, cx))))
    }
}

pub fn open(app: &mut AppView, window: &mut Window, cx: &mut Context<AppView>) {
    if app.album.is_empty() || app.album.needs_conversion() || app.conversion.is_some() {
        return;
    }
    let weak = cx.entity().downgrade();
    let view = cx.new(|cx| EditAlbumView::new(app, weak, window, cx));
    dialogs::open_tool("Edit Album", dialogs::DIALOG_WIDTH, view, window, cx);
}
