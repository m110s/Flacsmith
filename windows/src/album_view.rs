//! Right part of the window (Linux: window.ui + album_header.rs + action_bar.rs):
//! content header, lock banner, empty state (dashed drop zone), album card with the
//! cover and the Tags / Files actions, the track list card, Save / Revert bar and the
//! conversion progress.

use crate::files::DraggedFiles;
use crate::fluent::{Fluent, glyph, glyph_sized, icon, s};
use crate::widgets::{card, icon_label, menu_item};
use crate::{AppView, HEADER_HEIGHT, NARROW_WIDTH};
use flacsmith_core::album::CoverSource;
use gpui_kit::component::{
    Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    menu::DropdownMenu as _,
    progress::Progress,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::sync::Arc;

/// Linux: AdwClamp around the cards
const CLAMP: f32 = 900.;
const COVER: f32 = 128.;

impl AppView {
    /// Content header: Close Album left, album / artist in the middle ("• " with
    /// unsaved changes), Delete Original Files… right
    pub fn render_content_header(&self, f: &Fluent, caption_w: Pixels, cx: &mut Context<Self>) -> impl IntoElement {
        let loaded = !self.album.is_empty();
        let title = self.album.title_and_artist();
        let dirty = self.album.is_dirty();
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .px(s(6.))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(s(120.))
                    .right(caption_w + px(120.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .map(|d| match &title {
                        Some((album, artist)) => d
                            .child(
                                div()
                                    .max_w_full()
                                    .truncate()
                                    .text_base()
                                    .font_weight(FontWeight::BOLD)
                                    .child(if dirty { format!("• {album}") } else { album.clone() }),
                            )
                            .child(div().max_w_full().truncate().text_xs().text_color(f.text2).child(artist.clone())),
                        None => d,
                    }),
            )
            .when(loaded && self.conversion.is_none(), |d| {
                d.child(crate::title_bar_button(
                    "close-album",
                    icon::CANCEL,
                    "Close Album",
                    cx.listener(|this, _, window, cx| this.close_album(window, cx)),
                ))
            })
            .child(div().flex_1())
            .when(!self.original_dirs.is_empty() && self.conversion.is_none(), |d| {
                d.child(crate::title_bar_button(
                    "delete-originals",
                    icon::DELETE,
                    "Delete Original Files…",
                    cx.listener(|this, _, window, cx| this.ask_delete_originals(window, cx)),
                ))
            })
    }

    pub fn render_content(&mut self, f: &Fluent, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lock = self.album.lock_message();
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .when_some(lock, |d, message| d.child(self.render_lock_banner(f, message, cx)))
            .child(if self.album.is_empty() {
                self.render_empty(f, cx).into_any_element()
            } else {
                self.render_album(f, window, cx).into_any_element()
            })
    }

    /// Linux: AdwBanner under the header bar + Convert…
    fn render_lock_banner(&self, f: &Fluent, message: String, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex_none()
            .min_h(s(46.))
            .px(s(16.))
            .flex()
            .items_center()
            .justify_center()
            .gap(s(16.))
            .bg(f.accent.opacity(0.14))
            .border_b_1()
            .border_color(f.stroke)
            .child(glyph(icon::LOCK).text_color(f.accent))
            .child(div().min_w_0().child(message))
            .child(
                Button::new("banner-convert")
                    .primary()
                    .label("Convert…")
                    .disabled(self.conversion.is_some())
                    .on_click(cx.listener(|this, _, window, cx| this.open_convert(window, cx))),
            )
    }

    /// Empty state: dashed drop zone over the whole right part (Linux: .dnd-area)
    fn render_empty(&self, f: &Fluent, cx: &mut Context<Self>) -> impl IntoElement {
        let accent = f.accent;
        div().flex_1().min_h_0().p(s(12.)).child(
            div()
                .id("drop-area")
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(s(12.))
                .rounded(px(12.))
                .border(px(3.))
                .border_dashed()
                .border_color(f.text3.opacity(0.3))
                .drag_over::<ExternalPaths>(move |style, _, _, _| style.border_color(accent).bg(accent.opacity(0.08)))
                .drag_over::<DraggedFiles>(move |style, _, _, _| style.border_color(accent).bg(accent.opacity(0.08)))
                .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                    this.open_paths(paths.paths().to_vec(), false, window, cx)
                }))
                .on_drop(cx.listener(|this, d: &DraggedFiles, window, cx| this.open_paths(d.paths.clone(), false, window, cx)))
                .child(glyph_sized(icon::AUDIO, 64.).text_color(f.text3))
                .child(div().mt(s(8.)).text_size(s(22.)).font_weight(FontWeight::BOLD).child("Drop an Album Here"))
                .child(
                    div()
                        .text_color(f.text2)
                        .text_center()
                        .child("A folder with songs or a CUE image — or double-click it in Files"),
                )
                .child(
                    div()
                        .mt(s(12.))
                        .flex()
                        .gap(s(12.))
                        .child(
                            Button::new("empty-open-folder")
                                .primary()
                                .rounded(px(20.))
                                .px(s(20.))
                                .label("Open Folder…")
                                .on_click(cx.listener(|this, _, window, cx| this.pick_folder(window, cx))),
                        )
                        .child(
                            Button::new("empty-open-files")
                                .rounded(px(20.))
                                .px(s(20.))
                                .label("Open Files…")
                                .on_click(cx.listener(|this, _, window, cx| this.pick_files(window, cx))),
                        ),
                )
                .when(self.reading, |d| d.child(div().mt(s(8.)).text_color(f.text2).child("Reading…"))),
        )
    }

    fn render_album(&mut self, f: &Fluent, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let narrow = f32::from(window.viewport_size().width) < NARROW_WIDTH;
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div().flex_1().min_h_0().flex().justify_center().px(s(12.)).pt(s(12.)).child(
                    div()
                        .w_full()
                        .max_w(s(CLAMP))
                        .h_full()
                        .flex()
                        .flex_col()
                        .gap(s(12.))
                        .child(self.render_album_card(f, narrow, cx))
                        .child(self.render_tracks(f, window, cx))
                        .child(self.render_save_bar(f, cx))
                        .when_some(self.render_progress(f), |d, p| d.child(p)),
                ),
            )
    }

    /// Album card: cover + details (drop zone for another album) + action bar
    fn render_album_card(&mut self, f: &Fluent, narrow: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let (album, _) = self.album.title_and_artist().unwrap_or_default();
        let (line2, line3) = self.album.header_lines().unwrap_or_default();
        let accent = f.accent;
        let (choices, active) = self.album.album_choices();
        let details = div()
            .id("album-details")
            .relative()
            .flex_1()
            .min_w_0()
            .h(s(COVER))
            .px(s(14.))
            .flex()
            .flex_col()
            .justify_center()
            .gap(s(4.))
            .rounded(px(10.))
            .border_2()
            .border_dashed()
            .border_color(transparent_black())
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.border_color(accent).bg(accent.opacity(0.08)))
            .drag_over::<DraggedFiles>(move |style, _, _, _| style.border_color(accent).bg(accent.opacity(0.08)))
            // Drop here always REPLACES the album (Linux: .album-header-dnd)
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| this.open_paths(paths.paths().to_vec(), true, window, cx)))
            .on_drop(cx.listener(|this, d: &DraggedFiles, window, cx| this.open_paths(d.paths.clone(), true, window, cx)))
            .child(div().text_size(s(22.)).font_weight(FontWeight::BOLD).truncate().child(album))
            .child(div().truncate().child(line2))
            .child(div().text_sm().text_color(f.text2).truncate().child(line3))
            .when(choices.len() > 1, |d| d.child(self.album_switcher(&choices, active, cx)));
        card(f)
            .flex_none()
            .flex()
            .flex_col()
            .child(
                div()
                    .p(s(12.))
                    .flex()
                    .items_center()
                    .gap(s(4.))
                    .child(self.render_cover(f, cx))
                    .child(details),
            )
            .child(div().h(px(1.)).bg(f.divider))
            .child(self.render_action_bar(f, narrow, cx))
    }

    /// "Album 1 of 2 ▾" top right of the card: switches the active album
    fn album_switcher(&self, choices: &[(String, Vec<u64>)], active: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity().downgrade();
        let items: Vec<(String, Vec<u64>)> = choices.to_vec();
        let n = items.len();
        div().absolute().top(s(2.)).right(s(2.)).child(
            Button::new("album-switcher")
                .ghost()
                .small()
                .tooltip("Switch Album")
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(s(6.))
                        .text_sm()
                        .child(format!("Album {} of {}", active + 1, n))
                        .child(glyph_sized(icon::CHEVRON_DOWN, 10.)),
                )
                .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                    menu = menu.min_w(px(260.));
                    for (i, (label, ids)) in items.iter().enumerate() {
                        let view = view.clone();
                        let first = ids.first().copied();
                        menu = menu.item(menu_item(label.clone()).checked(i == active).on_click(move |_, _, cx| {
                            view.update(cx, |this, cx| {
                                if let Some(id) = first {
                                    this.select_track(id, cx);
                                }
                            })
                            .ok();
                        }));
                    }
                    menu
                }),
        )
    }

    /// Cover 128 px, rounded; hover "Change Cover…", click = choose, drop an image
    fn render_cover(&mut self, f: &Fluent, cx: &mut Context<Self>) -> impl IntoElement {
        let image = self.cover_image();
        let hover = self.cover_hover;
        let accent = f.accent;
        div()
            .id("cover")
            .relative()
            .flex_none()
            .size(s(COVER))
            .rounded(px(12.))
            .overflow_hidden()
            .bg(f.subtle_pressed)
            .cursor_pointer()
            .flex()
            .items_center()
            .justify_center()
            .on_hover(cx.listener(|this, on: &bool, _, cx| {
                this.cover_hover = *on;
                cx.notify();
            }))
            .on_click(cx.listener(|this, _, window, cx| this.pick_cover(window, cx)))
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.border_2().border_color(accent))
            .drag_over::<DraggedFiles>(move |style, _, _, _| style.border_2().border_color(accent))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                if let Some(p) = paths.paths().first() {
                    this.set_cover(p.clone(), window, cx);
                }
            }))
            .on_drop(cx.listener(|this, d: &DraggedFiles, window, cx| {
                if let Some(p) = d.paths.first() {
                    this.set_cover(p.clone(), window, cx);
                }
            }))
            .map(|d| match image {
                Some(image) => d.child(img(image).size_full().object_fit(ObjectFit::Cover)),
                None => d.child(glyph_sized(icon::DISC, 48.).text_color(f.text3)),
            })
            .when(hover, |d| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(black().opacity(0.55))
                        .text_color(white())
                        .text_sm()
                        .font_weight(FontWeight::BOLD)
                        .child("Change Cover…"),
                )
            })
    }

    /// Image of the active album's cover, read once per (album, source)
    fn cover_image(&mut self) -> Option<Arc<Image>> {
        let group = self.album.active_group();
        let source = self.album.cover_of(group);
        if let Some((g, src, image)) = &self.cover_cache {
            if *g == group && *src == source {
                return image.clone();
            }
        }
        let image = match &source {
            CoverSource::None => None,
            _ => self.album.cover_bytes_of(group).map(|bytes| {
                let format = image_format(&bytes);
                Arc::new(Image::from_bytes(format, bytes))
            }),
        };
        self.cover_cache = Some((group, source, image.clone()));
        image
    }

    /// Linux "layout A": Tags (Edit · MusicBrainz · From Names) left, Files (Rename ·
    /// Convert) right; narrow window → only icons (name in the tooltip)
    fn render_action_bar(&self, f: &Fluent, narrow: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = self.conversion.is_some() || self.saving;
        let locked = self.album.needs_conversion();
        let tags_off = busy || locked;
        let action = |id: &'static str, ch: char, label: &'static str, tip: &'static str, disabled: bool| {
            Button::new(id)
                .ghost()
                .tooltip(tip)
                .disabled(disabled)
                .child(if narrow { glyph(ch) } else { icon_label(glyph(ch), label) })
        };
        let section = |text: &'static str| div().text_xs().text_color(f.text2).font_weight(FontWeight::BOLD).child(text);
        div()
            .px(s(10.))
            .py(s(6.))
            .flex()
            .items_center()
            .gap(s(4.))
            .child(section("TAGS").mr(s(4.)))
            .child(
                action("act-edit", icon::EDIT, "Edit Album…", "Edit Album…", tags_off)
                    .on_click(cx.listener(|this, _, window, cx| crate::edit_album::open(this, window, cx))),
            )
            .child(
                action("act-mb", icon::GLOBE, "MusicBrainz…", "Fill tags from MusicBrainz…", tags_off)
                    .on_click(cx.listener(|this, _, window, cx| crate::musicbrainz::open(this, window, cx))),
            )
            .child(
                action("act-names", icon::RENAME, "From Names…", "Tags from Filenames…", tags_off)
                    .on_click(cx.listener(|this, _, window, cx| crate::filenames::open(this, window, cx))),
            )
            .child(div().flex_1())
            .child(section("FILES").mr(s(4.)))
            .child(
                action("act-rename", icon::DOCUMENT, "Rename…", "Rename Files…", busy || self.album.is_cue())
                    .on_click(cx.listener(|this, _, window, cx| crate::rename::open(this, window, cx))),
            )
            .child({
                let b = Button::new("act-convert")
                    .tooltip("Convert…")
                    .disabled(busy)
                    .child(if narrow { glyph(icon::SYNC) } else { icon_label(glyph(icon::SYNC), "Convert…") })
                    .on_click(cx.listener(|this, _, window, cx| this.open_convert(window, cx)));
                // Suggested when the album needs conversion
                if locked { b.primary() } else { b.ghost() }
            })
    }

    /// Linux: GtkRevealer bar under the track list ("Unsaved Changes" · Revert · Save)
    fn render_save_bar(&self, f: &Fluent, cx: &mut Context<Self>) -> impl IntoElement {
        let dirty = self.album.is_dirty();
        let locked = self.album.needs_conversion();
        div().flex_none().pb(s(12.)).when(dirty, |d| {
            d.child(
                card(f)
                    .px(s(14.))
                    .py(s(8.))
                    .flex()
                    .items_center()
                    .gap(s(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::BOLD)
                            .child(if locked { "Unsaved Changes — applied when converting" } else { "Unsaved Changes" }),
                    )
                    .child(
                        Button::new("revert")
                            .label("Revert")
                            .w(s(110.))
                            .disabled(self.saving || self.conversion.is_some())
                            .on_click(cx.listener(|this, _, _, cx| this.revert(cx))),
                    )
                    .child(
                        Button::new("save")
                            .primary()
                            .label(if self.saving { "Saving…" } else { "Save" })
                            .w(s(110.))
                            .disabled(locked || self.saving || self.conversion.is_some())
                            .tooltip("Save (Ctrl+S)")
                            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                    ),
            )
        })
    }

    /// Conversion progress (Linux: progress box at the bottom)
    fn render_progress(&self, f: &Fluent) -> Option<AnyElement> {
        let run = self.conversion.as_ref()?;
        let (done, total) = run.engine.get_progress();
        let value = if total == 0 { 0. } else { done as f32 / total as f32 * 100. };
        Some(
            card(f)
                .flex_none()
                .mb(s(12.))
                .px(s(14.))
                .py(s(10.))
                .flex()
                .flex_col()
                .gap(s(8.))
                .child(
                    div()
                        .flex()
                        .child(div().flex_1().font_weight(FontWeight::BOLD).child(format!("Converting to {}…", run.profile_name)))
                        .child(div().text_color(f.text2).child(format!("{done} / {total}"))),
                )
                .child(Progress::new("convert-progress").value(value))
                .into_any_element(),
        )
    }
}

/// Cover image format from its first bytes
fn image_format(bytes: &[u8]) -> ImageFormat {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        ImageFormat::Png
    } else if bytes.starts_with(b"GIF8") {
        ImageFormat::Gif
    } else if bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        ImageFormat::Webp
    } else if bytes.starts_with(b"BM") {
        ImageFormat::Bmp
    } else {
        ImageFormat::Jpeg
    }
}

/// Height for tool dialogs: follows the window (Linux: window height − 48)
pub fn dialog_height(window: &Window) -> Pixels {
    let h = f32::from(window.viewport_size().height);
    px((h - HEADER_HEIGHT - 96.).max(360.))
}

