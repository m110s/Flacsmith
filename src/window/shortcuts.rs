//! Keyboard Shortcuts dijalog (`AdwShortcutsDialog`, Ctrl+?). Spisak mora da prati
//! stvarne prečice: `setup_actions` (win.*), `application.rs` (app.*), lista numera
//! (`track_list.rs`), explorer (`sidebar/file_browser.rs`) i bookmarks.

use super::FlacsmithWindow;
use libadwaita as adw;
use libadwaita::prelude::*;

impl FlacsmithWindow {
    pub(super) fn show_shortcuts_dialog(&self) {
        let dialog = adw::ShortcutsDialog::new();
        let section = |title: &str, items: &[(&str, &str)]| {
            let s = adw::ShortcutsSection::new(Some(title));
            for (name, accel) in items {
                s.add(adw::ShortcutsItem::new(name, accel));
            }
            dialog.add(s);
        };
        section(
            "General",
            &[
                ("Open Folder", "<Control>o"),
                ("Open Files", "<Control><Shift>o"),
                ("Save Changes", "<Control>s"),
                ("Preferences", "<Control>comma"),
                ("Keyboard Shortcuts", "<Control>question"),
                ("Quit", "<Control>q"),
            ],
        );
        section(
            "Track List",
            &[
                ("Edit Track Title", "Return"),
                ("Confirm Title", "Return"),
                ("Cancel Editing", "Escape"),
                ("Edit Previous / Next Track", "Up Down"),
                ("Play / Pause Track", "space"),
                ("Seek Back / Forward 5 Seconds", "Left Right"),
                ("Stop Playback", "Escape"),
            ],
        );
        section(
            "Files",
            &[
                ("Open Folder / Add to Album", "Return"),
                ("Add Folder as Album", "<Control>Return"),
                ("Go Up", "BackSpace"),
                ("Refresh", "F5"),
                ("Select All", "<Control>a"),
                ("Copy", "<Control>c"),
                ("Cut", "<Control>x"),
                ("Paste", "<Control>v"),
                ("Rename", "F2"),
                ("New Folder", "<Control><Shift>n"),
                ("Copy Path", "<Control><Shift>c"),
                ("Move to Trash", "Delete"),
                ("Delete Permanently", "<Shift>Delete"),
                ("Context Menu", "Menu"),
            ],
        );
        section("Bookmarks", &[("Remove Bookmark", "Delete")]);
        dialog.present(Some(self));
    }
}
