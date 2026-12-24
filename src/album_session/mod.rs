//! GObject omotač oko `flacsmith_core::album::Album` (model albuma bez UI-ja):
//! svaka izmena se izvrši u modelu, pa se njegovi događaji emituju kao signali
//! `files-changed`, `tags-changed`, `cover-changed`, `active-changed` i
//! `notify::dirty`. UI delovi samo slušaju signale.

mod imp;

pub use flacsmith_core::album::{AlbumGroup, CoverSource};
use flacsmith_core::album::{Album, Event};
use crate::models::AudioFile;
use gtk::glib;
use gtk::glib::prelude::*;
use gtk::glib::subclass::prelude::*;
use std::cell::Ref;
use std::collections::HashSet;
use std::path::PathBuf;

glib::wrapper! {
    pub struct AlbumSession(ObjectSubclass<imp::AlbumSession>);
}

impl Default for AlbumSession {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl AlbumSession {
    pub fn new() -> Self {
        Self::default()
    }

    fn album(&self) -> Ref<'_, Album> {
        self.imp().album.borrow()
    }

    /// Izmena modela, pa signali za sve što se promenilo (posle pozajmice — rukovaoci
    /// signala smeju da čitaju sesiju).
    fn change<R>(&self, f: impl FnOnce(&mut Album) -> R) -> R {
        let (r, events) = {
            let mut album = self.imp().album.borrow_mut();
            let r = f(&mut album);
            (r, album.take_events())
        };
        for e in events {
            match e {
                Event::FilesChanged => self.emit_by_name::<()>("files-changed", &[]),
                Event::TagsChanged => self.emit_by_name::<()>("tags-changed", &[]),
                Event::CoverChanged => self.emit_by_name::<()>("cover-changed", &[]),
                Event::ActiveChanged => self.emit_by_name::<()>("active-changed", &[]),
                Event::DirtyChanged => self.notify("dirty"),
            }
        }
        r
    }

    // ── Čitanje ──────────────────────────────────────────────────────────────

    pub fn files(&self) -> Ref<'_, Vec<AudioFile>> {
        Ref::map(self.album(), |a| a.files())
    }

    pub fn is_empty(&self) -> bool {
        self.album().is_empty()
    }

    pub fn paths(&self) -> HashSet<PathBuf> {
        self.album().paths()
    }

    pub fn album_keys(&self) -> HashSet<PathBuf> {
        self.album().album_keys()
    }

    pub fn is_cue(&self) -> bool {
        self.album().is_cue()
    }

    pub fn cover(&self) -> CoverSource {
        self.album().cover()
    }

    pub fn cover_of(&self, group: u32) -> CoverSource {
        self.album().cover_of(group)
    }

    pub fn cover_bytes_of(&self, group: u32) -> Option<Vec<u8>> {
        self.album().cover_bytes_of(group)
    }

    pub fn groups(&self) -> Vec<AlbumGroup> {
        self.album().groups()
    }

    pub fn group_of(&self, file_id: u64) -> Option<u32> {
        self.album().group_of(file_id)
    }

    pub fn active_group(&self) -> u32 {
        self.album().active_group()
    }

    pub fn active_files(&self) -> Vec<AudioFile> {
        self.album().active_files()
    }

    pub fn files_of(&self, group: u32) -> Vec<AudioFile> {
        self.album().files_of(group)
    }

    pub fn original_names(&self) -> Vec<PathBuf> {
        self.album().original_names()
    }

    pub fn is_dirty(&self) -> bool {
        self.album().is_dirty()
    }

    pub fn conversion_reason(&self, f: &AudioFile) -> Option<&'static str> {
        self.album().conversion_reason(f)
    }

    pub fn needs_conversion(&self) -> bool {
        self.album().needs_conversion()
    }

    pub fn lock_message(&self) -> Option<String> {
        self.album().lock_message()
    }

    pub fn title_and_artist(&self) -> Option<(String, String)> {
        self.album().title_and_artist()
    }

    // ── Izmene ───────────────────────────────────────────────────────────────

    pub fn set_active_group(&self, group: u32) {
        self.change(|a| a.set_active_group(group))
    }

    pub fn set_require_hires(&self, on: bool) {
        self.change(|a| a.set_require_hires(on))
    }

    pub fn add(&self, new_files: Vec<AudioFile>) -> usize {
        self.change(|a| a.add(new_files))
    }

    pub fn replace(&self, new_files: Vec<AudioFile>) -> usize {
        self.change(|a| a.replace(new_files))
    }

    pub fn remove(&self, ids: &HashSet<u64>) {
        self.change(|a| a.remove(ids))
    }

    pub fn clear(&self) {
        self.change(|a| a.clear())
    }

    pub fn preserve_names_on_next_add(&self) {
        self.change(|a| a.preserve_names_on_next_add())
    }

    /// Izmena tagova (pending do Save). Zatvaranje dobija sve numere i ne sme da
    /// zove sesiju.
    pub fn edit<R>(&self, f: impl FnOnce(&mut Vec<AudioFile>) -> R) -> R {
        self.change(|a| a.edit(f))
    }

    pub fn revert(&self) {
        self.change(|a| a.revert())
    }

    #[allow(dead_code)]
    pub fn revert_tags(&self) {
        self.change(|a| a.revert_tags())
    }

    pub fn mark_saved(&self, wrote_cover: &HashSet<u32>) {
        self.change(|a| a.mark_saved(wrote_cover))
    }

    pub fn set_cover(&self, path: PathBuf) {
        self.change(|a| a.set_cover(path))
    }

    pub fn set_cover_for(&self, group: u32, path: PathBuf) {
        self.change(|a| a.set_cover_for(group, path))
    }

    pub fn merge_groups(&self, which: &HashSet<u32>) {
        self.change(|a| a.merge_groups(which))
    }

    // ── Signali ──────────────────────────────────────────────────────────────

    pub fn connect_files_changed<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("files-changed", false, move |args| {
            f(&args[0].get::<Self>().unwrap());
            None
        })
    }

    pub fn connect_tags_changed<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("tags-changed", false, move |args| {
            f(&args[0].get::<Self>().unwrap());
            None
        })
    }

    pub fn connect_cover_changed<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("cover-changed", false, move |args| {
            f(&args[0].get::<Self>().unwrap());
            None
        })
    }

    pub fn connect_active_changed<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("active-changed", false, move |args| {
            f(&args[0].get::<Self>().unwrap());
            None
        })
    }

    pub fn connect_dirty_notify<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_notify_local(Some("dirty"), move |s, _| f(s))
    }
}
