use gtk::subclass::prelude::*;
use gtk::{glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;

#[derive(Debug, Default)]
pub struct FileRow {
    pub checkbox: gtk::CheckButton,
    pub filename_label: gtk::Label,
    pub quality_label: gtk::Label,
    pub size_label: gtk::Label,
    pub remove_button: gtk::Button,
    pub path: RefCell<Option<PathBuf>>,
    /// Jedinstveni ID reda (CUE numere dele putanju, pa se po njoj ne mogu razlikovati).
    pub id: Cell<u64>,
}

#[glib::object_subclass]
impl ObjectSubclass for FileRow {
    const NAME: &'static str = "FlacsmithFileRow";
    type Type = super::FileRow;
    type ParentType = gtk::Box;
}

impl ObjectImpl for FileRow {
    fn constructed(&self) {
        self.parent_constructed();

        let obj = self.obj();
        obj.set_orientation(gtk::Orientation::Horizontal);
        obj.set_spacing(12);
        obj.set_margin_start(12);
        obj.set_margin_end(12);
        obj.set_margin_top(8);
        obj.set_margin_bottom(8);

        // Checkbox
        self.checkbox.set_valign(gtk::Align::Center);
        obj.append(&self.checkbox);

        // File info box
        let info_box = gtk::Box::new(gtk::Orientation::Vertical, 4);
        info_box.set_hexpand(true);
        info_box.set_valign(gtk::Align::Center);

        // Filename
        self.filename_label.set_halign(gtk::Align::Start);
        self.filename_label
            .set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        self.filename_label.add_css_class("heading");
        info_box.append(&self.filename_label);

        // Quality and size info
        let meta_box = gtk::Box::new(gtk::Orientation::Horizontal, 12);

        self.quality_label.set_halign(gtk::Align::Start);
        self.quality_label.add_css_class("dim-label");
        self.quality_label.add_css_class("caption");
        meta_box.append(&self.quality_label);

        self.size_label.set_halign(gtk::Align::Start);
        self.size_label.add_css_class("dim-label");
        self.size_label.add_css_class("caption");
        meta_box.append(&self.size_label);

        info_box.append(&meta_box);
        obj.append(&info_box);

        // Remove button
        self.remove_button.set_icon_name("window-close-symbolic"); // ← PROMENJENA IKONA
        self.remove_button.set_valign(gtk::Align::Center);
        self.remove_button.add_css_class("flat");
        self.remove_button.add_css_class("circular");
        self.remove_button.add_css_class("error"); // ← DODATO za crvenu boju
        obj.append(&self.remove_button);
    }
}

impl WidgetImpl for FileRow {}
impl BoxImpl for FileRow {}
