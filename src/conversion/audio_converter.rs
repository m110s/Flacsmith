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
        cover_path: Option<&Path>,
        clean_foreign_tags: bool,
        preserve_prefixes: &[String],
    ) -> Result<(), String> {
        if !Self::is_available() {
            return Err("ffmpeg is not installed".to_string());
        }

        let input = &audio_file.path;
        let cue = audio_file.cue_track.as_ref();
        let start = std::time::Instant::now();

        // Cover art embedovanje zavisi od formata:
        //  - FLAC/MP3: cover kao drugi ulazni stream + attached_pic
        //  - Opus: ffmpeg ne podržava attached_pic u Ogg/Opus mukseru, pa cover
        //    upisujemo kao METADATA_BLOCK_PICTURE (base64 FLAC picture blok) komentar
        let is_opus = matches!(profile, ConversionProfile::HighQualityOpus);
        let embed_cover_stream = cover_path.is_some() && !is_opus;
        let opus_cover_b64 = if cover_path.is_some() && is_opus {
            cover_path
                .and_then(|p| std::fs::read(p).ok())
                .map(|bytes| {
                    let mime = Self::detect_cover_mime(&bytes);
                    Self::build_metadata_block_picture(&bytes, mime)
                })
        } else {
            None
        };

        let mut cmd = Command::new("ffmpeg");

        // CUE numera: tačan isečak izvornog fajla. I `-ss` i `-t` su INPUT opcije
        // na input 0 (oba PRE `-i input`) — `-ss` = brz seek, `-t` = trajanje čitanja.
        // VAŽNO: `-t` mora biti pre `-i input`, ne između input 0 i input 1 (cover),
        // inače ffmpeg gubi fast-seek i dekodira fajl od početka za svaku numeru.
        if let Some(t) = cue {
            cmd.arg("-ss")
                .arg(format!("{:.3}", t.start_ms as f64 / 1000.0));
            if let Some(end) = t.end_ms {
                let dur = end.saturating_sub(t.start_ms);
                cmd.arg("-t").arg(format!("{:.3}", dur as f64 / 1000.0));
            }
        }

        cmd.arg("-i").arg(input);

        // Cover art (FLAC/MP3): drugi ulazni fajl (uvek eksterni image fajl).
        if embed_cover_stream {
            cmd.arg("-i").arg(cover_path.unwrap());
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
                cmd.arg("-id3v2_version").arg("3");
            }
            ConversionProfile::HighQualityOpus => {
                // Opus: 512 kbps (near-lossless)
                cmd.arg("-codec:a").arg("libopus");
                cmd.arg("-b:a").arg("512k");
                cmd.arg("-vbr").arg("on");
                cmd.arg("-compression_level").arg("10"); // Max quality
            }
        }

        // Redni broj + ukupno: MP3 koristi kombinovan "N/Ukupno" (ID3 TRCK),
        // FLAC/Opus zaseban TRACKNUMBER + TRACKTOTAL (vorbis konvencija).
        let is_mp3 = matches!(profile, ConversionProfile::StandardMp3);
        let add_track = |cmd: &mut Command, num: u32, total: Option<u32>| match total {
            Some(t) if is_mp3 => {
                cmd.arg("-metadata").arg(format!("track={}/{}", num, t));
            }
            Some(t) => {
                cmd.arg("-metadata").arg(format!("track={}", num));
                cmd.arg("-metadata").arg(format!("TRACKTOTAL={}", t));
            }
            None => {
                cmd.arg("-metadata").arg(format!("track={}", num));
            }
        };

        // Broj diska + ukupno: MP3 kombinovan "disc=N/T" (ID3 TPOS),
        // FLAC/Opus zaseban DISCNUMBER + DISCTOTAL (vorbis konvencija).
        let add_disc = |cmd: &mut Command, num: Option<u32>, total: Option<u32>| {
            match (num, total) {
                (Some(d), Some(t)) if is_mp3 => {
                    cmd.arg("-metadata").arg(format!("disc={}/{}", d, t));
                }
                (Some(d), t) => {
                    cmd.arg("-metadata").arg(format!("disc={}", d));
                    if let Some(t) = t {
                        if !is_mp3 {
                            cmd.arg("-metadata").arg(format!("DISCTOTAL={}", t));
                        }
                    }
                }
                _ => {}
            }
        };
        // Kompilacija (Various Artists): COMPILATION=1 za sve formate.
        let add_compilation = |cmd: &mut Command, comp: bool| {
            if comp {
                cmd.arg("-metadata").arg("compilation=1");
            }
        };

        // --- Metapodaci ---
        if let Some(t) = cue {
            // CUE numera: strip izvornih tagova, upiši tagove ove pesme.
            cmd.arg("-map_metadata").arg("-1");
            cmd.arg("-metadata").arg(format!("title={}", t.title));
            add_track(&mut cmd, t.number, audio_file.total_tracks);
            add_disc(&mut cmd, audio_file.disc_number, audio_file.disc_total);
            add_compilation(&mut cmd, audio_file.compilation);
            let artist = t.performer.as_ref().or(audio_file.artist.as_ref());
            if let Some(a) = artist {
                cmd.arg("-metadata").arg(format!("artist={}", a));
            }
            if let Some(v) = &audio_file.album {
                cmd.arg("-metadata").arg(format!("album={}", v));
            }
            if let Some(v) = &audio_file.album_artist {
                cmd.arg("-metadata").arg(format!("album_artist={}", v));
            } else if let Some(v) = &audio_file.artist {
                cmd.arg("-metadata").arg(format!("album_artist={}", v));
            }
            if let Some(v) = &audio_file.year {
                if !v.is_empty() {
                    cmd.arg("-metadata").arg(format!("date={}", v));
                }
            }
            if let Some(v) = &audio_file.genre {
                if !v.is_empty() {
                    cmd.arg("-metadata").arg(format!("genre={}", v));
                }
            }
        } else {
            // Ceo fajl: po default-u zadrži izvorne tagove (map_metadata 0) i prepiši
            // staged vrednosti; uz clean opciju strip-uj sve (map_metadata -1) i
            // ručno vrati samo tagove iz izabranih kategorija za čuvanje.
            cmd.arg("-map_metadata").arg(if clean_foreign_tags { "-1" } else { "0" });
            if clean_foreign_tags && !preserve_prefixes.is_empty() {
                for (k, v) in Self::read_preserved_tags(input, preserve_prefixes) {
                    cmd.arg("-metadata").arg(format!("{}={}", k, v));
                }
            }
            if let Some(v) = &audio_file.title {
                if !v.is_empty() {
                    cmd.arg("-metadata").arg(format!("title={}", v));
                }
            }
            if let Some(v) = audio_file.track_number {
                add_track(&mut cmd, v, audio_file.total_tracks);
            }
            add_disc(&mut cmd, audio_file.disc_number, audio_file.disc_total);
            add_compilation(&mut cmd, audio_file.compilation);
            if let Some(v) = &audio_file.artist {
                if !v.is_empty() {
                    cmd.arg("-metadata").arg(format!("artist={}", v));
                }
            }
            if let Some(v) = &audio_file.album {
                if !v.is_empty() {
                    cmd.arg("-metadata").arg(format!("album={}", v));
                }
            }
            if let Some(v) = &audio_file.album_artist {
                if !v.is_empty() {
                    cmd.arg("-metadata").arg(format!("album_artist={}", v));
                }
            }
            if let Some(v) = &audio_file.year {
                if !v.is_empty() {
                    cmd.arg("-metadata").arg(format!("date={}", v));
                }
            }
            if let Some(v) = &audio_file.genre {
                if !v.is_empty() {
                    cmd.arg("-metadata").arg(format!("genre={}", v));
                }
            }
        }

        // Opus cover: METADATA_BLOCK_PICTURE base64 komentar (jedini način za Ogg/Opus).
        if let Some(b64) = &opus_cover_b64 {
            cmd.arg("-metadata")
                .arg(format!("METADATA_BLOCK_PICTURE={}", b64));
        }

        // --- Stream mapiranje ---
        if embed_cover_stream {
            // Audio iz input 0, cover iz input 1 (eksterni image fajl)
            cmd.arg("-map").arg("0:a");
            cmd.arg("-map").arg("1:0");
            cmd.arg("-codec:v").arg("copy");
            if let ConversionProfile::CdQualityFlac = profile {
                cmd.arg("-disposition:v").arg("attached_pic");
            }
        } else {
            // Bez cover stream-a (Opus ili bez cover-a): samo audio stream
            cmd.arg("-map").arg("0:a");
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

    /// Čita iz izvornog FLAC-a vorbis komentare čiji se ključ poklapa sa nekim
    /// od `prefixes` (kategorije za čuvanje pri clean-u). Vraća parove (ključ, vrednost).
    fn read_preserved_tags(path: &Path, prefixes: &[String]) -> Vec<(String, String)> {
        let mut out = Vec::new();
        if let Ok(tag) = metaflac::Tag::read_from_path(path) {
            if let Some(vc) = tag.vorbis_comments() {
                for (k, vals) in &vc.comments {
                    if crate::settings::key_matches_prefix(k, prefixes) {
                        for v in vals {
                            out.push((k.clone(), v.clone()));
                        }
                    }
                }
            }
        }
        out
    }

    /// Detektuje MIME tip cover slike iz magic bajtova.
    fn detect_cover_mime(data: &[u8]) -> &'static str {
        if data.starts_with(&[0x89, b'P', b'N', b'G']) {
            "image/png"
        } else {
            "image/jpeg"
        }
    }

    /// Sklapa FLAC PICTURE blok (front cover) i base64-enkoduje ga za
    /// `METADATA_BLOCK_PICTURE` vorbis komentar (jedini način cover-a u Ogg/Opus).
    /// Polja width/height/depth/colors su 0 — plejeri ih čitaju iz same slike.
    fn build_metadata_block_picture(data: &[u8], mime: &str) -> String {
        let mut block: Vec<u8> = Vec::with_capacity(data.len() + 64);
        let push_u32 = |b: &mut Vec<u8>, v: u32| b.extend_from_slice(&v.to_be_bytes());

        push_u32(&mut block, 3); // tip slike: front cover
        push_u32(&mut block, mime.len() as u32);
        block.extend_from_slice(mime.as_bytes());
        push_u32(&mut block, 0); // dužina opisa (prazno)
        push_u32(&mut block, 0); // width
        push_u32(&mut block, 0); // height
        push_u32(&mut block, 0); // color depth
        push_u32(&mut block, 0); // broj boja (0 = ne-indeksirano)
        push_u32(&mut block, data.len() as u32);
        block.extend_from_slice(data);

        base64_encode(&block)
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

/// Standardni base64 enkoder (RFC 4648), bez zavisnosti od eksternog crate-a.
fn base64_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}
