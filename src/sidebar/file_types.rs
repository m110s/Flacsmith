// sidebar/file_types.rs
//! Prepoznavanje tipa fajla po ekstenziji za Files tab (šta se prikazuje,
//! koja ikonica, šta radi klik). Audio ekstenzije dolaze iz `audio_file`
//! (isti spisak koji koriste učitavanje i konverzija).

use std::path::Path;

use crate::models::audio_file::is_audio_ext;

/// Slike koje prihvatamo kao omot
const IMAGE: &[&str] = &["jpg", "jpeg", "png", "webp", "bmp", "gif"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FileKind {
    /// Pesma — klik je dodaje u listu
    Audio,
    /// CUE sheet — klik dodaje album (numere iz CUE-a)
    Cue,
    /// Slika — dvoklik je postavlja kao omot
    Image,
    Other,
}

impl FileKind {
    pub fn of(path: impl AsRef<Path>) -> Self {
        let ext = path
            .as_ref()
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        if ext == "cue" {
            FileKind::Cue
        } else if is_audio_ext(&ext) {
            FileKind::Audio
        } else if IMAGE.contains(&ext.as_str()) {
            FileKind::Image
        } else {
            FileKind::Other
        }
    }

    /// Da li se prikazuje u Files tabu
    pub fn is_shown(self) -> bool {
        self != FileKind::Other
    }

    /// Da li se dodaje u listu (klik / Enter / prevlačenje)
    pub fn is_addable(self) -> bool {
        matches!(self, FileKind::Audio | FileKind::Cue)
    }

    pub fn icon_name(self) -> &'static str {
        match self {
            FileKind::Audio => "audio-x-generic-symbolic",
            FileKind::Cue => "media-optical-symbolic",
            FileKind::Image => "image-x-generic-symbolic",
            FileKind::Other => "text-x-generic-symbolic",
        }
    }
}

/// Prirodno poređenje imena: bez obzira na velika/mala slova, a brojevi se
/// porede kao brojevi ("Track 2" < "Track 10").
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;

    let mut a = a.chars().peekable();
    let mut b = b.chars().peekable();
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(ca), Some(cb)) if ca.is_ascii_digit() && cb.is_ascii_digit() => {
                let mut na = String::new();
                while let Some(c) = a.peek().copied().filter(char::is_ascii_digit) {
                    na.push(c);
                    a.next();
                }
                let mut nb = String::new();
                while let Some(c) = b.peek().copied().filter(char::is_ascii_digit) {
                    nb.push(c);
                    b.next();
                }
                let ta = na.trim_start_matches('0');
                let tb = nb.trim_start_matches('0');
                let ord = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb));
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (Some(ca), Some(cb)) => {
                let ord = ca.to_lowercase().cmp(cb.to_lowercase());
                if ord != Ordering::Equal {
                    return ord;
                }
                a.next();
                b.next();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cmp::Ordering;

    #[test]
    fn kinds() {
        assert_eq!(FileKind::of("/a/01 - X.FLAC"), FileKind::Audio);
        assert_eq!(FileKind::of("x.wv"), FileKind::Audio);
        assert_eq!(FileKind::of("Album.CUE"), FileKind::Cue);
        assert_eq!(FileKind::of("cover.JPG"), FileKind::Image);
        assert_eq!(FileKind::of("rip.log"), FileKind::Other);
        assert_eq!(FileKind::of("noext"), FileKind::Other);
        assert!(FileKind::Cue.is_addable() && !FileKind::Image.is_addable());
    }

    #[test]
    fn natural_order() {
        assert_eq!(natural_cmp("Track 2", "Track 10"), Ordering::Less);
        assert_eq!(natural_cmp("abc", "ABD"), Ordering::Less);
        assert_eq!(natural_cmp("a", "a1"), Ordering::Less);
        assert_eq!(natural_cmp("file007", "file7"), Ordering::Equal);
        let mut v = vec!["b10", "B2", "a", "b1"];
        v.sort_by(|x, y| natural_cmp(x, y));
        assert_eq!(v, vec!["a", "b1", "B2", "b10"]);
    }
}
