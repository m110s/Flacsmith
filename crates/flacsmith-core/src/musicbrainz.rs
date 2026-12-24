//! MusicBrainz online lookup — pretraga izdanja (release) i preuzimanje track liste.
//!
//! Koristi javni MusicBrainz REST API (ws/2). Bez API ključa; obavezan je samo
//! smislen `User-Agent` i poštovanje limita od ~1 zahteva/sek. Svi zahtevi idu kroz
//! `send()`: globalni throttle (≥ 1.1 s između zahteva) + automatski ponovni pokušaj
//! za privremene greške (503 i sl.) uz poštovanje `Retry-After`.

use serde_json::Value;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const USER_AGENT: &str = concat!("Flacsmith/", env!("CARGO_PKG_VERSION"), " ( https://github.com/m110s/Flacsmith )");
const BASE: &str = "https://musicbrainz.org/ws/2";

/// Jedno izdanje iz rezultata pretrage (sažeti podaci za listu).
#[derive(Debug, Clone)]
pub struct MbRelease {
    pub id: String,
    pub title: String,
    pub artist: String,
    /// Datum izdanja ("2002", "2002-09-30"…).
    pub date: Option<String>,
    /// ISO kod zemlje izdanja ("GB", "US"…).
    pub country: Option<String>,
    pub track_count: Option<u32>,
    /// Broj numera po disku (redom: disk 1, 2…); prazno ako MB ne javi.
    pub disc_tracks: Vec<u32>,
    /// Izdavačka kuća (label), ako je poznata.
    pub label: Option<String>,
}

/// Kako se naš album slaže sa izdanjem (po broju numera).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    /// Isti ukupan broj numera — ceo album.
    Whole,
    /// Naš album je jedan disk izdanja sa više diskova (npr. učitan samo CD1).
    Disc(u32),
    /// Neki disk izdanja ima isto numera, ali ne znamo koji je naš (više kandidata,
    /// a numere nemaju broj diska).
    DiscUnknown,
    No,
}

impl MbRelease {
    /// Godina (prve 4 cifre datuma), ako je dostupna.
    pub fn year(&self) -> Option<String> {
        self.date.as_ref().and_then(|d| {
            let y: String = d.chars().take_while(|c| c.is_ascii_digit()).collect();
            if y.len() == 4 {
                Some(y)
            } else {
                None
            }
        })
    }

    /// Jednolinijski opis za podnaslov reda u listi rezultata.
    pub fn summary(&self) -> String {
        let mut parts: Vec<String> = vec![self.artist.clone()];
        if let Some(d) = &self.date {
            parts.push(d.clone());
        }
        if let Some(c) = &self.country {
            parts.push(c.clone());
        }
        if let Some(n) = self.track_count {
            if self.disc_tracks.len() > 1 {
                parts.push(format!("{} tracks on {} discs", n, self.disc_tracks.len()));
            } else {
                parts.push(format!("{} tracks", n));
            }
        }
        if let Some(l) = &self.label {
            parts.push(l.clone());
        }
        parts.join(" · ")
    }

    /// Slaganje sa našim albumom: `ours` = broj naših numera po disku (`None` = numere
    /// bez broja diska). Ceo album → `Whole`; album od jednog diska koji odgovara disku
    /// izdanja sa više diskova → `Disc(n)` (bez broja diska: samo ako je kandidat jedan).
    pub fn fit(&self, ours: &std::collections::BTreeMap<Option<u32>, u32>) -> Fit {
        let total: u32 = ours.values().sum();
        if total > 0 && self.track_count == Some(total) {
            return Fit::Whole;
        }
        if self.disc_tracks.len() < 2 || ours.len() != 1 {
            return Fit::No;
        }
        let (disc, count) = ours.iter().next().map(|(d, c)| (*d, *c)).unwrap();
        match disc {
            Some(d) => match self.disc_tracks.get((d as usize).wrapping_sub(1)) {
                Some(n) if *n == count => Fit::Disc(d),
                _ => Fit::No,
            },
            None => {
                let hits: Vec<usize> = (0..self.disc_tracks.len())
                    .filter(|i| self.disc_tracks[*i] == count)
                    .collect();
                match hits.as_slice() {
                    [] => Fit::No,
                    [i] => Fit::Disc(*i as u32 + 1),
                    _ => Fit::DiscUnknown,
                }
            }
        }
    }
}

/// Jedna numera iz detaljnog izdanja.
#[derive(Debug, Clone)]
pub struct MbTrack {
    /// Redni broj numere u okviru diska (1-based).
    pub position: u32,
    /// Broj diska (1-based).
    pub disc: u32,
    pub title: String,
    /// Izvođač numere (za kompilacije/Various Artists).
    pub artist: Option<String>,
}

