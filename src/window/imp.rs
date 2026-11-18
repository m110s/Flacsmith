use crate::conversion::ConversionEngine;
use crate::models::{AudioFile, ConversionProfile};
use crate::settings::AppSettings;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{glib, CompositeTemplate};
use libadwaita as adw;
use libadwaita::subclass::prelude::*;
use std::cell::RefCell;

/// Widgeti Lookup panela (popunjavanje tagova iz imena fajlova ili online baze).
#[derive(Debug, Clone)]
pub struct LookupPanel {
    /// Izbor obrasca imena fajla ("Auto-detect" ili eksplicitni pattern).
    pub pattern_combo: adw::ComboRow,
    /// Lista preview redova: šta bi bilo popunjeno za svaki fajl.
    pub preview_list: gtk::ListBox,
    pub only_empty_switch: adw::SwitchRow,
}

/// Widgeti Online Lookup panela (MusicBrainz pretraga).
#[derive(Debug, Clone)]
pub struct OnlineLookupPanel {
    pub album_row: adw::EntryRow,
    pub artist_row: adw::EntryRow,
    pub search_btn: gtk::Button,
    /// Lista rezultata pretrage (izbor jednog izdanja).
    pub results_list: gtk::ListBox,
    /// Status/progres tekst (dim caption).
    pub status_label: gtk::Label,
    pub only_empty_switch: adw::SwitchRow,
    /// Popuni i naslove numera (po poziciji).
    pub titles_switch: adw::SwitchRow,
    pub apply_btn: gtk::Button,
}

/// Widgeti File Edit panela (preименовање fajlova po tag patternu).
#[derive(Debug, Clone)]
pub struct FileEditPanel {
    pub pattern_combo: adw::ComboRow,
    /// Lista preview redova: kako će učitane pesme izgledati nakon preimenovanja.
    pub preview_list: gtk::ListBox,
}

/// Widgeti slide-in editor panela (album-level polja + kontejner za per-track redove).
#[derive(Debug, Clone)]
pub struct EditorPanel {
    pub split: adw::OverlaySplitView,
    pub album_row: adw::EntryRow,
    pub artist_row: adw::EntryRow,
    pub year_row: adw::EntryRow,
    pub genre_row: adw::EntryRow,
    pub total_tracks_row: adw::EntryRow,
    pub disc_total_row: adw::EntryRow,
    /// "Various Artists" — kompilacija: COMPILATION=1 + otkriva per-track Artist.
    pub va_switch: adw::SwitchRow,
    pub clean_tags_switch: adw::SwitchRow,
    pub tracks_list: gtk::ListBox,
}

/// Widgeti jednog per-track reda u editoru.
#[derive(Debug, Clone)]
pub struct TrackRow {
    pub id: u64,
    /// Broj numere (uvek vidljiv).
    pub num_entry: gtk::Entry,
    /// Broj diska (vidljiv samo kad je album multi-disc).
    pub disc_entry: gtk::Entry,
    /// Izvođač numere (vidljiv samo kad je "Various Artists" uključen).
    pub artist_entry: gtk::Entry,
    /// Red sa naslovom (AdwEntryRow).
    pub title_row: adw::EntryRow,
}

#[derive(Debug, CompositeTemplate)]
#[template(resource = "/org/flacsmith/Flacsmith/ui/window.ui")]
pub struct FlacsmithWindow {
    // Template children - UI elements
    #[template_child]
    pub content_stack: TemplateChild<gtk::Stack>,

    #[template_child]
    pub drop_area: TemplateChild<gtk::Box>,

    #[template_child]
    pub choose_files_button: TemplateChild<gtk::Button>,

    #[template_child]
    pub choose_folder_button: TemplateChild<gtk::Button>,

    #[template_child]
    pub file_list: TemplateChild<gtk::ListBox>,

    #[template_child]
    pub remove_files_button: TemplateChild<gtk::Button>,

    /// Dugme u sidebar headerbaru (levo): briše `Original/` folder(e) tekuće sesije.
    #[template_child]
    pub delete_originals_button: TemplateChild<gtk::Button>,

    #[template_child]
    pub convert_button: TemplateChild<gtk::Button>,

