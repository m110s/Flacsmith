//! Tags from Filenames… (Linux: dialogs.rs + filenames.rs): pattern, Only Fill Empty
//! Tags (remembered), Your Album / Apply To (more albums or discs), Preview — exactly
//! what Apply does (`plan_from_filenames`), with a summary above the list. Apply only
//! with real changes; the changes are pending until Save.

use crate::dialogs::{self, choice_row, footer, group_title, list_card, rows_card, switch_row};
use crate::fluent::{fluent, s};
use crate::AppView;
use flacsmith_core::filename_tags::{FILENAME_PATTERNS, FILENAME_PATTERN_HELP, plan_from_filenames};
use flacsmith_core::models::album_parts::{Part, disc_parts};
use flacsmith_core::models::AudioFile;
use flacsmith_core::settings::AppSettings;
use gpui_kit::component::WindowExt as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

struct NamesView {
    app: WeakEntity<AppView>,
    files: Vec<AudioFile>,
    pattern: usize,
    only_empty: bool,
    /// (title, subtitle, parts) of the "Your Album" / "Apply To" row
    parts: Option<(&'static str, &'static str, Vec<Part>)>,
    part: usize,
    scroll: ScrollHandle,
}

impl NamesView {
    fn scope(&self) -> Vec<AudioFile> {
        let part = self.parts.as_ref().and_then(|(_, _, p)| p.get(self.part).cloned()).unwrap_or(Part::All);
        self.files.iter().filter(|f| part.contains(f)).cloned().collect()
    }
}

impl Render for NamesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let f = fluent(cx).clone();
        let pattern = FILENAME_PATTERNS[self.pattern];
        let plans = plan_from_filenames(&self.scope(), pattern, self.only_empty);

        let view = cx.entity().downgrade();
        let mut top: Vec<AnyElement> = vec![choice_row(
            &f,
            "names-pattern",
            "Pattern",
            None,
            FILENAME_PATTERNS.iter().map(|p| p.to_string()).collect(),
            self.pattern,
            move |i, _, cx| {
                view.update(cx, |this, cx| {
                    this.pattern = i;
                    cx.notify();
                })
                .ok();
            },
        )];
        let view = cx.entity().downgrade();
        top.push(switch_row(
            &f,
            "names-only-empty",
            "Only Fill Empty Tags",
            Some("Off: replace existing tags with values from the file names"),
            self.only_empty,
            move |on, _, cx| {
                let mut s = AppSettings::load();
                s.names_only_fill_empty = on;
                let _ = s.save();
                view.update(cx, |this, cx| {
                    this.only_empty = on;
                    cx.notify();
                })
                .ok();
            },
        ));
        if let Some((title, subtitle, parts)) = &self.parts {
            let view = cx.entity().downgrade();
            top.push(choice_row(
                &f,
                "names-part",
                title,
                Some(subtitle),
                parts.iter().map(|p| if *p == Part::All { "All Discs".to_string() } else { p.label() }).collect(),
                self.part,
                move |i, _, cx| {
                    view.update(cx, |this, cx| {
                        this.part = i;
                        cx.notify();
                    })
                    .ok();
                },
            ));
        }

        let rows: Vec<AnyElement> = plans
            .iter()
            .map(|plan| {
                let (sub, dim) = if !plan.changes.is_empty() {
                    (plan.changes.join(" · "), false)
                } else if !plan.blocked.is_empty() {
                    (format!("Kept — already tagged ({})", plan.blocked.join(" · ")), true)
                } else {
                    ("No changes".to_string(), true)
                };
                div()
                    .min_h(s(52.))
                    .px(s(12.))
                    .py(s(6.))
                    .flex()
                    .flex_col()
                    .justify_center()
                    .when(dim, |d| d.opacity(0.55))
                    .child(div().truncate().child(plan.filename.clone()))
                    .child(div().text_xs().text_color(f.text2).truncate().child(sub))
                    .into_any_element()
            })
            .collect();

        let changing = plans.iter().filter(|p| !p.changes.is_empty()).count();
        let kept = plans.iter().filter(|p| p.changes.is_empty() && !p.blocked.is_empty()).count();
        let tracks = |n: usize| format!("{n} track{}", if n == 1 { "" } else { "s" });
        let status = if changing > 0 {
            let mut t = format!("{} will change", tracks(changing));
            if kept > 0 {
                t.push_str(&format!(" · {} kept because already tagged", tracks(kept)));
            }
            t
        } else if kept > 0 {
            format!("Nothing to change — {} already tagged. Turn off “Only Fill Empty Tags” to replace their tags.", tracks(kept))
        } else {
            "Nothing to change — the file names already match the tags, or don't fit this pattern.".to_string()
        };

        let app = self.app.clone();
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
                            .child(group_title("File Name Pattern", None))
                            .child(div().text_sm().text_color(f.text2).child(FILENAME_PATTERN_HELP)),
                    )
                    .child(rows_card(&f, top)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(s(2.))
                    .child(group_title("Preview", None))
                    .child(div().text_sm().text_color(f.text2).child(status)),
            )
            .child(list_card(&f, "names-list", &self.scroll, rows))
            .child(footer("names-apply", "Cancel", "Apply", changing > 0, move |_, window, cx| {
                window.close_dialog(cx);
                let plans = plans.clone();
                app.update(cx, |app, cx| {
                    app.album.edit(|files| {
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
                    app.sync(cx);
                })
                .ok();
            }))
    }
}

pub fn open(app: &mut AppView, window: &mut Window, cx: &mut Context<AppView>) {
    if app.album.is_empty() || app.album.needs_conversion() || app.conversion.is_some() {
        return;
    }
    let files = app.album.files().clone();
    // More albums → "Your Album" (the active one chosen); one album with more discs
    // → "Apply To" (All Discs / Disc N)
    let (albums, active) = app.album.album_choices();
    let (parts, part) = if albums.len() > 1 {
        let parts: Vec<Part> = albums.into_iter().map(|(l, ids)| Part::Album(l, ids)).collect();
        (Some(("Your Album", "Other albums are left unchanged", parts)), active)
    } else {
        let parts = disc_parts(&files);
        ((!parts.is_empty()).then_some(("Apply To", "Other discs are left unchanged", parts)), 0)
    };
    let weak = cx.entity().downgrade();
    let view = cx.new(|_| NamesView {
        app: weak,
        files,
        pattern: 0,
        only_empty: AppSettings::load().names_only_fill_empty,
        parts,
        part,
        scroll: ScrollHandle::new(),
    });
    dialogs::open_tool("Tags from Filenames", dialogs::DIALOG_WIDTH, view, window, cx);
}
