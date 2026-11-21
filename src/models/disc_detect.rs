//! Album od više CUE image-a u istom folderu (npr. dva `.wv` + `.cue`, svaki je jedan
//! disk). CUE retko nosi broj diska, pa se on određuje ovako:
//!
//! 1. `REM DISCNUMBER` iz CUE-a / DISCNUMBER tag izvornog fajla (ako su svi različiti);
//! 2. oznaka u delu naziva po kome se diskovi RAZLIKUJU — CUE TITLE ("…, priča prva" /
//!    "… priča druga", "Album CD1" / "Album CD2", "Part I" / "Part II"…);
//! 3. ista oznaka u imenu `.cue` fajla.
//!
//! Ako redosled ne može da se odredi → `Ambiguous` sa predlogom (po imenu fajla), a
//! korisnik bira redosled (dijalog u `window/files.rs`).
//!
//! **Diskovi ili posebni albumi** (odluka korisnika 2026-11-21): nazivi isti ili se
//! razlikuju SAMO po oznaci diska ("Album CD1" / "Album CD2", "Disc 2") → jedan album
//! sa više diskova (zajednički naziv, `CD1/`, `CD2/` pri konverziji). Nazivi se
//! razlikuju po još nečemu ("…, priča prva" / "… priča druga" — MusicBrainz ih vodi
//! kao dva izdanja) → **posebni albumi**: svaki zadržava svoj naziv, bez broja diska.

use super::AudioFile;
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Ishod prepoznavanja.
#[derive(Debug, PartialEq, Eq)]
pub enum CueDiscs {
    /// Nije album od više CUE image-a (ili diskovi već imaju različite brojeve).
    NotMultiCue,
    /// CUE-ovi su posebni albumi (različiti nazivi) — ništa se ne menja; broj albuma.
    SeparateAlbums(usize),
    /// Brojevi diska su dodeljeni.
    Assigned,
    /// Ne zna se redosled: predlog (CUE putanje redom po imenu fajla) — dodeli ga
    /// `apply_disc_order`-om pošto korisnik potvrdi ili promeni redosled.
    Ambiguous(Vec<PathBuf>),
}

/// Jedan disk (CUE image) za prikaz u dijalogu: CUE putanja, naziv, broj numera,
/// prvih nekoliko naslova.
#[derive(Debug, Clone)]
pub struct DiscInfo {
    pub cue: PathBuf,
    pub title: String,
    pub tracks: usize,
    pub first_titles: Vec<String>,
}

/// CUE putanja → indeksi numera (BTreeMap: stabilan redosled po putanji).
fn cue_groups(files: &[AudioFile]) -> BTreeMap<PathBuf, Vec<usize>> {
    let mut g: BTreeMap<PathBuf, Vec<usize>> = BTreeMap::new();
    for (i, f) in files.iter().enumerate() {
        if let Some(cue) = f.cue_track.as_ref().and_then(|t| t.cue_path.clone()) {
            g.entry(cue).or_default().push(i);
        }
    }
    g
}

/// Prepoznaj diskove i dodeli brojeve (`disc_number`, `disc_total`, zajednički naziv
/// albuma). Vidi opis modula.
pub fn assign_cue_discs(files: &mut [AudioFile]) -> CueDiscs {
    let groups = cue_groups(files);
    if groups.len() < 2 {
        return CueDiscs::NotMultiCue;
    }
    let cues: Vec<PathBuf> = groups.keys().cloned().collect();

    // 1. Broj diska iz CUE-a / taga — ako ga svaki disk ima i svi su različiti.
    let tagged: Vec<Option<u32>> =
        cues.iter().map(|c| files[groups[c][0]].disc_number).collect();
    if distinct(&tagged) {
        return CueDiscs::NotMultiCue;
    }

    // 2./3. Oznaka u delu naziva po kome se diskovi razlikuju: CUE TITLE, pa ime fajla.
    let titles: Vec<String> = cues
        .iter()
        .map(|c| files[groups[c][0]].album.clone().unwrap_or_default())
        .collect();
    // Nazivi se razlikuju po nečemu osim oznake diska → posebni albumi. Isti nazivi su
    // uvek jedan album (disk iz imena fajla ili od korisnika).
    let same = titles.iter().all(|t| t.trim().eq_ignore_ascii_case(titles[0].trim()));
    if !same
        && !differing_parts_in_context(&titles)
            .iter()
            .all(|(before, part)| only_disc_marker(part, ends_with_disc_word(before)))
    {
        return CueDiscs::SeparateAlbums(cues.len());
    }
    let stems: Vec<String> = cues
        .iter()
        .map(|c| c.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default())
        .collect();
    let from = |names: &[String]| -> Option<Vec<u32>> {
        let marks: Vec<Option<u32>> = differing_parts(names).iter().map(|p| disc_marker(p)).collect();
        distinct(&marks).then(|| marks.into_iter().map(Option::unwrap).collect())
    };
    let numbers = from(&titles).or_else(|| from(&stems));

    match numbers {
        Some(nums) => {
            // Redosled diskova = po broju oznake (1, 2… ili 2, 3 → 1, 2).
            let mut order: Vec<(u32, PathBuf)> = nums.into_iter().zip(cues).collect();
            order.sort();
            let order: Vec<PathBuf> = order.into_iter().map(|(_, c)| c).collect();
            apply_disc_order(files, &order);
            CueDiscs::Assigned
        }
        None => {
            let mut order = cues;
            order.sort_by(|a, b| {
                crate::sidebar::file_types::natural_cmp(
                    &a.file_name().unwrap_or_default().to_string_lossy(),
                    &b.file_name().unwrap_or_default().to_string_lossy(),
                )
            });
            CueDiscs::Ambiguous(order)
        }
    }
}

