//! Primena MusicBrainz izdanja na numere albuma (bez UI-ja, testabilno).
//!
//! Više diskova: numera se upari sa numerom izdanja po (disk, broj numere). Disk numere
//! je iz taga ili foldera (`CD2/`), a ako ga nema — iz slaganja albuma sa izdanjem
//! (`MbRelease::fit`: npr. 15 numera = jedini disk izdanja sa 15 numera). Nepoznat
//! disk → naslov se NE upisuje (ne pogađamo naslove sa diska 1).

use crate::models::AudioFile;
use crate::musicbrainz::{Fit, MbReleaseDetail};
use std::collections::BTreeMap;

/// Ishod primene: koliko numera je promenjeno i koliko nije dobilo naslov jer im je
/// disk nepoznat (izdanje sa više diskova).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub changed: u32,
    pub unknown_disc: u32,
}

/// Broj numera po disku (`None` = numere bez broja diska).
pub fn disc_groups(files: &[AudioFile]) -> BTreeMap<Option<u32>, u32> {
    let mut m = BTreeMap::new();
    for f in files {
        *m.entry(f.disc_number).or_insert(0) += 1;
    }
    m
}

/// Disk izdanja kome pripada svaka naša numera (redom kao `files`). Izdanje sa jednim
/// diskom → 1. Više diskova: disk iz taga/foldera, a ako ga nema — iz slaganja albuma
/// sa izdanjem (npr. 15 numera = jedini disk sa 15). `None` = ne znamo (ne pogađamo).
pub fn discs_in_release(files: &[AudioFile], detail: &MbReleaseDetail) -> Vec<Option<u32>> {
    if detail.disc_count <= 1 {
        return vec![Some(1); files.len()];
    }
    let assumed = match detail.release.fit(&disc_groups(files)) {
        Fit::Disc(d) => Some(d),
        _ => None,
    };
    files.iter().map(|f| f.disc_number.or(assumed)).collect()
}

/// Uparivanje naših numera sa numerama izdanja (isti disk i broj numere): za svaku
/// našu numeru indeks u `detail.tracks`, ili `None`. Isto pravilo koriste Apply i
/// pregled izdanja — pregled pokazuje tačno ono što će Apply upisati.
pub fn match_tracks(files: &[AudioFile], detail: &MbReleaseDetail) -> Vec<Option<usize>> {
    discs_in_release(files, detail)
        .into_iter()
        .zip(files)
        .map(|(disc, f)| match (f.track_number, disc) {
            (Some(tn), Some(d)) => detail
                .tracks
                .iter()
                .position(|t| t.disc == d && t.position == tn),
            _ => None,
        })
        .collect()
}

