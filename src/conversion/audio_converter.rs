use crate::models::{AudioFile, ConversionProfile};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub struct AudioConverter;

impl AudioConverter {
    pub fn is_available() -> bool {
        Command::new("ffmpeg").arg("-version").output().is_ok()
    }

    pub fn convert(
        audio_file: &AudioFile,
        output: &Path,
        profile: ConversionProfile,
    ) -> Result<(), String> {
        if !Self::is_available() {
            return Err("ffmpeg is not installed".to_string());
        }

        let input = &audio_file.path;
        let cue = audio_file.cue_track.as_ref();
        let start = std::time::Instant::now();

        let mut cmd = Command::new("ffmpeg");

        // CUE numera: tačan isečak izvornog fajla. `-ss` pre `-i` (brz seek; pri
        // re-enkodovanju je sample-accurate), `-t` posle `-i` = trajanje izlaza.
        if let Some(t) = cue {
            cmd.arg("-ss")
                .arg(format!("{:.3}", t.start_ms as f64 / 1000.0));
        }

        cmd.arg("-i").arg(input);

        if let Some(t) = cue {
            if let Some(end) = t.end_ms {
                let dur = end.saturating_sub(t.start_ms);
                cmd.arg("-t").arg(format!("{:.3}", dur as f64 / 1000.0));
            }
        }

        // Add profile-specific arguments
        match profile {
            ConversionProfile::CdQualityFlac => {
                // FLAC: 16-bit, 44.1 kHz
                cmd.arg("-ar").arg("44100");
                cmd.arg("-sample_fmt").arg("s16");
                cmd.arg("-compression_level").arg("8"); // Max FLAC compression
            }
            ConversionProfile::StandardMp3 => {
                // MP3: 320 kbps CBR
                cmd.arg("-codec:a").arg("libmp3lame");
                cmd.arg("-b:a").arg("320k");
                cmd.arg("-q:a").arg("0"); // Highest quality
            }
            ConversionProfile::HighQualityOpus => {
                // Opus: 512 kbps (near-lossless)
                cmd.arg("-codec:a").arg("libopus");
                cmd.arg("-b:a").arg("512k");
                cmd.arg("-vbr").arg("on");
                cmd.arg("-compression_level").arg("10"); // Max quality
            }
        }

        // CUE numera: zamenjujemo album-wide tagove tagovima ove pesme.
        if let Some(t) = cue {
            cmd.arg("-map_metadata").arg("-1");
            cmd.arg("-metadata").arg(format!("title={}", t.title));
            cmd.arg("-metadata").arg(format!("track={}", t.number));
            let artist = t.performer.as_ref().or(audio_file.artist.as_ref());
            if let Some(a) = artist {
                cmd.arg("-metadata").arg(format!("artist={}", a));
            }
            if let Some(album) = &audio_file.album {
                cmd.arg("-metadata").arg(format!("album={}", album));
            }
            if let Some(album_artist) = &audio_file.artist {
                cmd.arg("-metadata")
                    .arg(format!("album_artist={}", album_artist));
            }
        }

        cmd.arg("-y"); // Overwrite output
        cmd.arg(output);

        cmd.stdin(Stdio::null());
        cmd.stdout(Stdio::null());
        cmd.stderr(Stdio::null());

        println!(
            "[FFMPEG START] {:?} -> {:?}",
            input.file_name().unwrap(),
            profile.description()
        );

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Failed to spawn ffmpeg: {}", e))?;

        let status = child
            .wait()
            .map_err(|e| format!("Failed to wait for ffmpeg: {}", e))?;

        let duration = start.elapsed();
        println!(
            "[FFMPEG END] {:?} - took {:?}",
            input.file_name().unwrap(),
            duration
        );

        if !status.success() {
            return Err("ffmpeg failed".to_string());
        }

        if !output.exists() {
            return Err("Output not created".to_string());
        }

        Ok(())
    }

    pub fn get_output_path(
        audio_file: &AudioFile,
        output_dir: Option<&Path>,
        profile: ConversionProfile,
    ) -> PathBuf {
        let extension = profile.output_extension();
        let output_filename = format!("{}.{}", audio_file.output_stem(), extension);

        if let Some(dir) = output_dir {
            dir.join(output_filename)
        } else {
            let parent = audio_file.path.parent().unwrap_or_else(|| Path::new("."));
            let converted_dir = parent.join("Converted");
            converted_dir.join(output_filename)
        }
    }
}