/// Dodeli diskove po redosledu CUE-ova (`order[0]` = disk 1) i zajednički naziv albuma.
pub fn apply_disc_order(files: &mut [AudioFile], order: &[PathBuf]) {
    let groups = cue_groups(files);
    let total = order.len() as u32;
    let titles: Vec<String> = order
        .iter()
        .filter_map(|c| groups.get(c))
        .map(|idx| files[idx[0]].album.clone().unwrap_or_default())
        .collect();
    let album = common_album_title(&titles);
    for (n, cue) in order.iter().enumerate() {
        for &i in groups.get(cue).map(Vec::as_slice).unwrap_or_default() {
            files[i].disc_number = Some(n as u32 + 1);
            files[i].disc_total = Some(total);
            if let Some(a) = &album {
                files[i].album = Some(a.clone());
            }
        }
    }
}

/// Diskovi za dijalog, redom kao `order`.
pub fn disc_infos(files: &[AudioFile], order: &[PathBuf]) -> Vec<DiscInfo> {
    let groups = cue_groups(files);
    order
        .iter()
        .filter_map(|c| {
            let idx = groups.get(c)?;
            let first = &files[idx[0]];
            Some(DiscInfo {
                cue: c.clone(),
                title: first.album.clone().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| {
                    c.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
                }),
                tracks: idx.len(),
                first_titles: idx.iter().take(3).filter_map(|i| files[*i].title.clone()).collect(),
            })
        })
        .collect()
}

/// Oznaka diska ("CD1", "Disc 2", "disk_3", "CD-4") koja počinje na `i` (na granici reči):
/// broj diska i pozicija iza cifara. Iza cifara ne sme slovo/cifra ("CD1x" ne).
fn disc_marker_at(chars: &[char], i: usize) -> Option<(u32, usize)> {
    if i > 0 && chars[i - 1].is_alphanumeric() {
        return None;
    }
    let head: String = chars[i..].iter().take(4).collect::<String>().to_ascii_lowercase();
    let word = ["disc", "disk", "cd"].into_iter().find(|w| head.starts_with(w))?;
    let mut j = i + word.len();
    while j < chars.len() && matches!(chars[j], ' ' | '_' | '.' | '-') {
        j += 1;
    }
    let start = j;
    while j < chars.len() && chars[j].is_ascii_digit() {
        j += 1;
    }
    if j == start || j - start > 2 || chars.get(j).is_some_and(|c| c.is_alphanumeric()) {
        return None;
    }
    let n: u32 = chars[start..j].iter().collect::<String>().parse().ok()?;
    (n > 0).then_some((n, j))
}

fn is_title_sep(c: char) -> bool {
    c.is_whitespace() || matches!(c, '-' | '–' | '—' | ':' | '_' | '.' | ',' | '|' | '/' | '~')
}

/// Oznaka diska na POČETKU teksta ("CD1 - The Original Album", "[Disc 2] Bonus",
/// "CD2") → (broj, ostatak bez razdvajača). Za imena foldera i naziv albuma.
pub fn leading_disc_marker(text: &str) -> Option<(u32, String)> {
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() && (chars[i].is_whitespace() || matches!(chars[i], '(' | '[' | '{')) {
        i += 1;
    }
    let (n, mut end) = disc_marker_at(&chars, i)?;
    while end < chars.len() && matches!(chars[end], ')' | ']' | '}') {
        end += 1;
    }
    let rest: String = chars[end..].iter().collect();
    Some((n, rest.trim_matches(is_title_sep).to_string()))
}

