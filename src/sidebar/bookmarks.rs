// sidebar/bookmarks.rs
//! Bookmarks u Files tabu (kopija iz mkv-processor-a, prilagođena flacsmith-u).
//! Ključ je PUTANJA, ne ime (dva foldera "CD1" ne smeju da se brišu zajedno).
//! Čuvaju se u `~/.config/flacsmith/bookmarks.json`.
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use libadwaita as adw;
use libadwaita::prelude::*;
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};

use super::file_browser::{paste_items, ClipOp, FileBrowser, PasteResult};
use crate::settings::AppSettings;

/// Sadržaj prevlačenja bookmark-a (promena redosleda) — prefiks da tekst
/// prevučen iz drugih programa ne bude shvaćen kao bookmark
const BOOKMARK_DRAG_PREFIX: &str = "flacsmith-bookmark:";

pub struct BookmarkManager {
    bookmarks: RefCell<Vec<(String, String)>>, // (name, path)
}

impl BookmarkManager {
    pub fn new() -> Self {
        // Podrazumevani bookmarks samo pri prvom pokretanju — ranije su se
        // dodavali pri svakom pokretanju, pa obrisan "Home" nije mogao da nestane
        let bookmarks = load_bookmarks().unwrap_or_else(|| {
            let defaults: Vec<(String, String)> = [
                ("Music", dirs::audio_dir()),
                ("Downloads", dirs::download_dir()),
                ("Home", dirs::home_dir()),
            ]
            .into_iter()
            .filter_map(|(name, dir)| dir.map(|d| (name.to_string(), d.to_string_lossy().to_string())))
            .collect();
            save_bookmarks(&defaults);
            defaults
        });

        Self { bookmarks: RefCell::new(bookmarks) }
    }

    /// Dodaje na početak; `false` ako folder već postoji u listi
    pub fn add_bookmark(&self, name: String, path: String) -> bool {
        if self.has_bookmark(&path) {
            return false;
        }
        self.bookmarks.borrow_mut().insert(0, (name, path));
        self.save();
        true
    }

    pub fn remove_bookmark(&self, path: &str) {
        self.bookmarks.borrow_mut().retain(|(_, p)| p != path);
        self.save();
    }

    pub fn get_bookmarks(&self) -> Vec<(String, String)> {
        self.bookmarks.borrow().clone()
    }

    pub fn has_bookmark(&self, path: &str) -> bool {
        self.bookmarks.borrow().iter().any(|(_, p)| p == path)
    }

    /// Premesti stavku sa indeksa `from` na indeks `to` (promena redosleda)
    pub fn move_index(&self, from: usize, to: usize) {
        let mut list = self.bookmarks.borrow_mut();
        if from >= list.len() || to >= list.len() || from == to {
            return;
        }
        let item = list.remove(from);
        list.insert(to, item);
        drop(list);
        self.save();
    }

    fn save(&self) {
        save_bookmarks(&self.bookmarks.borrow());
    }
}

impl std::fmt::Debug for BookmarkManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BookmarkManager").field("bookmarks", &self.bookmarks.borrow()).finish()
    }
}

impl Default for BookmarkManager {
    fn default() -> Self {
        Self::new()
    }
}

/// Bookmarks kao `AdwSidebar` (libadwaita 1.9) — isti izgled kao "Places" u Nautilusu.
///
/// - klik / Enter: otvori folder u Files tabu; bookmark trenutnog foldera je istaknut
/// - desni klik / Menu: Open, Show in Files, Move Up/Down, Remove; Delete = Remove
/// - prevlačenje bookmark-a: promena redosleda (AdwSidebar to nema — DragSource na
///   unutrašnjem GtkListBox-u, red → indeks; ako se struktura promeni, ostaje Move Up/Down)
/// - spuštanje fajlova (Files tab, Nautilus) na bookmark: premesti u taj folder,
///   uz Ctrl kopiraj
pub struct BookmarksView {
    pub sidebar: adw::Sidebar,
    section: adw::SidebarSection,
    manager: Rc<BookmarkManager>,
    browser: Weak<FileBrowser>,
    /// Indeks stavke za koju je otvoren kontekst meni
    menu_index: Cell<Option<u32>>,
    actions: gio::SimpleActionGroup,
}

impl std::fmt::Debug for BookmarksView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BookmarksView").finish_non_exhaustive()
    }
}

