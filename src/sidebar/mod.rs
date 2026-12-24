// sidebar/ — Files tab (file browser + bookmarks).
// Kopija iz mkv-processor-a, prilagođena flacsmith-u; kod se namerno ne deli
// između aplikacija (svaka ispravlja svoje specifičnosti).

pub mod bookmarks;
pub mod file_browser;
pub mod file_entry;
pub use flacsmith_core::file_types;
pub mod files_tab;

pub use files_tab::{create_files_tab, FilesTab};
