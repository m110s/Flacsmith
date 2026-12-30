mod album_session;
mod application;
mod config;
mod preferences;
mod sidebar;
mod theme_picker;
mod window;

// Logika bez UI-ja je u flacsmith-core (deli je i Windows verzija); putanje
// `crate::models::…` itd. ostaju iste.
pub use flacsmith_core::{conversion, filename_tags, mb_apply, mb_parts, models, musicbrainz, settings, tag_writer};

use gtk::gio;
use gtk::prelude::*;

use application::FlacsmithApplication;
use config::APP_ID;

fn main() -> gtk::glib::ExitCode {
    // Register resources
    gio::resources_register_include!("flacsmith.gresource").expect("Failed to register resources.");

    // Create and run application. HANDLES_OPEN → primamo fajlove/foldere preko
    // "Open With" (Nautilus desni klik) i komandne linije.
    let app = FlacsmithApplication::new(APP_ID, &gio::ApplicationFlags::HANDLES_OPEN);
    app.run()
}