    #[template_child]
    pub write_tags_button: TemplateChild<gtk::Button>,

    /// Kontekstualno dugme u donjoj traci (vidljivo na Tags tabu, swap sa convert).
    #[template_child]
    pub write_tags_button_bottom: TemplateChild<gtk::Button>,

    /// Tab stack levog sidebara (Conversion / Tags) — za swap donjeg dugmeta.
    #[template_child]
    pub sidebar_view_stack: TemplateChild<adw::ViewStack>,

    /// Content NavigationPage — naslov se menja "Converter" ↔ "Tagger" po tabu.
    #[template_child]
    pub content_page: TemplateChild<adw::NavigationPage>,

    /// Files tab (sidebar) — kontejner u koji se ubacuje file browser + bookmarks.
    #[template_child]
    pub files_tab_box: TemplateChild<gtk::Box>,
    pub files_tab: RefCell<Option<crate::sidebar::FilesTab>>,

    #[template_child]
    pub tag_edit_list: TemplateChild<gtk::ListBox>,
    #[template_child]
    pub tag_edit_row: TemplateChild<adw::ActionRow>,

    #[template_child]
    pub file_edit_list: TemplateChild<gtk::ListBox>,
    #[template_child]
    pub file_edit_row: TemplateChild<adw::ActionRow>,

    #[template_child]
    pub tags_from_files_list: TemplateChild<gtk::ListBox>,
    #[template_child]
    pub tags_from_files_row: TemplateChild<adw::ActionRow>,

    #[template_child]
    pub online_lookup_list: TemplateChild<gtk::ListBox>,
    #[template_child]
    pub online_lookup_row: TemplateChild<adw::ActionRow>,

    #[template_child]
    pub progress_box: TemplateChild<gtk::Box>,

    #[template_child]
    pub progress_bar: TemplateChild<gtk::ProgressBar>,

    #[template_child]
    pub current_file_label: TemplateChild<gtk::Label>,

    pub audio_files: RefCell<Vec<AudioFile>>,

    pub conversion_engine: RefCell<Option<ConversionEngine>>,

    #[template_child]
    pub toast_overlay: TemplateChild<adw::ToastOverlay>,
    #[template_child]
    pub album_header_box: TemplateChild<gtk::Box>,
    #[template_child]
    pub album_info_box: TemplateChild<gtk::Box>,
    #[template_child]
    pub album_artist_label: TemplateChild<gtk::Label>,
    #[template_child]
    pub album_title_label: TemplateChild<gtk::Label>,
    #[template_child]
    pub album_meta_label: TemplateChild<gtk::Label>,
    #[template_child]
    pub cover_button: TemplateChild<gtk::Button>,
    #[template_child]
    pub cover_picture: TemplateChild<gtk::Image>,

    /// Staged cover slike (putanja na disku); upisuje se u izlaz/originale tek na akciju.
    pub cover_path: RefCell<Option<std::path::PathBuf>>,
    /// Izvorni FLAC čiji embedovan cover koristimo (kad korisnik nije izabrao fajl).
    pub cover_embedded_src: RefCell<Option<std::path::PathBuf>>,

