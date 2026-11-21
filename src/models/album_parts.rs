//! Delovi liste za alate (MusicBrainz, Tags from Filenames, Edit Album): više albuma
//! u listi (albumi iz `AlbumSession::groups`) — svaki album je deo; inače, kod albuma
//! sa više diskova — svaki disk. Alat radi nad izabranim delom, ostali se ne diraju.
//! `album_titles` — redosled albuma u listi po nazivu ("priča prva" < "priča druga").

use super::disc_detect::{differing_parts, disc_marker};
use super::AudioFile;

/// Deo albuma.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    All,
    /// Jedan album liste (naziv za prikaz, id-evi numera).
    Album(String, Vec<u64>),
    Disc(u32),
}

impl Part {
    pub fn contains(&self, f: &AudioFile) -> bool {
        match self {
            Part::All => true,
            Part::Album(_, ids) => ids.contains(&f.id),
            Part::Disc(d) => f.disc_number.unwrap_or(1) == *d,
        }
    }

    pub fn label(&self) -> String {
        match self {
            Part::All => "All".into(),
            Part::Album(a, _) if a.is_empty() => "(No Album Title)".into(),
            Part::Album(a, _) => a.clone(),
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

/// Diskovi albuma za izbor u alatu: `[All, Disc 1, Disc 2…]`, ili prazno (jedan disk).
pub fn disc_parts(files: &[AudioFile]) -> Vec<Part> {
    let mut discs: Vec<u32> = files.iter().map(|f| f.disc_number.unwrap_or(1)).collect();
    discs.sort_unstable();
    discs.dedup();
    if discs.len() > 1 {
        std::iter::once(Part::All).chain(discs.into_iter().map(Part::Disc)).collect()
    } else {
        Vec::new()
    }
}

/// Koliko numera ima naslov iz liste (npr. numere MusicBrainz izdanja), bez obzira na
/// velika slova, dijakritike i interpunkciju — po tome se bira deo albuma za izdanje.
pub fn title_hits<'a>(files: impl Iterator<Item = &'a AudioFile>, titles: &[String]) -> usize {
    let fold = |s: &str| super::audio_file::fold_artist_name(s);
    let wanted: std::collections::HashSet<String> = titles.iter().map(|t| fold(t)).collect();
    files
        .filter(|f| f.title.as_deref().is_some_and(|t| wanted.contains(&fold(t))))
        .count()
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
    fn albums_ordered_by_marker() {
        let files = vec![
            t("Novogodišnji koncert priča druga", None, "Ne lomite mi bagrenja"),
            t("Novogodišnji koncert, priča prva", None, "Kad odem"),
        ];
        assert_eq!(
            album_titles(&files),
            ["Novogodišnji koncert, priča prva", "Novogodišnji koncert priča druga"]
        );
        // MB izdanje "priča druga" → taj album, po naslovima numera.
        let titles = ["ne lomite mi bagrenja!".to_string()];
        assert_eq!(title_hits(files[..1].iter(), &titles), 1);
        assert_eq!(title_hits(files[1..].iter(), &titles), 0);
    }

    #[test]
    fn discs_of_one_album() {
        let files = vec![t("A", Some(1), "x"), t("A", Some(2), "y")];
        assert_eq!(disc_parts(&files), [Part::All, Part::Disc(1), Part::Disc(2)]);
        assert!(disc_parts(&[t("A", None, "x")]).is_empty());
    }
}