/// Popuni tagove iz izdanja (pending izmene — poziva se unutar `AlbumSession::edit`).
/// `only_empty` = ne diraj postojeće vrednosti; `set_titles` = upiši i naslove numera.
pub fn apply_release(
    files: &mut [AudioFile],
    detail: &MbReleaseDetail,
    only_empty: bool,
    set_titles: bool,
) -> Outcome {
    let album = detail.release.title.clone();
    let album_artist = detail.release.artist.clone();
    let year = detail.release.year();

    let multi = detail.disc_count > 1;
    let discs = discs_in_release(files, detail);
    let matches = match_tracks(files, detail);

    let is_empty = |o: &Option<String>| o.as_ref().map(|s| s.trim().is_empty()).unwrap_or(true);

    let mut changed = 0u32;
    let mut unknown_disc = 0u32;
    for (i, f) in files.iter_mut().enumerate() {
        let mut any = false;
        let disc = discs[i];
        if multi && disc.is_none() && f.track_number.is_some() {
            unknown_disc += 1;
        }

        if !only_empty || is_empty(&f.album) {
            if f.album.as_deref() != Some(album.as_str()) {
                f.album = Some(album.clone());
                any = true;
            }
        }
        // Numera iz MB izdanja: isti disk i broj numere.
        let mb_track = matches[i].map(|k| &detail.tracks[k]);

        // Izvođač numere (ARTIST — ono što plejeri prikazuju). Uparena numera
        // dobija MB izvođača numere (fallback: izvođač izdanja); neuparena samo
        // ako je prazna / prati izvođača albuma (ne-VA) — vidi
        // `track_artist_follows_album`. Mora pre izmene album_artist-a.
        if !only_empty || is_empty(&f.artist) {
            let target = match mb_track {
                Some(t) => Some(t.artist.clone().unwrap_or_else(|| album_artist.clone())),
                None if !f.compilation
                    && crate::models::audio_file::track_artist_follows_album(
                        f.artist.as_deref(),
                        f.album_artist.as_deref(),
                        Some(album_artist.as_str()),
                    ) =>
                {
                    Some(album_artist.clone())
                }
                None => None,
            };
            if let Some(a) = target.filter(|a| !a.trim().is_empty()) {
                if f.artist.as_deref() != Some(a.as_str()) {
                    f.artist = Some(a.clone());
                    if let Some(ct) = f.cue_track.as_mut() {
                        ct.performer = Some(a);
                    }
                    any = true;
                }
            }
        }

        if !only_empty || is_empty(&f.album_artist) {
            if f.album_artist.as_deref() != Some(album_artist.as_str()) {
                f.album_artist = Some(album_artist.clone());
                any = true;
            }
        }
        if let Some(y) = &year {
            if !only_empty || is_empty(&f.year) {
                if f.year.as_deref() != Some(y.as_str()) {
                    f.year = Some(y.clone());
                    any = true;
                }
            }
        }
        // Ukupno numera: na DISKU ove numere (više diskova), inače u izdanju.
        let total = if multi {
            disc.and_then(|d| (d as usize).checked_sub(1))
                .and_then(|i| detail.release.disc_tracks.get(i).copied())
        } else {
            detail.release.track_count
        };
        if let Some(t) = total {
            if !only_empty || f.total_tracks.is_none() {
                if f.total_tracks != Some(t) {
                    f.total_tracks = Some(t);
                    any = true;
                }
            }
        }
        // Broj diska / ukupno diskova (samo izdanja sa više diskova).
        if multi {
            if let Some(d) = disc {
                if (!only_empty || f.disc_number.is_none()) && f.disc_number != Some(d) {
                    f.disc_number = Some(d);
                    any = true;
                }
            }
            let dt = detail.disc_count;
            if (!only_empty || f.disc_total.is_none()) && f.disc_total != Some(dt) {
                f.disc_total = Some(dt);
                any = true;
            }
        }

        // Naslovi: poklopi po broju numere (+ disku ako je poznat).
        if set_titles {
            if let Some(mb) = mb_track {
                if (!only_empty || is_empty(&f.title)) && !mb.title.is_empty() {
                    if f.title.as_deref() != Some(mb.title.as_str()) {
                        f.title = Some(mb.title.clone());
                        if let Some(ct) = f.cue_track.as_mut() {
                            ct.title = mb.title.clone();
                        }
                        any = true;
                    }
                }
            }
        }

        if any {
            changed += 1;
        }
    }
    Outcome {
        changed,
        unknown_disc,
    }
}

/// "All Albums as Discs" (lista je prepoznata kao više albuma, a izdanje je jedno sa
/// više diskova): disk izdanja za svaki naš album, redom kao `albums`. Pravila:
/// 1. broj diska iz taga/foldera — svaki album ima jedan, međusobno različiti;
/// 2. broj numera — svaki album ima tačno jedan disk izdanja sa istim brojem numera;
/// 3. naslovi numera (`tracks`, kad su poznati) — disk sa najviše istih naslova;
/// 4. redosled u listi — kad se broj numera slaže disk po disk.
///
/// `None` = ne zna se koji album je koji disk (ili izdanje ima manje diskova).
pub fn albums_as_discs(
    albums: &[Vec<AudioFile>],
    disc_tracks: &[u32],
    tracks: &[crate::musicbrainz::MbTrack],
) -> Option<Vec<u32>> {
    let n = disc_tracks.len() as u32;
    if albums.len() < 2 || (albums.len() as u32) > n {
        return None;
    }
    let valid = |v: Vec<Option<u32>>| -> Option<Vec<u32>> {
        let mut seen = std::collections::HashSet::new();
        v.into_iter()
            .map(|d| d.filter(|d| (1..=n).contains(d) && seen.insert(*d)))
            .collect()
    };
    // 1. Broj diska iz taga / foldera.
    let tagged = albums
        .iter()
        .map(|a| {
            let discs: std::collections::BTreeSet<Option<u32>> = a.iter().map(|f| f.disc_number).collect();
            match discs.into_iter().collect::<Vec<_>>().as_slice() {
                [Some(d)] => Some(*d),
                _ => None,
            }
        })
        .collect();
    if let Some(v) = valid(tagged) {
        return Some(v);
    }
    // 2. Jedini disk sa istim brojem numera.
    let by_count = albums
        .iter()
        .map(|a| {
            let hits: Vec<u32> = (1..=n).filter(|d| disc_tracks[*d as usize - 1] as usize == a.len()).collect();
            match hits.as_slice() {
                [d] => Some(*d),
                _ => None,
            }
        })
        .collect();
    if let Some(v) = valid(by_count) {
        return Some(v);
    }
    // 3. Naslovi numera.
    if !tracks.is_empty() {
        use crate::models::album_parts::title_hits;
        let by_titles = albums
            .iter()
            .map(|a| {
                let hits: Vec<(usize, u32)> = (1..=n)
                    .map(|d| {
                        let titles: Vec<String> =
                            tracks.iter().filter(|t| t.disc == d).map(|t| t.title.clone()).collect();
                        (title_hits(a.iter(), &titles), d)
                    })
                    .collect();
                let best = hits.iter().map(|(h, _)| *h).max().unwrap_or(0);
                let top: Vec<u32> = hits.iter().filter(|(h, _)| *h == best).map(|(_, d)| *d).collect();
                (best > 0 && top.len() == 1).then(|| top[0])
            })
            .collect();
        if let Some(v) = valid(by_titles) {
            return Some(v);
        }
    }
    // 4. Redosled u listi, ako se broj numera slaže disk po disk.
    albums
        .iter()
        .enumerate()
        .all(|(i, a)| disc_tracks[i] as usize == a.len())
        .then(|| (1..=albums.len() as u32).collect())
}