/// Oznaka diska na početku ili na KRAJU naziva albuma: "CD1 - The Original Album",
/// "Layla CD2", "Layla (Disc 1)", "Layla - Disc 2" → (broj, naziv bez oznake).
/// "Part I/II", "priča prva" nisu oznaka diska (to su posebni albumi).
pub fn album_disc_marker(title: &str) -> Option<(u32, String)> {
    if let Some(found) = leading_disc_marker(title) {
        return Some(found);
    }
    let chars: Vec<char> = title.chars().collect();
    (0..chars.len()).rev().find_map(|i| {
        let (n, end) = disc_marker_at(&chars, i)?;
        if !chars[end..].iter().all(|c| c.is_whitespace() || matches!(c, ')' | ']' | '}')) {
            return None;
        }
        let rest: String = chars[..i].iter().collect();
        let rest = rest.trim_end_matches(|c: char| is_title_sep(c) || matches!(c, '(' | '[' | '{'));
        Some((n, rest.trim().to_string()))
    })
}

const DISC: [&str; 5] = ["cd", "cds", "disc", "disk", "disque"];

/// Tekst se završava rečju za disk ("Opera (Disc " → da).
fn ends_with_disc_word(text: &str) -> bool {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .rfind(|t| !t.is_empty())
        .is_some_and(|t| DISC.contains(&t))
}

/// Deo naziva sadrži samo oznaku diska ("cd2", " (Disc 2)", "disc two"; uz `after_disc_word`
/// — reč za disk je odmah ispred — i "2", "II", "two") — nazivi su onda isti album.
fn only_disc_marker(part: &str, after_disc_word: bool) -> bool {
    let tokens: Vec<String> = part
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(String::from)
        .collect();
    let is_disc_tok = |t: &str| {
        DISC.contains(&t)
            || DISC.iter().any(|d| {
                t.strip_prefix(d).is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
            })
    };
    let has_disc_word = after_disc_word || tokens.iter().any(|t| is_disc_tok(t));
    tokens.iter().all(|t| {
        is_disc_tok(t)
            || t.chars().all(|c| c.is_ascii_digit())
            || (has_disc_word && disc_marker(t).is_some())
    })
}

/// Svi `Some` i međusobno različiti.
fn distinct(v: &[Option<u32>]) -> bool {
    let mut seen = std::collections::HashSet::new();
    v.iter().all(|x| x.is_some_and(|n| seen.insert(n)))
}

/// Deo svakog naziva po kome se razlikuju: bez zajedničkog početka i kraja, proširen na
/// cele reči ("…, priča prva" / "… priča druga" → ", priča prva" / " priča druga").
pub(crate) fn differing_parts(names: &[String]) -> Vec<String> {
    differing_parts_in_context(names).into_iter().map(|(_, p)| p).collect()
}

/// Kao `differing_parts`, uz tekst ispred razlike (za "Disc I" / "Disc II").
fn differing_parts_in_context(names: &[String]) -> Vec<(String, String)> {
    let chars: Vec<Vec<char>> = names.iter().map(|n| n.to_lowercase().chars().collect()).collect();
    let min = chars.iter().map(Vec::len).min().unwrap_or(0);
    let mut p = 0;
    while p < min && chars.iter().all(|c| c[p] == chars[0][p]) {
        p += 1;
    }
    let mut q = 0;
    while q < min - p && chars.iter().all(|c| c[c.len() - 1 - q] == chars[0][chars[0].len() - 1 - q]) {
        q += 1;
    }
    chars
        .iter()
        .map(|c| {
            let (mut s, mut e) = (p, c.len() - q);
            while s > 0 && c[s - 1].is_alphanumeric() {
                s -= 1;
            }
            while e < c.len() && c[e].is_alphanumeric() {
                e += 1;
            }
            (c[..s].iter().collect(), c[s..e].iter().collect())
        })
        .collect()
}

/// Broj diska iz oznake: "2", "cd2", "disc 2", "II", "prva"/"druga", "first"/"second"…
pub(crate) fn disc_marker(text: &str) -> Option<u32> {
    let folded: String = text
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'č' | 'ć' => 'c',
            'š' => 's',
            'ž' => 'z',
            'đ' => 'd',
            c => c,
        })
        .collect();
    folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .find_map(|tok| {
            // "cd2", "disc2", "d2"… → slova pa cifre.
            let digits = tok.trim_start_matches(|c: char| c.is_alphabetic());
            if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) {
                return digits.parse().ok().filter(|n| (1..=20).contains(n));
            }
            Some(match tok {
                "i" | "one" | "first" | "prva" | "prvi" | "prvo" | "jedan" => 1,
                "ii" | "two" | "second" | "druga" | "drugi" | "drugo" | "dva" => 2,
                "iii" | "three" | "third" | "treca" | "treci" | "trece" | "tri" => 3,
                "iv" | "four" | "fourth" | "cetvrta" | "cetvrti" | "cetvrto" => 4,
                "v" | "five" | "fifth" | "peta" | "peti" | "peto" => 5,
                "vi" | "six" | "sixth" | "sesta" | "sesti" => 6,
                _ => return None,
            })
        })
}

