//! MusicBrainz "Your Album": na koji deo liste se izdanje primenjuje (album, disk,
//! svi diskovi, svi albumi kao diskovi jednog izdanja) i šta se traži. Bez UI-ja —
//! isto pravilo kao Linux `window/mb_dialog.rs`.

use crate::album::Album;
use crate::models::album_parts::{disc_parts, Part};
use crate::models::audio_file::{album_key, fold_artist_name};
use crate::models::disc_detect::album_disc_marker;
use crate::models::AudioFile;
use crate::musicbrainz::{Fit, MbRelease, MbReleaseDetail};
use std::collections::HashSet;

/// Deo liste za MusicBrainz (zamrznut po id-evima numera — Apply menja ALBUM tag).
#[derive(Debug, Clone)]
pub struct MbPart {
    /// Naziv u izboru — posle Apply-a posebnog albuma novi naziv albuma.
    pub label: String,
    /// Deo je poseban album (naziv = ALBUM tag), ne disk.
    pub is_album: bool,
    /// `None` = ceo album ("All Discs").
    pub ids: Option<HashSet<u64>>,
    /// "All Albums as Discs": svi albumi liste su diskovi JEDNOG izdanja.
    pub as_discs: bool,
}

/// Delovi liste: više albuma → po albumu, pa "All Albums as Discs"; diskovi jednog
/// albuma → "All Discs" pa disk po disk. Jedan deo → jedan element.
pub fn parts(album: &Album) -> Vec<MbPart> {
    let (albums, _) = album.album_choices();
    if albums.len() > 1 {
        let all: HashSet<u64> = albums.iter().flat_map(|(_, ids)| ids.iter().copied()).collect();
        return albums
            .into_iter()
            .map(|(label, ids)| MbPart { label, is_album: true, ids: Some(ids.into_iter().collect()), as_discs: false })
            .chain(std::iter::once(MbPart {
                label: "All Albums as Discs".into(),
                is_album: false,
                ids: Some(all),
                as_discs: true,
            }))
            .collect();
    }
    let files = album.files();
    let out: Vec<MbPart> = disc_parts(files)
        .iter()
        .map(|p| MbPart {
            label: if *p == Part::All { "All Discs".into() } else { p.label() },
            is_album: false,
            ids: (*p != Part::All).then(|| files.iter().filter(|f| p.contains(f)).map(|f| f.id).collect()),
            as_discs: false,
        })
        .collect();
    if out.is_empty() {
        vec![MbPart { label: String::new(), is_album: false, ids: None, as_discs: false }]
    } else {
        out
    }
}

/// Numere dela (ceo album kad `ids` nema).
pub fn scope_files(album: &Album, part: &MbPart) -> Vec<AudioFile> {
    album
        .files()
        .iter()
        .filter(|f| part.ids.as_ref().is_none_or(|s| s.contains(&f.id)))
        .cloned()
        .collect()
}

/// Albumi dela "All Albums as Discs" redom kao u listi.
pub fn albums_of(album: &Album, part: &MbPart) -> Vec<Vec<AudioFile>> {
    let ids = part.ids.clone().unwrap_or_default();
    album
        .groups()
        .into_iter()
        .map(|g| album.files_of(g.id).into_iter().filter(|f| ids.contains(&f.id)).collect::<Vec<_>>())
        .filter(|a| !a.is_empty())
        .collect()
}

/// Numere kako ih Apply vidi za ovo izdanje ("All Albums as Discs": svaki album sa
/// brojem svog diska; `None` = ne zna se koji album je koji disk).
pub fn files_for(album: &Album, part: &MbPart, detail: &MbReleaseDetail) -> Option<Vec<AudioFile>> {
    if part.as_discs {
        let albums = albums_of(album, part);
        let discs = crate::mb_apply::albums_as_discs(&albums, &detail.release.disc_tracks, &detail.tracks)?;
        Some(crate::mb_apply::as_discs(&albums, &discs))
    } else {
        Some(scope_files(album, part))
    }
}

/// Polja pretrage (Album, Artist) za deo.
pub fn search_fields(album: &Album, part: &MbPart) -> (String, String) {
    let files = scope_files(album, part);
    let Some(first) = files.first() else { return Default::default() };
    let title = if part.as_discs {
        search_title_for_discs(&albums_of(album, part))
    } else {
        let title = first.album.clone().unwrap_or_default();
        if album_disc_marker(&title).is_some() {
            // "CD1 - The Original Album" je naziv diska: traži po svim diskovima albuma.
            let mut by_disc: Vec<Vec<AudioFile>> = Vec::new();
            for f in album.files_of(album.group_of(first.id).unwrap_or(0)) {
                match by_disc.iter_mut().find(|d| d[0].disc_number == f.disc_number) {
                    Some(d) => d.push(f),
                    None => by_disc.push(vec![f]),
                }
            }
            Some(search_title_for_discs(&by_disc)).filter(|t| !t.is_empty()).unwrap_or(title)
        } else {
            title
        }
    };
    let artist = first.album_artist.clone().or_else(|| first.artist.clone()).unwrap_or_default();
    (title, artist)
}

/// "Your Album": "naslov · izvođač · godina · N tracks [· D discs]"; za "All Albums
/// as Discs": "2 albums → discs of one release · 27 tracks".
pub fn summary(album: &Album, part: &MbPart) -> String {
    if part.as_discs {
        let albums = albums_of(album, part);
        let tracks: usize = albums.iter().map(Vec::len).sum();
        return format!("{} albums → discs of one release · {tracks} tracks", albums.len());
    }
    album_summary(&scope_files(album, part))
}