/// Detaljno izdanje sa kompletnom track listom.
#[derive(Debug, Clone)]
pub struct MbReleaseDetail {
    pub release: MbRelease,
    pub tracks: Vec<MbTrack>,
    /// Broj diskova (broj `media` elemenata).
    pub disc_count: u32,
}

/// Escape Lucene specijalnih znakova unutar navodnika (dovoljno je `\` i `"`).
fn escape_lucene(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Spoji `artist-credit` niz u jedno ime (uvažava `joinphrase`).
fn join_artist_credit(credit: &Value) -> String {
    let arr = match credit.as_array() {
        Some(a) => a,
        None => return String::new(),
    };
    let mut out = String::new();
    for item in arr {
        if let Some(name) = item.get("name").and_then(|v| v.as_str()) {
            out.push_str(name);
        } else if let Some(name) = item
            .get("artist")
            .and_then(|a| a.get("name"))
            .and_then(|v| v.as_str())
        {
            out.push_str(name);
        }
        if let Some(join) = item.get("joinphrase").and_then(|v| v.as_str()) {
            out.push_str(join);
        }
    }
    out.trim().to_string()
}

/// Minimalni razmak između dva zahteva (MusicBrainz limit je ~1 zahtev/sek po IP-u).
const MIN_INTERVAL: Duration = Duration::from_millis(1100);
/// Ukupan broj pokušaja za privremene greške (503/502/504/429, mrežne greške).
const MAX_ATTEMPTS: usize = 3;
/// Pauze pre 2., 3. i 4. pokušaja (ako server ne pošalje `Retry-After`).
const BACKOFF: [Duration; 3] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
];
/// Gornja granica za `Retry-After` — da UI ne čeka predugo.
const MAX_RETRY_AFTER: Duration = Duration::from_secs(10);
/// Timeout jednog HTTP zahteva.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// Trenutak poslednjeg zahteva (deljeno između pretrage i preview-a).
static LAST_REQUEST: Mutex<Option<Instant>> = Mutex::new(None);

/// Sačekaj ako je prethodni zahtev bio pre manje od `MIN_INTERVAL`.
/// Poziva se uvek iz pozadinskog threada, pa je `sleep` bezbedan.
fn throttle() {
    let mut last = LAST_REQUEST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(t) = *last {
        let elapsed = t.elapsed();
        if elapsed < MIN_INTERVAL {
            std::thread::sleep(MIN_INTERVAL - elapsed);
        }
    }
    *last = Some(Instant::now());
}

/// Privremene HTTP greške — MusicBrainz vraća 503 kad je preopterećen ili kad
/// ograniči IP zbog prečestih zahteva; posle kratke pauze zahtev obično prođe.
fn is_retryable(code: u16) -> bool {
    matches!(code, 429 | 502 | 503 | 504)
}

/// Novi GET zahtev sa obaveznim User-Agent zaglavljem i timeout-om.
fn request(url: &str) -> ureq::Request {
    ureq::get(url)
        .set("User-Agent", USER_AGENT)
        .set("Accept", "application/json")
        .timeout(REQUEST_TIMEOUT)
}

/// Pošalji zahtev uz throttle i automatski ponovni pokušaj za privremene greške;
/// vraća telo kao string.
fn send(req: ureq::Request) -> Result<String, String> {
    let mut attempt = 0;
    loop {
        throttle();
        let reason;
        let wait = match req.clone().call() {
            Ok(resp) => {
                return resp
                    .into_string()
                    .map_err(|e| format!("Failed to read response: {}", e));
            }
            Err(ureq::Error::Status(code, resp)) => {
                if !is_retryable(code) || attempt + 1 >= MAX_ATTEMPTS {
                    return Err(if is_retryable(code) {
                        format!(
                            "MusicBrainz is busy (HTTP {}), please try again in a moment",
                            code
                        )
                    } else {
                        format!("Server returned HTTP {}", code)
                    });
                }
                let retry_after = resp
                    .header("Retry-After")
                    .and_then(|v| v.trim().parse::<u64>().ok())
                    .map(Duration::from_secs);
                reason = format!("HTTP {code}");
                retry_after
                    .unwrap_or(BACKOFF[attempt.min(BACKOFF.len() - 1)])
                    .min(MAX_RETRY_AFTER)
            }
            Err(ureq::Error::Transport(t)) => {
                reason = t.to_string();
                if attempt + 1 >= MAX_ATTEMPTS {
                    eprintln!("MusicBrainz: giving up: {}", t);
                    return Err(match t.kind() {
                        ureq::ErrorKind::Dns | ureq::ErrorKind::ConnectionFailed => {
                            "Can't reach MusicBrainz — check your internet connection".into()
                        }
                        _ => "MusicBrainz is not responding — the server is probably busy, \
                              please try again in a few minutes"
                            .into(),
                    });
                }
                BACKOFF[attempt.min(BACKOFF.len() - 1)]
            }
        };
        eprintln!(
            "MusicBrainz: attempt {} failed ({}), retrying in {:?}",
            attempt + 1,
            reason,
            wait
        );
        std::thread::sleep(wait);
        attempt += 1;
    }
}

