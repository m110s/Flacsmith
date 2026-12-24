//! Upis tagova i omota u fajlove na disku (bez UI-ja). FLAC preko `metaflac`,
//! ostali formati preko `lofty`.

use crate::models::audio_file::effective_track_artist;
use crate::models::AudioFile;
use std::path::PathBuf;

/// Upisuje staged tagove + cover u originalne fajlove. FLAC ide preko `metaflac`
/// (precizan clean/preserve po vorbis ključevima), ostali formati preko `lofty`.
/// CUE: album-level + cover samo jednom po izvornom fajlu (per-track se preskače).
pub fn write_album_tags(
    files: Vec<AudioFile>,
    cover: Option<Vec<u8>>,
    clean: bool,
    preserve: Vec<String>,
) -> Result<usize, String> {
    use std::collections::HashSet;

    let cover_mime = cover.as_deref().map(detect_image_mime);
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut written = 0usize;

    for f in &files {
        let is_cue = f.cue_track.is_some();
        if is_cue && !seen.insert(f.path.clone()) {
            continue; // CUE album = jedan fajl, pišemo album-level samo jednom
        }

        let is_flac = f
            .path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("flac"))
            .unwrap_or(false);

        if is_flac {
            write_one_flac(f, is_cue, &cover, cover_mime, clean, &preserve)?;
        } else {
            write_one_lofty(f, is_cue, &cover, cover_mime, clean, &preserve)?;
        }
        written += 1;
    }

    Ok(written)
}

/// FLAC upis preko metaflac — clean/preserve radi tačno po vorbis ključevima.
fn write_one_flac(
    f: &AudioFile,
    is_cue: bool,
    cover: &Option<Vec<u8>>,
    cover_mime: Option<&'static str>,
    clean: bool,
    preserve: &[String],
) -> Result<(), String> {
    use crate::settings::key_matches_prefix;

    let mut tag = metaflac::Tag::read_from_path(&f.path)
        .map_err(|e| format!("{}: {}", f.filename, e))?;

    // Clean: obriši sve vorbis komentare OSIM onih iz izabranih kategorija za čuvanje.
    if clean {
        tag.vorbis_comments_mut()
            .comments
            .retain(|k, _| key_matches_prefix(k, preserve));
    }

    set_or_remove(&mut tag, "ALBUM", &f.album);
    set_or_remove(&mut tag, "ALBUMARTIST", &f.album_artist);
    set_or_remove(&mut tag, "DATE", &f.year);
    set_or_remove(&mut tag, "GENRE", &f.genre);
    match f.total_tracks {
        Some(t) => tag.set_vorbis("TRACKTOTAL", vec![t.to_string()]),
        None => tag.remove_vorbis("TRACKTOTAL"),
    }
    match f.disc_number {
        Some(d) => tag.set_vorbis("DISCNUMBER", vec![d.to_string()]),
        None => tag.remove_vorbis("DISCNUMBER"),
    }
    tag.remove_vorbis("TOTALDISCS"); // izbegni dupli variant uz DISCTOTAL
    match f.disc_total {
        Some(t) => tag.set_vorbis("DISCTOTAL", vec![t.to_string()]),
        None => tag.remove_vorbis("DISCTOTAL"),
    }
    if f.compilation {
        tag.set_vorbis("COMPILATION", vec!["1".to_string()]);
    } else {
        tag.remove_vorbis("COMPILATION");
    }

    if !is_cue {
        set_or_remove(&mut tag, "ARTIST", &effective_track_artist(f));
        set_or_remove(&mut tag, "TITLE", &f.title);
        match f.track_number {
            Some(n) => tag.set_vorbis("TRACKNUMBER", vec![n.to_string()]),
            None => tag.remove_vorbis("TRACKNUMBER"),
        }
    }

    if let (Some(bytes), Some(mime)) = (cover, cover_mime) {
        // Novi omot zamenjuje i sliku tipa "Other" — mnogi fajlovi drže stari omot
        // kao Other, pa bi ga plejeri (i prikaz) i dalje videli prvog.
        tag.remove_picture_type(metaflac::block::PictureType::CoverFront);
        tag.remove_picture_type(metaflac::block::PictureType::Other);
        tag.add_picture(mime, metaflac::block::PictureType::CoverFront, bytes.clone());
    }

    tag.save().map_err(|e| format!("{}: {}", f.filename, e))?;
    Ok(())
}

