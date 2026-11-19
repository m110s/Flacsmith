//! Akcije albuma — sve vidljive, grupisane po nameni (Tags / Files).
//! Uzan prozor: dugmad ostaju u jednom redu, ali samo sa ikonicom (tooltip nosi naziv).

use super::FlacsmithWindow;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;

/// Ispod ove širine prozora (sidebar uzima ~36 %) dugmad ostaju samo sa ikonicom —
/// sve akcije i dalje vidljive, u jednom redu.
const ICONS_ONLY_BELOW: &str = "max-width: 960sp";

impl FlacsmithWindow {
    pub(super) fn setup_action_bar(&self) {
        let imp = self.imp();
        let mut labels = Vec::new();

        let mut button = |icon: &str, text: &str, action: &str, tooltip: &str, b: Option<&gtk::Button>| {
            let btn = b.cloned().unwrap_or_default();
            let content = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            content.set_halign(gtk::Align::Center);
            content.append(&gtk::Image::from_icon_name(icon));
            let label = gtk::Label::new(Some(text));
            content.append(&label);
            btn.set_child(Some(&content));
            btn.set_action_name(Some(action));
            btn.set_tooltip_text(Some(tooltip));
            labels.push(label);
            btn
        };
        let edit = button("document-edit-symbolic", "Edit", "win.edit-album", "Edit Album Tags", None);
        let mb = button(
            "web-browser-symbolic",
            "MusicBrainz",
            "win.musicbrainz",
            "Fill Tags from MusicBrainz",
            None,
        );
        let names = button(
            "text-x-generic-symbolic",
            "From Names",
            "win.tags-from-filenames",
            "Fill Tags from File Names",
            None,
        );
        let rename =
            button("insert-text-symbolic", "Rename", "win.rename", "Rename Files from Tags", None);
        let convert = button(
            "media-optical-cd-audio-symbolic",
            "Convert",
            "win.convert",
            "Convert to Another Format",
            Some(&imp.convert_button),
        );

        let row = |buttons: &[&gtk::Button]| {
            let b = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            for btn in buttons {
                b.append(*btn);
            }
            b
        };

        // Dve grupe sa natpisom: tag alati levo, operacije nad fajlovima desno.
        let group = |title: &str, content: &gtk::Box| {
            let g = gtk::Box::new(gtk::Orientation::Vertical, 6);
            let t = gtk::Label::new(Some(title));
            t.set_xalign(0.0);
            t.add_css_class("caption-heading");
            t.add_css_class("dim-label");
            g.append(&t);
            g.append(content);
            g
        };
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 18);
        bar.append(&group("Tags", &row(&[&edit, &mb, &names])));
        let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        spacer.set_hexpand(true);
        bar.append(&spacer);
        bar.append(&group("Files", &row(&[&rename, &convert])));
        imp.actions_top.append(&bar);

        // Uži prozor → samo ikonice (naziv u tooltipu), sve akcije u jednom redu.
        let narrow = adw::Breakpoint::new(adw::BreakpointCondition::parse(ICONS_ONLY_BELOW).unwrap());
        for l in &labels {
            narrow.add_setter(l, "visible", Some(&false.to_value()));
        }
        self.add_breakpoint(narrow);
    }
}
