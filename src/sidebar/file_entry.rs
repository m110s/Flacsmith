// sidebar/file_entry.rs
//! GObject stavka liste u Files tabu (jedan folder / fajl).

use gtk::glib;
use gtk::subclass::prelude::*;

use super::file_types::FileKind;

mod imp {
    use gtk::glib;
    use gtk::subclass::prelude::*;
    use std::cell::{Cell, RefCell};

    use crate::sidebar::file_types::FileKind;

    #[derive(Debug)]
    pub struct FileEntry {
        pub icon_name: RefCell<String>,
        pub filename: RefCell<String>,
        pub full_path: RefCell<String>,
        pub size_info: RefCell<String>,
        pub is_directory: Cell<bool>,
        pub kind: Cell<FileKind>,
        /// Prigušen prikaz (npr. `Original/` — originali posle konverzije)
        pub dimmed: Cell<bool>,
        /// Rezultat pretrage: folder stavke u odnosu na folder pretrage
        /// ("Album › CD1"); prazno u običnom prikazu foldera.
        pub location: RefCell<String>,
    }

    impl Default for FileEntry {
        fn default() -> Self {
            Self {
                icon_name: RefCell::default(),
                filename: RefCell::default(),
                full_path: RefCell::default(),
                size_info: RefCell::default(),
                is_directory: Cell::new(false),
                kind: Cell::new(FileKind::Other),
                dimmed: Cell::new(false),
                location: RefCell::default(),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for FileEntry {
        const NAME: &'static str = "FlacsmithFileEntry";
        type Type = super::FileEntry;
        type ParentType = glib::Object;
    }

    impl ObjectImpl for FileEntry {}
}

glib::wrapper! {
    pub struct FileEntry(ObjectSubclass<imp::FileEntry>);
}

impl FileEntry {
    pub fn new(
        icon_name: &str,
        filename: &str,
        full_path: &str,
        size_info: &str,
        is_directory: bool,
        kind: FileKind,
        dimmed: bool,
    ) -> Self {
        let obj: Self = glib::Object::new();
        let imp = obj.imp();
        *imp.icon_name.borrow_mut() = icon_name.to_string();
        *imp.filename.borrow_mut() = filename.to_string();
        *imp.full_path.borrow_mut() = full_path.to_string();
        *imp.size_info.borrow_mut() = size_info.to_string();
        imp.is_directory.set(is_directory);
        imp.kind.set(kind);
        imp.dimmed.set(dimmed);
        obj
    }

    pub fn icon_name(&self) -> String {
        self.imp().icon_name.borrow().clone()
    }
    pub fn filename(&self) -> String {
        self.imp().filename.borrow().clone()
    }
    pub fn full_path(&self) -> String {
        self.imp().full_path.borrow().clone()
    }
    pub fn size_info(&self) -> String {
        self.imp().size_info.borrow().clone()
    }
    pub fn is_directory(&self) -> bool {
        self.imp().is_directory.get()
    }
    pub fn kind(&self) -> FileKind {
        self.imp().kind.get()
    }
    pub fn dimmed(&self) -> bool {
        self.imp().dimmed.get()
    }
    pub fn location(&self) -> String {
        self.imp().location.borrow().clone()
    }
    pub fn set_location(&self, location: &str) {
        *self.imp().location.borrow_mut() = location.to_string();
    }
}