/// GET zahtev ka gotovom URL-u; vraća telo kao string.
fn get(url: &str) -> Result<String, String> {
    send(request(url))
}

/// Pretraga izdanja po albumu + (opciono) izvođaču. Vraća do `limit` rezultata.
pub fn search_releases(album: &str, artist: &str, limit: u32) -> Result<Vec<MbRelease>, String> {
    let album = album.trim();
    if album.is_empty() {
        return Err("Enter an album title to search".to_string());
    }

    // Lucene upit: release:"..." [AND artist:"..."]
    let mut query = format!("release:\"{}\"", escape_lucene(album));
    let artist = artist.trim();
    if !artist.is_empty() {
        query.push_str(&format!(" AND artist:\"{}\"", escape_lucene(artist)));
    }

    let url = format!("{}/release/", BASE);
    let body = send(
        request(&url)
            .query("query", &query)
            .query("fmt", "json")
            .query("limit", &limit.to_string()),
    )?;

    let v: Value = serde_json::from_str(&body).map_err(|e| format!("Bad response: {}", e))?;
    let releases = v
        .get("releases")
        .and_then(|r| r.as_array())
        .ok_or("No results")?;

    let mut out = Vec::new();
    for r in releases {
        let id = match r.get("id").and_then(|v| v.as_str()) {
            Some(s) => s.to_string(),
            None => continue,
        };
        let title = r
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("Unknown")
            .to_string();
        let artist = r
            .get("artist-credit")
            .map(join_artist_credit)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Unknown Artist".to_string());
        let date = r
            .get("date")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string());
        let country = r
            .get("country")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string());
        let track_count = r
            .get("track-count")
            .and_then(|v| v.as_u64())
            .map(|n| n as u32);
        let label = r
            .get("label-info")
            .and_then(|li| li.as_array())
            .and_then(|arr| arr.first())
            .and_then(|first| first.get("label"))
            .and_then(|l| l.get("name"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        // Pretraga daje `media[].track-count` (redom po diskovima).
        let disc_tracks = r
            .get("media")
            .and_then(|m| m.as_array())
            .map(|media| {
                media
                    .iter()
                    .map(|m| m.get("track-count").and_then(|v| v.as_u64()).unwrap_or(0) as u32)
                    .collect()
            })
            .unwrap_or_default();

        out.push(MbRelease {
            id,
            title,
            artist,
            date,
            country,
            track_count,
            disc_tracks,
            label,
        });
    }

    Ok(out)
}