    /// Slide-in panel koji sadrži Tag Edit, File Edit i Lookup stranicu.
    pub editor: RefCell<Option<EditorPanel>>,
    pub file_editor: RefCell<Option<FileEditPanel>>,
    pub lookup_panel: RefCell<Option<LookupPanel>>,
    pub online_panel: RefCell<Option<OnlineLookupPanel>>,
    /// Keširani rezultati MusicBrainz pretrage (poravnati sa redovima u results_list).
    pub mb_results: RefCell<Vec<crate::musicbrainz::MbRelease>>,
    /// Detaljno izabrano izdanje (sa numerama), spremno za Apply.
    pub mb_detail: RefCell<Option<crate::musicbrainz::MbReleaseDetail>>,
    /// Keš preuzetih detalja po MBID-u — re-otvaranje istog albuma je instant
    /// (izbegava ponovni mrežni poziv ka MusicBrainz, koji ume da traje 3–4s).
    pub mb_detail_cache: RefCell<std::collections::HashMap<String, crate::musicbrainz::MbReleaseDetail>>,
    /// GtkStack unutar panela — prebacuje između stranica.
    pub panel_stack: RefCell<Option<gtk::Stack>>,
    /// Per-track redovi u editoru.
    pub editor_track_rows: RefCell<Vec<TrackRow>>,
    /// `true` kad su numere u editoru grupisane po diskovima (multi-disc album).
    pub editor_grouped: std::cell::Cell<bool>,
    /// `true` kad je aktivan Tags tab → glavna lista prikazuje tagove umesto imena fajlova.
    pub tag_view_mode: std::cell::Cell<bool>,
    /// Snapshot originalnih tagova (po id-u) za "Reset Tags".
    pub original_files: RefCell<std::collections::HashMap<u64, AudioFile>>,
    /// Snapshot originalnih putanja fajlova (poravnato po redosledu) za "Reset Names".
    pub original_names: RefCell<Vec<std::path::PathBuf>>,
    /// Kad je `true`, `finish_add_files` ne pregazi snapshot imena (reload posle rename).
    pub preserve_names: std::cell::Cell<bool>,
    /// Poruka koju treba prikazati kao toast NAKON reload-a (rename/reset potvrda).
    pub pending_toast: RefCell<Option<String>>,

    /// `Original/` folder(i) nastali poslednjom in-place konverzijom — meta dugmeta za brisanje.
    pub pending_original_dirs: RefCell<Vec<std::path::PathBuf>>,
    /// Putanje nekonvertovanih (nečekiranih) fajlova koji su ostali u root-u — za opcioni reload.
    pub pending_unconverted: RefCell<Vec<std::path::PathBuf>>,
    /// FileMonitor-i na roditeljskim folderima učitanih fajlova — uklanjaju redove
    /// kad fajl nestane sa diska (i vraćaju na empty ekran kad svi nestanu).
    pub dir_monitors: RefCell<Vec<gtk::gio::FileMonitor>>,

    // Input Info rows
    #[template_child]
    pub input_tracks_row: TemplateChild<adw::ActionRow>,
    #[template_child]
    pub input_duration_row: TemplateChild<adw::ActionRow>,
    #[template_child]
    pub input_size_row: TemplateChild<adw::ActionRow>,
    #[template_child]
    pub input_codec_row: TemplateChild<adw::ActionRow>,

    // Output Info rows
    #[template_child]
    pub output_tracks_row: TemplateChild<adw::ActionRow>,
    #[template_child]
    pub output_size_row: TemplateChild<adw::ActionRow>,
    #[template_child]
    pub output_ratio_row: TemplateChild<adw::ActionRow>,
    #[template_child]
    pub output_codec_row: TemplateChild<adw::ActionRow>,

    // Profile list boxes
    #[template_child]
    pub profile_cd_list: TemplateChild<gtk::ListBox>,
    #[template_child]
    pub profile_mp3_list: TemplateChild<gtk::ListBox>,
    #[template_child]
    pub profile_opus_list: TemplateChild<gtk::ListBox>,

    // Selected profile
    pub selected_profile: RefCell<ConversionProfile>,
}

#[glib::object_subclass]
impl ObjectSubclass for FlacsmithWindow {
    const NAME: &'static str = "FlacsmithWindow";
    type Type = super::FlacsmithWindow;
    type ParentType = adw::ApplicationWindow;

    fn class_init(klass: &mut Self::Class) {
        klass.bind_template();
    }

    fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
        obj.init_template();
    }
}

impl ObjectImpl for FlacsmithWindow {
    fn constructed(&self) {
        self.parent_constructed();

        let obj = self.obj();

        // Vrati poslednje dimenzije prozora.
        let settings = AppSettings::load();
        obj.set_default_size(settings.window_width, settings.window_height);
        if settings.window_maximized {
            obj.maximize();
        }

        // Sačuvaj dimenzije pri zatvaranju (load→modify→save da ne pregazimo ostalo).
        obj.connect_close_request(|win| {
            let mut settings = AppSettings::load();
            settings.window_maximized = win.is_maximized();
            // Poslednji folder u Files tabu — sledeće pokretanje kreće odatle.
            if let Some(tab) = win.imp().files_tab.borrow().as_ref() {
                settings.browser_path =
                    Some(tab.browser.current_path().to_string_lossy().to_string());
            }
            let (w, h) = win.default_size();
            if w > 0 && h > 0 {
                settings.window_width = w;
                settings.window_height = h;
            }
            if let Err(e) = settings.save() {
                eprintln!("Failed to save window size: {}", e);
            }
            glib::Propagation::Proceed
        });

        // Setup UI after construction
        obj.setup_callbacks();
    }
}

