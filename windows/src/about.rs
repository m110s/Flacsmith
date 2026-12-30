//! About Flacsmith (Linux: application.rs, AdwAboutDialog): icon, name, version,
//! description, developers, license, website. The Windows version bundles FFmpeg
//! (with LAME and Opus) — its license is in the installation folder.

use crate::fluent::{Fluent, glyph, icon};
use crate::settings_ui::{Card, Section, about_card, links};
use gpui_kit::*;
use std::sync::{Arc, OnceLock};

const NAME: &str = "Flacsmith";
const COMMENTS: &str = "Convert Hi-Res audio to CD quality, tag albums and rename their files";
const DEVELOPERS: &str = "Claude and Miloš";
const COPYRIGHT: &str = "© 2026";
const WEBSITE: &[(&str, &str)] = &[
    ("github.com/m110s/Flacsmith", "https://github.com/m110s/Flacsmith"),
    ("Report an issue", "https://github.com/m110s/Flacsmith/issues"),
];
const LICENSE: &[(&str, &str)] = &[("GNU GPL v3.0 or later", "https://www.gnu.org/licenses/gpl-3.0.html")];
/// Bundled with the Windows version
const BUNDLED: &[(&str, &str)] = &[("ffmpeg.org (GPL v3 build)", "https://ffmpeg.org")];

fn app_icon() -> Arc<Image> {
    static ICON: OnceLock<Arc<Image>> = OnceLock::new();
    ICON.get_or_init(|| {
        let svg = include_str!("../../Flacsmith.svg");
        Arc::new(Image::from_bytes(ImageFormat::Svg, svg.as_bytes().to_vec()))
    })
    .clone()
}

/// Settings › About
pub fn sections(f: &Fluent) -> Vec<Section> {
    vec![
        Section::new(
            "",
            vec![
                about_card(app_icon(), NAME, env!("CARGO_PKG_VERSION"), COMMENTS, f),
                Card::new(glyph(icon::GLOBE), "Website").about("Source code, new versions, reporting problems").control(links("website", WEBSITE)),
                Card::new(glyph(icon::CONTACT), "Developers").about(DEVELOPERS),
                Card::new(glyph(icon::DOCUMENT), "License").about(COPYRIGHT).control(links("license", LICENSE)),
            ],
        ),
        Section::new(
            "Thanks to",
            vec![
                Card::new(glyph(icon::AUDIO), "FFmpeg")
                    .about("Reads and converts the music, with LAME and Opus; comes with Flacsmith")
                    .control(links("bundled", BUNDLED)),
            ],
        ),
    ]
}