pub fn album_summary(files: &[AudioFile]) -> String {
    let Some(first) = files.first() else { return String::new() };
    let nonempty = |o: &Option<String>| o.clone().filter(|s| !s.trim().is_empty());
    let mut sub: Vec<String> = Vec::new();
    sub.push(nonempty(&first.album).unwrap_or_else(|| "Unknown Album".into()));
    sub.extend(nonempty(&first.album_artist).or_else(|| nonempty(&first.artist)));
    sub.extend(nonempty(&first.year));
    sub.push(format!("{} tracks", files.len()));
    let discs: std::collections::BTreeSet<u32> = files.iter().map(|f| f.disc_number.unwrap_or(1)).collect();
    if discs.len() > 1 {
        sub.push(format!("{} discs", discs.len()));
    }
    sub.join(" · ")
}

/// Zašto se izdanje slaže sa delom (✓ + tooltip); `None` = ne slaže se.
pub fn why_fits(album: &Album, part: &MbPart, r: &MbRelease) -> Option<String> {
    if part.as_discs {
        let albums = albums_of(album, part);
        let discs = crate::mb_apply::albums_as_discs(&albums, &r.disc_tracks, &[])?;
        let same = albums
            .iter()
            .zip(&discs)
            .all(|(a, d)| r.disc_tracks.get(*d as usize - 1).is_some_and(|n| *n as usize == a.len()));
        return same
            .then(|| format!("Each of your {} albums is a disc of this release (same number of tracks)", albums.len()));
    }
    let groups = crate::mb_apply::disc_groups(&scope_files(album, part));
    let ours: u32 = groups.values().sum();
    match r.fit(&groups) {
        Fit::Whole => Some("Same number of tracks as your album".to_string()),
        Fit::Disc(d) => Some(format!("Disc {d} of this release has the same number of tracks as your album")),
        Fit::DiscUnknown => Some(format!(
            "A disc of this release has {ours} tracks — set the disc number in Edit Album so the right one is used"
        )),
        Fit::No => None,
    }
}

/// Deo koji bolje odgovara otvorenom izdanju: izabrani nema nijedan isti naslov, a
/// drugi neurađen deo ima (`None` = ostaje izabrani).
pub fn auto_part(album: &Album, parts: &[MbPart], done: &[bool], current: usize, detail: &MbReleaseDetail) -> Option<usize> {
    use crate::models::album_parts::title_hits;
    let titles: Vec<String> = detail.tracks.iter().map(|t| t.title.clone()).collect();
    let hits = |p: &MbPart| title_hits(scope_files(album, p).iter(), &titles);
    let cur = parts.get(current)?;
    if cur.ids.is_none() || cur.as_discs {
        // "All Discs": samo izdanje od jednog diska bira disk po naslovima.
        if detail.disc_count > 1 {
            return None;
        }
    } else if hits(cur) > 0 {
        return None;
    }
    parts
        .iter()
        .enumerate()
        .filter(|(i, p)| *i != current && p.ids.is_some() && !p.as_discs && !done.get(*i).copied().unwrap_or(false))
        .map(|(i, p)| (hits(p), i))
        .filter(|(h, _)| *h > 0)
        .max_by_key(|(h, _)| *h)
        .map(|(_, i)| i)
}

/// Naziv za pretragu kad su albumi diskovi jednog izdanja: naziv bez oznake diska
/// ako je svima isti, zajednički početak, pa naziv iz foldera albuma, inače naziv
/// prvog albuma bez oznake diska.
pub fn search_title_for_discs(albums: &[Vec<AudioFile>]) -> String {
    let titles: Vec<String> = albums
        .iter()
        .filter_map(|a| a.first())
        .map(|f| {
            let t = f.album.clone().unwrap_or_default();
            album_disc_marker(&t).map(|(_, rest)| rest).unwrap_or(t)
        })
        .collect();
    let Some(first) = titles.first().cloned() else { return String::new() };
    if titles.iter().all(|t| fold_artist_name(t) == fold_artist_name(&first)) && !first.trim().is_empty() {
        return first;
    }
    let words: Vec<Vec<&str>> = titles.iter().map(|t| t.split_whitespace().collect()).collect();
    let common: Vec<&str> = (0..words.iter().map(Vec::len).min().unwrap_or(0))
        .take_while(|i| words.iter().all(|w| w[*i].eq_ignore_ascii_case(words[0][*i])))
        .map(|i| words[0][i])
        .collect();
    let common = common.join(" ");
    let common = common.trim_matches(|c: char| !c.is_alphanumeric());
    if common.chars().count() >= 3 {
        return common.to_string();
    }
    let artist = albums
        .first()
        .and_then(|a| a.first())
        .and_then(|f| f.album_artist.clone().or_else(|| f.artist.clone()))
        .unwrap_or_default();
    if let Some(dir) = albums.first().and_then(|a| a.first()).map(|f| album_key(&f.path)) {
        let name = dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let mut clean = String::new();
        let mut depth = 0;
        for c in name.chars() {
            match c {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth = (depth - 1).max(0),
                c if depth == 0 => clean.push(c),
                _ => {}
            }
        }
        let parts: Vec<&str> = clean.split(" - ").map(str::trim).filter(|s| !s.is_empty()).collect();
        let title = match parts.as_slice() {
            [a, rest @ ..] if !rest.is_empty() && fold_artist_name(a) == fold_artist_name(&artist) => {
                Some(rest.join(" - "))
            }
            [_, b] => Some(b.to_string()),
            _ => None,
        };
        if let Some(t) = title.filter(|t| t.chars().count() >= 2) {
            return t;
        }
    }
    first
}
