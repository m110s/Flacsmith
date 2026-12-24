//! Convert… (Linux: convert.rs + conversion_run.rs): Output (format + quality in one
//! drop-down, estimated size, Delete Originals After Converting) and Tracks with check
//! boxes. Conversion is "in place": originals move to `Original/`, the output goes to
//! the album folder, then the converted tracks are loaded for tagging. Afterwards
//! the trash button in the header deletes `Original/` (with a list of the files).

use crate::dialogs::{self, choice_row, footer, group_title, list_card, property_row, rows_card, switch_row};
use crate::fluent::{fluent, s};
use crate::{AppView, notify, notify_error};
use flacsmith_core::conversion::plan::{self, estimate_output};
use flacsmith_core::conversion::ConversionEngine;
use flacsmith_core::library::{self, format_file_size, track_number, track_title};
use flacsmith_core::models::{AudioFile, ConversionProfile};
use flacsmith_core::settings::AppSettings;
use gpui_kit::component::{
    Disableable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariant, ButtonVariants as _},
    checkbox::Checkbox,
    scroll::ScrollableElement as _,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::path::PathBuf;

/// A conversion in progress
pub struct Running {
    pub engine: ConversionEngine,
    pub profile_name: String,
    original_dirs: Vec<PathBuf>,
    unconverted: Vec<PathBuf>,
}

struct ConvertView {
    app: WeakEntity<AppView>,
    files: Vec<AudioFile>,
    /// Track needs conversion (locked format)
    needs: Vec<bool>,
    /// (profile, label) in the drop-down: FLAC, then Opus and MP3 qualities
    choices: Vec<ConversionProfile>,
    profile: ConversionProfile,
    checked: Vec<bool>,
    delete_originals: bool,
    scroll: ScrollHandle,
}

impl ConvertView {
    /// Another format: tracks already in it are off (no conversion into the same),
    /// the rest get the default choice — those that need conversion, otherwise all
    fn apply_format(&mut self) {
        let p = self.profile;
        let any_needs = self.files.iter().zip(&self.needs).any(|(f, n)| *n && !p.already_in(f));
        self.checked = self.files.iter().zip(&self.needs).map(|(f, n)| !p.already_in(f) && (!any_needs || *n)).collect();
    }

    fn chosen(&self) -> Vec<AudioFile> {
        self.files.iter().zip(&self.checked).filter(|(_, c)| **c).map(|(f, _)| f.clone()).collect()
    }

    fn estimate(&self) -> String {
        let chosen = self.chosen();
        let n = chosen.len();
        if n == 0 {
            return "No tracks selected".into();
        }
        let input: u64 = chosen.iter().map(|f| f.file_size).sum();
        let output: u64 = chosen.iter().map(|f| estimate_output(f, self.profile)).sum();
        let change = if input > 0 {
            let pct = (output as f64 / input as f64 - 1.0) * 100.0;
            if pct <= 0.0 { format!(" ({:.0} % smaller)", -pct) } else { format!(" ({:.0} % larger)", pct) }
        } else {
            String::new()
        };
        format!("{} track{} · ~{}{}", n, if n == 1 { "" } else { "s" }, format_file_size(output), change)
    }
}

fn profile_label(p: &ConversionProfile) -> String {
    format!("{} · {}", p.format_name(), p.quality_name())
}

