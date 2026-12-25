//! Track list (Linux: window/track_list.rs): number (▶ on hover and while playing),
//! title (or the file name in italics) — double-click / Enter / F2 edits it in the row
//! (Enter confirms, Esc cancels, ↑ / ↓ confirm and move, leaving the field confirms),
//! subtitle (artist on compilations · file name · "WAV · needs conversion"), duration,
//! ✕ Remove from List on hover. Headers "Disc N" / album name when the list has more
//! discs / albums. Selecting a track selects its album (card, cover, tools).
//!
//! Keys on the list: ↑ / ↓ select, Space play / pause, ← / → ±5 s, Esc stop,
//! Delete remove from list.

use crate::fluent::{Fluent, glyph, glyph_sized, icon, s};
use crate::player::PlayState;
use crate::widgets::{Tip as _, card, menu_row};
use crate::{
    AppView, CancelEdit, EditNext, EditPrev, EditTitle, PlayPause, RemoveTrack, SeekBack, SeekForward, SelectNextTrack,
    SelectPrevTrack, StopPlayback, TITLE_EDIT_CONTEXT, TRACKS_CONTEXT,
};
use flacsmith_core::library::{track_number, track_title};
use flacsmith_core::models::AudioFile;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::HashSet;
use std::rc::Rc;

pub fn bind_keys(cx: &mut App) {
    let list = Some(TRACKS_CONTEXT);
    let edit = Some(TITLE_EDIT_CONTEXT);
    cx.bind_keys([
        KeyBinding::new("up", SelectPrevTrack, list),
        KeyBinding::new("down", SelectNextTrack, list),
        KeyBinding::new("enter", EditTitle, list),
        KeyBinding::new("f2", EditTitle, list),
        KeyBinding::new("space", PlayPause, list),
        KeyBinding::new("left", SeekBack, list),
        KeyBinding::new("right", SeekForward, list),
        KeyBinding::new("escape", StopPlayback, list),
        KeyBinding::new("delete", RemoveTrack, list),
        KeyBinding::new("escape", CancelEdit, edit),
        KeyBinding::new("up", EditPrev, edit),
        KeyBinding::new("down", EditNext, edit),
    ]);
}

/// How an edit ends
#[derive(Clone, Copy, PartialEq)]
enum EditEnd {
    Commit,
    Cancel,
    Move(isize),
}

/// Rows have the height of two lines whether or not there is a second line
/// (Linux: TWO_LINES_PX — a row must not grow when its track starts playing)
const ROW_HEIGHT: f32 = 60.;

impl AppView {
    // ── Selection ──────────────────────────────────────────────────────────

    /// Selects a track; its album becomes the active one
    pub fn select_track(&mut self, id: u64, cx: &mut Context<Self>) {
        self.selected_track = Some(id);
        if let Some(g) = self.album.group_of(id) {
            self.album.set_active_group(g);
        }
        if let Some(ix) = self.child_index_of(id) {
            self.list_scroll.scroll_to_item(ix);
        }
        self.sync(cx);
    }

    fn move_selection(&mut self, step: isize, cx: &mut Context<Self>) {
        let ids: Vec<u64> = self.album.files().iter().map(|f| f.id).collect();
        if ids.is_empty() {
            return;
        }
        let next = match self.selected_track.and_then(|id| ids.iter().position(|x| *x == id)) {
            Some(i) => (i as isize + step).clamp(0, ids.len() as isize - 1) as usize,
            None => 0,
        };
        self.select_track(ids[next], cx);
    }

    /// Track after / before `id` in the list
    fn neighbor(&self, id: u64, step: isize) -> Option<u64> {
        let files = self.album.files();
        let i = files.iter().position(|f| f.id == id)? as isize + step;
        (i >= 0).then(|| files.get(i as usize).map(|f| f.id)).flatten()
    }

    // ── Title edit ─────────────────────────────────────────────────────────

