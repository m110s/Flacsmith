mod album_session;
mod application;
mod config;
mod filename_tags;
mod conversion;
mod mb_apply;
mod models;
mod musicbrainz;
mod preferences;
mod settings;
mod sidebar;
mod tag_writer;
mod utils;
mod window;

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