impl Render for ConvertView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let f = fluent(cx).clone();
        let selected = self.choices.iter().position(|p| *p == self.profile).unwrap_or(0);
        let view = cx.entity().downgrade();
        let format_row = choice_row(
            &f,
            "convert-format",
            "Format",
            Some(self.profile.format_hint()),
            self.choices.iter().map(profile_label).collect(),
            selected,
            move |i, _, cx| {
                view.update(cx, |this, cx| {
                    if let Some(p) = this.choices.get(i).copied() {
                        let format_changed = !p.same_format(&this.profile);
                        this.profile = p;
                        if format_changed {
                            this.apply_format();
                        }
                        cx.notify();
                    }
                })
                .ok();
            },
        );
        let view = cx.entity().downgrade();
        let delete_row = switch_row(
            &f,
            "convert-delete",
            "Delete Originals After Converting",
            Some("Otherwise you can delete them later"),
            self.delete_originals,
            move |on, _, cx| {
                let mut s = AppSettings::load();
                s.delete_originals = on;
                let _ = s.save();
                view.update(cx, |this, cx| {
                    this.delete_originals = on;
                    cx.notify();
                })
                .ok();
            },
        );
        let eligible = self.files.iter().filter(|f| !self.profile.already_in(f)).count();
        let n = self.checked.iter().filter(|c| **c).count();
        let all = n == eligible;
        let toggle = Button::new("convert-toggle-all")
            .ghost()
            .small()
            .label(if all { "Select None" } else { "Select All" })
            .on_click(cx.listener(move |this, _, _, cx| {
                let p = this.profile;
                this.checked = this.files.iter().map(|f| !all && !p.already_in(f)).collect();
                cx.notify();
            }));
        let rows: Vec<AnyElement> = self
            .files
            .iter()
            .enumerate()
            .map(|(i, file)| {
                let already = self.profile.already_in(file);
                let title = track_title(file).unwrap_or_else(|| file.filename.clone());
                let title = match track_number(file) {
                    Some(n) => format!("{n:02}  {title}"),
                    None => title,
                };
                let mut sub = format!("{} {}", file.codec, file.quality_string());
                if self.needs[i] {
                    sub.push_str(" · needs conversion");
                }
                if already {
                    sub.push_str(&format!(" · already {}", self.profile.format_name()));
                }
                div()
                    .id(("convert-track", i))
                    .min_h(s(52.))
                    .px(s(12.))
                    .flex()
                    .items_center()
                    .gap(s(12.))
                    .when(already, |d| d.opacity(0.55))
                    .child(
                        Checkbox::new(("convert-check", i))
                            .checked(self.checked[i])
                            .disabled(already)
                            .on_click(cx.listener(move |this, on: &bool, _, cx| {
                                this.checked[i] = *on;
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .py(s(6.))
                            .flex()
                            .flex_col()
                            .child(div().truncate().child(title))
                            .child(div().text_xs().text_color(f.text2).truncate().child(sub)),
                    )
                    .when(!already, |d| {
                        d.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| {
                            this.checked[i] = !this.checked[i];
                            cx.notify();
                        }))
                    })
                    .into_any_element()
            })
            .collect();
        let app = self.app.clone();
        let chosen = self.chosen();
        let profile = self.profile;
        dialogs::body(window)
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(s(12.))
                    .child(div().id("convert-output-title").child(group_title("Output", None)).tooltip(|window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(
                            "Converted files are written to the album folder; the originals are moved to an “Original” folder next to them.",
                        )
                        .build(window, cx)
                    }))
                    .child(rows_card(&f, vec![format_row, property_row(&f, "Estimated Size", self.estimate()), delete_row])),
            )
            .child(group_title("Tracks", Some(toggle.into_any_element())))
            .child(list_card(&f, "convert-tracks", &self.scroll, rows))
            .child(footer("convert-ok", "Cancel", "Convert", n > 0, move |_, window, cx| {
                window.close_dialog(cx);
                let chosen = chosen.clone();
                app.update(cx, |this, cx| this.start_conversion(chosen, profile, window, cx)).ok();
            }))
    }
}

impl AppView {
    pub fn open_convert(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.album.is_empty() || self.conversion.is_some() || self.saving {
            return;
        }
        if !flacsmith_core::conversion::AudioConverter::is_available() {
            notify_error(window, cx, "FFmpeg was not found — it is needed for conversion");
            return;
        }
        let files = self.album.files().clone();
        let needs = files.iter().map(|f| self.album.conversion_reason(f).is_some()).collect();
        let offered = plan::offered_formats(&files);
        if offered.is_empty() {
            notify(window, cx, "The album is already in every format offered");
            return;
        }
        let choices: Vec<ConversionProfile> = offered.iter().flat_map(|p| p.qualities()).collect();
        let profile = plan::initial_profile(self.last_profile, &offered);
        let profile = if choices.contains(&profile) { profile } else { choices[0] };
        let app = cx.entity().downgrade();
        let view = cx.new(|_| {
            let mut v = ConvertView {
                app,
                checked: vec![false; files.len()],
                files,
                needs,
                choices,
                profile,
                delete_originals: AppSettings::load().delete_originals,
                scroll: ScrollHandle::new(),
            };
            v.apply_format();
            v
        });
        dialogs::open_tool("Convert", dialogs::DIALOG_WIDTH, view, window, cx);
    }

