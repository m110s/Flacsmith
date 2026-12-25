//! MusicBrainz… (Linux: dialogs.rs `show_musicbrainz_dialog` + mb_dialog.rs): Your
//! Album (which album / disc the release is for, ✓ = done), Album and Artist to search
//! for, Only Fill Empty Tags and Set Track Titles (remembered), Releases (✓ = same
//! number of tracks; double-click or the eye = preview), Apply. The changes are
//! pending until Save. More parts: after Apply the next part is chosen, its fields are
//! filled and the results wait for Search.

use crate::dialogs::{self, choice_row, footer, group_title, list_card, property_row, rows_card, switch_row};
use crate::fluent::{Fluent, fluent, glyph, glyph_sized, icon, s};
use crate::widgets::{Tip as _, icon_label, row};
use crate::AppView;
use flacsmith_core::album::Album;
use flacsmith_core::mb_apply;
use flacsmith_core::mb_parts::{self, MbPart};
use flacsmith_core::musicbrainz::{self, Fit, MbRelease, MbReleaseDetail};
use flacsmith_core::settings::AppSettings;
use gpui_kit::component::{
    Disableable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    input::{Input, InputEvent, InputState},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::{HashMap, HashSet};

/// Segoe "View" (the eye of the Linux preview button)
const EYE: char = '\u{E890}';

struct MbView {
    app: WeakEntity<AppView>,
    parts: Vec<MbPart>,
    done: Vec<bool>,
    part: usize,
    album_q: Entity<InputState>,
    artist_q: Entity<InputState>,
    only_empty: bool,
    set_titles: bool,
    results: Vec<MbRelease>,
    selected: Option<usize>,
    /// Message under "Releases"; `None` with results = counts of matching releases
    status: Option<String>,
    busy: bool,
    /// Answers of an older search / fetch are ignored
    generation: u64,
    cache: HashMap<String, MbReleaseDetail>,
    /// Something was applied: Cancel is no longer "undo" → Close
    applied: bool,
    scroll: ScrollHandle,
}

fn query_input(window: &mut Window, cx: &mut Context<MbView>) -> Entity<InputState> {
    let state = cx.new(|cx| InputState::new(window, cx));
    // Enter in the fields searches (it does not apply)
    cx.subscribe_in(&state, window, |this, _, e: &InputEvent, window, cx| {
        if matches!(e, InputEvent::PressEnter { .. }) {
            this.search(window, cx);
        }
    })
    .detach();
    state
}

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

fn plural(n: usize, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}

impl MbView {
    fn album<R>(&self, cx: &App, f: impl FnOnce(&Album) -> R) -> Option<R> {
        self.app.upgrade().map(|app| f(&app.read(cx).album))
    }

    fn current(&self) -> MbPart {
        self.parts[self.part].clone()
    }

    /// Search fields for the chosen part (they can still be changed)
    fn prefill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let part = self.current();
        let (album, artist) = self.album(cx, |a| mb_parts::search_fields(a, &part)).unwrap_or_default();
        self.album_q.update(cx, |s, cx| s.set_value(album, window, cx));
        self.artist_q.update(cx, |s, cx| s.set_value(artist, window, cx));
    }

    fn clear_results(&mut self) {
        self.generation += 1;
        self.results.clear();
        self.selected = None;
        self.busy = false;
    }

    fn pick_part(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        if i == self.part {
            return;
        }
        self.part = i;
        self.prefill(window, cx);
        cx.notify();
    }

    fn search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let album = self.album_q.read(cx).value().to_string();
        let artist = self.artist_q.read(cx).value().to_string();
        self.clear_results();
        if album.trim().is_empty() {
            self.status = Some("Enter an album title to search.".into());
            cx.notify();
            return;
        }
        self.busy = true;
        self.status = Some("Searching MusicBrainz…".into());
        let generation = self.generation;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx.background_spawn(async move { musicbrainz::search_releases(&album, &artist, 25) }).await;
            this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                this.busy = false;
                match result {
                    Err(e) => this.status = Some(e),
                    Ok(list) if list.is_empty() => this.status = Some("No matching releases found.".into()),
                    Ok(list) => {
                        this.results = list;
                        this.status = None;
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Tracks of the release `ix` (from the cache or MusicBrainz), then `then`
    fn with_detail(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, MbReleaseDetail, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let Some(mbid) = self.results.get(ix).map(|r| r.id.clone()) else { return };
        self.selected = Some(ix);
        if let Some(detail) = self.cache.get(&mbid).cloned() {
            self.loaded(&detail, cx);
            then(self, detail, window, cx);
            return;
        }
        self.busy = true;
        self.status = Some("Loading tracks…".into());
        let generation = self.generation;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx.background_spawn(async move { musicbrainz::fetch_release(&mbid) }).await;
            this.update_in(cx, |this, window, cx| {
                if this.generation != generation {
                    return;
                }
                this.busy = false;
                match result {
                    Err(e) => this.status = Some(e),
                    Ok(detail) => {
                        this.cache.insert(detail.release.id.clone(), detail.clone());
                        this.loaded(&detail, cx);
                        then(this, detail, window, cx);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Release loaded: status, and the part with its titles when the chosen one has none
    fn loaded(&mut self, detail: &MbReleaseDetail, cx: &mut Context<Self>) {
        let (parts, done, current) = (self.parts.clone(), self.done.clone(), self.part);
        if let Some(i) = self.album(cx, |a| mb_parts::auto_part(a, &parts, &done, current, detail)).flatten() {
            // Chosen by the release: the search fields stay as they are
            self.part = i;
        }
        self.status = Some(format!(
            "Loaded “{}” — {}. Apply to fill tags.",
            detail.release.title,
            plural(detail.tracks.len(), "track")
        ));
        cx.notify();
    }

    fn preview(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.with_detail(ix, window, cx, |this, detail, window, cx| open_preview(this, detail, window, cx));
    }

    fn apply_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.selected {
            self.with_detail(ix, window, cx, |this, detail, window, cx| this.apply(detail, window, cx));
        }
    }

    /// Fill the chosen part from the release (pending changes)
    fn apply(&mut self, detail: MbReleaseDetail, window: &mut Window, cx: &mut Context<Self>) {
        let part = self.current();
        let more = self.parts.len() > 1;
        // A single-disc release does not go over more discs at once (they would all
        // get the same titles) — a disc has to be chosen
        if more && detail.disc_count <= 1 && (part.ids.is_none() || part.as_discs) {
            crate::notify(
                window,
                cx,
                if part.as_discs {
                    "This release is a single disc — choose one of your albums in “Your Album”"
                } else {
                    "This release is a single disc — choose which disc it is for in “Your Album”"
                },
            );
            return;
        }
        let Some(prepared) = self.album(cx, |a| mb_parts::files_for(a, &part, &detail)).flatten() else {
            crate::notify(
                window,
                cx,
                "Can’t tell which of your albums is which disc of this release — set disc numbers in Edit Album",
            );
            return;
        };
        let (only_empty, set_titles) = (self.only_empty, self.set_titles);
        let Some(outcome) = self
            .app
            .update(cx, |app, cx| {
                let merge: HashSet<u32> = if part.as_discs {
                    prepared.iter().filter_map(|f| app.album.group_of(f.id)).collect()
                } else {
                    HashSet::new()
                };
                let outcome = app.album.edit(|files| {
                    let mut sub = prepared;
                    let o = mb_apply::apply_release(&mut sub, &detail, only_empty, set_titles);
                    for s in sub {
                        if let Some(f) = files.iter_mut().find(|f| f.id == s.id) {
                            *f = s;
                        }
                    }
                    o
                });
                // The albums were discs of one release → one album from now on
                if merge.len() > 1 {
                    app.album.merge_groups(&merge);
                }
                app.sync(cx);
                outcome
            })
            .ok()
        else {
            return;
        };

        // More parts: ✓ for this one, then the next one not done yet (its search
        // fields, the results cleared — waits for Search). The last one / the whole
        // album / all albums as discs → close.
        let cur = self.part;
        let next = if more {
            self.done[cur] = true;
            if part.ids.is_none() || part.as_discs {
                None
            } else {
                (0..self.parts.len()).find(|i| self.parts[*i].ids.is_some() && !self.parts[*i].as_discs && !self.done[*i])
            }
        } else {
            None
        };
        match next {
            None => window.close_dialog(cx),
            Some(i) => {
                // A separate album carries its new name (from the release)
                if self.parts[cur].is_album {
                    let p = self.parts[cur].clone();
                    if let Some(name) = self.album(cx, |a| mb_parts::scope_files(a, &p).first().and_then(|f| f.album.clone())).flatten() {
                        self.parts[cur].label = name;
                    }
                }
                self.part = i;
                self.prefill(window, cx);
                self.clear_results();
                self.status = Some(format!("Now “{}” — adjust the search if needed, then Search.", self.parts[i].label));
                self.applied = true;
                self.album_q.update(cx, |s, cx| s.focus(window, cx));
                cx.notify();
            }
        }
        if outcome.unknown_disc > 0 {
            crate::notify(
                window,
                cx,
                format!(
                    "Titles not filled for {} — disc number unknown. Set it in Edit Album, then apply again.",
                    plural(outcome.unknown_disc as usize, "track")
                ),
            );
        } else if outcome.changed == 0 {
            crate::notify(
                window,
                cx,
                if only_empty {
                    "No tags changed — the album is already tagged (turn off “Only Fill Empty Tags” to replace)"
                } else {
                    "No tags changed — the album already has these tags"
                },
            );
        }
    }

    fn release_row(&self, f: &Fluent, ix: usize, r: &MbRelease, why: Option<String>, cx: &mut Context<Self>) -> AnyElement {
        let selected = self.selected == Some(ix);
        div()
            .id(("mb-release", ix))
            .min_h(s(52.))
            .pl(s(12.))
            .pr(s(8.))
            .flex()
            .items_center()
            .gap(s(12.))
            .when(selected, |d| d.bg(f.subtle_pressed))
            .when(!selected, |d| d.hover(|d| d.bg(f.subtle_hover)))
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                if e.click_count() >= 2 {
                    this.preview(ix, window, cx);
                } else {
                    this.selected = Some(ix);
                    cx.notify();
                }
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .py(s(6.))
                    .flex()
                    .flex_col()
                    .child(div().truncate().child(r.title.clone()))
                    .child(div().text_xs().text_color(f.text2).truncate().child(r.summary())),
            )
            .when_some(why, |d, why| {
                d.child(div().id(("mb-fits", ix)).text_color(f.success).child(glyph(icon::CHECK_MARK)).tip(why))
            })
            .child(
                Button::new(("mb-preview", ix))
                    .ghost()
                    .small()
                    .child(glyph_sized(EYE, 14.))
                    .tooltip("Preview all tags")
                    .on_click(cx.listener(move |this, _, window, cx| this.preview(ix, window, cx))),
            )
            .into_any_element()
    }
}

impl Render for MbView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let f = fluent(cx).clone();
        let part = self.current();

        // Your Album: our album to compare with the releases; more albums / discs →
        // which part the release is for (✓ = done)
        let summary = self.album(cx, |a| mb_parts::summary(a, &part)).unwrap_or_default();
        let mut search_rows: Vec<AnyElement> = Vec::new();
        if self.parts.len() > 1 {
            let view = cx.entity().downgrade();
            search_rows.push(choice_row(
                &f,
                "mb-part",
                "Your Album",
                Some(&summary),
                self.parts
                    .iter()
                    .zip(&self.done)
                    .map(|(p, done)| if *done { format!("✓ {}", p.label) } else { p.label.clone() })
                    .collect(),
                self.part,
                move |i, window, cx| {
                    view.update(cx, |this, cx| this.pick_part(i, window, cx)).ok();
                },
            ));
        } else {
            search_rows.push(property_row(&f, "Your Album", summary));
        }
        search_rows.push(entry_row(&f, "Album", &self.album_q));
        search_rows.push(entry_row(&f, "Artist", &self.artist_q));

        let view = cx.entity().downgrade();
        let only_empty = switch_row(&f, "mb-only-empty", "Only Fill Empty Tags", None, self.only_empty, move |on, _, cx| {
            let mut s = AppSettings::load();
            s.mb_only_fill_empty = on;
            let _ = s.save();
            view.update(cx, |this, cx| {
                this.only_empty = on;
                cx.notify();
            })
            .ok();
        });
        let view = cx.entity().downgrade();
        let titles = switch_row(
            &f,
            "mb-titles",
            "Set Track Titles",
            Some("Match titles by track number"),
            self.set_titles,
            move |on, _, cx| {
                let mut s = AppSettings::load();
                s.mb_set_track_titles = on;
                let _ = s.save();
                view.update(cx, |this, cx| {
                    this.set_titles = on;
                    cx.notify();
                })
                .ok();
            },
        );

        // Releases with ✓ when they fit the chosen part (the whole part or one disc)
        let fits: Vec<Option<String>> =
            self.album(cx, |a| self.results.iter().map(|r| mb_parts::why_fits(a, &part, r)).collect()).unwrap_or_default();
        let status = self.status.clone().unwrap_or_else(|| {
            let matching = fits.iter().filter(|w| w.is_some()).count();
            let ours = self.album(cx, |a| mb_parts::scope_files(a, &part).len()).unwrap_or(0);
            if part.as_discs {
                let n = self.album(cx, |a| mb_parts::albums_of(a, &part).len()).unwrap_or(0);
                format!(
                    "{} · {matching} have your {n} albums as discs ({ours} tracks) ✓. Double-click to preview.",
                    plural(self.results.len(), "release")
                )
            } else {
                format!(
                    "{} · {matching} match your album ({ours} tracks) ✓. Double-click to preview.",
                    plural(self.results.len(), "release")
                )
            }
        });
        let results = self.results.clone();
        let rows: Vec<AnyElement> =
            results.iter().enumerate().map(|(i, r)| self.release_row(&f, i, r, fits.get(i).cloned().flatten(), cx)).collect();

        let search_btn = Button::new("mb-search")
            .min_w(px(96.))
            .child(icon_label(glyph(icon::SEARCH), "Search"))
            .disabled(self.busy)
            .on_click(cx.listener(|this, _, window, cx| this.search(window, cx)));
        let view = cx.entity().downgrade();
        dialogs::body(window)
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(s(12.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(s(2.))
                            .child(group_title("Search MusicBrainz", Some(search_btn.into_any_element())))
                            .child(div().text_sm().text_color(f.text2).child("Find this album in the open MusicBrainz database.")),
                    )
                    .child(rows_card(&f, search_rows))
                    .child(rows_card(&f, vec![only_empty, titles])),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(s(2.))
                    .child(group_title("Releases", None))
                    .child(div().text_sm().text_color(f.text2).child(status)),
            )
            .child(list_card(&f, "mb-results", &self.scroll, rows))
            .child(footer(
                "mb-apply",
                if self.applied { "Close" } else { "Cancel" },
                "Apply",
                self.selected.is_some() && !self.busy,
                move |_, window, cx| {
                    view.update(cx, |this, cx| this.apply_selected(window, cx)).ok();
                },
            ))
    }
}

/// Preview of a release: MusicBrainz tracks next to ours, paired the same way Apply
/// pairs them (disc + track number); Close (back to the releases) / Apply (this one)
struct PreviewView {
    mb: WeakEntity<MbView>,
    detail: MbReleaseDetail,
    release_line: String,
    /// "Your albums as discs: …" (green when known which album is which disc)
    discs_line: Option<(String, bool)>,
    count_line: (String, bool),
    /// (number, MusicBrainz title, our file name, our title); `None` = missing on that side
    rows: Vec<(String, Option<String>, Option<(String, Option<String>)>)>,
    mb_count: usize,
    local_count: usize,
    show_tags: bool,
    scroll: ScrollHandle,
}

fn open_preview(mb: &mut MbView, detail: MbReleaseDetail, window: &mut Window, cx: &mut Context<MbView>) {
    let part = mb.current();
    let Some((prepared, scope_default, albums)) = mb.album(cx, |a| {
        (
            mb_parts::files_for(a, &part, &detail),
            mb_parts::scope_files(a, &part),
            part.as_discs.then(|| mb_parts::albums_of(a, &part)),
        )
    }) else {
        return;
    };

    let r = &detail.release;
    let mut info: Vec<String> = vec![format!("Artist: {}", r.artist)];
    info.extend(r.year().map(|y| format!("Year: {y}")));
    info.extend(r.date.as_ref().map(|d| format!("Date: {d}")));
    info.extend(r.country.as_ref().map(|c| format!("Country: {c}")));
    info.extend(r.label.as_ref().map(|l| format!("Label: {l}")));
    if detail.disc_count > 1 {
        info.push(format!("Discs: {}", detail.disc_count));
    }

    // "All Albums as Discs": which album goes to which disc
    let discs_line = albums.map(|albums| match &prepared {
        Some(files) => {
            let names: Vec<String> = albums
                .iter()
                .map(|a| {
                    let disc = files.iter().find(|f| f.id == a[0].id).and_then(|f| f.disc_number).unwrap_or(0);
                    let name = a[0].album.clone().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "Unknown Album".into());
                    format!("“{name}” → disc {disc}")
                })
                .collect();
            (format!("Your albums as discs: {}", names.join("    ·    ")), true)
        }
        None => ("Your albums as discs: can’t tell which album is which disc — set disc numbers in Edit Album".into(), false),
    });

    let scope = prepared.unwrap_or(scope_default);
    let multi = detail.disc_count > 1;
    let matches = mb_apply::match_tracks(&scope, &detail);
    let mut rows: Vec<(String, Option<String>, Option<(String, Option<String>)>)> = detail
        .tracks
        .iter()
        .enumerate()
        .map(|(k, t)| {
            let num = if multi { format!("{}-{:02}", t.disc, t.position) } else { format!("{:02}", t.position) };
            let local = matches.iter().position(|m| *m == Some(k)).map(|i| (scope[i].filename.clone(), scope[i].title.clone()));
            (num, Some(t.title.clone()), local)
        })
        .collect();
    // Our tracks without a pair go last
    rows.extend(
        (0..scope.len()).filter(|i| matches[*i].is_none()).map(|i| ("—".to_string(), None, Some((scope[i].filename.clone(), scope[i].title.clone())))),
    );

    let fit = detail.release.fit(&mb_apply::disc_groups(&scope));
    let mb_count = detail.tracks.len();
    let mb_part = if multi { format!("{mb_count} tracks on {} discs", detail.disc_count) } else { format!("{mb_count} tracks") };
    let note = match fit {
        Fit::Whole => String::new(),
        Fit::Disc(d) => format!("    —  matches disc {d}; only disc {d} will be filled"),
        Fit::DiscUnknown => "    —  a disc matches, but your tracks have no disc number; set it in Edit Album".into(),
        Fit::No => "    —  counts differ".into(),
    };
    let count_line = (
        format!("MusicBrainz: {mb_part}    ·    Your files: {} tracks{note}", scope.len()),
        matches!(fit, Fit::Whole | Fit::Disc(_)),
    );

    let title = detail.release.title.clone();
    let weak = cx.entity().downgrade();
    let view = cx.new(|_| PreviewView {
        mb: weak,
        release_line: info.join("      "),
        discs_line,
        count_line,
        rows,
        mb_count,
        local_count: scope.len(),
        detail,
        show_tags: false,
        scroll: ScrollHandle::new(),
    });
    let width = (f32::from(window.viewport_size().width) - 48.).clamp(640., 960.);
    window.open_dialog(cx, move |dialog, _, cx| {
        let f = fluent(cx).clone();
        let view = view.clone();
        dialog
            .bg(f.chrome_solid)
            .title(title.clone())
            .w(px(width))
            .on_ok(|_, _, _| false)
            .content(move |content, _, _| content.child(view.clone()))
    });
}

impl Render for PreviewView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let f = fluent(cx).clone();
        let colored = |(text, ok): &(String, bool)| {
            div().text_sm().text_color(if *ok { f.success } else { f.critical }).child(text.clone())
        };
        let half = || div().flex_1().min_w_0().flex().items_center().gap(s(12.));
        let show_tags = self.show_tags;
        let rows: Vec<AnyElement> = self
            .rows
            .iter()
            .map(|(num, mb, local)| {
                let local_text = local.as_ref().map(|(name, title)| {
                    if show_tags {
                        title.clone().filter(|t| !t.trim().is_empty()).unwrap_or_else(|| "(no title)".into())
                    } else {
                        name.clone()
                    }
                });
                div()
                    .min_h(s(36.))
                    .px(s(12.))
                    .flex()
                    .items_center()
                    .child(
                        half()
                            .child(div().w(s(36.)).flex_none().text_color(f.text2).child(num.clone()))
                            .child(div().flex_1().truncate().when(mb.is_none(), |d| d.text_color(f.text3)).child(mb.clone().unwrap_or("—".into()))),
                    )
                    .child(
                        half().child(
                            div().flex_1().truncate().when(local_text.is_none(), |d| d.text_color(f.text3)).child(local_text.unwrap_or("—".into())),
                        ),
                    )
                    .into_any_element()
            })
            .collect();

        let mb = self.mb.clone();
        let detail = self.detail.clone();
        dialogs::body(window)
            .gap(s(10.))
            .child(div().flex_none().font_weight(FontWeight::BOLD).child("Release"))
            .child(div().flex_none().text_sm().child(self.release_line.clone()))
            .when_some(self.discs_line.as_ref(), |d, line| d.child(colored(line)))
            .child(colored(&self.count_line))
            .child(
                div()
                    .flex_none()
                    .px(s(12.))
                    .pt(s(4.))
                    .flex()
                    .items_center()
                    .font_weight(FontWeight::BOLD)
                    .child(
                        half()
                            .child(div().w(s(36.)).flex_none().child("#"))
                            .child(div().flex_1().child(format!("MusicBrainz ({})", self.mb_count))),
                    )
                    .child(
                        half().child(div().flex_1().child(format!("Your files ({})", self.local_count))).child(
                            Button::new("mb-show-tags")
                                .min_w(px(128.))
                                .label(if show_tags { "Show Filenames" } else { "Show Tags" })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.show_tags = !this.show_tags;
                                    cx.notify();
                                })),
                        ),
                    ),
            )
            .child(list_card(&f, "mb-preview-list", &self.scroll, rows))
            .child(footer("mb-preview-apply", "Close", "Apply", true, move |_, window, cx| {
                // This release → pending changes; closes the preview (and the
                // MusicBrainz dialog when there is no other part left)
                window.close_dialog(cx);
                let detail = detail.clone();
                mb.update(cx, |this, cx| this.apply(detail, window, cx)).ok();
            }))
    }
}