    pub fn start_edit(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        // Locked (the banner explains) — no field
        if self.album.needs_conversion() || self.conversion.is_some() {
            return;
        }
        let current = self.album.files().iter().find(|f| f.id == id).and_then(track_title).unwrap_or_default();
        let input = cx.new(|cx| InputState::new(window, cx).default_value(current.clone()));
        cx.subscribe_in(&input, window, move |this, _, e: &InputEvent, window, cx| match e {
            InputEvent::PressEnter { .. } => this.finish_edit(id, EditEnd::Commit, window, cx),
            // Leaving the field confirms (Linux: focus out)
            InputEvent::Blur => this.finish_edit(id, EditEnd::Commit, window, cx),
            _ => {}
        })
        .detach();
        input.update(cx, |state, cx| {
            state.focus(window, cx);
            state.set_selections(vec![(0..current.len(), false)], cx);
        });
        self.selected_track = Some(id);
        self.editing = Some((id, input));
        cx.notify();
    }

    fn finish_edit(&mut self, id: u64, end: EditEnd, window: &mut Window, cx: &mut Context<Self>) {
        let Some((editing, input)) = self.editing.take() else { return };
        if editing != id {
            self.editing = Some((editing, input));
            return;
        }
        if end != EditEnd::Cancel {
            let text = input.read(cx).value().trim().to_string();
            let new_title = (!text.is_empty()).then_some(text);
            let changed = self.album.files().iter().find(|f| f.id == id).is_some_and(|f| track_title(f) != new_title);
            if changed {
                self.album.edit(|files| {
                    if let Some(f) = files.iter_mut().find(|f| f.id == id) {
                        f.title = new_title.clone();
                        if let (Some(ct), Some(t)) = (f.cue_track.as_mut(), &new_title) {
                            ct.title = t.clone();
                        }
                    }
                });
                self.sync(cx);
            }
        }
        match end {
            EditEnd::Move(step) => match self.neighbor(id, step) {
                Some(next) => {
                    self.select_track(next, cx);
                    self.start_edit(next, window, cx);
                }
                None => self.list_focus.focus(window, cx),
            },
            EditEnd::Commit | EditEnd::Cancel => {
                if !matches!(end, EditEnd::Commit) || window.focused(cx).is_none_or(|f| f != self.list_focus) {
                    self.list_focus.focus(window, cx);
                }
            }
        }
        cx.notify();
    }

    /// Child index of the row of `id` in the list (headers are children too)
    fn child_index_of(&self, id: u64) -> Option<usize> {
        let files = self.album.files();
        let headers = list_headers(self, files);
        let i = files.iter().position(|f| f.id == id)?;
        Some(i + headers.iter().filter(|(at, _)| *at <= i).count())
    }

    fn remove_selected(&mut self, cx: &mut Context<Self>) {
        if self.conversion.is_some() {
            return;
        }
        let Some(id) = self.selected_track else { return };
        let next = self.neighbor(id, 1).or_else(|| self.neighbor(id, -1));
        self.remove_tracks(HashSet::from([id]), cx);
        if let Some(n) = next {
            self.select_track(n, cx);
        }
    }

    // ── View ───────────────────────────────────────────────────────────────

