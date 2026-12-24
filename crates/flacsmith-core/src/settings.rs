use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ColorScheme {
    Light,
    #[default]
    Auto,
    Dark,
}

/// Kategorija tagova koja se MOŽE sačuvati pri "clean" upisu (inače se briše).
/// `prefixes` se poklapaju case-insensitive, kao prefiks vorbis ključa.
pub struct PreservableTag {
    pub id: &'static str,
    pub label: &'static str,
    pub subtitle: &'static str,
    pub prefixes: &'static [&'static str],
    pub default_on: bool,
}

/// Tagovi koje korisnik može da odluči da sačuva pri clean-u.
/// Sve što nije u našem standardnom setu niti ovde uključeno — briše se.
pub const PRESERVABLE_TAGS: &[PreservableTag] = &[
    PreservableTag {
        id: "replaygain",
        label: "ReplayGain",
        subtitle: "Volume normalization data (REPLAYGAIN_*)",
        prefixes: &["REPLAYGAIN_", "R128_"],
        default_on: true,
    },
    PreservableTag {
        id: "comment",
        label: "Comment",
        subtitle: "COMMENT, DESCRIPTION",
        prefixes: &["COMMENT", "DESCRIPTION"],
        default_on: false,
    },
    PreservableTag {
        id: "composer",
        label: "Composer / Performer",
        subtitle: "COMPOSER, PERFORMER, CONDUCTOR",
        prefixes: &["COMPOSER", "PERFORMER", "CONDUCTOR"],
        default_on: false,
    },
    PreservableTag {
        id: "copyright",
        label: "Copyright / Publisher",
        subtitle: "COPYRIGHT, ORGANIZATION, LABEL, PUBLISHER",
        prefixes: &["COPYRIGHT", "ORGANIZATION", "LABEL", "PUBLISHER"],
        default_on: false,
    },
    PreservableTag {
        id: "musicbrainz",
        label: "MusicBrainz / AcoustID",
        subtitle: "MUSICBRAINZ_*, ACOUSTID_*",
        prefixes: &["MUSICBRAINZ", "ACOUSTID"],
        default_on: false,
    },
    PreservableTag {
        id: "isrc",
        label: "ISRC / Barcode",
        subtitle: "ISRC, BARCODE, CATALOGNUMBER",
        prefixes: &["ISRC", "BARCODE", "CATALOGNUMBER"],
        default_on: false,
    },
    PreservableTag {
        id: "lyrics",
        label: "Lyrics",
        subtitle: "LYRICS, UNSYNCEDLYRICS",
        prefixes: &["LYRICS", "UNSYNCEDLYRICS"],
        default_on: false,
    },
    PreservableTag {
        id: "encoder",
        label: "Encoder info",
        subtitle: "ENCODER, ENCODED_BY",
        prefixes: &["ENCODER", "ENCODED"],
        default_on: false,
    },
];

/// Podrazumevani skup ID-jeva kategorija koje se čuvaju (samo ReplayGain).
pub fn default_preserve_tags() -> Vec<String> {
    PRESERVABLE_TAGS
        .iter()
        .filter(|t| t.default_on)
        .map(|t| t.id.to_string())
        .collect()
}

/// `true` ako se vorbis ključ poklapa sa nekim od datih prefiksa (case-insensitive).
pub fn key_matches_prefix(key: &str, prefixes: &[String]) -> bool {
    let up = key.to_uppercase();
    prefixes.iter().any(|p| up.starts_with(p.as_str()))
}

fn default_window_width() -> i32 {
    870
}

fn default_true() -> bool {
    true
}

