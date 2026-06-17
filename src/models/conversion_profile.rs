use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConversionProfile {
    CdQualityFlac,
    HighQualityOpus,
    StandardMp3,
}

impl ConversionProfile {
    pub fn name(&self) -> &str {
        match self {
            Self::CdQualityFlac => "CD Quality",
            Self::HighQualityOpus => "High Quality Opus",
            Self::StandardMp3 => "Standard MP3",
        }
    }

    pub fn description(&self) -> &str {
        match self {
            Self::CdQualityFlac => "16-bit / 44.1 kHz FLAC",
            Self::HighQualityOpus => "512 kbps Opus (near-lossless)",
            Self::StandardMp3 => "320 kbps MP3",
        }
    }

    pub fn output_extension(&self) -> &str {
        match self {
            Self::CdQualityFlac => "flac",
            Self::HighQualityOpus => "opus",
            Self::StandardMp3 => "mp3",
        }
    }

    pub fn sox_args(&self) -> Vec<String> {
        match self {
            Self::CdQualityFlac => vec![
                "-r".to_string(),
                "44100".to_string(),
                "-b".to_string(),
                "16".to_string(),
            ],
            Self::HighQualityOpus => vec![
                "-r".to_string(),
                "48000".to_string(),
                "-C".to_string(),
                "512".to_string(),
            ],
            Self::StandardMp3 => vec!["-C".to_string(), "320".to_string()],
        }
    }

    pub fn needs_ffmpeg(&self) -> bool {
        match self {
            Self::CdQualityFlac => false,
            Self::HighQualityOpus => true,
            Self::StandardMp3 => true,
        }
    }
}

impl Default for ConversionProfile {
    fn default() -> Self {
        Self::CdQualityFlac
    }
}
