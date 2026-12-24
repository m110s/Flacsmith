//! Edit Album: primena polja albuma i numera na numere izabranog albuma (isto
//! pravilo kao Linux `window/edit_album.rs`).

use crate::models::audio_file::track_artist_follows_album;
use crate::models::AudioFile;

/// Polja numere u Edit Album (tekst kako je otkucan).
#[derive(Debug, Clone, Default)]
pub struct TrackEdit {
    pub id: u64,
    pub number: String,
    pub disc: String,
    pub artist: String,
    pub title: String,
}

/// Sva polja Edit Album dijaloga (tekst kako je otkucan).
#[derive(Debug, Clone, Default)]
pub struct AlbumEdit {
    pub album: String,
    pub album_artist: String,
    pub year: String,
    pub genre: String,
    pub total_tracks: String,
    pub disc_total: String,
    pub compilation: bool,
    pub tracks: Vec<TrackEdit>,
}

fn to_opt(s: &str) -> Option<String> {
    let t = s.trim();
    (!t.is_empty()).then(|| t.to_string())
}

/// Prazno → `Some(None)` (obriši), broj → `Some(Some(n))`, ostalo → `None` (zadrži).
fn number_field(s: &str) -> Option<Option<u32>> {
    let t = s.trim();
    if t.is_empty() {
        Some(None)
    } else {
        t.parse::<u32>().ok().map(Some)
    }
}

impl AlbumEdit {
    /// Polja iz numera albuma (prva numera daje polja albuma).
    pub fn from_files(files: &[AudioFile]) -> Self {
        let Some(first) = files.first() else { return Self::default() };
        let s = |o: &Option<String>| o.clone().unwrap_or_default();
        AlbumEdit {
            album: s(&first.album),
            album_artist: first.album_artist.clone().or_else(|| first.artist.clone()).unwrap_or_default(),
            year: s(&first.year),
            genre: s(&first.genre),
            total_tracks: first.total_tracks.unwrap_or(files.len() as u32).to_string(),
            disc_total: first.disc_total.map(|d| d.to_string()).unwrap_or_default(),
            compilation: first.compilation,
            tracks: files
                .iter()
                .map(|f| TrackEdit {
                    id: f.id,
                    number: f.track_number.map(|n| n.to_string()).unwrap_or_default(),
                    disc: f.disc_number.map(|d| d.to_string()).unwrap_or_default(),
                    artist: s(&f.artist),
                    title: s(&f.title),
                })
                .collect(),
        }
    }

    /// Primeni na numere za koje `in_scope` važi (ostali albumi se ne diraju).
    pub fn apply(&self, files: &mut [AudioFile], in_scope: impl Fn(&AudioFile) -> bool) {
        let album = to_opt(&self.album);
        let compilation = self.compilation;
        // Various Artists uključen a Album Artist prazan → "Various Artists".
        let album_artist =
            to_opt(&self.album_artist).or_else(|| compilation.then(|| "Various Artists".to_string()));
        let year = to_opt(&self.year);
        let genre = to_opt(&self.genre);
        let total = number_field(&self.total_tracks);
        let disc_total = number_field(&self.disc_total);
        for f in files.iter_mut().filter(|f| in_scope(f)) {
            f.album = album.clone();
            // Ne-VA album: izvođač numere prati izvođača albuma (prazan, stari album
            // artist ili ista osoba drugačije napisana).
            if !compilation
                && track_artist_follows_album(f.artist.as_deref(), f.album_artist.as_deref(), album_artist.as_deref())
            {
                f.artist = album_artist.clone();
                if let Some(ct) = f.cue_track.as_mut() {
                    ct.performer = album_artist.clone();
                }
            }
            f.album_artist = album_artist.clone();
            f.year = year.clone();
            f.genre = genre.clone();
            f.compilation = compilation;
            if let Some(n) = total {
                f.total_tracks = n;
            }
            if let Some(n) = disc_total {
                f.disc_total = n;
            }
        }
        for t in &self.tracks {
            let Some(f) = files.iter_mut().find(|f| f.id == t.id) else { continue };
            if let Some(n) = number_field(&t.number) {
                f.track_number = n;
            }
            if let Some(d) = number_field(&t.disc) {
                f.disc_number = d;
            }
            if compilation {
                f.artist = to_opt(&t.artist);
            }
            let title = to_opt(&t.title);
            f.title = title.clone();
            if let Some(ct) = f.cue_track.as_mut() {
                if let Some(n) = f.track_number {
                    ct.number = n;
                }
                if let Some(t) = &title {
                    ct.title = t.clone();
                }
                if compilation {
                    ct.performer = f.artist.clone();
                }
            }
        }
    }
}
