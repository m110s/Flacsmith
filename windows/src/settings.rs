//! Settings (Ctrl+,; Linux: preferences/mod.rs): a page of the window with navigation and
//! search. Every change is saved to settings.json right away; the main window applies what
//! has to apply at once (theme, Hi-Res FLAC lock). Keyboard shortcuts and About are pages too.

use crate::fluent::{Fluent, fluent, glyph, icon};
use crate::settings_ui::{Card, NavItem, Pager, Picture, Section, button, choice, pictures, stepper, switch};
use crate::{AppView, about, shortcuts};
use flacsmith_core::settings::{AppSettings, ColorScheme, PRESERVABLE_TAGS};
use gpui_kit::component::{Disableable as _, WindowExt as _};
use gpui_kit::*;
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    General,
    Appearance,
    Conversion,
    Tagging,
    Shortcuts,
    About,
}

/// The navigation, in the order of `PAGES`
const PAGES: [Page; 6] = [Page::General, Page::Appearance, Page::Conversion, Page::Tagging, Page::Shortcuts, Page::About];
const NAV: &[NavItem] = &[
    NavItem { icon: icon::SETTINGS, label: "General", separated: false },
    NavItem { icon: icon::COLOR, label: "Appearance", separated: false },
    NavItem { icon: icon::SYNC, label: "Conversion", separated: false },
    NavItem { icon: icon::TAG, label: "Tagging", separated: false },
    NavItem { icon: icon::KEYBOARD, label: "Keyboard shortcuts", separated: true },
    NavItem { icon: icon::INFO, label: "About", separated: false },
];

const THEMES: [(ColorScheme, Picture, &str); 3] = [
    (ColorScheme::Auto, Picture::System, "System"),
    (ColorScheme::Light, Picture::Light, "Light"),
    (ColorScheme::Dark, Picture::Dark, "Dark"),
];
const MAX_THREADS: u32 = 32;

pub struct SettingsView {
    app: WeakEntity<AppView>,
    pager: Pager,
    _search: Subscription,
}

impl SettingsView {
    fn new(app: WeakEntity<AppView>, page: Page, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (pager, search) = Pager::new(page as usize, window, cx);
        Self { app, pager, _search: search }
    }

    fn show(&mut self, page: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.pager.show(page, window, cx);
        cx.notify();
    }

    /// Esc: `true` when it was used to clear the search
    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        cx.notify();
        self.pager.clear_search(window, cx)
    }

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
        id: &'static str,
        on: bool,
        f: &Fluent,
        cx: &mut Context<Self>,
        apply: impl Fn(&mut AppSettings, bool) + 'static,
    ) -> Div {
        switch(
            id,
            on,
            true,
            f,
            cx.listener(move |this, on: &bool, window, cx| {
                let on = *on;
                this.set(|s| apply(s, on), window, cx)
            }),
        )
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let f = fluent(cx).clone();
        let settings = AppSettings::load();
        let pager = self.pager.clone();
        pager.render(
            NAV,
            None,
            None,
            &f,
            window,
            cx,
            |ix, window, cx| match PAGES[ix] {
                Page::General => self.general_page(&settings, &f, window, cx),
                Page::Appearance => self.appearance_page(&settings, &f, cx),
                Page::Conversion => self.conversion_page(&settings, &f, cx),
                Page::Tagging => self.tagging_page(&settings, &f, cx),
                Page::Shortcuts => shortcuts::sections(),
                Page::About => about::sections(&f),
            },
            Self::show,
        )
    }
}

// ── Pages ────────────────────────────────────────────────────────────────────

impl SettingsView {
    fn general_page(&mut self, settings: &AppSettings, f: &Fluent, window: &mut Window, cx: &mut Context<Self>) -> Vec<Section> {
        // Files: the folder the explorer starts in
        let chosen = settings.use_start_folder && settings.start_folder.is_some();
        let this = cx.entity().downgrade();
        let start_in = choice(
            "start-in",
            vec!["Last used folder".into(), "Chosen folder".into()],
            Some(usize::from(chosen)),
            "",
            true,
            f,
            window,
            cx,
            move |ix, window, cx| {
                this.update(cx, |this, cx| {
                    if ix == 1 && AppSettings::load().start_folder.is_none() {
                        // Chosen folder without a folder → offer the choice right away
                        this.choose_folder(window, cx);
                    } else {
                        this.set(|s| s.use_start_folder = ix == 1, window, cx);
                    }
                })
                .ok();
            },
        );
        let folder = Card::plain("Folder")
            .about(settings.start_folder.clone().unwrap_or("Not chosen yet".into()))
            .enabled(chosen)
            .control(
                button("start-folder", "Change…")
                    .disabled(!chosen)
                    .on_click(cx.listener(|this, _, window, cx| this.choose_folder(window, cx))),
            );
        let this = cx.entity().downgrade();
        let at_end = choice(
            "at-end",
            vec!["Stop".into(), "Play next track".into()],
            Some(usize::from(settings.play_next_track)),
            "",
            true,
            f,
            window,
            cx,
            move |ix, window, cx| {
                this.update(cx, |this, cx| this.set(|s| s.play_next_track = ix == 1, window, cx)).ok();
            },
        );
        vec![
            Section::new(
                "Files",
                vec![
                    Card::new(glyph(icon::FOLDER), "Start in")
                        .about("Folder shown in Files when Flacsmith starts")
                        .keywords("directory location sidebar explorer")
                        .control(start_in)
                        .sub(folder),
                ],
            ),
            Section::new(
                "Playback",
                vec![
                    Card::new(glyph(icon::PLAY), "At the end of a track")
                        .about("When you play a track from the list")
                        .keywords("player listen continue")
                        .control(at_end),
                ],
            ),
        ]
    }