impl WidgetImpl for FlacsmithWindow {}
impl WindowImpl for FlacsmithWindow {}
impl ApplicationWindowImpl for FlacsmithWindow {}
impl AdwApplicationWindowImpl for FlacsmithWindow {}

impl Default for FlacsmithWindow {
    fn default() -> Self {
        Self {
            content_stack: TemplateChild::default(),
            drop_area: TemplateChild::default(),
            choose_files_button: TemplateChild::default(),
            choose_folder_button: TemplateChild::default(),
            file_list: TemplateChild::default(),
            remove_files_button: TemplateChild::default(),
            delete_originals_button: TemplateChild::default(),
            convert_button: TemplateChild::default(),
            write_tags_button: TemplateChild::default(),
            write_tags_button_bottom: TemplateChild::default(),
            sidebar_view_stack: TemplateChild::default(),
            content_page: TemplateChild::default(),
            progress_box: TemplateChild::default(),
            progress_bar: TemplateChild::default(),
            current_file_label: TemplateChild::default(),
            audio_files: RefCell::new(Vec::new()),
            conversion_engine: RefCell::new(None),
            toast_overlay: TemplateChild::default(),
            album_header_box: TemplateChild::default(),
            album_info_box: TemplateChild::default(),
            album_artist_label: TemplateChild::default(),
            album_title_label: TemplateChild::default(),
            album_meta_label: TemplateChild::default(),
            cover_button: TemplateChild::default(),
            cover_picture: TemplateChild::default(),
            cover_path: RefCell::new(None),
            cover_embedded_src: RefCell::new(None),
            files_tab_box: TemplateChild::default(),
            files_tab: RefCell::new(None),
            tag_edit_list: TemplateChild::default(),
            tag_edit_row: TemplateChild::default(),
            file_edit_list: TemplateChild::default(),
            file_edit_row: TemplateChild::default(),
            tags_from_files_list: TemplateChild::default(),
            tags_from_files_row: TemplateChild::default(),
            online_lookup_list: TemplateChild::default(),
            online_lookup_row: TemplateChild::default(),
            editor: RefCell::new(None),
            file_editor: RefCell::new(None),
            lookup_panel: RefCell::new(None),
            online_panel: RefCell::new(None),
            mb_results: RefCell::new(Vec::new()),
            mb_detail: RefCell::new(None),
            mb_detail_cache: RefCell::new(std::collections::HashMap::new()),
            panel_stack: RefCell::new(None),
            editor_track_rows: RefCell::new(Vec::new()),
            editor_grouped: std::cell::Cell::new(false),
            tag_view_mode: std::cell::Cell::new(false),
            original_files: RefCell::new(std::collections::HashMap::new()),
            original_names: RefCell::new(Vec::new()),
            preserve_names: std::cell::Cell::new(false),
            pending_toast: RefCell::new(None),
            pending_original_dirs: RefCell::new(Vec::new()),
            pending_unconverted: RefCell::new(Vec::new()),
            dir_monitors: RefCell::new(Vec::new()),
            input_tracks_row: TemplateChild::default(),
            input_duration_row: TemplateChild::default(),
            input_size_row: TemplateChild::default(),
            input_codec_row: TemplateChild::default(),
            output_tracks_row: TemplateChild::default(),
            output_size_row: TemplateChild::default(),
            output_ratio_row: TemplateChild::default(),
            output_codec_row: TemplateChild::default(),
            profile_cd_list: TemplateChild::default(),
            profile_mp3_list: TemplateChild::default(),
            profile_opus_list: TemplateChild::default(),
            selected_profile: RefCell::new(ConversionProfile::CdQualityFlac),
        }
    }
}
