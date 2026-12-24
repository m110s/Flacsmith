use crate::models::AudioFile;

/// Ciljni format konverzije. Lossy formati nose bitrate (kbps).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConversionProfile {
    /// FLAC 16-bit / 44.1 kHz (CD kvalitet).
    CdQualityFlac,
    Opus(u32),
    Mp3(u32),
}

/// Formati redom kojim se nude (FLAC → Opus → MP3) — prvi koji ima smisla je predlog.
pub const FORMATS: [ConversionProfile; 3] = [
    ConversionProfile::CdQualityFlac,
    ConversionProfile::Opus(512),
    ConversionProfile::Mp3(320),
];

pub const OPUS_KBPS: [u32; 4] = [512, 256, 192, 128];
pub const MP3_KBPS: [u32; 4] = [320, 256, 192, 128];

impl ConversionProfile {
    /// Naziv formata (padajući meni).
    pub fn format_name(&self) -> &'static str {
        match self {
            Self::CdQualityFlac => "FLAC",
            Self::Opus(_) => "Opus",
            Self::Mp3(_) => "MP3",
        }
    }

    /// Kratak opis formata (podnaslov reda "Format").
    pub fn format_hint(&self) -> &'static str {
        match self {
            Self::CdQualityFlac => "Lossless, CD quality",
            Self::Opus(_) => "Lossy, best quality for the size",
            Self::Mp3(_) => "Lossy, plays everywhere",
        }
    }

    /// Ponuđeni kvaliteti za format (FLAC ima samo jedan).
    pub fn qualities(&self) -> Vec<ConversionProfile> {
        match self {
            Self::CdQualityFlac => vec![Self::CdQualityFlac],
            Self::Opus(_) => OPUS_KBPS.iter().map(|k| Self::Opus(*k)).collect(),
            Self::Mp3(_) => MP3_KBPS.iter().map(|k| Self::Mp3(*k)).collect(),
        }
    }

    /// Naziv kvaliteta (padajući meni).
    pub fn quality_name(&self) -> String {
        match self {
            Self::CdQualityFlac => "16-bit / 44.1 kHz".to_string(),
            Self::Opus(k) | Self::Mp3(k) => format!("{k} kbps"),
        }
    }

    /// Isti format (bez obzira na kvalitet)?
    pub fn same_format(&self, other: &ConversionProfile) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }

    pub fn output_extension(&self) -> &'static str {
        match self {
            Self::CdQualityFlac => "flac",
            Self::Opus(_) => "opus",
            Self::Mp3(_) => "mp3",
        }
    }

    /// Numera je već u ovom formatu — konverzija bi bila u isto (FLAC: već CD ili
    /// niže; lossy: isti kodek, ponovno kodiranje samo gubi kvalitet). CUE numera
    /// nikad nije "već" — konverzija je tada i razdvajanje albuma na numere.
    pub fn already_in(&self, f: &AudioFile) -> bool {
        if f.cue_track.is_some() {
            return false;
        }
        match self {
            Self::CdQualityFlac => {
                f.codec == "FLAC" && f.bit_depth <= 16 && f.sample_rate <= 44_100
            }
            Self::Opus(_) => f.codec == "Opus",
            Self::Mp3(_) => f.codec == "MP3",
        }
    }
}

impl Default for ConversionProfile {
    fn default() -> Self {
        Self::CdQualityFlac
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(codec: &str, bits: u8, rate: u32) -> AudioFile {
        AudioFile {
            id: 1,
            path: "/x/01.flac".into(),
            filename: "01.flac".into(),
            sample_rate: rate,
            bit_depth: bits,
            bitrate_kbps: None,
            codec: codec.into(),
            lossless: true,
            file_size: 1,
            total_ms: 1000,
            title: None,
            track_number: None,
            artist: None,
            album: None,
            album_artist: None,
            year: None,
            genre: None,
            total_tracks: None,
            disc_number: None,
            disc_total: None,
            compilation: false,
            has_embedded_cover: false,
            cue_track: None,
        }
    }

    #[test]
    fn already_in_format() {
        let cd = ConversionProfile::CdQualityFlac;
        assert!(cd.already_in(&file("FLAC", 16, 44_100)));
        assert!(!cd.already_in(&file("FLAC", 24, 96_000)));
        assert!(!cd.already_in(&file("WAV", 16, 44_100)));
        assert!(ConversionProfile::Opus(128).already_in(&file("Opus", 0, 48_000)));
        assert!(!ConversionProfile::Mp3(320).already_in(&file("FLAC", 16, 44_100)));
        assert!(ConversionProfile::Opus(512).same_format(&ConversionProfile::Opus(128)));
    }
}
