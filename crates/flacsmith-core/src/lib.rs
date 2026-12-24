//! Flacsmith without UI: audio files and CUE sheets, albums (`album::Album`),
//! conversion with FFmpeg, tag writing, MusicBrainz and the settings file.
//! The Linux (GTK4 / libadwaita) and Windows (GPUI) versions share this crate.

pub mod album;
pub mod conversion;
pub mod file_types;
pub mod filename_tags;
pub mod mb_apply;
pub mod models;
pub mod musicbrainz;
pub mod settings;
pub mod tag_writer;
pub mod tools;
