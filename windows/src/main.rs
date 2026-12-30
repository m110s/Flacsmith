//! Flacsmith for Windows: GPUI Kit UI over flacsmith-core (the same logic as the GTK
//! version).
//!
//! The layout follows the Linux version: on the left the Files sidebar (explorer +
//! bookmarks) with its own header bar, on the right the album being edited — album
//! card (cover, details, Tags / Files actions), the track list (titles edited in the
//! row) and the Save / Revert bar. All tag changes are pending until Save; Rename and
//! Convert are explicit operations on the files. `AppView` holds the state; its `impl`
//! is split by area into the modules below.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod about;
mod album_ops;
mod album_view;
#[allow(dead_code)]
mod confirm;
mod convert;
mod dialogs;
mod edit_album;
mod files;
mod filenames;
#[allow(dead_code)]
mod fluent;
mod musicbrainz;
mod player;
mod rename;
mod settings;
#[allow(dead_code)]
mod settings_ui;
#[allow(dead_code)]
mod shell;
mod shortcuts;
mod single_instance;
mod track_list;
#[allow(dead_code)]
mod widgets;
mod window_state;

use files::{FilesEvent, FilesView};
use flacsmith_core::album::Album;
use flacsmith_core::settings::{AppSettings, ColorScheme};
use fluent::{Fluent, fluent, glyph, glyph_sized, icon, s};
use gpui_kit::component::{
    TitleBar, WindowExt as _,
    button::{Button, ButtonVariants as _},
    input::InputState,
    menu::PopupMenu,
    notification::Notification,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::path::PathBuf;
use widgets::menu_item;

actions!(
    flacsmith,
    [
        OpenFolder,
        OpenFiles,
        Save,
        Settings,
        ShowShortcuts,
        About,
        Quit,
        // Track list (key context TRACKS)
        SelectPrevTrack,
        SelectNextTrack,
        EditTitle,
        PlayPause,
        SeekBack,
        SeekForward,
        StopPlayback,
        RemoveTrack,
        // Title being edited (key context TITLE_EDIT)
        CancelEdit,
        EditPrev,
        EditNext,
    ]
);

/// Adwaita HeaderBar
pub const HEADER_HEIGHT: f32 = 47.;
/// Linux: NavigationSplitView, 36 % of the window, 360–520 px
const SIDEBAR_FRACTION: f32 = 0.36;
const SIDEBAR_MIN: f32 = 360.;
const SIDEBAR_MAX: f32 = 520.;
/// Linux: AdwBreakpoint max-width 960sp → the action bar shows only icons
pub const NARROW_WIDTH: f32 = 960.;
pub const TRACKS_CONTEXT: &str = "TrackList";
pub const TITLE_EDIT_CONTEXT: &str = "TitleEdit";

/// Minimize / maximize / close at the end of the title bar: gpui-component draws three
/// buttons as wide as its TITLE_BAR_HEIGHT (34 px, not scaled with the text size)
const CAPTION_BUTTONS_W: Pixels = px(3. * 34.);

/// Context menu opened at the mouse (track list)
pub struct CtxMenu {
    pub menu: Entity<PopupMenu>,
    pub position: Point<Pixels>,
    _sub: Subscription,
}

pub struct AppView {
    pub files: Entity<FilesView>,
    /// The album being edited — the only source of truth (flacsmith_core::album)
    pub album: Album,
    pub focus: FocusHandle,
    /// Track list (selection, Space / arrows / Enter)
    pub list_focus: FocusHandle,
    pub list_scroll: ScrollHandle,
    pub selected_track: Option<u64>,
    /// Title edited in the row: (track id, field)
    pub editing: Option<(u64, Entity<InputState>)>,
    /// Cover shown in the card: (album, source) → image
    pub cover_cache: Option<(u32, flacsmith_core::album::CoverSource, Option<std::sync::Arc<Image>>)>,
    pub cover_hover: bool,
    /// `Original/` folders of the album (Delete Originals button), refreshed on changes
    pub original_dirs: Vec<PathBuf>,
    pub conversion: Option<convert::Running>,
    pub saving: bool,
    /// Files are being read (background)
    pub reading: bool,
    /// After converting part of an album: chosen cover per album stays an unsaved change
    pub pending_cover: Vec<(Vec<PathBuf>, PathBuf)>,
    /// Last format chosen in Convert… (this session)
    pub last_profile: flacsmith_core::models::ConversionProfile,
    /// Watches the album folders: deleted files leave the list, `Original/` appears / goes
    pub album_watch: Option<album_ops::AlbumWatch>,
    pub player: player::Player,
    pub ctx_menu: Option<CtxMenu>,
    /// Settings over the whole window (settings.rs)
    pub settings: Option<Entity<settings::SettingsView>>,
    /// Closing was confirmed (unsaved changes) — the next close request goes through
    pub force_close: bool,
    dark: bool,
    mica: bool,
    _subscriptions: Vec<Subscription>,
}

impl AppView {
    fn new(
        dark: bool,
        mica: bool,
        messages: Option<futures::channel::mpsc::UnboundedReceiver<String>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let files = cx.new(|cx| FilesView::new(window, cx));
        let subscriptions = vec![
            // Follows the Windows light / dark setting while running (Appearance › Auto)
            cx.observe_window_appearance(window, |this: &mut Self, window, cx| this.apply_theme(window, cx)),
            cx.subscribe_in(&files, window, |this, _, event: &FilesEvent, window, cx| match event {
                FilesEvent::Add(paths) => this.open_paths(paths.clone(), false, window, cx),
                FilesEvent::Cover(path) => {
                    if this.album.is_empty() {
                        notify(window, cx, "Add songs first, then choose a cover");
                    } else {
                        this.set_cover(path.clone(), window, cx);
                    }
                }
            }),
        ];
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let mut album = Album::new();
        album.set_require_hires(AppSettings::load().require_hires_conversion);
        album.take_events();
        let this = Self {
            files,
            album,
            focus,
            list_focus: cx.focus_handle(),
            list_scroll: ScrollHandle::new(),
            selected_track: None,
            editing: None,
            cover_cache: None,
            cover_hover: false,
            original_dirs: Vec::new(),
            conversion: None,
            saving: false,
            reading: false,
            pending_cover: Vec::new(),
            last_profile: Default::default(),
            album_watch: None,
            player: player::Player::default(),
            ctx_menu: None,
            settings: None,
            force_close: false,
            dark,
            mica,
            _subscriptions: subscriptions,
        };
        // flacsmith.exe <files / folders>… ("Open with" from Explorer)
        let args: Vec<PathBuf> = std::env::args_os().skip(1).map(Into::into).collect();
        if !args.is_empty() {
            // Deferred: the window's root is not there yet, so a notification from here
            // ("Reading 16 files…") would panic
            let view = cx.entity().downgrade();
            window.defer(cx, move |window, cx| {
                view.update(cx, |this, cx| this.open_paths(args, false, window, cx)).ok();
            });
        }
        // Later runs ("Open with" while running) send their paths here
        if let Some(mut messages) = messages {
            cx.spawn_in(window, async move |this, cx| {
                use futures::StreamExt as _;
                while let Some(message) = messages.next().await {
                    let paths: Vec<PathBuf> =
                        message.lines().map(str::trim).filter(|l| !l.is_empty()).map(PathBuf::from).collect();
                    let alive = this
                        .update_in(cx, |this, window, cx| {
                            window.activate_window();
                            if !paths.is_empty() {
                                this.close_settings(window, cx);
                                this.open_paths(paths, false, window, cx);
                            }
                        })
                        .is_ok();
                    if !alive {
                        break;
                    }
                }
            })
            .detach();
        }
        // Background work: conversion progress, playback position, folder watcher
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_millis(250)).await;
                let alive = this.update_in(cx, |this, window, cx| this.tick(window, cx)).is_ok();
                if !alive {
                    break;
                }
            }
        })
        .detach();
        this
    }

    /// Every 250 ms: conversion progress, playback, changes in the album folders
    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.conversion.is_some() {
            self.poll_conversion(window, cx);
        }
        if self.player.is_active() {
            self.player_tick(cx);
        }
        if self.album_watch.as_ref().is_some_and(|w| w.changed()) {
            self.on_album_folders_changed(cx);
        }
    }

    // ── Theme ──────────────────────────────────────────────────────────────

    pub fn apply_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dark = wants_dark(window.appearance());
        if dark != self.dark {
            self.dark = dark;
            fluent::apply(dark, self.mica, 14., cx);
            cx.refresh_windows();
        }
        window_state::set_dark_frame(window, dark, cx);
    }

    /// Linux: NavigationSplitView, 36 % of the width, 360–520 px
    fn sidebar_width(window: &Window) -> Pixels {
        let w = f32::from(window.viewport_size().width);
        px((w * SIDEBAR_FRACTION).clamp(SIDEBAR_MIN, SIDEBAR_MAX))
    }

    // ── Title bar ──────────────────────────────────────────────────────────

    /// Two header bars in one title bar: the sidebar's (+ | Flacsmith | ☰) and the
    /// content's (Close Album | album / artist | Delete Originals, window buttons)
    fn render_title_bar(&self, f: &Fluent, sidebar_w: Pixels, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let caption_w = if cfg!(target_os = "windows") || matches!(window.window_decorations(), Decorations::Client { .. }) {
            CAPTION_BUTTONS_W
        } else {
            px(0.)
        };
        TitleBar::new()
            .pl_0()
            .bg(f.layer)
            .h(s(HEADER_HEIGHT))
            .child(
                div()
                    .w(sidebar_w)
                    .flex_none()
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(f.chrome)
                    .border_r_1()
                    .border_color(f.stroke)
                    .relative()
                    .child(div().text_base().font_weight(FontWeight::BOLD).child("Flacsmith"))
                    .child(
                        div()
                            .absolute()
                            .left(s(6.))
                            .top_0()
                            .bottom_0()
                            .flex()
                            .items_center()
                            .child(self.open_menu(f, window, cx)),
                    )
                    .child(
                        div()
                            .absolute()
                            .right(s(6.))
                            .top_0()
                            .bottom_0()
                            .flex()
                            .items_center()
                            .child(self.main_menu(f, window, cx)),
                    ),
            )
            .child(self.render_content_header(f, caption_w, cx))
    }

    /// Split button like on Linux: `+` opens a folder, `▾` the menu Open Folder… / Open Files…
    fn open_menu(&self, f: &Fluent, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focus = self.focus.clone();
        let trigger =
            Button::new("open-menu").ghost().compact().tooltip("Open Folder or Files").child(glyph_sized(icon::CHEVRON_DOWN, 10.));
        let menu = widgets::shadow_dropdown("open-menu-popup", Anchor::TopLeft, trigger, f, window, cx, move |menu, _, _| {
            menu.min_w(px(240.))
                .action_context(focus.clone())
                .item(menu_item("Open Folder…").action(Box::new(OpenFolder)))
                .item(menu_item("Open Files…").action(Box::new(OpenFiles)))
        });
        div()
            .flex()
            .items_center()
            .rounded(px(4.))
            .bg(f.subtle_hover)
            .child(title_bar_button(
                "open-folder",
                icon::ADD,
                "Open Folder… (Ctrl+O)",
                cx.listener(|this, _, window, cx| this.pick_folder(window, cx)),
            ))
            .child(div().w(px(1.)).h(s(16.)).bg(f.text3.opacity(0.4)))
            .child(menu)
    }

    /// Main menu (Linux: open-menu in the sidebar header bar)
    fn main_menu(&self, f: &Fluent, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = self.focus.clone();
        let trigger = Button::new("main-menu").ghost().tooltip("Main Menu").child(glyph(icon::MENU));
        widgets::shadow_dropdown("main-menu-popup", Anchor::TopRight, trigger, f, window, cx, move |menu, _, _| {
            menu.min_w(px(260.))
                .action_context(focus.clone())
                .item(menu_item("Settings").action(Box::new(Settings)))
                .item(menu_item("Keyboard Shortcuts").action(Box::new(ShowShortcuts)))
                .separator()
                .item(menu_item("About Flacsmith").action(Box::new(About)))
        })
    }

    // ── Context menu ───────────────────────────────────────────────────────

    fn render_ctx_menu(&self, f: &Fluent, cx: &App) -> Option<AnyElement> {
        let m = self.ctx_menu.as_ref()?;
        Some(
            deferred(
                div().absolute().size_full().on_scroll(|_, _, cx| cx.stop_propagation()).child(
                    anchored()
                        .position(m.position)
                        .snap_to_window_with_margin(px(8.))
                        .child(div().rounded(widgets::menu_radius(cx)).shadow(widgets::menu_shadow(f)).child(m.menu.clone())),
                ),
            )
            .with_priority(1)
            .into_any_element(),
        )
    }

    pub fn open_ctx_menu(
        &mut self,
        position: Point<Pixels>,
        build: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let menu = PopupMenu::build(window, cx, build);
        let focus = menu.focus_handle(cx);
        window.defer(cx, move |window, cx| focus.focus(window, cx));
        let sub = cx.subscribe(&menu, |this, menu, _: &DismissEvent, cx| {
            if this.ctx_menu.as_ref().is_some_and(|m| m.menu == menu) {
                this.ctx_menu = None;
                cx.notify();
            }
        });
        self.ctx_menu = Some(CtxMenu { menu, position, _sub: sub });
        cx.notify();
    }

    /// Settings changed: options that apply right away
    pub fn settings_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.apply_theme(window, cx);
        let require = AppSettings::load().require_hires_conversion;
        self.album.set_require_hires(require);
        self.sync(cx);
    }

    /// Window closing: unsaved changes → Save / Discard / Cancel
    fn should_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.force_close || !self.album.is_dirty() {
            self.on_close(window, cx);
            return true;
        }
        self.ask_close(window, cx);
        false
    }

    fn on_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window_state::save(window.window_bounds());
        self.player_stop(cx);
        let dir = self.files.read(cx).current_dir().to_string_lossy().to_string();
        let mut settings = AppSettings::load();
        settings.browser_path = Some(dir);
        let _ = settings.save();
    }
}

