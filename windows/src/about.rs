//! About Flacsmith (Linux: application.rs, AdwAboutDialog): icon, name, version,
//! description, developers, license, website. The Windows version bundles FFmpeg
//! (with LAME and Opus) — its license is in the installation folder.

use crate::fluent::{fluent, s};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::link::Link;
use gpui_kit::*;
use std::sync::{Arc, OnceLock};

const NAME: &str = "Flacsmith";
const COMMENTS: &str = "Convert Hi-Res audio to CD quality, tag albums and rename their files";
const DEVELOPERS: &str = "Claude and Miloš";
const COPYRIGHT: &str = "© 2026";
const WEBSITE: &str = "https://github.com/m110s/Flacsmith";
const ISSUES: &str = "https://github.com/m110s/Flacsmith/issues";
const LICENSE_URL: &str = "https://www.gnu.org/licenses/gpl-3.0.html";
/// Bundled with the Windows version
const BUNDLED: &[(&str, &str, &str)] = &[("FFmpeg (LAME, Opus)", "GPL v3 build", "https://ffmpeg.org")];

fn icon() -> Arc<Image> {
    static ICON: OnceLock<Arc<Image>> = OnceLock::new();
    ICON.get_or_init(|| {
        let svg = include_str!("../../Flacsmith.svg");
        Arc::new(Image::from_bytes(ImageFormat::Svg, svg.as_bytes().to_vec()))
    })
    .clone()
}

fn link(id: &'static str, text: &'static str, url: &'static str) -> Link {
    Link::new(id).href(url).child(text)
}

pub fn open(window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, move |dialog, _, cx| {
        let f = fluent(cx).clone();
        // "label — value" row in the lower part (Credits / Legal on Linux)
        let info = |label: &'static str, value: AnyElement| {
            div()
                .flex()
                .gap(s(12.))
                .child(div().w(s(96.)).flex_none().text_color(f.text2).child(label))
                .child(div().flex_1().min_w_0().child(value))
        };
        let bundled = div().flex().flex_col().gap(s(4.)).children(BUNDLED.iter().enumerate().map(|(i, (name, license, url))| {
            div()
                .flex()
                .gap(s(6.))
                .child(Link::new(("bundled", i)).href(*url).child(*name))
                .child(div().text_color(f.text2).child(format!("({license})")))
        }));
        dialog
            .bg(f.card)
            .w(px(440.))
            .child(
                div()
                    .font_family(crate::fluent::ui_font())
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(s(4.))
                    .pt(s(8.))
                    .child(img(icon()).size(s(96.)).mb(s(8.)))
                    .child(div().text_xl().font_weight(FontWeight::BOLD).child(NAME))
                    .child(div().text_sm().text_color(f.text2).child(format!("Version {}", env!("CARGO_PKG_VERSION"))))
                    .child(div().mt(s(8.)).px(s(16.)).text_center().child(COMMENTS))
                    .child(
                        div()
                            .mt(s(8.))
                            .flex()
                            .gap(s(16.))
                            .child(link("website", "Website", WEBSITE))
                            .child(link("issues", "Report an Issue", ISSUES)),
                    )
                    .child(
                        div()
                            .mt(s(16.))
                            .pt(s(16.))
                            .w_full()
                            .border_t_1()
                            .border_color(f.divider)
                            .text_sm()
                            .flex()
                            .flex_col()
                            .gap(s(8.))
                            .child(info("Developers", DEVELOPERS.into_any_element()))
                            .child(info(
                                "License",
                                div()
                                    .flex()
                                    .gap(s(6.))
                                    .child(div().child(COPYRIGHT))
                                    .child(link("license", "GNU GPL v3.0 or later", LICENSE_URL))
                                    .into_any_element(),
                            ))
                            .child(info("Includes", bundled.into_any_element())),
                    ),
            )
    });
}