fn default_window_height() -> i32 {
    900
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub delete_originals: bool,
    pub thread_count: u32,
    #[serde(default)]
    pub color_scheme: ColorScheme,
    #[serde(default = "default_window_width")]
    pub window_width: i32,
    #[serde(default = "default_window_height")]
    pub window_height: i32,
    #[serde(default)]
    pub window_maximized: bool,
    /// Pri upisu tagova obriši SVE ostale tagove i ostavi samo naše standardne.
    #[serde(default)]
    pub clean_foreign_tags: bool,
    /// ID-jevi kategorija tagova koje se ČUVAJU i pri clean-u (vidi PRESERVABLE_TAGS).
    #[serde(default = "default_preserve_tags")]
    pub preserve_tag_categories: Vec<String>,
    /// Online Lookup: popuni samo prazna polja (pamti poslednje stanje slidera).
    #[serde(default = "default_true")]
    pub mb_only_fill_empty: bool,
    /// Tags from Filenames: popuni samo prazna polja (pamti poslednje stanje).
    #[serde(default = "default_true")]
    pub names_only_fill_empty: bool,
    /// Online Lookup: popuni i naslove numera po broju (pamti poslednje stanje slidera).
    #[serde(default = "default_true")]
    pub mb_set_track_titles: bool,
    /// Poslednji folder u Files tabu (čuva se pri zatvaranju prozora).
    #[serde(default)]
    pub browser_path: Option<String>,
    /// Hi-Res FLAC (> 16 bit / 44.1 kHz) se taguje tek posle konverzije u CD kvalitet.
    #[serde(default = "default_true")]
    pub require_hires_conversion: bool,
    /// Na kraju puštene numere pusti sledeću (inače stani).
    #[serde(default)]
    pub play_next_track: bool,
    /// Files tab pri pokretanju kreće od `start_folder` (inače od poslednjeg foldera).
    #[serde(default)]
    pub use_start_folder: bool,
    /// Izabran početni folder (Preferences → Files).
    #[serde(default)]
    pub start_folder: Option<String>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            delete_originals: false,
            thread_count: num_cpus::get() as u32,
            color_scheme: ColorScheme::Auto,
            window_width: default_window_width(),
            window_height: default_window_height(),
            window_maximized: false,
            clean_foreign_tags: false,
            preserve_tag_categories: default_preserve_tags(),
            mb_only_fill_empty: true,
            mb_set_track_titles: true,
            names_only_fill_empty: true,
            browser_path: None,
            require_hires_conversion: true,
            play_next_track: false,
            use_start_folder: false,
            start_folder: None,
        }
    }
}

impl AppSettings {
    /// Spljošten spisak uppercase prefiksa koje treba SAČUVATI pri clean-u,
    /// na osnovu izabranih kategorija (`preserve_tag_categories`).
    pub fn preserve_prefixes(&self) -> Vec<String> {
        let mut out = Vec::new();
        for cat in PRESERVABLE_TAGS {
            if self.preserve_tag_categories.iter().any(|id| id == cat.id) {
                for p in cat.prefixes {
                    out.push(p.to_uppercase());
                }
            }
        }
        out
    }

    /// Folder od koga Files tab kreće pri pokretanju: izabran (ako postoji) ili
    /// poslednji; `None` → Music.
    pub fn startup_folder(&self) -> Option<PathBuf> {
        let chosen = self
            .use_start_folder
            .then(|| self.start_folder.as_ref().map(PathBuf::from))
            .flatten()
            .filter(|p| p.is_dir());
        chosen.or_else(|| self.browser_path.as_ref().map(PathBuf::from))
    }

    pub fn config_dir() -> PathBuf {
        let mut path = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
        path.push("flacsmith");
        path
    }

    pub fn config_file() -> PathBuf {
        let mut path = Self::config_dir();
        path.push("settings.json");
        path
    }

    pub fn load() -> Self {
        let config_file = Self::config_file();

        if config_file.exists() {
            if let Ok(contents) = fs::read_to_string(&config_file) {
                if let Ok(settings) = serde_json::from_str(&contents) {
                    return settings;
                }
            }
        }

        Self::default()
    }

    pub fn save(&self) -> Result<(), Box<dyn std::error::Error>> {
        let config_dir = Self::config_dir();
        fs::create_dir_all(&config_dir)?;

        let config_file = Self::config_file();
        let json = serde_json::to_string_pretty(self)?;

        let mut file = fs::File::create(&config_file)?;
        file.write_all(json.as_bytes())?;
        Ok(())
    }
}