    /// Moves the originals to `Original/` and starts FFmpeg (in the background)
    fn start_conversion(&mut self, selected: Vec<AudioFile>, profile: ConversionProfile, window: &mut Window, cx: &mut Context<Self>) {
        // Originals are moved — don't play a file that moves
        self.player_stop(cx);
        if selected.is_empty() || self.conversion.is_some() {
            return;
        }
        // Our own move must not empty the list
        self.album_watch = None;
        let prepared = plan::prepare_in_place(&self.album, selected, profile);
        let plan = match prepared {
            Ok(p) => p,
            Err(e) => {
                notify_error(window, cx, e);
                self.sync_watch(cx);
                return;
            }
        };
        let settings = AppSettings::load();
        let engine = ConversionEngine::new_in_place(
            plan.tasks,
            profile,
            plan.covers,
            settings.clean_foreign_tags,
            settings.preserve_prefixes(),
        );
        engine.start(settings.thread_count.max(1));
        self.last_profile = profile;
        self.pending_cover = plan.pending_cover;
        self.editing = None;
        self.conversion = Some(Running {
            engine,
            profile_name: profile.format_name().to_string(),
            original_dirs: plan.original_dirs,
            unconverted: plan.unconverted,
        });
        cx.notify();
    }

    /// Watcher again after a conversion that did not start
    fn sync_watch(&mut self, cx: &mut Context<Self>) {
        self.watch_album_folders();
        cx.notify();
    }

    /// Every 250 ms while converting: finished → reload, notifications
    pub fn poll_conversion(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(run) = &self.conversion else { return };
        let (done, total) = run.engine.get_progress();
        if done < total {
            cx.notify();
            return;
        }
        let run = self.conversion.take().expect("running");
        let (success, failed) = run.engine.get_results();
        let elapsed = run.engine.get_elapsed_time().map(library::format_elapsed).unwrap_or_else(|| "unknown time".into());
        // `Original/`: deleted right away (Convert › Delete Originals), otherwise the
        // trash button in the header offers it
        if AppSettings::load().delete_originals {
            for d in &run.original_dirs {
                if let Err(e) = std::fs::remove_dir_all(d) {
                    eprintln!("Failed to delete {:?}: {}", d, e);
                }
            }
        }
        // The album after converting: converted tracks + the ones not converted
        let unconverted: Vec<PathBuf> = run.unconverted.into_iter().filter(|p| p.exists()).collect();
        if success == 0 || unconverted.is_empty() {
            // The chosen cover went into every converted track — nothing stays a change
            self.pending_cover.clear();
        }
        if success > 0 {
            let mut reload = run.engine.get_successful_output_paths();
            reload.extend(unconverted);
            self.read_files(reload, true, window, cx);
            notify(window, cx, format!("Converted {} track{} in {}", success, if success == 1 { "" } else { "s" }, elapsed));
        }
        if failed > 0 {
            notify_error(window, cx, format!("Failed to convert {} file{}", failed, if failed == 1 { "" } else { "s" }));
        }
        cx.notify();
    }