/// Preuzmi detaljno izdanje (sa numerama) po MBID-u.
pub fn fetch_release(mbid: &str) -> Result<MbReleaseDetail, String> {
    // MBID je UUID — bezbedan u URL-u; `inc` koristi `+` kao separator (ne sme se enkodovati).
    let url = format!(
        "{}/release/{}?inc=recordings+artist-credits+labels&fmt=json",
        BASE, mbid
    );
    let body = get(&url)?;
    let v: Value = serde_json::from_str(&body).map_err(|e| format!("Bad response: {}", e))?;

    let title = v
        .get("title")
        .and_then(|x| x.as_str())
        .unwrap_or("Unknown")
        .to_string();
    let artist = v
        .get("artist-credit")
        .map(join_artist_credit)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Unknown Artist".to_string());
    let date = v
        .get("date")
        .and_then(|x| x.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());
    let country = v
        .get("country")
        .and_then(|x| x.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());
    let label = v
        .get("label-info")
        .and_then(|li| li.as_array())
        .and_then(|arr| arr.first())
        .and_then(|first| first.get("label"))
        .and_then(|l| l.get("name"))
        .and_then(|x| x.as_str())
        .map(|s| s.to_string());

    let media = v
        .get("media")
        .and_then(|m| m.as_array())
        .ok_or("Release has no track data")?;

    let mut tracks = Vec::new();
    let disc_count = media.len() as u32;
    for (disc_idx, medium) in media.iter().enumerate() {
        let disc = (disc_idx + 1) as u32;
        if let Some(track_arr) = medium.get("tracks").and_then(|t| t.as_array()) {
            for (i, t) in track_arr.iter().enumerate() {
                // Pozicija: koristi "position" ako postoji, inače redni indeks.
                let position = t
                    .get("position")
                    .and_then(|p| p.as_u64())
                    .map(|n| n as u32)
                    .unwrap_or((i + 1) as u32);
                let title = t
                    .get("title")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string();
                let track_artist = t
                    .get("artist-credit")
                    .map(join_artist_credit)
                    .filter(|s| !s.is_empty());
                tracks.push(MbTrack {
                    position,
                    disc,
                    title,
                    artist: track_artist,
                });
            }
        }
    }

    let track_count = if tracks.is_empty() {
        None
    } else {
        Some(tracks.len() as u32)
    };
    let disc_tracks = (1..=disc_count)
        .map(|d| tracks.iter().filter(|t| t.disc == d).count() as u32)
        .collect();

    Ok(MbReleaseDetail {
        release: MbRelease {
            id: mbid.to_string(),
            title,
            artist,
            date,
            country,
            track_count,
            disc_tracks,
            label,
        },
        tracks,
        disc_count,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// Lokalni server: odgovara redom zadatim statusima (jedan po konekciji).
    fn serve(statuses: Vec<u16>) -> (String, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let h = std::thread::spawn(move || {
            for code in statuses {
                let (mut s, _) = listener.accept().unwrap();
                let mut buf = [0u8; 2048];
                let _ = s.read(&mut buf);
                let body = if code == 200 { "{\"ok\":true}" } else { "busy" };
                let extra = if code == 503 { "Retry-After: 1\r\n" } else { "" };
                let _ = write!(
                    s,
                    "HTTP/1.1 {} X\r\n{}Content-Length: {}\r\nConnection: close\r\n\r\n{}",
                    code,
                    extra,
                    body.len(),
                    body
                );
            }
        });
        (url, h)
    }

    #[test]
    fn retries_503_then_succeeds() {
        let (url, h) = serve(vec![503, 503, 200]);
        assert_eq!(get(&url).unwrap(), "{\"ok\":true}");
        h.join().unwrap();
    }

    fn release(discs: &[u32]) -> MbRelease {
        MbRelease {
            id: String::new(),
            title: String::new(),
            artist: String::new(),
            date: None,
            country: None,
            track_count: Some(discs.iter().sum()),
            disc_tracks: discs.to_vec(),
            label: None,
        }
    }

    fn ours(groups: &[(Option<u32>, u32)]) -> std::collections::BTreeMap<Option<u32>, u32> {
        groups.iter().copied().collect()
    }

    #[test]
    fn fit_whole_and_single_disc() {
        let two = release(&[15, 15]);
        // Oba CD-a (sa ili bez broja diska) → ceo album.
        assert_eq!(two.fit(&ours(&[(Some(1), 15), (Some(2), 15)])), Fit::Whole);
        assert_eq!(two.fit(&ours(&[(None, 30)])), Fit::Whole);
        // Samo CD2 (broj diska iz foldera/taga) → disk 2.
        assert_eq!(two.fit(&ours(&[(Some(2), 15)])), Fit::Disc(2));
        // 15 numera bez broja diska, a oba diska imaju 15 → ne pogađamo.
        assert_eq!(two.fit(&ours(&[(None, 15)])), Fit::DiscUnknown);
        // Jedan kandidat → taj disk.
        assert_eq!(release(&[15, 12]).fit(&ours(&[(None, 12)])), Fit::Disc(2));
        // Pogrešan broj numera / jedan disk izdanja koji se ne slaže.
        assert_eq!(two.fit(&ours(&[(Some(1), 14)])), Fit::No);
        assert_eq!(release(&[15]).fit(&ours(&[(None, 14)])), Fit::No);
        assert_eq!(two.fit(&ours(&[(Some(3), 15)])), Fit::No);
    }

    #[test]
    fn does_not_retry_404() {
        let (url, h) = serve(vec![404]);
        assert_eq!(get(&url).unwrap_err(), "Server returned HTTP 404");
        h.join().unwrap();
    }
}

#[cfg(test)]
mod live_probe {
    #[test]
    #[ignore]
    fn live_search() {
        let t = std::time::Instant::now();
        let r = super::search_releases("Greatest Hits", "Bonnie Tyler", 25);
        eprintln!("{:?} in {:?}", r.as_ref().map(|v| v.len()), t.elapsed());
    }
}