    /// Card with the track list; fills the rest of the height and scrolls inside
    pub fn render_tracks(&mut self, f: &Fluent, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let files = self.album.files().clone();
        let headers = list_headers(self, &files);
        let mut children: Vec<AnyElement> = Vec::new();
        for (i, file) in files.iter().enumerate() {
            for (_, text) in headers.iter().filter(|(at, _)| *at == i) {
                children.push(
                    div()
                        .flex_none()
                        .px(s(14.))
                        .pt(s(14.))
                        .pb(s(8.))
                        .border_b_1()
                        .border_color(f.row_line())
                        .text_sm()
                        .font_weight(FontWeight::BOLD)
                        .text_color(f.text2)
                        .truncate()
                        .child(text.clone())
                        .into_any_element(),
                );
            }
            let last = i + 1 == files.len();
            // The line belongs to the slot, the highlight is inset inside it. flex_none:
            // otherwise the rows shrink to fit the card instead of scrolling
            children.push(
                div()
                    .flex_none()
                    .h(s(ROW_HEIGHT))
                    .p(s(4.))
                    .when(!last, |d| d.border_b_1().border_color(f.row_line()))
                    .child(self.render_track_row(f, i, file, window, cx))
                    .into_any_element(),
            );
        }
        card(f)
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .key_context(TRACKS_CONTEXT)
            .track_focus(&self.list_focus)
            .on_action(cx.listener(|this, _: &SelectPrevTrack, _, cx| this.move_selection(-1, cx)))
            .on_action(cx.listener(|this, _: &SelectNextTrack, _, cx| this.move_selection(1, cx)))
            .on_action(cx.listener(|this, _: &EditTitle, window, cx| {
                if let Some(id) = this.selected_track {
                    this.start_edit(id, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &PlayPause, _, cx| {
                if let Some(id) = this.selected_track {
                    this.player_toggle(id, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &SeekBack, _, cx| this.player_seek_relative(-5_000, cx)))
            .on_action(cx.listener(|this, _: &SeekForward, _, cx| this.player_seek_relative(5_000, cx)))
            .on_action(cx.listener(|this, _: &StopPlayback, _, cx| this.player_stop(cx)))
            .on_action(cx.listener(|this, _: &RemoveTrack, _, cx| this.remove_selected(cx)))
            .child(
                div()
                    .relative()
                    .size_full()
                    .child(
                        div()
                            .id("track-rows")
                            .size_full()
                            .flex()
                            .flex_col()
                            .overflow_y_scroll()
                            .track_scroll(&self.list_scroll)
                            .children(children),
                    )
                    .vertical_scrollbar(&self.list_scroll),
            )
    }

    fn render_track_row(&self, f: &Fluent, ix: usize, file: &AudioFile, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let id = file.id;
        let selected = self.selected_track == Some(id);
        let state = self.player.state_of(id);
        let playing_row = state != PlayState::Stopped;
        let group: SharedString = format!("track-{ix}").into();
        let title = track_title(file);
        let conversion = self.album.conversion_reason(file);
        let editing = self.editing.as_ref().filter(|(e, _)| *e == id).map(|(_, input)| input.clone());

        let mut sub: Vec<String> = Vec::new();
        if file.compilation {
            sub.extend(file.artist.clone().filter(|s| !s.trim().is_empty()));
        }
        if file.cue_track.is_none() && title.is_some() {
            sub.push(file.filename.clone());
        }
        if let Some(format) = conversion {
            sub.push(format!("{format} · needs conversion"));
        }
        let sub = sub.join(" · ");

        // ▶ / ⏸ in place of the number (on hover and while the track plays)
        let number = track_number(file).map(|n| format!("{n:02}")).unwrap_or_default();
        let play_glyph = if state == PlayState::Playing { icon::PAUSE } else { icon::PLAY };
        let play_tip = if state == PlayState::Playing { "Pause (Space)" } else { "Play (Space)" };
        let num_slot = div()
            .relative()
            .flex_none()
            .w(s(30.))
            .h(s(30.))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(f.text2)
                    .when(playing_row, |d| d.opacity(0.))
                    .group_hover(group.clone(), |s| s.opacity(0.))
                    .child(number),
            )
            .child(
                div()
                    .id(("track-play", ix))
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .cursor_pointer()
                    .text_color(f.accent)
                    .when(!playing_row, |d| d.opacity(0.))
                    .group_hover(group.clone(), |s| s.opacity(1.))
                    .hover(|s| s.bg(f.subtle_hover))
                    .tip(play_tip)
                    // Selects the track and focuses the list right away, so the keys work
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.list_focus.focus(window, cx);
                            this.select_track(id, cx);
                            this.player_toggle(id, cx);
                        }),
                    )
                    .child(glyph(play_glyph)),
            );

        let title_el = match editing {
            Some(input) => div()
                .key_context(TITLE_EDIT_CONTEXT)
                .on_action(cx.listener(move |this, _: &CancelEdit, window, cx| this.finish_edit(id, EditEnd::Cancel, window, cx)))
                .on_action(cx.listener(move |this, _: &EditPrev, window, cx| this.finish_edit(id, EditEnd::Move(-1), window, cx)))
                .on_action(cx.listener(move |this, _: &EditNext, window, cx| this.finish_edit(id, EditEnd::Move(1), window, cx)))
                .child(crate::widgets::text_input(&input, f, window, cx).small())
                .into_any_element(),
            None => div()
                .truncate()
                .map(|d| match &title {
                    Some(t) => d.child(t.clone()),
                    None => d.italic().text_color(f.text2).child(file.filename.clone()),
                })
                .into_any_element(),
        };

        // Second line: the subtitle, or the progress bar while the track plays
        let line2 = if playing_row {
            self.render_progress_bar(f, ix, cx).into_any_element()
        } else {
            div().text_xs().text_color(f.text2).truncate().child(sub).into_any_element()
        };
        let duration = if playing_row {
            format!("{} / {}", fmt_ms(self.player.position_ms()), fmt_ms(self.player.length_ms()))
        } else {
            file.format_duration()
        };

        let menu_view = cx.entity().downgrade();
        div()
            .id(("track-row", ix))
            .group(group.clone())
            .size_full()
            .px(s(8.))
            .flex()
            .items_center()
            .gap(s(12.))
            .rounded(px(6.))
            .when(selected, |d| d.bg(f.accent.opacity(if f.dark { 0.22 } else { 0.15 })))
            .when(!selected, |d| d.hover(|s| s.bg(f.subtle_hover)))
            .when(title.is_none(), |d| d.tip("No title tag — showing the file name"))
            .child(num_slot)
            .child(div().flex_1().min_w_0().flex().flex_col().justify_center().gap(s(2.)).child(title_el).child(line2))
            .child(div().flex_none().text_sm().text_color(f.text2).child(duration))
            .child(
                div()
                    .id(("track-remove", ix))
                    .flex_none()
                    .size(s(28.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(4.))
                    .cursor_pointer()
                    .opacity(0.)
                    .group_hover(group, |s| s.opacity(1.))
                    .hover(|s| s.bg(f.critical.opacity(0.15)).text_color(f.critical))
                    .tip("Remove from List")
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.conversion.is_none() {
                            this.remove_tracks(HashSet::from([id]), cx);
                        }
                    }))
                    .child(glyph_sized(icon::CANCEL, 11.)),
            )
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                this.list_focus.focus(window, cx);
                this.select_track(id, cx);
                if e.click_count() >= 2 {
                    this.start_edit(id, window, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                    this.list_focus.focus(window, cx);
                    this.select_track(id, cx);
                    let state = this.player.state_of(id);
                    let view = menu_view.clone();
                    this.open_ctx_menu(
                        e.position,
                        move |menu, _, _| {
                            let (v1, v2, v3) = (view.clone(), view.clone(), view.clone());
                            let play = Rc::new(move |cx: &mut App| {
                                v1.update(cx, |this, cx| this.player_toggle(id, cx)).ok();
                            });
                            let p1 = play.clone();
                            // Always Play | Pause · Stop; what can't be done is greyed
                            // out by the state of THIS track (Linux decision)
                            menu.min_w(px(180.))
                                .item(
                                    menu_row(Some(icon::PLAY), "Play", Some("Space"))
                                        .disabled(state == PlayState::Playing)
                                        .on_click(move |_, _, cx| p1(cx)),
                                )
                                .separator()
                                .item(
                                    menu_row(Some(icon::PAUSE), "Pause", Some("Space"))
                                        .disabled(state != PlayState::Playing)
                                        .on_click(move |_, _, cx| play(cx)),
                                )
                                .item(
                                    menu_row(Some(icon::STOP), "Stop", Some("Esc"))
                                        .disabled(state == PlayState::Stopped)
                                        .on_click(move |_, _, cx| {
                                            v2.update(cx, |this, cx| this.player_stop(cx)).ok();
                                        }),
                                )
                                .separator()
                                .item(menu_row(Some(icon::CANCEL), "Remove from List", Some("Delete")).on_click(move |_, _, cx| {
                                    v3.update(cx, |this, cx| {
                                        if this.conversion.is_none() {
                                            this.remove_tracks(HashSet::from([id]), cx);
                                        }
                                    })
                                    .ok();
                                }))
                        },
                        window,
                        cx,
                    );
                }),
            )
    }

    /// Position of the playing track: bar 4 px with a 12 px knob, 14 px to grab;
    /// click or drag, the seek happens on release (Linux: the player does not move
    /// the knob while it is held)
    fn render_progress_bar(&self, f: &Fluent, ix: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let fraction = self.player.display_fraction();
        let bounds = self.player.bar_bounds.clone();
        let accent = f.accent;
        let _ = ix;
        div()
            .h(s(14.))
            .w_full()
            .flex()
            .items_center()
            .relative()
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.player.drag = this.player.fraction_at(e.position);
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                if this.player.drag.is_some() && e.pressed_button == Some(MouseButton::Left) {
                    this.player.drag = this.player.fraction_at(e.position);
                    cx.notify();
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| this.release_knob(cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, cx| this.release_knob(cx)))
            .on_children_prepainted(move |b, _, _| {
                if let Some(b) = b.first() {
                    bounds.set(Some(*b));
                }
            })
            .child(
                div().relative().w_full().h(px(4.)).rounded_full().bg(f.text3.opacity(0.35)).child(
                    div().absolute().left_0().top_0().bottom_0().w(relative(fraction)).rounded_full().bg(accent),
                ),
            )
            .child(
                div()
                    .absolute()
                    .left(relative(fraction))
                    .ml(px(-6.))
                    .size(px(12.))
                    .rounded_full()
                    .bg(accent)
                    .border_2()
                    .border_color(white().opacity(0.9)),
            )
    }
}

