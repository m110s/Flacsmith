use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gio, glib};
use libadwaita as adw;
use libadwaita::prelude::*;
use libadwaita::subclass::prelude::*;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use crate::preferences::{apply_color_scheme, PreferencesWindow};
use crate::settings::AppSettings;
use crate::window::FlacsmithWindow;

mod imp {
    use super::*;

    #[derive(Debug, Default)]
    pub struct FlacsmithApplication {
        /// Jedinstveni prozor — ponovo se koristi i pri "Open With" (open()).
        pub window: RefCell<Option<FlacsmithWindow>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for FlacsmithApplication {
        const NAME: &'static str = "FlacsmithApplication";
        type Type = super::FlacsmithApplication;
        type ParentType = adw::Application;
    }

    impl ObjectImpl for FlacsmithApplication {}

    impl FlacsmithApplication {
        /// Vrati postojeći prozor ili ga napravi (CSS + color scheme jednom).
        fn ensure_window(&self) -> FlacsmithWindow {
            if let Some(win) = self.window.borrow().as_ref() {
                return win.clone();
            }

            let app = self.obj();

            // Load settings and apply color scheme
            let settings = AppSettings::load();
            apply_color_scheme(settings.color_scheme);

            // Load custom CSS
            let provider = gtk::CssProvider::new();
            provider.load_from_resource("/org/flacsmith/Flacsmith/style.css");
            gtk::style_context_add_provider_for_display(
                &gtk::gdk::Display::default().expect("Could not connect to a display."),
                &provider,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );

            let window = FlacsmithWindow::new(app.upcast_ref::<adw::Application>());
            self.window.replace(Some(window.clone()));
            window
        }
    }

    impl ApplicationImpl for FlacsmithApplication {
        fn activate(&self) {
            let window = self.ensure_window();
            window.present();
        }

        fn open(&self, files: &[gio::File], _hint: &str) {
            let window = self.ensure_window();
            let paths: Vec<PathBuf> = files.iter().filter_map(|f| f.path()).collect();
            if !paths.is_empty() {
                window.open_paths(paths);
            }
            window.present();
        }

        fn startup(&self) {
            self.parent_startup();

            let app = self.obj();

            // Setup preferences action
            let preferences_action = gio::SimpleAction::new("preferences", None);
            preferences_action.connect_activate(glib::clone!(
                #[weak]
                app,
                move |_, _| {
                    app.show_preferences();
                }
            ));
            app.add_action(&preferences_action);

            // Setup about action
            let about_action = gio::SimpleAction::new("about", None);
            about_action.connect_activate(glib::clone!(
                #[weak]
                app,
                move |_, _| {
                    app.show_about();
                }
            ));
            app.add_action(&about_action);

            // Quit: zatvara prozor(e) kroz close-request — nesačuvane izmene i dalje
            // dobijaju pitanje (ne `app.quit()`, koji bi ga preskočio).
            let quit_action = gio::SimpleAction::new("quit", None);
            quit_action.connect_activate(glib::clone!(
                #[weak]
                app,
                move |_, _| {
                    for w in app.windows() {
                        w.close();
                    }
                }
            ));
            app.add_action(&quit_action);

            // Sve prečice na jednom mestu (i `win.*`: u `constructed` prozora aplikacija
            // još nije postavljena). Spisak u Keyboard Shortcuts: `window/shortcuts.rs`.
            for (action, accels) in [
                ("app.preferences", &["<Control>comma"][..]),
                ("app.quit", &["<Control>q"]),
                ("win.open-folder", &["<Control>o"]),
                ("win.open-files", &["<Control><Shift>o"]),
                ("win.save", &["<Control>s"]),
                ("win.shortcuts", &["<Control>question"]),
            ] {
                app.set_accels_for_action(action, accels);
            }
        }
    }

    impl GtkApplicationImpl for FlacsmithApplication {}
    impl AdwApplicationImpl for FlacsmithApplication {}
}

glib::wrapper! {
    pub struct FlacsmithApplication(ObjectSubclass<imp::FlacsmithApplication>)
        @extends gio::Application, gtk::Application, adw::Application,
        @implements gio::ActionMap, gio::ActionGroup;
}

impl FlacsmithApplication {
    pub fn new(application_id: &str, flags: &gio::ApplicationFlags) -> Self {
        glib::Object::builder()
            .property("application-id", application_id)
            .property("flags", flags)
            .build()
    }

    fn show_preferences(&self) {
        let window = self.active_window().unwrap();

        // Load current settings
        let settings = AppSettings::load();

        let preferences = Rc::new(PreferencesWindow::new(&window, &settings));

        // Save settings when dialog is closed
        let prefs_clone = preferences.clone();
        let window_weak = window.downgrade();
        preferences.dialog.connect_closed(move |_| {
            // Get updated settings
            let updated_settings = prefs_clone.to_settings();

            if let Err(e) = updated_settings.save() {
                eprintln!("Failed to save settings: {}", e);
            }
            if let Some(win) = window_weak
                .upgrade()
                .and_downcast::<crate::window::FlacsmithWindow>()
            {
                win.settings_changed();
            }
        });

        preferences.present(&window);
    }

    fn show_about(&self) {
        let window = self.active_window().unwrap();

        let about = adw::AboutDialog::builder()
            .application_name("Flacsmith")
            .application_icon("org.flacsmith.Flacsmith")
            .version(crate::config::VERSION)
            .developer_name("Claude and Miloš")
            .copyright("© 2026 Claude and Miloš")
            .license_type(gtk::License::MitX11)
            .build();

        about.present(Some(&window));
    }
}