impl BookmarksView {
    pub fn new(manager: Rc<BookmarkManager>, browser: &Rc<FileBrowser>) -> Rc<Self> {
        let sidebar = adw::Sidebar::new();
        sidebar.add_css_class("bookmarks-sidebar");
        let section = adw::SidebarSection::new();
        sidebar.append(section.clone());

        let placeholder = adw::StatusPage::builder()
            .icon_name("starred-symbolic")
            .description("Use + to bookmark the current folder")
            .build();
        placeholder.add_css_class("compact");
        sidebar.set_placeholder(Some(&placeholder));

        let view = Rc::new(Self {
            sidebar,
            section,
            manager,
            browser: Rc::downgrade(browser),
            menu_index: Cell::new(None),
            actions: gio::SimpleActionGroup::new(),
        });

        view.setup_activation();
        view.setup_menu();
        view.setup_shortcuts();
        view.setup_drop();
        view.setup_reorder_drag();

        // Isticanje bookmark-a trenutnog foldera
        let weak = Rc::downgrade(&view);
        browser.connect_navigated(move |path| {
            if let Some(v) = weak.upgrade() {
                v.sync_selection(path);
            }
        });

        view.rebuild();
        view
    }

    pub fn rebuild(&self) {
        self.section.remove_all();
        for (name, path) in self.manager.get_bookmarks() {
            let exists = Path::new(&path).is_dir();
            let item = adw::SidebarItem::new(&name);
            item.set_icon_name(Some(if exists { bookmark_icon(&path) } else { "dialog-warning-symbolic" }));
            item.set_subtitle(Some(if exists { path.as_str() } else { "Folder not found" }));
            item.set_tooltip(Some(&if exists { path.clone() } else { format!("Folder not found:\n{}", path) }));
            self.section.append(item);
        }
        if let Some(b) = self.browser.upgrade() {
            self.sync_selection(&b.current_path());
        }
    }

    fn sync_selection(&self, current: &Path) {
        let index = self
            .manager
            .get_bookmarks()
            .iter()
            .position(|(_, p)| Path::new(p) == current)
            .map(|i| i as u32)
            .unwrap_or(gtk::INVALID_LIST_POSITION);
        if self.sidebar.selected() != index {
            self.sidebar.set_selected(index);
        }
    }

    fn path_at(&self, index: u32) -> Option<String> {
        self.manager.get_bookmarks().get(index as usize).map(|(_, p)| p.clone())
    }

    fn open(&self, index: u32) {
        let (Some(path), Some(browser)) = (self.path_at(index), self.browser.upgrade()) else { return };
        browser.navigate(Path::new(&path), None);
        // navigate ne uspe za nepostojeći folder — vrati isticanje
        self.sync_selection(&browser.current_path());
    }

    fn remove(&self, index: u32) {
        if let Some(path) = self.path_at(index) {
            self.manager.remove_bookmark(&path);
            self.rebuild();
        }
    }

    fn move_by(&self, index: u32, delta: i32) {
        let to = index as i32 + delta;
        if to >= 0 {
            self.manager.move_index(index as usize, to as usize);
            self.rebuild();
        }
    }

    /// Indeks reda koji ima fokus (za tastaturu)
    fn focused_index(&self) -> Option<u32> {
        let focus = self.sidebar.root()?.focus()?;
        let row = if let Some(r) = focus.downcast_ref::<gtk::ListBoxRow>() {
            r.clone()
        } else {
            focus.ancestor(gtk::ListBoxRow::static_type())?.downcast().ok()?
        };
        row.is_ancestor(&self.sidebar).then(|| row.index()).filter(|&i| i >= 0).map(|i| i as u32)
    }

    fn setup_activation(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.sidebar.connect_activated(move |_, index| {
            if let Some(v) = weak.upgrade() {
                v.open(index);
            }
        });
    }