/// Upis u ne-FLAC formate (MP3, M4A, Opus, Vorbis, WAV…) preko lofty. Lofty mapira
/// standardne pojmove na format-specifične ključeve. Clean na ne-FLAC je grublji:
/// zadrži samo ReplayGain (ako je u preserve setu), ostalo obriši — fine-grained
/// preserve kategorije važe samo za FLAC.
fn write_one_lofty(
    f: &AudioFile,
    is_cue: bool,
    cover: &Option<Vec<u8>>,
    cover_mime: Option<&'static str>,
    clean: bool,
    preserve: &[String],
) -> Result<(), String> {
    use lofty::config::WriteOptions;
    use lofty::file::TaggedFileExt;
    use lofty::picture::{MimeType, Picture, PictureType};
    use lofty::prelude::{Accessor, ItemKey, TagExt};
    use lofty::tag::Tag;

    let mut tagged = lofty::read_from_path(&f.path)
        .map_err(|e| format!("{}: {}", f.filename, e))?;
    if tagged.primary_tag().is_none() {
        let tt = tagged.file_type().primary_tag_type();
        tagged.insert_tag(Tag::new(tt));
    }
    let tag = tagged
        .primary_tag_mut()
        .ok_or_else(|| format!("{}: no writable tag", f.filename))?;

    // Clean: zadrži samo ReplayGain (ako je tražen), obriši sve ostalo.
    if clean {
        let keep_rg = preserve.iter().any(|p| p.starts_with("REPLAYGAIN"));
        tag.retain(|item| {
            keep_rg
                && matches!(
                    item.key(),
                    ItemKey::ReplayGainTrackGain
                        | ItemKey::ReplayGainTrackPeak
                        | ItemKey::ReplayGainAlbumGain
                        | ItemKey::ReplayGainAlbumPeak
                )
        });
    }

    // Pomoćnik: postavi tekstualni ItemKey ako ima vrednost, inače ukloni.
    let set_text = |tag: &mut Tag, key: ItemKey, val: &Option<String>| match val {
        Some(v) if !v.trim().is_empty() => {
            tag.insert_text(key, v.clone());
        }
        _ => {
            tag.remove_key(&key);
        }
    };

    set_text(tag, ItemKey::AlbumTitle, &f.album);
    set_text(tag, ItemKey::AlbumArtist, &f.album_artist);
    set_text(tag, ItemKey::RecordingDate, &f.year);
    set_text(tag, ItemKey::Genre, &f.genre);
    match f.total_tracks {
        Some(t) => tag.set_track_total(t),
        None => tag.remove_track_total(),
    }
    match f.disc_number {
        Some(d) => tag.set_disk(d),
        None => tag.remove_disk(),
    }
    match f.disc_total {
        Some(t) => tag.set_disk_total(t),
        None => tag.remove_disk_total(),
    }
    if f.compilation {
        tag.insert_text(ItemKey::FlagCompilation, "1".to_string());
    } else {
        tag.remove_key(&ItemKey::FlagCompilation);
    }

    if !is_cue {
        set_text(tag, ItemKey::TrackArtist, &effective_track_artist(f));
        set_text(tag, ItemKey::TrackTitle, &f.title);
        match f.track_number {
            Some(n) => tag.set_track(n),
            None => tag.remove_track(),
        }
    }

    if let (Some(bytes), Some(mime)) = (cover, cover_mime) {
        tag.remove_picture_type(PictureType::CoverFront);
        tag.remove_picture_type(PictureType::Other);
        let mime = if mime == "image/png" {
            MimeType::Png
        } else {
            MimeType::Jpeg
        };
        let pic =
            Picture::new_unchecked(PictureType::CoverFront, Some(mime), None, bytes.clone());
        tag.push_picture(pic);
    }

    tag.save_to_path(&f.path, WriteOptions::default())
        .map_err(|e| format!("{}: {}", f.filename, e))?;
    Ok(())
}

/// Postavi vorbis tag ako vrednost postoji, inače ukloni.
fn set_or_remove(tag: &mut metaflac::Tag, key: &str, val: &Option<String>) {
    match val {
        Some(v) if !v.trim().is_empty() => tag.set_vorbis(key, vec![v.clone()]),
        _ => tag.remove_vorbis(key),
    }
}

/// Detektuje MIME tip slike iz prvih bajtova.
fn detect_image_mime(data: &[u8]) -> &'static str {
    if data.starts_with(&[0xFF, 0xD8]) {
        "image/jpeg"
    } else if data.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png"
    } else {
        "image/jpeg"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    /// Fajl sa starim omotom tipa "Other" (čest slučaj): Save novog omota mora
    /// zameniti sliku koju prikaz čita, inače se posle Save vraća stari omot.
    #[test]
    fn new_cover_replaces_old_other_picture() {
        let ok = |c: &mut Command| c.output().map(|o| o.status.success()).unwrap_or(false);
        let dir = std::env::temp_dir().join(format!("flacsmith-cover-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let flac = dir.join("01.flac");
        let old = dir.join("old.png");
        let new = dir.join("new.jpg");
        if !ok(Command::new("ffmpeg").args(["-v", "quiet", "-y", "-f", "lavfi", "-i"])
            .arg("anullsrc=r=44100:cl=stereo").args(["-t", "0.1"]).arg(&flac))
            || !ok(Command::new("ffmpeg").args(["-v", "quiet", "-y", "-f", "lavfi", "-i", "color=red:s=8x8", "-frames:v", "1"]).arg(&old))
            || !ok(Command::new("ffmpeg").args(["-v", "quiet", "-y", "-f", "lavfi", "-i", "color=blue:s=8x8", "-frames:v", "1"]).arg(&new))
            || !ok(Command::new("metaflac").arg(format!("--import-picture-from=0||||{}", old.display())).arg(&flac))
        {
            eprintln!("ffmpeg/metaflac nisu dostupni — test preskočen");
            return;
        }
        let new_bytes = std::fs::read(&new).unwrap();
        let files = AudioFile::collect_from_path(flac.clone());
        assert_eq!(files.len(), 1);
        write_album_tags(files, Some(new_bytes.clone()), false, vec![]).unwrap();

        assert_eq!(AudioFile::read_embedded_cover(&flac), Some(new_bytes));
        let tag = metaflac::Tag::read_from_path(&flac).unwrap();
        assert_eq!(tag.pictures().count(), 1, "stari Other omot mora biti uklonjen");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
