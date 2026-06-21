mod application;
mod config;
mod conversion;
mod file_list;
mod file_row;
mod models;
mod musicbrainz;
mod preferences; // ← DODATO
mod progress_view;
mod settings;
mod sidebar;
mod utils;
mod window;

use gtk::gio;
use gtk::prelude::*;

use application::FlacsmithApplication;
use config::APP_ID;

fn main() -> gtk::glib::ExitCode {
    // Register resources
    gio::resources_register_include!("flacsmith.gresource").expect("Failed to register resources.");

    // Create and run application
    let app = FlacsmithApplication::new(APP_ID, &gio::ApplicationFlags::default());
    app.run()
}