impl Render for AppView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let f = fluent(cx).clone();
        let page = match self.settings.clone() {
            Some(settings) => settings_ui::window_page(settings.into(), HEADER_HEIGHT, cx, Self::leave_settings, Self::close_settings),
            None => self.render_main(&f, window, cx),
        };
        div()
            .size_full()
            .track_focus(&self.focus)
            // Not while Settings covers the album
            .when(self.settings.is_none(), |d| {
                d.on_action(cx.listener(|this, _: &OpenFolder, window, cx| this.pick_folder(window, cx)))
                    .on_action(cx.listener(|this, _: &OpenFiles, window, cx| this.pick_files(window, cx)))
                    .on_action(cx.listener(|this, _: &Save, window, cx| this.save(window, cx)))
            })
            .on_action(cx.listener(|this, _: &Settings, window, cx| this.open_settings(None, window, cx)))
            .on_action(cx.listener(|this, _: &ShowShortcuts, window, cx| this.open_settings(Some(settings::Page::Shortcuts), window, cx)))
            .on_action(cx.listener(|this, _: &About, window, cx| this.open_settings(Some(settings::Page::About), window, cx)))
            .on_action(cx.listener(|this, _: &Quit, window, cx| {
                if this.should_close(window, cx) {
                    window.remove_window();
                }
            }))
            .relative()
            // Settings: the navigation is a shade darker than the page next to it
            .bg(if self.settings.is_some() { f.chrome } else { f.layer })
            .font_family(fluent::ui_font())
            .text_color(f.text1)
            .child(page)
            .when_some(self.render_ctx_menu(&f, cx), |d, menu| d.child(menu))
    }
}

