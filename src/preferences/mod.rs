use crate::settings::{AppSettings, ColorScheme, PRESERVABLE_TAGS};
use gtk::glib;
use gtk::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::cell::Cell;
use std::rc::Rc;

pub struct PreferencesWindow {
    pub dialog: adw::PreferencesDialog,
    delete_originals_switch: adw::SwitchRow,
    require_hires_switch: adw::SwitchRow,
    thread_count_spin: adw::SpinRow,
    /// Files: od kog foldera Files tab kreće (0 = poslednji, 1 = izabran) + folder.
    start_mode_row: adw::ComboRow,
    start_folder: Rc<std::cell::RefCell<Option<String>>>,
    /// Playback: na kraju numere (0 = stani, 1 = sledeća).
    at_end_row: adw::ComboRow,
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

        // Theme: AdwToggleGroup (Light / Auto / Dark) — standardna kontrola direktno u
        // grupi (bez kartice), 40px grupa sa 34px toggle-ovima (.theme-toggle-group
        // u style.css) — isto kao u gsubtitler-u i mkv-processor-u.
        let theme_group = adw::ToggleGroup::builder()
            .homogeneous(true)
            .hexpand(true)
            .build();
        theme_group.add_css_class("theme-toggle-group");
        for (name, label) in [("light", "Light"), ("auto", "Auto"), ("dark", "Dark")] {
            theme_group.add(adw::Toggle::builder().name(name).label(label).build());
        }
        theme_group.set_active_name(Some(match settings.color_scheme {
            ColorScheme::Light => "light",
            ColorScheme::Auto => "auto",
            ColorScheme::Dark => "dark",
        }));
        let color_scheme_c = color_scheme.clone();
        theme_group.connect_active_name_notify(move |g| {
            let scheme = match g.active_name().as_deref() {
                Some("light") => ColorScheme::Light,
                Some("dark") => ColorScheme::Dark,
                _ => ColorScheme::Auto,
            };
            color_scheme_c.set(scheme);
            apply_color_scheme(scheme);
        });

        appearance_group.add(&theme_group);
        page.add(&appearance_group);

        // Files: početni folder explorera.
        let files_group = adw::PreferencesGroup::new();
        files_group.set_title("Files");
        let start_mode_row = adw::ComboRow::new();
        start_mode_row.set_title("Start In");
        start_mode_row.set_subtitle("Folder shown in Files when Flacsmith starts");
        start_mode_row.set_model(Some(&gtk::StringList::new(&["Last Used Folder", "Chosen Folder"])));
        start_mode_row.set_selected(u32::from(settings.use_start_folder));
        let start_folder = Rc::new(std::cell::RefCell::new(settings.start_folder.clone()));
        let folder_row = adw::ActionRow::new();
        folder_row.set_title("Folder");
        folder_row.set_use_markup(false);
        let shown = |p: &Option<String>| p.clone().unwrap_or_else(|| "None".into());
        folder_row.set_subtitle(&shown(&settings.start_folder));
        let choose = gtk::Button::with_label("Choose…");
        choose.set_valign(gtk::Align::Center);
        folder_row.add_suffix(&choose);
        folder_row.set_activatable_widget(Some(&choose));
        folder_row.set_sensitive(settings.use_start_folder);
        start_mode_row.connect_selected_notify(glib::clone!(
            #[weak]
            folder_row,
            #[weak]
            choose,
            #[strong]
            start_folder,
            move |row| {
                let chosen = row.selected() == 1;
                folder_row.set_sensitive(chosen);
                // Izabran folder bez foldera → odmah ponudi izbor.
                if chosen && start_folder.borrow().is_none() {
                    choose.emit_clicked();
                }
            }
        ));
        choose.connect_clicked(glib::clone!(
            #[weak]
            folder_row,
            #[strong]
            start_folder,
            move |btn| {
                let fd = gtk::FileDialog::new();
                fd.set_title("Choose Start Folder");
                let initial = start_folder
                    .borrow()
                    .clone()
                    .or_else(|| dirs::audio_dir().map(|p| p.to_string_lossy().to_string()));
                if let Some(p) = initial {
                    fd.set_initial_folder(Some(&gtk::gio::File::for_path(p)));
                }
                let parent = btn.root().and_downcast::<gtk::Window>();
                fd.select_folder(
                    parent.as_ref(),
                    gtk::gio::Cancellable::NONE,
                    glib::clone!(
                        #[weak]
                        folder_row,
                        #[strong]
                        start_folder,
                        move |res| {
                            if let Some(path) = res.ok().and_then(|f| f.path()) {
                                let p = path.to_string_lossy().to_string();
                                folder_row.set_subtitle(&p);
                                start_folder.replace(Some(p));
                            }
                        }
                    ),
                );
            }
        ));
        files_group.add(&start_mode_row);
        files_group.add(&folder_row);
        page.add(&files_group);

        // Processing Settings Group
        let processing_group = adw::PreferencesGroup::new();
        processing_group.set_title("Processing Settings");
        processing_group.set_description(Some("Configure how files are processed"));

        let delete_originals_switch = adw::SwitchRow::new();
        delete_originals_switch.set_title("Delete originals after conversion");
        delete_originals_switch.set_subtitle(
            "Automatically remove the Original folder after a successful conversion \
             (otherwise delete it later with the button in the header bar)",
        );
        delete_originals_switch.set_active(settings.delete_originals);
        processing_group.add(&delete_originals_switch);

        page.add(&processing_group);

        // Tagovanje
        let tagging_group = adw::PreferencesGroup::new();
        tagging_group.set_title("Tagging");
        let require_hires_switch = adw::SwitchRow::new();
        require_hires_switch.set_title("Require Conversion for Hi-Res FLAC");
        require_hires_switch.set_subtitle(
            "Tag Hi-Res FLAC albums only after converting them to CD quality",
        );
        require_hires_switch.set_active(settings.require_hires_conversion);
        tagging_group.add(&require_hires_switch);
        page.add(&tagging_group);

        // Puštanje numera iz liste.
        let playback_group = adw::PreferencesGroup::new();
        playback_group.set_title("Playback");
        let at_end_row = adw::ComboRow::new();
        at_end_row.set_title("At End of Track");
        at_end_row.set_model(Some(&gtk::StringList::new(&["Stop", "Play Next Track"])));
        at_end_row.set_selected(u32::from(settings.play_next_track));
        playback_group.add(&at_end_row);
        page.add(&playback_group);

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
            require_hires_switch,
            thread_count_spin,
            start_mode_row,
            start_folder,
            at_end_row,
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
        settings.require_hires_conversion = self.require_hires_switch.is_active();
        settings.thread_count = self.thread_count_spin.value() as u32;
        settings.color_scheme = self.color_scheme.get();
        settings.start_folder = self.start_folder.borrow().clone();
        // "Chosen Folder" bez foldera → ostaje poslednji.
        settings.use_start_folder = self.start_mode_row.selected() == 1 && settings.start_folder.is_some();
        settings.play_next_track = self.at_end_row.selected() == 1;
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
