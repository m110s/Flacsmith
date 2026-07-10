use crate::settings::{AppSettings, ColorScheme, PRESERVABLE_TAGS};
use gtk::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::cell::Cell;
use std::rc::Rc;

pub struct PreferencesWindow {
    pub dialog: adw::PreferencesDialog,
    delete_originals_switch: adw::SwitchRow,
    keep_unconverted_switch: adw::SwitchRow,
    thread_count_spin: adw::SpinRow,
    color_scheme: Rc<Cell<ColorScheme>>,
    /// Po jedan prekidač za svaku kategoriju tagova koja se može sačuvati (id, switch).
    preserve_switches: Vec<(String, adw::SwitchRow)>,
}

impl PreferencesWindow {
    pub fn new(_parent: &impl IsA<gtk::Window>, settings: &AppSettings) -> Self {
        let dialog = adw::PreferencesDialog::new();

        // Create preferences page
        let page = adw::PreferencesPage::new();
        page.set_title("General");
        page.set_icon_name(Some("preferences-system-symbolic"));

        // Appearance Group
        let appearance_group = adw::PreferencesGroup::new();
        appearance_group.set_title("Appearance");
        appearance_group.set_description(Some("Customize the look and feel"));

        let color_scheme = Rc::new(Cell::new(settings.color_scheme));

        // Theme selector row
        let theme_row = adw::ActionRow::new();

        let toggle_box = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        toggle_box.set_margin_top(8);
        toggle_box.set_margin_bottom(8);
        toggle_box.set_margin_start(8);
        toggle_box.set_margin_end(8);
        toggle_box.set_halign(gtk::Align::Fill);
        toggle_box.set_homogeneous(true);

        let light_button = gtk::ToggleButton::with_label("Light");
        let auto_button = gtk::ToggleButton::with_label("Auto");
        let dark_button = gtk::ToggleButton::with_label("Dark");

        light_button.add_css_class("flat");
        auto_button.add_css_class("flat");
        dark_button.add_css_class("flat");

        light_button.set_hexpand(true);
        auto_button.set_hexpand(true);
        dark_button.set_hexpand(true);

        // Link buttons as a group
        auto_button.set_group(Some(&light_button));
        dark_button.set_group(Some(&light_button));

        // Set initial state
        match settings.color_scheme {
            ColorScheme::Light => light_button.set_active(true),
            ColorScheme::Auto => auto_button.set_active(true),
            ColorScheme::Dark => dark_button.set_active(true),
        }

        toggle_box.append(&light_button);
        toggle_box.append(&auto_button);
        toggle_box.append(&dark_button);

        // Connect signals
        let color_scheme_light = color_scheme.clone();
        light_button.connect_toggled(move |btn| {
            if btn.is_active() {
                color_scheme_light.set(ColorScheme::Light);
                apply_color_scheme(ColorScheme::Light);
            }
        });

        let color_scheme_auto = color_scheme.clone();
        auto_button.connect_toggled(move |btn| {
            if btn.is_active() {
                color_scheme_auto.set(ColorScheme::Auto);
                apply_color_scheme(ColorScheme::Auto);
            }
        });

        let color_scheme_dark = color_scheme.clone();
        dark_button.connect_toggled(move |btn| {
            if btn.is_active() {
                color_scheme_dark.set(ColorScheme::Dark);
                apply_color_scheme(ColorScheme::Dark);
            }
        });

        theme_row.set_child(Some(&toggle_box));
        appearance_group.add(&theme_row);
        page.add(&appearance_group);

        // Processing Settings Group
        let processing_group = adw::PreferencesGroup::new();
        processing_group.set_title("Processing Settings");
        processing_group.set_description(Some("Configure how files are processed"));

        let delete_originals_switch = adw::SwitchRow::new();
        delete_originals_switch.set_title("Delete originals after conversion");
        delete_originals_switch.set_subtitle(
            "Automatically remove the Original folder after a successful conversion \
             (otherwise use the trash button in the sidebar)",
        );
        delete_originals_switch.set_active(settings.delete_originals);
        processing_group.add(&delete_originals_switch);

        let keep_unconverted_switch = adw::SwitchRow::new();
        keep_unconverted_switch.set_title("Keep non-converted files in list");
        keep_unconverted_switch
            .set_subtitle("After conversion, also reload files you didn't convert");
        keep_unconverted_switch.set_active(settings.keep_unconverted_in_list);
        processing_group.add(&keep_unconverted_switch);

        page.add(&processing_group);

        // Performance Settings Group
        let performance_group = adw::PreferencesGroup::new();
        performance_group.set_title("Performance");
        performance_group.set_description(Some("Configure processing performance"));

        let adjustment =
            gtk::Adjustment::new(settings.thread_count as f64, 1.0, 32.0, 1.0, 4.0, 0.0);

        let thread_count_spin = adw::SpinRow::new(Some(&adjustment), 1.0, 0);
        thread_count_spin.set_title("Parallel Conversions");
        thread_count_spin.set_subtitle("Number of files to convert simultaneously");

        performance_group.add(&thread_count_spin);
        page.add(&performance_group);

        // Add page to dialog
        dialog.add(&page);

        // --- Tags page ---
        let tags_page = adw::PreferencesPage::new();
        tags_page.set_title("Tags");
        tags_page.set_icon_name(Some("user-bookmarks-symbolic"));

        let preserve_group = adw::PreferencesGroup::new();
        preserve_group.set_title("Preserve when cleaning");
        preserve_group.set_description(Some(
            "When \"Remove all other tags\" is on, these categories are kept. \
             Everything else (composer, comment, encoder, DiscID/CDDB…) is removed. \
             Core tags (title, artist, album, track, date, genre) are always written.",
        ));

        let mut preserve_switches: Vec<(String, adw::SwitchRow)> = Vec::new();
        for cat in PRESERVABLE_TAGS {
            let row = adw::SwitchRow::new();
            row.set_title(cat.label);
            row.set_subtitle(cat.subtitle);
            let active = settings.preserve_tag_categories.iter().any(|id| id == cat.id);
            row.set_active(active);
            preserve_group.add(&row);
            preserve_switches.push((cat.id.to_string(), row));
        }

        tags_page.add(&preserve_group);
        dialog.add(&tags_page);

        Self {
            dialog,
            delete_originals_switch,
            keep_unconverted_switch,
            thread_count_spin,
            color_scheme,
            preserve_switches,
        }
    }

    pub fn present(&self, parent: &gtk::Window) {
        self.dialog.present(Some(parent));
    }

    pub fn to_settings(&self) -> AppSettings {
        // Krećemo od postojećih da sačuvamo polja kojima Preferences ne upravlja
        // (npr. dimenzije prozora).
        let mut settings = AppSettings::load();
        settings.delete_originals = self.delete_originals_switch.is_active();
        settings.keep_unconverted_in_list = self.keep_unconverted_switch.is_active();
        settings.thread_count = self.thread_count_spin.value() as u32;
        settings.color_scheme = self.color_scheme.get();
        settings.preserve_tag_categories = self
            .preserve_switches
            .iter()
            .filter(|(_, sw)| sw.is_active())
            .map(|(id, _)| id.clone())
            .collect();
        settings
    }
}

pub fn apply_color_scheme(scheme: ColorScheme) {
    let style_manager = adw::StyleManager::default();
    match scheme {
        ColorScheme::Light => style_manager.set_color_scheme(adw::ColorScheme::ForceLight),
        ColorScheme::Auto => style_manager.set_color_scheme(adw::ColorScheme::Default),
        ColorScheme::Dark => style_manager.set_color_scheme(adw::ColorScheme::ForceDark),
    }
}
