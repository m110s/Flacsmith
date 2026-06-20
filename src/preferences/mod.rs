use crate::settings::{AppSettings, ColorScheme, PRESERVABLE_TAGS};
use gtk::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

pub struct PreferencesWindow {
    pub dialog: adw::PreferencesDialog,
    output_directory: Rc<RefCell<Option<PathBuf>>>,
    delete_originals_switch: adw::SwitchRow,
    thread_count_spin: adw::SpinRow,
    color_scheme: Rc<Cell<ColorScheme>>,
    /// Po jedan prekidač za svaku kategoriju tagova koja se može sačuvati (id, switch).
    preserve_switches: Vec<(String, adw::SwitchRow)>,
}

impl PreferencesWindow {
    pub fn new(parent: &impl IsA<gtk::Window>, settings: &AppSettings) -> Self {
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

        // Output Settings Group
        let output_group = adw::PreferencesGroup::new();
        output_group.set_title("Output Settings");
        output_group.set_description(Some("Configure where converted files will be saved"));

        let output_directory = Rc::new(RefCell::new(settings.output_directory_path()));

        let output_row = adw::ActionRow::new();
        output_row.set_title("Output Directory");

        // Current selection label row
        let selection_row = adw::ActionRow::new();
        selection_row.set_title("Current Selection");
        selection_row.add_css_class("property");

        let initial_label = if let Some(ref path) = settings.output_directory {
            path.clone()
        } else {
            "Same as source files".to_string()
        };

        let selection_label = gtk::Label::new(Some(&initial_label));
        selection_label.set_halign(gtk::Align::Start);
        selection_label.add_css_class("dim-label");
        selection_label.add_css_class("caption");
        selection_label.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        selection_row.add_suffix(&selection_label);

        // Button box
        let button_box = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        button_box.set_valign(gtk::Align::Center);

        // Same as Source button
        let same_as_source_button = gtk::Button::with_label("Same as Source");
        same_as_source_button.add_css_class("flat");

        let output_dir_clone_same = output_directory.clone();
        let label_clone_same = selection_label.clone();
        same_as_source_button.connect_clicked(move |_| {
            output_dir_clone_same.replace(None);
            label_clone_same.set_label("Same as source files");
        });

        button_box.append(&same_as_source_button);

        // Choose Folder button
        let choose_button = gtk::Button::with_label("Choose Folder");
        choose_button.add_css_class("flat");

        let output_dir_clone = output_directory.clone();
        let label_clone = selection_label.clone();
        let parent_clone = parent.clone();
        choose_button.connect_clicked(move |_| {
            let dialog = gtk::FileChooserNative::new(
                Some("Choose Output Directory"),
                Some(&parent_clone),
                gtk::FileChooserAction::SelectFolder,
                Some("Select"),
                Some("Cancel"),
            );

            let output_dir_clone2 = output_dir_clone.clone();
            let label_clone2 = label_clone.clone();
            dialog.connect_response(move |dialog, response| {
                if response == gtk::ResponseType::Accept {
                    if let Some(file) = dialog.file() {
                        if let Some(path) = file.path() {
                            label_clone2.set_label(&path.to_string_lossy());
                            output_dir_clone2.replace(Some(path.clone()));
                        }
                    }
                }
            });

            dialog.show();
        });

        button_box.append(&choose_button);
        output_row.add_suffix(&button_box);

        output_group.add(&output_row);
        output_group.add(&selection_row);
        page.add(&output_group);

        // Processing Settings Group
        let processing_group = adw::PreferencesGroup::new();
        processing_group.set_title("Processing Settings");
        processing_group.set_description(Some("Configure how files are processed"));

        let delete_originals_switch = adw::SwitchRow::new();
        delete_originals_switch.set_title("Delete originals after conversion");
        delete_originals_switch
            .set_subtitle("Permanently remove original files after successful conversion");
        delete_originals_switch.set_active(settings.delete_originals);

        processing_group.add(&delete_originals_switch);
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
            output_directory,
            delete_originals_switch,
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
        settings.output_directory = self
            .output_directory
            .borrow()
            .as_ref()
            .map(|p| p.to_string_lossy().to_string());
        settings.delete_originals = self.delete_originals_switch.is_active();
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
