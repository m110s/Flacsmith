//! System / Light / Dark as three small pictures of a window, like GNOME Settings › Appearance.
//! The same file is in Torrenter, Flacsmith, gSubtitler and MKV Processor (only the `use` lines differ).

use gtk::cairo;
use gtk::prelude::*;
use libadwaita as adw;
use std::rc::Rc;

const HEIGHT: f64 = 82.0;

const CSS: &str = "
.theme-choices { padding: 16px 12px 10px 12px; }
.theme-choice, .theme-choice:hover, .theme-choice:active, .theme-choice:checked {
    background: none;
    box-shadow: none;
    padding: 5px;
}
.theme-choice label { font-weight: normal; }
.theme-choice:checked label { font-weight: bold; }
.theme-picture {
    border-radius: 9px;
    box-shadow: 0 0 0 1px alpha(currentColor, 0.15);
    outline: 3px solid transparent;
    outline-offset: 2px;
}
.theme-choice:hover .theme-picture { outline-color: alpha(currentColor, 0.15); }
.theme-choice:checked .theme-picture { outline-color: @accent_bg_color; }
";

#[derive(Clone, Copy)]
struct Colors {
    window: u32,
    sidebar: u32,
    line: u32,
    text: u32,
    card: u32,
}

const LIGHT: Colors = Colors { window: 0xfafafb, sidebar: 0xebebed, line: 0xc4c4c8, text: 0x77777c, card: 0xffffff };
const DARK: Colors = Colors { window: 0x222226, sidebar: 0x2e2e32, line: 0x5e5e64, text: 0xc0c0c4, card: 0x1d1d20 };

/// A card for a `PreferencesGroup`. `active` and the argument of `on_change` are "auto", "light" or "dark".
pub fn theme_picker(active: &str, on_change: impl Fn(&str) + 'static) -> gtk::Box {
    load_css();
    let row = gtk::Box::builder().spacing(4).homogeneous(true).build();
    let on_change = Rc::new(on_change);
    let mut first: Option<gtk::ToggleButton> = None;
    for (name, label, tooltip) in [
        ("auto", "System", "Follow the system style"),
        ("light", "Light", "Always light"),
        ("dark", "Dark", "Always dark"),
    ] {
        let choice = gtk::Box::new(gtk::Orientation::Vertical, 10);
        choice.append(&picture(name));
        choice.append(&gtk::Label::new(Some(label)));
        let button = gtk::ToggleButton::builder()
            .child(&choice)
            .tooltip_text(tooltip)
            .active(name == active || (name == "auto" && active != "light" && active != "dark"))
            .css_classes(["flat", "theme-choice"])
            .build();
        button.update_property(&[gtk::accessible::Property::Label(label)]);
        match &first {
            Some(first) => button.set_group(Some(first)),
            None => first = Some(button.clone()),
        }
        let on_change = on_change.clone();
        button.connect_toggled(move |button| {
            if button.is_active() {
                on_change(name);
            }
        });
        row.append(&button);
    }

    let clamp = adw::Clamp::builder().maximum_size(440).child(&row).hexpand(true).build();
    let card = gtk::Box::builder().css_classes(["card", "theme-choices"]).build();
    card.append(&clamp);
    card
}

fn load_css() {
    static LOADED: std::sync::Once = std::sync::Once::new();
    LOADED.call_once(|| {
        let Some(display) = gtk::gdk::Display::default() else { return };
        let provider = gtk::CssProvider::new();
        provider.load_from_string(CSS);
        gtk::style_context_add_provider_for_display(&display, &provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
    });
}

fn picture(name: &'static str) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::builder()
        .content_width(76)
        .content_height(HEIGHT as i32)
        .hexpand(true)
        .overflow(gtk::Overflow::Hidden)
        // `.accent` makes `color()` the accent colour
        .css_classes(["theme-picture", "accent"])
        .build();
    area.set_draw_func(move |area, cr, width, _| {
        let (width, accent) = (f64::from(width), area.color());
        draw_window(cr, width, if name == "dark" { DARK } else { LIGHT }, &accent);
        if name == "auto" {
            cr.move_to(width * 0.62, 0.0);
            cr.line_to(width, 0.0);
            cr.line_to(width, HEIGHT);
            cr.line_to(width * 0.38, HEIGHT);
            cr.close_path();
            cr.clip();
            draw_window(cr, width, DARK, &accent);
        }
    });
    area
}

fn draw_window(cr: &cairo::Context, width: f64, colors: Colors, accent: &gtk::gdk::RGBA) {
    let fill = |color: u32| {
        let part = |shift: u32| f64::from((color >> shift) & 0xff) / 255.0;
        cr.set_source_rgb(part(16), part(8), part(0));
    };
    let bar = |x: f64, y: f64, length: f64| {
        rounded(cr, x, y, length, 3.0, 1.5);
        let _ = cr.fill();
    };
    let sidebar = (width * 0.29).round();

    fill(colors.window);
    let _ = cr.paint();
    fill(colors.sidebar);
    cr.rectangle(0.0, 0.0, sidebar, HEIGHT);
    let _ = cr.fill();
    fill(colors.text);
    bar(7.0, 8.0, sidebar * 0.47);
    fill(colors.line);
    for (row, share) in [0.58, 0.47, 0.63, 0.42].into_iter().enumerate() {
        bar(7.0, 20.0 + 9.0 * row as f64, sidebar * share);
    }

    let (left, right) = (sidebar + 9.0, width - 9.0);
    let inside = right - left;
    fill(colors.text);
    bar(left + inside * 0.3, 8.0, inside * 0.4);
    fill(colors.line);
    cr.arc(right - 1.5, 9.5, 2.6, 0.0, std::f64::consts::TAU);
    let _ = cr.fill();
    for (y, title, value) in [(20.0, 0.53, 0.6), (47.0, 0.42, 0.37)] {
        rounded(cr, left + 0.5, y + 0.5, inside - 1.0, 21.0, 5.0);
        fill(colors.card);
        let _ = cr.fill_preserve();
        cr.set_source_rgba(0.5, 0.5, 0.5, 0.25);
        cr.set_line_width(1.0);
        let _ = cr.stroke();
        fill(colors.text);
        bar(left + 6.0, y + 6.0, inside * title);
        cr.set_source_rgb(accent.red().into(), accent.green().into(), accent.blue().into());
        bar(left + 6.0, y + 13.0, inside * value);
    }
}

fn rounded(cr: &cairo::Context, x: f64, y: f64, width: f64, height: f64, radius: f64) {
    use std::f64::consts::{FRAC_PI_2, PI};
    cr.new_sub_path();
    cr.arc(x + width - radius, y + radius, radius, -FRAC_PI_2, 0.0);
    cr.arc(x + width - radius, y + height - radius, radius, 0.0, FRAC_PI_2);
    cr.arc(x + radius, y + height - radius, radius, FRAC_PI_2, PI);
    cr.arc(x + radius, y + radius, radius, PI, PI + FRAC_PI_2);
    cr.close_path();
}