/// Zajednički naziv albuma: zajednički početak naziva diskova, bez razdvajača i reči za
/// disk na kraju ("Album CD1"/"Album CD2" → "Album"). `None` ako su nazivi isti ili
/// zajednički deo nije upotrebljiv.
fn common_album_title(titles: &[String]) -> Option<String> {
    if titles.len() < 2 || titles.iter().all(|t| *t == titles[0]) {
        return None;
    }
    let chars: Vec<Vec<char>> = titles.iter().map(|t| t.chars().collect()).collect();
    let min = chars.iter().map(Vec::len).min().unwrap_or(0);
    let mut p = 0;
    while p < min && chars.iter().all(|c| c[p] == chars[0][p]) {
        p += 1;
    }
    let mut prefix: String = chars[0][..p].iter().collect();
    // Odseci nedovršenu reč na kraju ("Album C" iz "Album CD1"/"Album CD2"… ne, ali
    // "Live Par" iz "Live Part 1"/"Live Party" da).
    if chars.iter().any(|c| c.get(p).is_some_and(|ch| ch.is_alphanumeric()))
        && prefix.chars().last().is_some_and(|ch| ch.is_alphanumeric())
    {
        while prefix.chars().last().is_some_and(|ch| ch.is_alphanumeric()) {
            prefix.pop();
        }
    }
    const DISC_WORDS: [&str; 9] = ["cd", "disc", "disk", "part", "pt", "vol", "volume", "deo", "dio"];
    loop {
        let trimmed = prefix.trim_end_matches(|c: char| !c.is_alphanumeric()).to_string();
        let last = trimmed
            .rsplit(|c: char| !c.is_alphanumeric())
            .next()
            .unwrap_or("")
            .to_lowercase();
        if DISC_WORDS.contains(&last.as_str()) && trimmed.len() > last.len() {
            prefix = trimmed[..trimmed.len() - last.len()].to_string();
        } else {
            prefix = trimmed;
            break;
        }
    }
    (prefix.chars().count() >= 2).then_some(prefix)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::cue_sheet::CueTrack;

    fn cue_track(cue: &str, album: &str, n: u32, title: &str) -> AudioFile {
        AudioFile {
            id: 0,
            path: format!("/a/{cue}.wv").into(),
            filename: format!("{cue}.wv"),
            sample_rate: 44_100,
            bit_depth: 16,
            bitrate_kbps: None,
            codec: "WavPack".into(),
            lossless: true,
            file_size: 1,
            total_ms: 1000,
            title: Some(title.into()),
            track_number: Some(n),
            artist: None,
            album: Some(album.into()),
            album_artist: None,
            year: None,
            genre: None,
            total_tracks: None,
            disc_number: None,
            disc_total: None,
            compilation: false,
            has_embedded_cover: false,
            cue_track: Some(CueTrack {
                number: n,
                title: title.into(),
                performer: None,
                start_ms: 0,
                end_ms: None,
                file: None,
                cue_path: Some(format!("/a/{cue}.cue").into()),
            }),
        }
    }

    fn album(a: (&str, &str), b: (&str, &str)) -> Vec<AudioFile> {
        let mut v = Vec::new();
        for n in 1..=2 {
            v.push(cue_track(a.0, a.1, n, &format!("A{n}")));
            v.push(cue_track(b.0, b.1, n, &format!("B{n}")));
        }
        v
    }

    fn discs(files: &[AudioFile]) -> Vec<(String, Option<u32>, String)> {
        files
            .iter()
            .map(|f| (f.title.clone().unwrap(), f.disc_number, f.album.clone().unwrap()))
            .collect()
    }

    #[test]
    fn different_titles_are_separate_albums() {
        // Korisnikov slučaj: "…, priča prva" / "… priča druga" — MusicBrainz ih vodi kao
        // dva izdanja → dva albuma, nazivi i (prazni) diskovi ostaju.
        let mut f = album(
            ("Đorđe Balašević - Novogodišnji koncert priča druga", "Novogodišnji koncert priča druga"),
            ("Đorđe Balašević - Novogodišnji koncert, priča prva", "Novogodišnji koncert, priča prva"),
        );
        assert_eq!(assign_cue_discs(&mut f), CueDiscs::SeparateAlbums(2));
        assert!(f.iter().all(|x| x.disc_number.is_none() && x.album.as_deref() != Some("Novogodišnji koncert")));
        let mut f = album(("x", "Opera Part I"), ("y", "Opera Part II"));
        assert_eq!(assign_cue_discs(&mut f), CueDiscs::SeparateAlbums(2));
    }

    #[test]
    fn disc_marker_in_album_title() {
        let m = |s: &str| album_disc_marker(s).map(|(n, r)| (n, r));
        assert_eq!(m("CD1 - The Original Album"), Some((1, "The Original Album".into())));
        assert_eq!(m("CD2 - Bonus material"), Some((2, "Bonus material".into())));
        assert_eq!(m("[Disc 2] Bonus"), Some((2, "Bonus".into())));
        assert_eq!(m("Layla CD2"), Some((2, "Layla".into())));
        assert_eq!(m("Layla (Disc 1)"), Some((1, "Layla".into())));
        assert_eq!(m("Layla - disk_3"), Some((3, "Layla".into())));
        assert_eq!(m("CD1"), Some((1, String::new())));
        assert_eq!(m("Disco Inferno"), None);
        assert_eq!(m("Abacd 2"), None);
        assert_eq!(m("CD Singles"), None);
        assert_eq!(m("Opera Part II"), None);
        assert_eq!(m("Novogodišnji koncert, priča prva"), None);
        assert_eq!(m("Live CD1 Bonus"), None);
        assert_eq!(m("CD0"), None);
    }

    #[test]
    fn disc_words() {
        assert!(only_disc_marker(" (cd2)", false));
        assert!(only_disc_marker("disc two", false));
        assert!(only_disc_marker("2", false));
        assert!(only_disc_marker("ii", true));
        assert!(!only_disc_marker("ii", false));
        assert!(!only_disc_marker(", priča prva", false));
        assert!(!only_disc_marker("part ii", false));
        assert!(ends_with_disc_word("opera (disc "));
    }

    #[test]
    fn cd_numbers_and_roman() {
        let mut f = album(("x", "Live CD2"), ("y", "Live CD1"));
        assert_eq!(assign_cue_discs(&mut f), CueDiscs::Assigned);
        assert!(discs(&f).iter().all(|(t, n, a)| a == "Live"
            && *n == Some(if t.starts_with('B') { 1 } else { 2 })));

        let mut f = album(("x", "Opera (Disc II)"), ("y", "Opera (Disc I)"));
        assert_eq!(assign_cue_discs(&mut f), CueDiscs::Assigned);
        assert!(discs(&f).iter().all(|(t, n, a)| a == "Opera"
            && *n == Some(if t.starts_with('B') { 1 } else { 2 })));
    }

    #[test]
    fn marker_from_file_name_when_titles_equal() {
        let mut f = album(("Album (Disc 2)", "Album"), ("Album (Disc 1)", "Album"));
        assert_eq!(assign_cue_discs(&mut f), CueDiscs::Assigned);
        // Isti naziv ostaje; disk iz imena fajla.
        assert!(discs(&f).iter().all(|(t, n, a)| a == "Album"
            && *n == Some(if t.starts_with('B') { 1 } else { 2 })));
    }

    #[test]
    fn unknown_order_is_ambiguous() {
        // Isti naziv (jedan album), a imena fajlova bez oznake diska → pita se korisnik.
        let mut f = album(("Zeleno", "Album"), ("Plavo", "Album"));
        match assign_cue_discs(&mut f) {
            CueDiscs::Ambiguous(order) => {
                assert_eq!(order[0], PathBuf::from("/a/Plavo.cue"));
                apply_disc_order(&mut f, &order);
                assert!(discs(&f).iter().all(|(t, n, a)| *n
                    == Some(if t.starts_with('B') { 1 } else { 2 })
                    && a == "Album"));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn single_cue_or_tagged_discs_untouched() {
        let mut one: Vec<AudioFile> = (1..=3).map(|n| cue_track("x", "A", n, "t")).collect();
        assert_eq!(assign_cue_discs(&mut one), CueDiscs::NotMultiCue);
        let mut f = album(("x", "A"), ("y", "B"));
        for t in f.iter_mut() {
            t.disc_number = Some(if t.filename.starts_with('x') { 2 } else { 1 });
        }
        assert_eq!(assign_cue_discs(&mut f), CueDiscs::NotMultiCue);
        assert!(f.iter().all(|t| t.album.as_deref() != Some("")));
    }
}
