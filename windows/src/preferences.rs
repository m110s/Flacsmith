//! Preferences (Ctrl+,; Linux: preferences/mod.rs): pages General (Appearance, Files,
//! Processing, Tagging, Playback, Performance) and Tags (what “Remove All Other Tags”
//! keeps). Every change is saved to settings.json right away; the main window applies
//! what has to apply at once (theme, Hi-Res FLAC lock).

use crate::dialogs::choice_row;
use crate::fluent::{Fluent, fluent, glyph, icon, s};
use crate::widgets::{group, row, row_title, toggle_group, view_switcher};
use crate::AppView;
use flacsmith_core::settings::{AppSettings, ColorScheme, PRESERVABLE_TAGS};
use gpui_kit::component::{
    Disableable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    scroll::ScrollableElement as _,
    switch::Switch,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::path::PathBuf;

const PAGES: [(char, &str); 2] = [(icon::SETTINGS, "General"), (icon::TAG, "Tags")];
const THEMES: [(ColorScheme, &str); 3] = [(ColorScheme::Light, "Light"), (ColorScheme::Auto, "Auto"), (ColorScheme::Dark, "Dark")];

struct PreferencesView {
    app: WeakEntity<AppView>,
    page: usize,
    scroll: ScrollHandle,
}

impl PreferencesView {
    /// Save, then let the main window apply it
    fn set(&mut self, change: impl FnOnce(&mut AppSettings), window: &mut Window, cx: &mut Context<Self>) {
        let mut settings = AppSettings::load();
        change(&mut settings);
        let _ = settings.save();
        self.app.update(cx, |app, cx| app.settings_changed(window, cx)).ok();
        cx.notify();
    }

    fn choose_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let start = AppSettings::load()
            .start_folder
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .or_else(dirs::audio_dir);
        cx.spawn_in(window, async move |this, cx| {
            let picked = cx
                .background_spawn(async move {
                    let mut dialog = rfd::FileDialog::new().set_title("Choose Start Folder");
                    if let Some(dir) = start {
                        dialog = dialog.set_directory(dir);
                    }
                    dialog.pick_folder()
                })
                .await;
            if let Some(path) = picked {
                let path = path.to_string_lossy().to_string();
                this.update_in(cx, |this, window, cx| {
                    this.set(
                        |s| {
                            s.start_folder = Some(path);
                            s.use_start_folder = true;
                        },
                        window,
                        cx,
                    )
                })
                .ok();
            }
        })
        .detach();
    }

    fn switch(
        &self,
        f: &Fluent,
        id: &'static str,
        title: &str,
        subtitle: Option<&str>,
        on: bool,
        cx: &mut Context<Self>,
        apply: fn(&mut AppSettings, bool),
    ) -> AnyElement {
        row()
            .child(row_title(f, title, subtitle))
            .child(Switch::new(id).checked(on).on_click(cx.listener(move |this, on: &bool, window, cx| {
                let on = *on;
                this.set(|s| apply(s, on), window, cx)
            })))
            .into_any_element()
    }

    fn general_page(&mut self, f: &Fluent, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let settings = AppSettings::load();
        let this = cx.entity().downgrade();

        let theme_ix = THEMES.iter().position(|(c, _)| *c == settings.color_scheme).unwrap_or(1);
        let labels: Vec<&str> = THEMES.iter().map(|(_, l)| *l).collect();
        let appearance = group(
            f,
            "Appearance",
            None,
            None,
            vec![toggle_group("theme", f, &labels, theme_ix, move |ix, window, cx| {
                this.update(cx, |this, cx| this.set(|s| s.color_scheme = THEMES[ix].0, window, cx)).ok();
            })
            .into_any_element()],
            false,
        );

        // Files: the folder the explorer starts in
        let chosen = settings.use_start_folder && settings.start_folder.is_some();
        let this = cx.entity().downgrade();
        let start_in = choice_row(
            f,
            "start-in",
            "Start In",
            Some("Folder shown in Files when Flacsmith starts"),
            vec!["Last Used Folder".into(), "Chosen Folder".into()],
            usize::from(chosen),
            move |ix, window, cx| {
                this.update(cx, |this, cx| {
                    if ix == 1 && AppSettings::load().start_folder.is_none() {
                        // Chosen Folder without a folder → offer the choice right away
                        this.choose_folder(window, cx);
                    } else {
                        this.set(|s| s.use_start_folder = ix == 1, window, cx);
                    }
                })
                .ok();
            },
        );
        let folder = row()
            .when(!chosen, |d| d.opacity(0.5))
            .child(row_title(f, "Folder", Some(settings.start_folder.as_deref().unwrap_or("None"))))
            .child(
                Button::new("start-folder")
                    .label("Choose…")
                    .disabled(!chosen)
                    .on_click(cx.listener(|this, _, window, cx| this.choose_folder(window, cx))),
            )
            .into_any_element();
        let files = group(f, "Files", None, None, vec![start_in, folder], true);

        let processing = group(
            f,
            "Processing Settings",
            Some("Configure how files are processed"),
            None,
            vec![self.switch(
                f,
                "delete-originals",
                "Delete originals after conversion",
                Some(
                    "Automatically remove the Original folder after a successful conversion \
                     (otherwise delete it later with the button in the header bar)",
                ),
                settings.delete_originals,
                cx,
                |s, on| s.delete_originals = on,
            )],
            true,
        );

        let tagging = group(
            f,
            "Tagging",
            None,
            None,
            vec![self.switch(
                f,
                "require-hires",
                "Require Conversion for Hi-Res FLAC",
                Some("Tag Hi-Res FLAC albums only after converting them to CD quality"),
                settings.require_hires_conversion,
                cx,
                |s, on| s.require_hires_conversion = on,
            )],
            true,
        );

        let this = cx.entity().downgrade();
        let playback = group(
            f,
            "Playback",
            None,
            None,
            vec![choice_row(
                f,
                "at-end",
                "At End of Track",
                None,
                vec!["Stop".into(), "Play Next Track".into()],
                usize::from(settings.play_next_track),
                move |ix, window, cx| {
                    this.update(cx, |this, cx| this.set(|s| s.play_next_track = ix == 1, window, cx)).ok();
                },
            )],
            true,
        );

        // Parallel conversions: − / + (Linux: AdwSpinRow 1–32)
        let threads = settings.thread_count.clamp(1, 32);
        let step = move |delta: i32| {
            move |this: &mut Self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>| {
                let v = (threads as i32 + delta).clamp(1, 32) as u32;
                this.set(|s| s.thread_count = v, window, cx)
            }
        };
        let spin = row()
            .child(row_title(f, "Parallel Conversions", Some("Number of files to convert simultaneously")))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(s(4.))
                    .child(
                        Button::new("threads-minus")
                            .ghost()
                            .small()
                            .disabled(threads <= 1)
                            .child(glyph(icon::REMOVE))
                            .on_click(cx.listener(step(-1))),
                    )
                    .child(div().w(s(40.)).flex().justify_center().child(threads.to_string()))
                    .child(
                        Button::new("threads-plus")
                            .ghost()
                            .small()
                            .disabled(threads >= 32)
                            .child(glyph(icon::ADD))
                            .on_click(cx.listener(step(1))),
                    ),
            )
            .into_any_element();
        let performance = group(f, "Performance", Some("Configure processing performance"), None, vec![spin], true);

        vec![appearance, files, processing, tagging, playback, performance]
            .into_iter()
            .map(IntoElement::into_any_element)
            .collect()
    }

    fn tags_page(&mut self, f: &Fluent, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let settings = AppSettings::load();
        let rows: Vec<AnyElement> = PRESERVABLE_TAGS
            .iter()
            .map(|cat| {
                let on = settings.preserve_tag_categories.iter().any(|id| id == cat.id);
                let id = cat.id;
                row()
                    .child(row_title(f, cat.label, Some(cat.subtitle)))
                    .child(Switch::new(SharedString::from(format!("preserve-{id}"))).checked(on).on_click(cx.listener(
                        move |this, on: &bool, window, cx| {
                            let on = *on;
                            this.set(
                                |s| {
                                    s.preserve_tag_categories.retain(|c| c != id);
                                    if on {
                                        s.preserve_tag_categories.push(id.to_string());
                                    }
                                },
                                window,
                                cx,
                            )
                        },
                    )))
                    .into_any_element()
            })
            .collect();
        vec![group(
            f,
            "Preserve when cleaning",
            Some(
                "When \"Remove all other tags\" is on, these categories are kept. \
                 Everything else (composer, comment, encoder, DiscID/CDDB…) is removed. \
                 Core tags (title, artist, album, track, date, genre) are always written.",
            ),
            None,
            rows,
            true,
        )
        .into_any_element()]
    }
}