impl AppView {
    fn release_knob(&mut self, cx: &mut Context<Self>) {
        if let Some(f) = self.player.drag.take() {
            self.player_seek_fraction(f, cx);
        }
    }
}

/// Headers in the list: (index of the first track under it, text). More albums →
/// album name (+ "· Disc N"); one album with more discs → "Disc N"
fn list_headers(this: &AppView, files: &[AudioFile]) -> Vec<(usize, String)> {
    let groups = this.album.groups();
    let multi_album = groups.len() > 1;
    let multi_disc = {
        let mut discs = files.iter().map(|f| f.disc_number.unwrap_or(1));
        let first = discs.next();
        discs.any(|d| Some(d) != first)
    };
    if !multi_album && !multi_disc {
        return Vec::new();
    }
    let (labels, _) = if multi_album { this.album.album_choices() } else { (Vec::new(), 0) };
    let key = |f: &AudioFile| {
        (if multi_album { this.album.group_of(f.id).unwrap_or(0) } else { 0 }, f.disc_number.unwrap_or(1))
    };
    let mut out = Vec::new();
    let mut prev: Option<(u32, u32)> = None;
    for (i, f) in files.iter().enumerate() {
        let k = key(f);
        let text = match prev {
            p if multi_album && p.map(|p| p.0) != Some(k.0) => {
                let name = groups
                    .iter()
                    .position(|g| g.id == k.0)
                    .and_then(|i| labels.get(i).map(|(l, _)| l.clone()))
                    .unwrap_or_else(|| "(No Album Title)".into());
                Some(if multi_disc { format!("{name} · Disc {}", k.1) } else { name })
            }
            p if multi_disc && p.map(|p| p.1) != Some(k.1) => Some(format!("Disc {}", k.1)),
            _ => None,
        };
        if let Some(t) = text {
            out.push((i, t));
        }
        prev = Some(k);
    }
    out
}

/// m:ss
pub fn fmt_ms(ms: u64) -> String {
    let s = ms / 1000;
    format!("{}:{:02}", s / 60, s % 60)
}
