//! Delovi albuma za alate (MusicBrainz, Tags from Filenames, Edit Album) i listu:
//! kad su u jednom folderu POSEBNI albumi (različit ALBUM tag, npr. dva CUE-a "…, priča
//! prva" / "… priča druga") — svaki album je deo; inače, kod albuma sa više diskova —
//! svaki disk. Alat radi nad izabranim delom, ostali se ne diraju.

use super::disc_detect::{differing_parts, disc_marker};
use super::AudioFile;

/// Deo albuma.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    All,
    /// Jedan album (ALBUM tag) kad ih je u listi više.
    Album(String),
    Disc(u32),
}

impl Part {
    pub fn contains(&self, f: &AudioFile) -> bool {
        match self {
            Part::All => true,
            Part::Album(a) => album_of(f) == *a,
            Part::Disc(d) => f.disc_number.unwrap_or(1) == *d,
        }
    }

    pub fn label(&self) -> String {
        match self {
            Part::All => "All".into(),
            Part::Album(a) if a.is_empty() => "(No Album Title)".into(),
            Part::Album(a) => a.clone(),
            Part::Disc(d) => format!("Disc {d}"),
        }
    }
}

/// ALBUM tag numere (prazan → "").
pub fn album_of(f: &AudioFile) -> String {
    f.album.as_deref().unwrap_or("").trim().to_string()
}

/// Različiti nazivi albuma u listi, redom za prikaz: po oznaci u delu naziva po kome se
/// razlikuju ("priča prva" < "priča druga", "Vol. 1" < "Vol. 2"), inače prirodnim
/// redom. Jedan naziv → jedan element.
pub fn album_titles(files: &[AudioFile]) -> Vec<String> {
    let mut titles: Vec<String> = Vec::new();
    for f in files {
        let a = album_of(f);
        if !titles.contains(&a) {
            titles.push(a);
        }
    }
    if titles.len() < 2 {
        return titles;
    }
    let marks: Vec<Option<u32>> = differing_parts(&titles).iter().map(|p| disc_marker(p)).collect();
    let mut seen = std::collections::HashSet::new();
    let by_mark = marks.iter().all(|m| m.is_some_and(|n| seen.insert(n)));
    let mut keyed: Vec<(Option<u32>, String)> = marks.into_iter().zip(titles).collect();
    keyed.sort_by(|a, b| {
        if by_mark {
            a.0.cmp(&b.0)
        } else {
            crate::sidebar::file_types::natural_cmp(&a.1, &b.1)
        }
    });
    keyed.into_iter().map(|(_, t)| t).collect()
}

/// Delovi za izbor u alatu: `[All, …]`, ili prazno ako je album jedan deo (izbor se
/// ne prikazuje). Više albuma → po albumu; inače, ako `with_discs` i ima više diskova →
/// po disku.
pub fn parts(files: &[AudioFile], with_discs: bool) -> Vec<Part> {
    let titles = album_titles(files);
    if titles.len() > 1 {
        return std::iter::once(Part::All).chain(titles.into_iter().map(Part::Album)).collect();
    }
    if with_discs {
        let mut discs: Vec<u32> = files.iter().map(|f| f.disc_number.unwrap_or(1)).collect();
        discs.sort_unstable();
        discs.dedup();
        if discs.len() > 1 {
            return std::iter::once(Part::All).chain(discs.into_iter().map(Part::Disc)).collect();
        }
    }
    Vec::new()
}

/// Deo koji najbolje odgovara listi naslova (npr. numere MusicBrainz izdanja): najviše
/// istih naslova (bez obzira na velika slova, dijakritike i interpunkciju). `None` ako
/// se nijedan naslov ne poklapa.
pub fn best_part_for_titles(files: &[AudioFile], parts: &[Part], titles: &[String]) -> Option<Part> {
    let fold = |s: &str| super::audio_file::fold_artist_name(s);
    let wanted: std::collections::HashSet<String> = titles.iter().map(|t| fold(t)).collect();
    parts
        .iter()
        .filter(|p| **p != Part::All)
        .map(|p| {
            let hits = files
                .iter()
                .filter(|f| p.contains(f))
                .filter(|f| f.title.as_deref().is_some_and(|t| wanted.contains(&fold(t))))
                .count();
            (hits, p)
        })
        .filter(|(hits, _)| *hits > 0)
        .max_by_key(|(hits, _)| *hits)
        .map(|(_, p)| p.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(album: &str, disc: Option<u32>, title: &str) -> AudioFile {
        AudioFile {
            id: 0,
            path: "/a/x.flac".into(),
            filename: "x.flac".into(),
            sample_rate: 44_100,
            bit_depth: 16,
            bitrate_kbps: None,
            codec: "FLAC".into(),
            lossless: true,
            file_size: 1,
            total_ms: 1,
            title: Some(title.into()),
            track_number: Some(1),
            artist: None,
            album: Some(album.into()),
            album_artist: None,
            year: None,
            genre: None,
            total_tracks: None,
            disc_number: disc,
            disc_total: None,
            compilation: false,
            has_embedded_cover: false,
            cue_track: None,
        }
    }

    #[test]
    fn albums_ordered_by_marker_and_parts() {
        let files = vec![
            t("Novogodišnji koncert priča druga", None, "Ne lomite mi bagrenja"),
            t("Novogodišnji koncert, priča prva", None, "Kad odem"),
        ];
        assert_eq!(
            album_titles(&files),
            ["Novogodišnji koncert, priča prva", "Novogodišnji koncert priča druga"]
        );
        let p = parts(&files, true);
        assert_eq!(p.len(), 3);
        assert_eq!(p[1], Part::Album("Novogodišnji koncert, priča prva".into()));
        // MB izdanje "priča druga" → taj album, po naslovima numera.
        let best = best_part_for_titles(&files, &p, &["Ne lomite mi bagrenja".into()]);
        assert_eq!(best, Some(Part::Album("Novogodišnji koncert priča druga".into())));
    }

    #[test]
    fn discs_of_one_album_and_single_part() {
        let files = vec![t("A", Some(1), "x"), t("A", Some(2), "y")];
        assert_eq!(parts(&files, true), [Part::All, Part::Disc(1), Part::Disc(2)]);
        assert!(parts(&files, false).is_empty());
        assert!(parts(&[t("A", None, "x")], true).is_empty());
    }
}