impl Render for PreferencesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let f = fluent(cx).clone();
        // As tall as the window allows (the General page is taller than the window)
        let height = (f32::from(window.viewport_size().height) - 150.).max(320.);
        let page = match self.page {
            0 => self.general_page(&f, cx),
            _ => self.tags_page(&f, cx),
        };
        let this = cx.entity().downgrade();
        div().h(px(height)).w_full().font_family(crate::fluent::ui_font()).child(
            div()
                .size_full()
                .flex()
                .flex_col()
                // The strip goes from edge to edge: -16 px = the dialog's own padding
                .child(div().mx(px(-16.)).pb(s(16.)).child(view_switcher("prefs-pages", &f, &PAGES, self.page, move |ix, _, cx| {
                    this.update(cx, |this, cx| {
                        if this.page != ix {
                            this.page = ix;
                            this.scroll.set_offset(point(px(0.), px(0.)));
                        }
                        cx.notify();
                    })
                    .ok();
                })))
                .child(
                    // Scrollbar in the dialog's right margin: it does not cover the cards
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .mr(s(-12.))
                        .child(
                            div()
                                .id(("prefs-page", self.page))
                                .size_full()
                                .overflow_y_scroll()
                                .track_scroll(&self.scroll)
                                .child(div().flex().flex_col().gap(s(24.)).pb(s(12.)).pr(s(12.)).children(page)),
                        )
                        .vertical_scrollbar(&self.scroll),
                ),
        )
    }
}

pub fn open(app: WeakEntity<AppView>, window: &mut Window, cx: &mut App) {
    let view = cx.new(|_| PreferencesView { app, page: 0, scroll: ScrollHandle::new() });
    window.open_dialog(cx, move |dialog, _, cx| {
        dialog
            .bg(fluent(cx).chrome_solid)
            .title("Preferences")
            .w(px(650.))
            .on_ok(|_, _, _| false)
            .content({
                let view = view.clone();
                move |content, _, _| content.child(view.clone())
            })
    });
}
