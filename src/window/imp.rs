use crate::conversion::ConversionEngine;
use crate::models::ConversionProfile;
use crate::settings::AppSettings;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{glib, CompositeTemplate};
use libadwaita as adw;
use libadwaita::subclass::prelude::*;
use std::cell::RefCell;

/// Widgeti Tags from Filenames dijaloga.
#[derive(Debug, Clone)]
pub struct LookupPanel {
    pub dialog: adw::Dialog,
    /// Sažetak iznad pregleda ("16 tracks will change" / zašto nema izmena).
    pub status_label: gtk::Label,
    pub apply_btn: gtk::Button,
    /// Izbor obrasca imena fajla ("Auto-detect" ili eksplicitni pattern).
    pub pattern_combo: adw::ComboRow,
    /// Lista preview redova: šta bi bilo popunjeno za svaki fajl.
    pub preview_list: gtk::ListBox,
    pub only_empty_switch: adw::SwitchRow,
    /// Više albuma / diskova u listi: izbor dela (indeks u combo-u = indeks u Vec-u,
    /// prvi je `Part::All`). `None` kad je album jedan deo.
    pub part_combo: Option<(adw::ComboRow, Vec<crate::models::album_parts::Part>)>,
}

/// Widgeti MusicBrainz dijaloga.
#[derive(Debug, Clone)]
pub struct OnlineLookupPanel {
    pub dialog: adw::Dialog,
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
    /// "Your Album" (jedan deo) — naš album za poređenje sa izdanjima, samo prikaz.
    pub ours_row: Option<adw::ActionRow>,
    /// "Your Album" (više albuma / diskova) — izbor dela na koji se izdanje primenjuje.
    pub part_combo: Option<adw::ComboRow>,
    /// Zelena ✓ u redu "Your Album" kad je izabrani deo urađen.
    pub part_ok: Option<gtk::Image>,
    /// Delovi albuma u combo-u (isti redosled), zamrznuti po id-evima numera pri
    /// otvaranju dijaloga — Apply menja ALBUM tag, pa se delovi ne smeju računati iznova.
    pub parts: std::rc::Rc<Vec<MbPart>>,
    /// Deo je urađen (Apply) — ✓ u combo-u; redosled kao `parts`.
    pub parts_done: std::rc::Rc<std::cell::RefCell<Vec<bool>>>,
    /// Cancel → "Close" posle prvog Apply-a (primenjeno ostaje kao nesačuvana izmena).
    pub cancel_btn: gtk::Button,
}

/// Deo albuma u MusicBrainz dijalogu.
#[derive(Debug, Clone)]
pub struct MbPart {
    /// Naziv u combo-u — posle Apply-a posebnog albuma novi naziv albuma.
    pub label: std::cell::RefCell<String>,
    /// Deo je poseban album (naziv = ALBUM tag), ne disk.
    pub is_album: bool,
    /// `None` = ceo album ("All Discs").
    pub ids: Option<std::collections::HashSet<u64>>,
    /// "All Albums as Discs": svi albumi liste su diskovi JEDNOG izdanja (album →
    /// disk po `mb_apply::albums_as_discs`); posle Apply-a postaju jedan album.
    pub as_discs: bool,
}

/// Widgeti Rename Files dijaloga (preimenovanje fajlova po tag patternu).
#[derive(Debug, Clone)]
pub struct FileEditPanel {
    pub dialog: adw::Dialog,
    pub pattern_combo: adw::ComboRow,
    /// Lista preview redova: kako će učitane pesme izgledati nakon preimenovanja.
    pub preview_list: gtk::ListBox,
}

/// Widgeti Edit Album dijaloga (album-level polja + kontejner za per-track redove).
#[derive(Debug, Clone)]
pub struct EditorPanel {
    pub dialog: adw::Dialog,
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
    /// Više albuma u listi: koji album se uređuje (ostali se ne diraju).
    pub part_combo: Option<(adw::ComboRow, Vec<crate::models::album_parts::Part>)>,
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

#[derive(Debug, Default, CompositeTemplate)]
#[template(resource = "/org/flacsmith/Flacsmith/ui/window.ui")]
pub struct FlacsmithWindow {
    #[template_child]
    pub content_page: TemplateChild<adw::NavigationPage>,
    #[template_child]
    pub window_title: TemplateChild<adw::WindowTitle>,
    /// Kanta u headerbaru — vidljiva samo kad album ima `Original/` posle konverzije.
    #[template_child]
    pub delete_originals_button: TemplateChild<gtk::Button>,
    /// Convert… u traci akcija (istaknuto kad format traži konverziju).
    pub convert_button: gtk::Button,
    /// Prekidač albuma u kartici ("Album 1 of 2 ▾") — više albuma u listi.
    pub album_switcher: gtk::MenuButton,
    #[template_child]
    pub actions_top: TemplateChild<gtk::Box>,
    #[template_child]
    pub toast_overlay: TemplateChild<adw::ToastOverlay>,
    #[template_child]
    pub content_stack: TemplateChild<gtk::Stack>,

