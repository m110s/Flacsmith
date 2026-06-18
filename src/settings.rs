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

fn default_window_width() -> i32 {
    870
}

fn default_window_height() -> i32 {
    900
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub output_directory: Option<String>,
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
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            output_directory: None,
            delete_originals: false,
            thread_count: num_cpus::get() as u32,
            color_scheme: ColorScheme::Auto,
            window_width: default_window_width(),
            window_height: default_window_height(),
            window_maximized: false,
        }
    }
}

impl AppSettings {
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
                    println!("Loaded settings from: {:?}", config_file);
                    return settings;
                }
            }
        }

        println!("Using default settings");
        Self::default()
    }

    pub fn save(&self) -> Result<(), Box<dyn std::error::Error>> {
        let config_dir = Self::config_dir();
        fs::create_dir_all(&config_dir)?;

        let config_file = Self::config_file();
        let json = serde_json::to_string_pretty(self)?;

        let mut file = fs::File::create(&config_file)?;
        file.write_all(json.as_bytes())?;

        println!("Saved settings to: {:?}", config_file);
        Ok(())
    }

    pub fn output_directory_path(&self) -> Option<PathBuf> {
        self.output_directory.as_ref().map(PathBuf::from)
    }
}