impl AppView {
    /// Title bar, Files and the album (everything but Settings)
    fn render_main(&mut self, f: &Fluent, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let sidebar_w = Self::sidebar_width(window);
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(self.render_title_bar(f, sidebar_w, window, cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .w(sidebar_w)
                            .flex_none()
                            .h_full()
                            .bg(f.chrome)
                            .border_r_1()
                            .border_color(f.stroke)
                            .pt(s(12.))
                            .child(self.files.clone()),
                    )
                    .child(self.render_content(f, window, cx)),
            )
    }
}

/// Every notification goes through here: thin accent border (red for errors) and
/// rounded corners. The place stays GPUI Kit's own (top right), clear of the buttons below
pub fn toast(notification: Notification, error: bool, window: &mut Window, cx: &mut App) {
    let f = fluent(cx);
    let edge = if error { f.critical } else { f.accent };
    let notification = notification.border_color(edge).rounded(px(8.));
    // Deferred: at startup (files from the command line) the window has no Root yet
    window.defer(cx, move |window, cx| window.push_notification(notification, cx));
}

/// Short notification (Linux: toast) — only reports an outcome, no buttons
pub fn notify(window: &mut Window, cx: &mut App, text: impl Into<SharedString>) {
    toast(Notification::info(text.into()), false, window, cx);
}