    /// Prazan ekran: isprekidana DnD zona.
    #[template_child]
    pub drop_area: TemplateChild<gtk::Box>,

    /// Files tab (sidebar) — kontejner u koji se ubacuje file browser + bookmarks.
    #[template_child]
    pub files_tab_box: TemplateChild<gtk::Box>,
    pub files_tab: RefCell<Option<crate::sidebar::FilesTab>>,

    // Zaglavlje albuma
    #[template_child]
    pub album_info_box: TemplateChild<gtk::Box>,
    #[template_child]
    pub album_title_label: TemplateChild<gtk::Label>,
    #[template_child]
    pub album_artist_label: TemplateChild<gtk::Label>,
    #[template_child]
    pub album_meta_label: TemplateChild<gtk::Label>,
    #[template_child]
    pub cover_button: TemplateChild<gtk::Button>,
    #[template_child]
    pub cover_picture: TemplateChild<gtk::Image>,

    /// Numere albuma (redovi: `window::track_list`).
    #[template_child]
    pub track_list: TemplateChild<gtk::ListBox>,
    pub track_rows: RefCell<Vec<super::track_list::TrackRowUi>>,

    #[template_child]
    pub lock_banner: TemplateChild<adw::Banner>,
    #[template_child]
    pub save_revealer: TemplateChild<gtk::Revealer>,
    #[template_child]
    pub save_label: TemplateChild<gtk::Label>,
    #[template_child]
    pub progress_box: TemplateChild<gtk::Box>,
    #[template_child]
    pub progress_bar: TemplateChild<gtk::ProgressBar>,
    #[template_child]
    pub current_file_label: TemplateChild<gtk::Label>,

    /// Album koji se uređuje (numere, snapshot tagova, omot, dirty).
    pub session: crate::album_session::AlbumSession,

    pub conversion_engine: RefCell<Option<ConversionEngine>>,
    /// Profil poslednje konverzije (početni izbor u Convert dijalogu).
    pub selected_profile: RefCell<ConversionProfile>,

    /// Otvoreni dijalozi alata (`window::dialogs`) — `None` kad su zatvoreni.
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
    /// Izbor dela menja kod (Apply → sledeći deo, izdanje → deo po naslovima): ne
    /// prepisuj polja pretrage / ne briši rezultate kao pri ručnom izboru.
    pub mb_part_programmatic: std::cell::Cell<bool>,
    /// Numera koja se pušta (`window::player`).
    pub player: RefCell<Option<super::player::Playing>>,
    /// Per-track redovi u editoru.
    pub editor_track_rows: RefCell<Vec<TrackRow>>,
    /// `true` kad su numere u editoru grupisane po diskovima (multi-disc album).
    pub editor_grouped: std::cell::Cell<bool>,
    /// Poruka koju treba prikazati kao toast NAKON reload-a (rename/reset potvrda).
    pub pending_toast: RefCell<Option<String>>,

    /// `Original/` folder(i) konverzije u toku (auto-brisanje posle nje, "Delete originals").
    pub pending_original_dirs: RefCell<Vec<std::path::PathBuf>>,
    /// Putanje nekonvertovanih fajlova (ostaju u albumu posle konverzije).
    pub pending_unconverted: RefCell<Vec<std::path::PathBuf>>,
    /// Izabran omot koji posle reload-a (konverzija dela albuma) ostaje nesačuvana izmena.
    /// Po albumu: (putanje njegovih numera posle konverzije, izabrana slika).
    pub pending_cover: RefCell<Vec<(std::collections::HashSet<std::path::PathBuf>, std::path::PathBuf)>>,
    /// FileMonitor-i na roditeljskim folderima učitanih fajlova — uklanjaju redove
    /// kad fajl nestane sa diska (i vraćaju na empty ekran kad svi nestanu).
    pub dir_monitors: RefCell<Vec<gtk::gio::FileMonitor>>,
    /// Save u toku (upis u pozadini).
    pub saving: std::cell::Cell<bool>,
    /// Zatvori bez pitanja (korisnik je već odgovorio na "Save Changes?").
    pub force_close: std::cell::Cell<bool>,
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
            // Nesačuvane izmene → pitaj (Save / Discard / Cancel).
            if win.imp().session.is_dirty() && !win.imp().force_close.get() {
                win.ask_save_before_close();
                return glib::Propagation::Stop;
            }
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
