//! MusicBrainz online lookup — pretraga izdanja (release) i preuzimanje track liste.
//!
//! Koristi javni MusicBrainz REST API (ws/2). Bez API ključa; obavezan je samo
//! smislen `User-Agent` i poštovanje limita od ~1 zahteva/sek. Pošto su svi pozivi
//! vođeni korisnikom (klik na Search / izbor reda), ne radimo eksplicitno čekanje.

use serde_json::Value;

const USER_AGENT: &str = "Flacsmith/0.1.0 ( https://github.com/flacsmith/flacsmith )";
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
    /// Izdavačka kuća (label), ako je poznata.
    pub label: Option<String>,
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
            parts.push(format!("{} tracks", n));
        }
        if let Some(l) = &self.label {
            parts.push(l.clone());
        }
        parts.join(" · ")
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

/// GET zahtev sa obaveznim User-Agent zaglavljem; vraća telo kao string.
fn get(url: &str) -> Result<String, String> {
    let resp = ureq::get(url)
        .set("User-Agent", USER_AGENT)
        .set("Accept", "application/json")
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(code, _) => format!("Server returned HTTP {}", code),
            ureq::Error::Transport(t) => format!("Network error: {}", t),
        })?;
    resp.into_string()
        .map_err(|e| format!("Failed to read response: {}", e))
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
    let resp = ureq::get(&url)
        .set("User-Agent", USER_AGENT)
        .set("Accept", "application/json")
        .query("query", &query)
        .query("fmt", "json")
        .query("limit", &limit.to_string())
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(code, _) => format!("Server returned HTTP {}", code),
            ureq::Error::Transport(t) => format!("Network error: {}", t),
        })?;
    let body = resp
        .into_string()
        .map_err(|e| format!("Failed to read response: {}", e))?;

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

        out.push(MbRelease {
            id,
            title,
            artist,
            date,
            country,
            track_count,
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

    Ok(MbReleaseDetail {
        release: MbRelease {
            id: mbid.to_string(),
            title,
            artist,
            date,
            country,
            track_count,
            label,
        },
        tracks,
        disc_count,
    })
}
