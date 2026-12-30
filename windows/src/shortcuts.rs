//! Keyboard Shortcuts (Linux: window/shortcuts.rs, AdwShortcutsDialog). Same sections
//! and names as on Linux, only the shortcuts the Windows version has.

use crate::settings_ui::{KeySection, Keys, SETTINGS_KEYS, Section, shortcut_sections};

const SECTIONS: &[KeySection] = &[
    (
        "General",
        &[
            ("Open Folder", Keys::Strokes(&["ctrl-o"])),
            ("Open Files", Keys::Strokes(&["ctrl-shift-o"])),
            ("Save Changes", Keys::Strokes(&["ctrl-s"])),
            ("Settings", Keys::Strokes(&["ctrl-,"])),
            ("Keyboard Shortcuts", Keys::Strokes(&["ctrl-?"])),
            ("Quit", Keys::Strokes(&["ctrl-q"])),
        ],
    ),
    (
        "Track List",
        &[
            ("Edit Track Title", Keys::Strokes(&["enter", "f2"])),
            ("Confirm Title", Keys::Strokes(&["enter"])),
            ("Cancel Editing", Keys::Strokes(&["escape"])),
            ("Edit Previous / Next Track", Keys::Label("↑ ↓")),
            ("Play / Pause Track", Keys::Strokes(&["space"])),
            ("Seek Back / Forward 5 Seconds", Keys::Label("← →")),
            ("Stop Playback", Keys::Strokes(&["escape"])),
            ("Remove from List", Keys::Strokes(&["delete"])),
        ],
    ),
    (
        "Files",
        &[
            ("Open Folder / Add to Album", Keys::Strokes(&["enter"])),
            ("Add Folder as Album", Keys::Strokes(&["ctrl-enter"])),
            ("Go Up", Keys::Strokes(&["backspace"])),
            ("Refresh", Keys::Strokes(&["f5"])),
            ("Select All", Keys::Strokes(&["ctrl-a"])),
            ("Copy", Keys::Strokes(&["ctrl-c"])),
            ("Cut", Keys::Strokes(&["ctrl-x"])),
            ("Paste", Keys::Strokes(&["ctrl-v"])),
            ("Rename", Keys::Strokes(&["f2"])),
            ("New Folder", Keys::Strokes(&["ctrl-shift-n"])),
            ("Copy Path", Keys::Strokes(&["ctrl-shift-c"])),
            ("Move to Recycle Bin", Keys::Strokes(&["delete"])),
            ("Delete Permanently", Keys::Strokes(&["shift-delete"])),
        ],
    ),
    SETTINGS_KEYS,
];

/// Settings › Keyboard shortcuts
pub fn sections() -> Vec<Section> {
    shortcut_sections(SECTIONS)
}