/// Numere albuma kao diskovi izdanja (`discs` iz `albums_as_discs`), spremne za
/// `apply_release`: dobijaju broj diska, a naziv albuma, ukupno numera i ukupno
/// diskova se brišu — popune se iz izdanja i uz "Only Fill Empty Tags" (inače bi
/// albumi ostali sa starim, različitim nazivima i ne bi postali jedan album).
pub fn as_discs(albums: &[Vec<AudioFile>], discs: &[u32]) -> Vec<AudioFile> {
    albums
        .iter()
        .zip(discs)
        .flat_map(|(a, d)| {
            a.iter().cloned().map(move |mut f| {
                f.disc_number = Some(*d);
                f.album = None;
                f.total_tracks = None;
                f.disc_total = None;
                f
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::musicbrainz::{MbRelease, MbTrack};

    fn track(n: u32, disc: Option<u32>) -> AudioFile {
        AudioFile {
            id: n as u64 + disc.unwrap_or(0) as u64 * 100,
            path: format!("/a/CD{}/{n:02}.flac", disc.unwrap_or(0)).into(),
            filename: format!("{n:02}.flac"),
            sample_rate: 44_100,
            bit_depth: 16,
            bitrate_kbps: None,
            codec: "FLAC".into(),
            lossless: true,
            file_size: 1,
            total_ms: 1000,
            title: None,
            track_number: Some(n),
            artist: None,
            album: None,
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

    /// Izdanje sa dva diska po 3 numere: naslovi "D1-T1"… da se vidi odakle su.
    fn two_discs() -> MbReleaseDetail {
        let tracks = (1..=2)
            .flat_map(|d| {
                (1..=3).map(move |p| MbTrack {
                    position: p,
                    disc: d,
                    title: format!("D{d}-T{p}"),
                    artist: None,
                })
            })
            .collect();
        MbReleaseDetail {
            release: MbRelease {
                id: String::new(),
                title: "Album".into(),
                artist: "Artist".into(),
                date: Some("2002".into()),
                country: None,
                track_count: Some(6),
                disc_tracks: vec![3, 3],
                label: None,
            },
            tracks,
            disc_count: 2,
        }
    }

    fn titles(files: &[AudioFile]) -> Vec<String> {
        files
            .iter()
            .map(|f| f.title.clone().unwrap_or_default())
            .collect()
    }

    #[test]
    fn both_discs_with_disc_numbers() {
        let mut files: Vec<_> = (1..=3)
            .map(|n| track(n, Some(1)))
            .chain((1..=3).map(|n| track(n, Some(2))))
            .collect();
        let o = apply_release(&mut files, &two_discs(), false, true);
        assert_eq!(
            titles(&files),
            ["D1-T1", "D1-T2", "D1-T3", "D2-T1", "D2-T2", "D2-T3"]
        );
        assert_eq!(o.unknown_disc, 0);
        // Ukupno numera po DISKU, diskovi popunjeni.
        assert!(files
            .iter()
            .all(|f| f.total_tracks == Some(3) && f.disc_total == Some(2)));
    }

    #[test]
    fn only_cd2_loaded_gets_disc_2_titles() {
        let mut files: Vec<_> = (1..=3).map(|n| track(n, Some(2))).collect();
        apply_release(&mut files, &two_discs(), false, true);
        assert_eq!(titles(&files), ["D2-T1", "D2-T2", "D2-T3"]);
    }

    #[test]
    fn preview_pairs_follow_disc_not_order() {
        // Samo CD2: naše 3 numere idu uz numere 4–6 izdanja (disk 2), ne uz 1–3.
        let files: Vec<_> = (1..=3).map(|n| track(n, Some(2))).collect();
        assert_eq!(
            match_tracks(&files, &two_discs()),
            [Some(3), Some(4), Some(5)]
        );
    }

    #[test]
    fn unknown_disc_is_not_guessed() {
        // 3 numere bez broja diska, a oba diska imaju po 3 → ne znamo koji je.
        let mut files: Vec<_> = (1..=3).map(|n| track(n, None)).collect();
        let o = apply_release(&mut files, &two_discs(), false, true);
        assert_eq!(o.unknown_disc, 3);
        assert_eq!(titles(&files), ["", "", ""]);
        // Album-level tagovi se i dalje popune.
        assert!(files.iter().all(|f| f.album.as_deref() == Some("Album")));
        assert!(files.iter().all(|f| f.disc_number.is_none()));
    }

    #[test]
    fn albums_become_discs_of_one_release() {
        // Korisnikov slučaj: CD1 / CD2 prepoznati kao dva albuma ("CD1 - The Original
        // Album" / "CD2 - Bonus material"), izdanje je jedno sa 2 diska.
        let d = two_discs();
        let album = |disc: Option<u32>, name: &str| -> Vec<AudioFile> {
            (1..=3)
                .map(|n| {
                    let mut f = track(n, disc);
                    f.id += 1000 * name.len() as u64;
                    f.album = Some(name.into());
                    f.total_tracks = Some(14);
                    f
                })
                .collect()
        };
        // 1. Diskovi iz taga / foldera (obrnut redosled u listi ne smeta).
        let albums = vec![album(Some(2), "CD2 - Bonus"), album(Some(1), "CD1 - Original")];
        let discs = albums_as_discs(&albums, &d.release.disc_tracks, &[]).unwrap();
        assert_eq!(discs, [2, 1]);
        let mut files = as_discs(&albums, &discs);
        apply_release(&mut files, &d, true, true);
        assert!(files.iter().all(|f| f.album.as_deref() == Some("Album")
            && f.total_tracks == Some(3)
            && f.disc_total == Some(2)));
        assert_eq!(titles(&files), ["D2-T1", "D2-T2", "D2-T3", "D1-T1", "D1-T2", "D1-T3"]);

        // 3. Bez broja diska, isti broj numera → po naslovima.
        let mut a = album(None, "x");
        let mut b = album(None, "yy");
        for (i, f) in b.iter_mut().enumerate() {
            f.title = Some(format!("d1-t{}", i + 1));
        }
        for (i, f) in a.iter_mut().enumerate() {
            f.title = Some(format!("D2 T{}", i + 1));
        }
        let albums = vec![a, b];
        assert_eq!(albums_as_discs(&albums, &d.release.disc_tracks, &d.tracks), Some(vec![2, 1]));
        // Bez naslova izdanja → redosled u listi (broj numera se slaže disk po disk).
        assert_eq!(albums_as_discs(&albums, &d.release.disc_tracks, &[]), Some(vec![1, 2]));

        // 2. Po broju numera: 3 + 2.
        let short: Vec<AudioFile> = album(None, "z").into_iter().take(2).collect();
        assert_eq!(albums_as_discs(&[short.clone(), album(None, "w")], &[3, 2], &[]), Some(vec![2, 1]));
        // Izdanje sa jednim diskom ili bez slaganja → ne zna se.
        assert_eq!(albums_as_discs(&[short.clone(), album(None, "w")], &[5], &[]), None);
        assert_eq!(albums_as_discs(&[short.clone(), short], &[3, 3], &[]), None);
    }

    #[test]
    fn unique_disc_by_track_count() {
        // Izdanje 3 + 2 numere; naš album: 2 numere bez diska → jedini kandidat disk 2.
        let mut d = two_discs();
        d.tracks.retain(|t| !(t.disc == 2 && t.position == 3));
        d.release.disc_tracks = vec![3, 2];
        d.release.track_count = Some(5);
        let mut files: Vec<_> = (1..=2).map(|n| track(n, None)).collect();
        let o = apply_release(&mut files, &d, false, true);
        assert_eq!(o.unknown_disc, 0);
        assert_eq!(titles(&files), ["D2-T1", "D2-T2"]);
        assert!(files
            .iter()
            .all(|f| f.disc_number == Some(2) && f.total_tracks == Some(2)));
    }
}
