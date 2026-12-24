//! Keyboard Shortcuts (Linux: window/shortcuts.rs, AdwShortcutsDialog). Same sections
//! and names as on Linux, only the shortcuts the Windows version has.

use crate::fluent::{fluent, s};
use crate::widgets::group;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::kbd::Kbd;
use gpui_kit::*;

/// Keys of one action: GPUI notation (`ctrl-shift-a`) or a label (`← →`)
enum Keys {
    /// One or more shortcuts for the same action
    Strokes(&'static [&'static str]),
    Label(&'static str),
}

const SECTIONS: &[(&str, &[(&str, Keys)])] = &[
    (
        "General",
        &[
            ("Open Folder", Keys::Strokes(&["ctrl-o"])),
            ("Open Files", Keys::Strokes(&["ctrl-shift-o"])),
            ("Save Changes", Keys::Strokes(&["ctrl-s"])),
            ("Preferences", Keys::Strokes(&["ctrl-,"])),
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
];

fn keys(keys: &Keys) -> Div {
    let row = div().flex_none().flex().items_center().gap(s(6.));
    match keys {
        Keys::Label(text) => row.child(Kbd::label(*text)),
        Keys::Strokes(strokes) => row.children(strokes.iter().filter_map(|k| Keystroke::parse(k).ok()).map(Kbd::new)),
    }
}

pub fn open(window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, move |dialog, window, cx| {
        let f = fluent(cx).clone();
        // As tall as the window allows, the body scrolls
        let height = (f32::from(window.viewport_size().height) - 150.).max(320.);
        let sections = SECTIONS.iter().map(|(title, items)| {
            let rows = items
                .iter()
                .map(|(label, k)| {
                    div()
                        .min_h(s(40.))
                        .pl(s(12.))
                        .pr(s(8.))
                        .flex()
                        .items_center()
                        .gap(s(12.))
                        .child(div().flex_1().min_w_0().child(*label))
                        .child(keys(k))
                        .into_any_element()
                })
                .collect();
            group(&f, title, None, None, rows, true)
        });
        dialog
            .bg(f.card)
            .title("Keyboard Shortcuts")
            .w(px(560.))
            .child(
                div()
                    .id("shortcuts-scroll")
                    .max_h(px(height))
                    .overflow_y_scroll()
                    .font_family(crate::fluent::ui_font())
                    .child(div().flex().flex_col().gap(s(24.)).pt(s(8.)).pb(s(12.)).children(sections)),
            )
    });
}