pub fn notify_error(window: &mut Window, cx: &mut App, text: impl Into<SharedString>) {
    toast(Notification::error(text.into()), true, window, cx);
}

/// Icon button in the title bar. Reacts on mouse down: in the Windows title bar the
/// release is taken by the window move loop, so on_click would not arrive.
pub fn title_bar_button(
    id: &'static str,
    ch: char,
    tooltip: &'static str,
    on_press: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .on_mouse_down(MouseButton::Left, move |e, window, cx| {
            cx.stop_propagation();
            on_press(e, window, cx);
        })
        .child(Button::new(id).ghost().tooltip(tooltip).child(glyph(ch)))
}

/// FLACSMITH_THEME=dark|light (testing) > Settings › Appearance > Windows
fn wants_dark(system: WindowAppearance) -> bool {
    match std::env::var("FLACSMITH_THEME").as_deref() {
        Ok("dark") => return true,
        Ok("light") => return false,
        _ => {}
    }
    match AppSettings::load().color_scheme {
        ColorScheme::Dark => true,
        ColorScheme::Light => false,
        _ => fluent::is_dark(system),
    }
}

fn main() {
    // Already running: send it the paths and exit
    let messages = match single_instance::claim(&single_instance::message(std::env::args().skip(1))) {
        single_instance::Claim::Primary(rx) => rx,
        single_instance::Claim::Secondary => return,
    };
    let mut messages = Some(messages);

    gpui_kit::application().with_assets(gpui_kit::assets::Assets).run(move |cx| {
        gpui_kit::init(cx);
        cx.set_app_identity("org.flacsmith.Flacsmith", "Flacsmith");
        cx.bind_keys([
            KeyBinding::new("ctrl-o", OpenFolder, None),
            KeyBinding::new("ctrl-shift-o", OpenFiles, None),
            KeyBinding::new("ctrl-s", Save, None),
            KeyBinding::new("ctrl-,", Settings, None),
            KeyBinding::new("ctrl-?", ShowShortcuts, None),
            KeyBinding::new("ctrl-q", Quit, None),
        ]);
        track_list::bind_keys(cx);
        files::bind_keys(cx);
        confirm::bind_keys(cx);
        settings_ui::bind_keys(cx);
        // FFmpeg is looked up once (app folder, Program Files, winget, PATH); the first
        // lookup starts the tool — here, not in the UI thread later
        flacsmith_core::tools::prefetch(&["ffmpeg"]);
        let dark = wants_dark(cx.window_appearance());
        let mica = fluent::mica_supported();
        fluent::apply(dark, mica, 14., cx);

        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let options = WindowOptions {
            window_bounds: Some(window_state::restore(cx)),
            window_min_size: Some(size(px(870.), px(640.))),
            window_background: if mica { WindowBackgroundAppearance::MicaBackdrop } else { WindowBackgroundAppearance::Opaque },
            ..TitleBar::window_options()
        };
        gpui_kit::open_window(options, cx, move |window, cx| {
            // Alt+Tab and the taskbar
            window.set_window_title("Flacsmith");
            window_state::set_dark_frame(window, dark, cx);
            let messages = messages.take();
            let view = cx.new(|cx| AppView::new(dark, mica, messages, window, cx));
            let weak = view.downgrade();
            window.on_window_should_close(cx, move |window, cx| {
                weak.update(cx, |this, cx| this.should_close(window, cx)).unwrap_or(true)
            });
            view
        })
        .detach_and_log_err(cx);
    });
}