pub fn open(app: &mut AppView, window: &mut Window, cx: &mut Context<AppView>) {
    if app.album.is_empty() || app.album.needs_conversion() || app.conversion.is_some() {
        return;
    }
    let parts = mb_parts::parts(&app.album);
    // More albums: starts from the active one
    let part = if parts.len() > 1 && parts.iter().filter(|p| !p.as_discs).all(|p| p.is_album) {
        app.album.album_choices().1.min(parts.len() - 1)
    } else {
        0
    };
    let settings = AppSettings::load();
    let weak = cx.entity().downgrade();
    let view = cx.new(|cx| MbView {
        app: weak,
        done: vec![false; parts.len()],
        parts,
        part,
        album_q: query_input(window, cx),
        artist_q: query_input(window, cx),
        only_empty: settings.mb_only_fill_empty,
        set_titles: settings.mb_set_track_titles,
        results: Vec::new(),
        selected: None,
        status: Some(String::new()),
        busy: false,
        generation: 0,
        cache: HashMap::new(),
        applied: false,
        scroll: ScrollHandle::new(),
    });
    // The fields need the album, which is borrowed while this runs: fill them next
    let v = view.clone();
    window.defer(cx, move |window, cx| {
        v.update(cx, |this, cx| {
            this.prefill(window, cx);
            this.album_q.update(cx, |s, cx| s.focus(window, cx));
        });
    });
    dialogs::open_tool("MusicBrainz", dialogs::DIALOG_WIDTH, view, window, cx);
}