    fn appearance_page(&mut self, settings: &AppSettings, f: &Fluent, cx: &mut Context<Self>) -> Vec<Section> {
        let theme = THEMES.iter().position(|(c, ..)| *c == settings.color_scheme).unwrap_or(0);
        let this = cx.entity().downgrade();
        let themes = pictures("theme", &THEMES.map(|(_, picture, label)| (picture, label)), theme, f, move |ix, window, cx| {
            this.update(cx, |this, cx| this.set(|s| s.color_scheme = THEMES[ix].0, window, cx)).ok();
        });
        vec![Section::new(
            "",
            vec![Card::new(glyph(icon::COLOR), "Theme").about("System follows the mode set in Windows").keywords("dark light mode colors").below(themes)],
        )]
    }

    fn conversion_page(&mut self, settings: &AppSettings, f: &Fluent, cx: &mut Context<Self>) -> Vec<Section> {
        let threads = settings.thread_count.clamp(1, MAX_THREADS);
        let this = cx.entity().downgrade();
        let threads = stepper("threads", threads.to_string(), (threads > 1, threads < MAX_THREADS), move |up, window, cx| {
            this.update(cx, |this, cx| {
                this.set(|s| s.thread_count = (s.thread_count + u32::from(up)).saturating_sub(u32::from(!up)).clamp(1, MAX_THREADS), window, cx)
            })
            .ok();
        });
        vec![Section::new(
            "",
            vec![
                Card::new(glyph(icon::DELETE), "Delete originals after conversion")
                    .about("Removes the Original folder when a conversion succeeds. Off: delete it later with the button in the header bar.")
                    .keywords("remove source files")
                    .control(self.switch("delete-originals", settings.delete_originals, f, cx, |s, on| s.delete_originals = on)),
                Card::new(glyph(icon::SPEED_HIGH), "Files converted at the same time")
                    .about("More is faster, but uses more of the processor")
                    .keywords("parallel conversions threads performance cpu")
                    .control(threads),
            ],
        )]
    }

    fn tagging_page(&mut self, settings: &AppSettings, f: &Fluent, cx: &mut Context<Self>) -> Vec<Section> {
        let kept = PRESERVABLE_TAGS
            .iter()
            .map(|cat| {
                let on = settings.preserve_tag_categories.iter().any(|id| id == cat.id);
                let id = cat.id;
                Card::plain(cat.label).about(cat.subtitle).control(self.switch(id, on, f, cx, move |s, on| {
                    s.preserve_tag_categories.retain(|c| c != id);
                    if on {
                        s.preserve_tag_categories.push(id.to_string());
                    }
                }))
            })
            .fold(
                Card::new(glyph(icon::TAG), "Tags to keep")
                    .about(
                        "“Remove all other tags” leaves these; the rest (encoder, DiscID, CDDB…) is removed. \
                         Title, artist, album, track, date and genre are always written.",
                    )
                    .keywords("preserve when cleaning clean foreign"),
                Card::sub,
            );
        vec![
            Section::new(
                "Hi-Res FLAC",
                vec![
                    Card::new(glyph(icon::LOCK), "Convert before tagging")
                        .about("Hi-Res FLAC albums can be tagged only after converting them to CD quality")
                        .keywords("require conversion")
                        .control(self.switch("require-hires", settings.require_hires_conversion, f, cx, |s, on| s.require_hires_conversion = on)),
                ],
            ),
            Section::new("Cleaning", vec![kept]),
        ]
    }
}

// ── In the main window ───────────────────────────────────────────────────────

impl AppView {
    /// `None`: Ctrl+, — opens it, or closes it when it is open
    pub fn open_settings(&mut self, page: Option<Page>, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        match (&self.settings, page) {
            (Some(_), None) => return self.close_settings(window, cx),
            (Some(settings), Some(page)) => settings.clone().update(cx, |s, cx| s.show(page as usize, window, cx)),
            (None, page) => {
                let app = cx.weak_entity();
                self.settings = Some(cx.new(|cx| SettingsView::new(app, page.unwrap_or(Page::General), window, cx)));
            }
        }
        cx.notify();
    }

    pub fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.take().is_some() {
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    /// Esc
    pub fn leave_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(settings) = self.settings.clone() else { return };
        if !settings.update(cx, |s, cx| s.back(window, cx)) {
            self.close_settings(window, cx);
        }
    }
}
