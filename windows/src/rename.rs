//! Rename Files… (Linux: dialogs.rs `show_rename_dialog` + rename.rs): pattern, New
//! Names (new name + current one / "Unchanged"), Restore Original Names. Rename works
//! on the disk right away and reloads the album. With unsaved changes the album is
//! saved first (names are made from the tags).

use crate::dialogs::{self, choice_row, footer, group_title, list_card, rows_card};
use crate::fluent::{fluent, s};
use crate::{AppView, notify, notify_error};
use flacsmith_core::models::AudioFile;
use flacsmith_core::rename::{self, PATTERN_HELP, RENAME_PATTERNS};
use gpui_kit::component::{
    Disableable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::path::PathBuf;

struct RenameView {
    app: WeakEntity<AppView>,
    files: Vec<AudioFile>,
    originals: Vec<PathBuf>,
    pattern: usize,
    scroll: ScrollHandle,
}

impl Render for RenameView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let f = fluent(cx).clone();
        let pattern = RENAME_PATTERNS[self.pattern];
        let view = cx.entity().downgrade();
        let pattern_row = choice_row(
            &f,
            "rename-pattern",
            "Pattern",
            None,
            RENAME_PATTERNS.iter().map(|p| p.to_string()).collect(),
            self.pattern,
            move |i, _, cx| {
                view.update(cx, |this, cx| {
                    this.pattern = i;
                    cx.notify();
                })
                .ok();
            },
        );
        let any_change = self.files.iter().any(|file| rename::new_file_name(pattern, file) != file.filename);
        let rows: Vec<AnyElement> = self
            .files
            .iter()
            .map(|file| {
                let new_name = rename::new_file_name(pattern, file);
                let unchanged = new_name == file.filename;
                div()
                    .min_h(s(52.))
                    .px(s(12.))
                    .py(s(6.))
                    .flex()
                    .flex_col()
                    .justify_center()
                    .when(unchanged, |d| d.opacity(0.55))
                    .child(div().truncate().child(new_name))
                    .child(
                        div()
                            .text_xs()
                            .text_color(f.text2)
                            .truncate()
                            .child(if unchanged { "Unchanged".to_string() } else { file.filename.clone() }),
                    )
                    .into_any_element()
            })
            .collect();
        let current: Vec<&std::path::Path> = self.files.iter().map(|f| f.path.as_path()).collect();
        let can_restore = rename::names_differ(&current, &self.originals);
        let restore = Button::new("rename-restore")
            .ghost()
            .small()
            .label("Restore Original Names")
            .disabled(!can_restore)
            .on_click(cx.listener(|this, _, window, cx| {
                window.close_dialog(cx);
                this.app.update(cx, |app, cx| app.restore_names(window, cx)).ok();
            }));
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
                            .child(div().text_sm().text_color(f.text2).child(PATTERN_HELP)),
                    )
                    .child(rows_card(&f, vec![pattern_row])),
            )
            .child(group_title("New Names", Some(restore.into_any_element())))
            .child(list_card(&f, "rename-list", &self.scroll, rows))
            .child(footer("rename-ok", "Cancel", "Rename", any_change, move |_, window, cx| {
                window.close_dialog(cx);
                app.update(cx, |app, cx| app.rename_files(pattern, window, cx)).ok();
            }))
    }
}

impl AppView {
    /// Renames every track by the pattern, then reloads the album
    fn rename_files(&mut self, pattern: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.player_stop(cx);
        // Our own rename must not empty the list; the reload watches again
        self.album_watch = None;
        let files = self.album.files().clone();
        let outcome = rename::rename_files(&files, pattern);
        let message = outcome.message("Renamed");
        if outcome.renamed > 0 {
            self.read_files(outcome.paths, true, window, cx);
        } else {
            self.watch_album_folders();
        }
        if outcome.errors > 0 { notify_error(window, cx, message) } else { notify(window, cx, message) }
    }

    /// Names from when the album was loaded
    fn restore_names(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.player_stop(cx);
        let current: Vec<PathBuf> = self.album.files().iter().map(|f| f.path.clone()).collect();
        let originals = self.album.original_names();
        self.album_watch = None;
        match rename::reset_names(&current, &originals) {
            None => {
                self.watch_album_folders();
                notify(window, cx, "No original names to restore");
            }
            Some(outcome) => {
                let message = outcome.message("Restored");
                if outcome.renamed > 0 {
                    self.album.preserve_names_on_next_add();
                    self.read_files(outcome.paths, true, window, cx);
                } else {
                    self.watch_album_folders();
                }
                notify(window, cx, message);
            }
        }
    }
}

fn open_now(app: &mut AppView, window: &mut Window, cx: &mut Context<AppView>) {
    if app.album.is_empty() {
        return;
    }
    let files = app.album.files().clone();
    let originals = app.album.original_names();
    let weak = cx.entity().downgrade();
    let view = cx.new(|_| RenameView { app: weak, files, originals, pattern: 0, scroll: ScrollHandle::new() });
    dialogs::open_tool("Rename Files", dialogs::DIALOG_WIDTH, view, window, cx);
}

/// Rename reads the tags from the files after renaming (reload) — unsaved changes
/// would be lost, and the names would already come from them. So: Save first.
pub fn open(app: &mut AppView, window: &mut Window, cx: &mut Context<AppView>) {
    if app.conversion.is_some() || app.album.is_cue() {
        return;
    }
    if !app.album.is_dirty() || app.album.needs_conversion() {
        open_now(app, window, cx);
        return;
    }
    let view = cx.entity().downgrade();
    crate::confirm::open(
        window,
        cx,
        crate::confirm::Confirm {
            title: "Save Changes First?".into(),
            description: "Files are renamed from their tags. Save the album's unsaved changes before renaming.".into(),
            ok_text: "Save and Rename".into(),
            danger: false,
            default: crate::confirm::Default::Ok,
        },
        move |window, cx| {
            view.update(cx, |this, cx| this.save_then(window, cx, |this, window, cx| open_now(this, window, cx))).ok();
        },
    );
}