    fn setup_menu(self: &Rc<Self>) {
        let add = |name: &str, f: fn(&BookmarksView, u32)| {
            let action = gio::SimpleAction::new(name, None);
            let weak = Rc::downgrade(self);
            action.connect_activate(move |_, _| {
                let Some(v) = weak.upgrade() else { return };
                if let Some(index) = v.menu_index.get().or_else(|| v.focused_index()) {
                    f(&v, index);
                }
            });
            self.actions.add_action(&action);
        };
        add("open", |v, i| v.open(i));
        add("show-in-files", |v, i| {
            let Some(path) = v.path_at(i) else { return };
            let window = v.sidebar.root().and_downcast::<gtk::Window>();
            gtk::FileLauncher::new(Some(&gio::File::for_path(path))).launch(
                window.as_ref(),
                gio::Cancellable::NONE,
                |_| {},
            );
        });
        add("move-up", |v, i| v.move_by(i, -1));
        add("move-down", |v, i| v.move_by(i, 1));
        add("remove", |v, i| v.remove(i));
        self.sidebar.insert_action_group("bm", Some(&self.actions));

        let menu = gio::Menu::new();
        let open = gio::Menu::new();
        open.append(Some("Open"), Some("bm.open"));
        open.append(Some("Show in Files"), Some("bm.show-in-files"));
        menu.append_section(None, &open);
        let order = gio::Menu::new();
        order.append(Some("Move Up"), Some("bm.move-up"));
        order.append(Some("Move Down"), Some("bm.move-down"));
        menu.append_section(None, &order);
        let remove = gio::Menu::new();
        remove.append(Some("Remove"), Some("bm.remove"));
        menu.append_section(None, &remove);
        self.sidebar.set_menu_model(Some(&menu));

        let weak = Rc::downgrade(self);
        self.sidebar.connect_setup_menu(move |_, item| {
            let Some(v) = weak.upgrade() else { return };
            let index = item.map(|i| i.index());
            v.menu_index.set(index);
            let count = v.manager.get_bookmarks().len() as u32;
            let set = |name: &str, on: bool| {
                if let Some(a) = v.actions.lookup_action(name).and_downcast::<gio::SimpleAction>() {
                    a.set_enabled(on);
                }
            };
            let exists = index.and_then(|i| v.path_at(i)).is_some_and(|p| Path::new(&p).is_dir());
            set("open", exists);
            set("show-in-files", exists);
            set("move-up", index.is_some_and(|i| i > 0));
            set("move-down", index.is_some_and(|i| i + 1 < count));
            set("remove", index.is_some());
        });
    }

    fn setup_shortcuts(self: &Rc<Self>) {
        // Delete na redu sa fokusom (meni nije otvoren → menu_index = None)
        let weak = Rc::downgrade(self);
        let action = gtk::CallbackAction::new(move |_, _| {
            let Some(v) = weak.upgrade() else { return glib::Propagation::Proceed };
            match v.focused_index() {
                Some(i) => {
                    v.remove(i);
                    glib::Propagation::Stop
                }
                None => glib::Propagation::Proceed,
            }
        });
        let controller = gtk::ShortcutController::new();
        if let Some(trigger) = gtk::ShortcutTrigger::parse_string("Delete|KP_Delete") {
            controller.add_shortcut(gtk::Shortcut::new(Some(trigger), Some(action)));
        }
        self.sidebar.add_controller(controller);
    }

    /// Spuštanje: fajlovi → premesti/kopiraj u folder bookmark-a; bookmark → nov redosled
    fn setup_drop(self: &Rc<Self>) {
        self.sidebar.setup_drop_target(
            gdk::DragAction::MOVE | gdk::DragAction::COPY,
            &[gdk::FileList::static_type(), String::static_type()],
        );
        self.sidebar.connect_drop_enter(|_, _| gdk::DragAction::MOVE);

        let weak = Rc::downgrade(self);
        self.sidebar.connect_drop(move |_, index, value, action| {
            weak.upgrade().is_some_and(|v| v.handle_drop(index, value, action))
        });
    }

    fn handle_drop(self: &Rc<Self>, index: u32, value: &glib::Value, action: gdk::DragAction) -> bool {
        if let Ok(text) = value.get::<String>() {
            let Some(from) = text.strip_prefix(BOOKMARK_DRAG_PREFIX).and_then(|n| n.parse::<usize>().ok()) else {
                return false;
            };
            self.manager.move_index(from, index as usize);
            // Posle idle-a: drop handler pripada listi koju rebuild menja
            let weak = Rc::downgrade(self);
            glib::idle_add_local_once(move || {
                if let Some(v) = weak.upgrade() {
                    v.rebuild();
                }
            });
            return true;
        }

        let Ok(list) = value.get::<gdk::FileList>() else { return false };
        let Some(target) = self.path_at(index).map(PathBuf::from) else { return false };
        let sources: Vec<PathBuf> = list.files().iter().filter_map(|f| f.path()).collect();
        if sources.is_empty() || !target.is_dir() {
            return false;
        }
        let op = if action.contains(gdk::DragAction::MOVE) { ClipOp::Cut } else { ClipOp::Copy };
        self.drop_files(sources, target, op);
        true
    }