    /// Confirmation with the list of exactly what is deleted (name, size) + total
    pub fn ask_delete_originals(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dirs = self.original_dirs.clone();
        if dirs.is_empty() {
            return;
        }
        let files: Vec<(PathBuf, u64)> = dirs.iter().flat_map(|d| library::files_in_tree(d)).collect();
        let total: u64 = files.iter().map(|(_, s)| s).sum();
        let n = files.len();
        // Folder shown relative to the album's parent ("CD1/Original")
        let folder_of = {
            let dirs = dirs.clone();
            move |path: &std::path::Path| -> String {
                dirs.iter()
                    .find(|d| path.starts_with(d))
                    .and_then(|d| {
                        let album = d.parent()?;
                        path.parent()?.strip_prefix(album.parent().unwrap_or(album)).ok()
                    })
                    .map(|p| p.to_string_lossy().to_string())
                    .unwrap_or_default()
            }
        };
        let single_folder = files.first().map(|(p, _)| folder_of(p)).filter(|_| dirs.len() == 1);
        let description = format!(
            "{n} file{} ({}) kept by the conversion{} will be permanently deleted. The converted tracks are not affected.",
            if n == 1 { "" } else { "s" },
            format_file_size(total),
            single_folder.as_deref().map(|f| format!(" in “{f}”")).unwrap_or_default(),
        );
        // List items: folder headers (several Original/ folders) and files
        let mut items: Vec<(Option<String>, String, u64)> = Vec::new();
        let mut last_folder = String::new();
        for (path, size) in &files {
            let folder = folder_of(path);
            if single_folder.is_none() && folder != last_folder {
                items.push((Some(folder.clone()), String::new(), 0));
                last_folder = folder;
            }
            let name = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            items.push((None, name, *size));
        }
        let view = cx.entity().downgrade();
        let scroll = ScrollHandle::new();
        window.open_alert_dialog(cx, move |alert, _, cx| {
            let f = fluent(cx).clone();
            let rows = items.iter().enumerate().map(|(i, (header, name, size))| match header {
                Some(h) => div()
                    .px(s(12.))
                    .pt(s(10.))
                    .pb(s(4.))
                    .text_xs()
                    .font_weight(FontWeight::BOLD)
                    .text_color(f.text2)
                    .child(h.clone())
                    .into_any_element(),
                None => div()
                    .id(("orig-file", i))
                    .px(s(12.))
                    .py(s(7.))
                    .flex()
                    .gap(s(12.))
                    .when(i > 0, |d| d.border_t_1().border_color(f.divider))
                    .child(div().flex_1().min_w_0().truncate().child(name.clone()))
                    .child(div().flex_none().text_color(f.text2).child(format_file_size(*size)))
                    .into_any_element(),
            });
            let (v_delete, dirs) = (view.clone(), dirs.clone());
            let footer = div()
                .w_full()
                .flex()
                .justify_end()
                .gap_2()
                .child(Button::new("orig-cancel").label("Cancel").min_w(px(96.)).on_click(|_, window, cx| window.close_dialog(cx)))
                .child(
                    Button::new("orig-delete")
                        .label("Delete")
                        .min_w(px(96.))
                        .with_variant(ButtonVariant::Danger)
                        .on_click(move |_, window, cx| {
                            window.close_dialog(cx);
                            let dirs = dirs.clone();
                            v_delete.update(cx, |this, cx| this.delete_original_dirs(&dirs, window, cx)).ok();
                        }),
                );
            alert
                .bg(f.chrome_solid)
                .width(px(470.))
                .title("Delete Original Files?")
                .description(description.clone())
                .child(
                    crate::widgets::card(&f).w_full().overflow_hidden().child(
                        div()
                            .relative()
                            .max_h(px(380.))
                            .child(
                                div()
                                    .id("orig-list")
                                    .max_h(px(380.))
                                    .overflow_y_scroll()
                                    .track_scroll(&scroll)
                                    .children(rows)
                                    .when(items.is_empty(), |d| d.child(div().p(s(12.)).child("Empty folder"))),
                            )
                            .vertical_scrollbar(&scroll),
                    ),
                )
                .footer(footer)
        });
    }

    fn delete_original_dirs(&mut self, dirs: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        let mut failed: Option<String> = None;
        for d in dirs {
            if let Err(e) = std::fs::remove_dir_all(d) {
                failed = Some(format!("Couldn't delete “{}”: {}", d.display(), e));
            }
        }
        self.original_dirs = library::original_dirs(self.album.files());
        match failed {
            Some(e) => notify_error(window, cx, e),
            None => notify(window, cx, "Original files deleted"),
        }
        cx.notify();
    }
}