    fn drop_files(&self, sources: Vec<PathBuf>, target: PathBuf, op: ClipOp) {
        let browser = self.browser.clone();
        let folder = target.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        glib::spawn_future_local(async move {
            let results = gio::spawn_blocking(move || paste_items(&sources, &target, op))
                .await
                .unwrap_or_default();
            let Some(b) = browser.upgrade() else { return };
            let done = results.iter().filter(|r| matches!(r, PasteResult::Done(_))).count();
            let failed: Vec<_> = results
                .iter()
                .filter_map(|r| if let PasteResult::Failed(n, e) = r { Some((n, e)) } else { None })
                .collect();
            let verb = if op == ClipOp::Copy { "Copied" } else { "Moved" };
            if let Some((name, err)) = failed.first() {
                let inf = if op == ClipOp::Copy { "copy" } else { "move" };
                b.toast_message(&format!("Couldn't {} “{}”: {}", inf, name, err), true);
            } else if done > 0 {
                let what = if done == 1 { "1 item".to_string() } else { format!("{} items", done) };
                b.toast_message(&format!("{} {} to “{}”", verb, what, folder), false);
            }
        });
    }

    /// Prevlačenje bookmark-a. AdwSidebar nema ugrađenu promenu redosleda:
    /// DragSource na unutrašnjem GtkListBox-u, red ispod kursora → indeks.
    fn setup_reorder_drag(self: &Rc<Self>) {
        let Some(listbox) = find_descendant::<gtk::ListBox>(self.sidebar.upcast_ref()) else {
            eprintln!("Bookmarks: GtkListBox not found — drag to reorder disabled");
            return;
        };
        let drag = gtk::DragSource::new();
        drag.set_actions(gdk::DragAction::MOVE);
        let lb = listbox.clone();
        drag.connect_prepare(move |source, _x, y| {
            let row = lb.row_at_y(y as i32)?;
            let index = row.index();
            if index < 0 {
                return None;
            }
            let (w, h) = (row.width(), row.height());
            source.set_icon(Some(&gtk::WidgetPaintable::new(Some(&row))), w / 2, h / 2);
            Some(gdk::ContentProvider::for_value(&format!("{}{}", BOOKMARK_DRAG_PREFIX, index).to_value()))
        });
        listbox.add_controller(drag);
    }
}

fn find_descendant<T: IsA<gtk::Widget>>(w: &gtk::Widget) -> Option<T> {
    if let Some(t) = w.downcast_ref::<T>() {
        return Some(t.clone());
    }
    let mut child = w.first_child();
    while let Some(c) = child {
        if let Some(t) = find_descendant::<T>(&c) {
            return Some(t);
        }
        child = c.next_sibling();
    }
    None
}

fn bookmark_icon(path: &str) -> &'static str {
    let p = Some(Path::new(path).to_path_buf());
    if p == dirs::home_dir() {
        "user-home-symbolic"
    } else if p == dirs::audio_dir() {
        "folder-music-symbolic"
    } else if p == dirs::download_dir() {
        "folder-download-symbolic"
    } else if p == dirs::video_dir() {
        "folder-videos-symbolic"
    } else if p == dirs::picture_dir() {
        "folder-pictures-symbolic"
    } else if p == dirs::document_dir() {
        "folder-documents-symbolic"
    } else {
        "folder-symbolic"
    }
}

fn bookmarks_path() -> PathBuf {
    AppSettings::config_dir().join("bookmarks.json")
}

fn save_bookmarks(bookmarks: &[(String, String)]) {
    let path = bookmarks_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    match serde_json::to_string_pretty(bookmarks) {
        Ok(json) => {
            if let Err(e) = std::fs::write(&path, json) {
                eprintln!("Error saving bookmarks: {}", e);
            }
        }
        Err(e) => eprintln!("Error serializing bookmarks: {}", e),
    }
}

/// `None` = bookmarks.json ne postoji (prvo pokretanje) ili je neispravan
fn load_bookmarks() -> Option<Vec<(String, String)>> {
    let content = std::fs::read_to_string(bookmarks_path()).ok()?;
    serde_json::from_str(&content).ok()
}
