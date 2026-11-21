// sidebar/file_browser.rs
//! Files tab: lista foldera, pesama, CUE sheet-ova i slika (kopija iz
//! mkv-processor-a, prilagođena flacsmith-u — kod se namerno NE deli).
//!
//! Klasičan rad mišem (ListView): klik bira, dvoklik izvršava.
//! - dvoklik / Enter na folder → otvori folder (".." → gore)
//! - dvoklik / Enter na pesmu ili CUE → dodaj u listu
//! - dvoklik / Enter na stavku višestruke selekcije → dodaj SVE izabrane
//!   (folderi se dodaju rekurzivno)
//! - dvoklik / Enter na sliku → postavi kao omot
//! - Ctrl/Shift+klik menjaju selekciju, Ctrl+A bira sve
//!
//! Prvi klik dvoklika u ListView-u svede višestruku selekciju na jednu
//! stavku pre aktivacije. Zato gesture reda (samo posmatra, ne claim-uje)
//! pri pritisku na stavku višestruke selekcije zapamti izabrane putanje, a
//! aktivacija u double-click vremenu koristi zapamćen skup.
//!
//! Sve ostale operacije su `gio` akcije u grupi `fb` (instalirana na
//! ScrolledWindow-u): kontekst meni i prečice pozivaju ISTE akcije.
//! Clipboard je SISTEMSKI (isti format kao Nautilus, `x-special/gnome-copied-files`).
//!
//! | Akcija          | Prečica                                 |
//! |-----------------|-----------------------------------------|
//! | Open / Add      | dvoklik / Enter                         |
//! | Cut/Copy/Paste  | Ctrl+X / Ctrl+C / Ctrl+V                |
//! | Select all      | Ctrl+A (ugrađeno u ListView)            |
//! | Rename          | F2 (samo jedna stavka)                  |
//! | New Folder      | Ctrl+Shift+N                            |
//! | Copy Path       | Ctrl+Shift+C                            |
//! | Move to Trash   | Delete                                  |
//! | Delete (trajno) | Shift+Delete (uz potvrdu)               |
//! | Parent folder   | Backspace / Alt+Up                      |
//! | Escape          | poništi selekciju više stavki, inače gore |
//! | Refresh         | F5 / Ctrl+R                             |
//! | Kontekst meni   | Menu / Shift+F10                        |

use gtk::prelude::*;
use gtk::{gdk, gio, glib, Label, ListScrollFlags, PolicyType, PopoverMenu, ScrolledWindow};
use libadwaita as adw;
use libadwaita::prelude::*;
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use super::file_entry::FileEntry;
use super::file_types::{natural_cmp, FileKind};

const PARENT_NAME: &str = "..";
const RELOAD_DEBOUNCE: Duration = Duration::from_millis(300);
/// Format koji koriste Nautilus i ostali GNOME file manager-i (prvi red copy/cut)
const GNOME_COPIED_FILES: &str = "x-special/gnome-copied-files";
/// Folderi koje pravi konverzija — prikazuju se prigušeno
const DIMMED_DIRS: &[&str] = &["Original", "Converted"];
/// Pretraga: najviše rezultata (veći broj → "500+ results").
const SEARCH_MAX: usize = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClipOp {
    Copy,
    Cut,
}

/// Šta je OVA aplikacija stavila u sistemski clipboard (za prigušene "cut"
/// stavke i brz paste bez čitanja clipboard-a)
#[derive(Clone, Debug)]
struct Clip {
    paths: Vec<PathBuf>,
    op: ClipOp,
}

/// Rezultat paste-a jedne stavke
#[derive(Debug)]
pub(crate) enum PasteResult {
    Done(String),
    Skipped(String, &'static str),
    Failed(String, String),
}

/// Živ red liste (widget se reciklira): oznaka "već u listi" + putanja koju
/// red trenutno prikazuje — da `set_loaded` osveži oznake bez rebind-a liste
/// (items_changed bi poništio selekciju).
struct RowRef {
    mark: glib::WeakRef<gtk::Image>,
    path: Rc<RefCell<PathBuf>>,
}

type PathsCallback = Box<dyn Fn(Vec<PathBuf>)>;
type PathCallback = Box<dyn Fn(PathBuf)>;

pub struct FileBrowser {
    /// Widget koji se ubacuje u Files tab
    pub widget: ScrolledWindow,
    current_path: RefCell<PathBuf>,
    list_store: gio::ListStore,
    selection: gtk::MultiSelection,
    list_view: gtk::ListView,
    breadcrumb: Label,
    /// Trenutno otvoren kontekst meni (novi pri svakom otvaranju)
    menu: RefCell<Option<PopoverMenu>>,
    actions: gio::SimpleActionGroup,
    clip: RefCell<Option<Clip>>,
    monitor: RefCell<Option<gio::FileMonitor>>,
    reload_version: Cell<u32>,
    /// Desni klik je pogodio red (postavlja gesture reda, čita gesture liste)
    row_hit: Cell<bool>,
    /// Višestruka selekcija u trenutku pritiska na jednu od njenih stavki
    /// (dvoklik na nju dodaje sve — vidi opis modula)
    multi_press: RefCell<Option<(Vec<PathBuf>, Instant)>>,
    /// Ctrl + dvoklik je upravo poslao stavku u listu — aktivacija koja sledi
    /// (ListView dvoklik) ne sme još i da otvori folder.
    ctrl_added: Cell<Option<Instant>>,
    /// Fajlovi koji su već u listi (oznaka ✓)
    loaded: RefCell<HashSet<PathBuf>>,
    rows: RefCell<Vec<RowRef>>,
    toast_overlay: adw::ToastOverlay,
    window: glib::WeakRef<gtk::Window>,
    on_navigated: RefCell<Vec<Box<dyn Fn(&Path)>>>,
    on_add: RefCell<Option<PathsCallback>>,
    on_cover: RefCell<Option<PathCallback>>,
    /// Pretraga (kao Nautilus): zaglavlje "path" ↔ "search", polje i broj rezultata.
    header_stack: gtk::Stack,
    search_entry: gtk::SearchEntry,
    search_status: Label,
    /// Upit čiji se rezultati prikazuju (`None` = običan prikaz foldera).
    search_query: RefCell<Option<String>>,
    /// Generacija pretrage — stara pretraga (thread) prekida rad, rezultat se odbacuje.
    search_gen: std::sync::Arc<std::sync::atomic::AtomicU32>,
}

impl std::fmt::Debug for FileBrowser {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileBrowser")
            .field("current_path", &self.current_path.borrow())
            .finish_non_exhaustive()
    }
}

impl FileBrowser {
    pub fn new(
        window: &impl IsA<gtk::Window>,
        toast_overlay: &adw::ToastOverlay,
        header: &super::files_tab::BrowserHeader,
        start: Option<PathBuf>,
    ) -> Rc<Self> {
        let list_store = gio::ListStore::new::<FileEntry>();
        let selection = gtk::MultiSelection::new(Some(list_store.clone()));

        let list_view = gtk::ListView::new(Some(selection.clone()), None::<gtk::ListItemFactory>);
        list_view.add_css_class("file-browser");
        list_view.set_show_separators(false);

        let scroll = ScrolledWindow::new();
        scroll.set_policy(PolicyType::Never, PolicyType::Automatic);
        scroll.set_vexpand(true);
        scroll.set_child(Some(&list_view));

        let window: &gtk::Window = window.upcast_ref();
        let browser = Rc::new(Self {
            widget: scroll,
            current_path: RefCell::new(PathBuf::new()),
            list_store,
            selection,
            list_view,
            breadcrumb: header.breadcrumb.clone(),
            menu: RefCell::new(None),
            actions: gio::SimpleActionGroup::new(),
            clip: RefCell::new(None),
            monitor: RefCell::new(None),
            reload_version: Cell::new(0),
            row_hit: Cell::new(false),
            multi_press: RefCell::new(None),
            ctrl_added: Cell::new(None),
            loaded: RefCell::new(HashSet::new()),
            rows: RefCell::new(Vec::new()),
            toast_overlay: toast_overlay.clone(),
            window: window.downgrade(),
            on_navigated: RefCell::new(Vec::new()),
            on_add: RefCell::new(None),
            on_cover: RefCell::new(None),
            header_stack: header.stack.clone(),
            search_entry: header.search_entry.clone(),
            search_status: header.search_status.clone(),
            search_query: RefCell::new(None),
            search_gen: Default::default(),
        });

        browser.list_view.set_factory(Some(&build_factory(Rc::downgrade(&browser))));
        browser.setup_actions();
        browser.setup_shortcuts();
        browser.setup_activation();
        browser.setup_context_menu();
        browser.setup_system_clipboard();
        browser.setup_search();

        let start = start.filter(|p| p.is_dir()).unwrap_or_else(default_path);
        browser.navigate(&start, None);
        browser
    }

    // ── Veza sa prozorom ───────────────────────────────────────────────────

    /// Pesme / CUE / folderi koje treba dodati u listu
    pub fn connect_add(&self, f: impl Fn(Vec<PathBuf>) + 'static) {
        *self.on_add.borrow_mut() = Some(Box::new(f));
    }

    /// Slika izabrana za omot (dvoklik / Enter / meni)
    pub fn connect_cover(&self, f: impl Fn(PathBuf) + 'static) {
        *self.on_cover.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_navigated(&self, f: impl Fn(&Path) + 'static) {
        self.on_navigated.borrow_mut().push(Box::new(f));
    }

    pub fn current_path(&self) -> PathBuf {
        self.current_path.borrow().clone()
    }

    /// Fajlovi koji su trenutno u listi — dobijaju oznaku ✓
    pub fn set_loaded(&self, paths: HashSet<PathBuf>) {
        *self.loaded.borrow_mut() = paths;
        let loaded = self.loaded.borrow();
        self.rows.borrow_mut().retain(|r| match r.mark.upgrade() {
            Some(mark) => {
                mark.set_visible(loaded.contains(&*r.path.borrow()));
                true
            }
            None => false,
        });
    }

    fn emit_add(&self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        if let Some(f) = self.on_add.borrow().as_ref() {
            f(paths);
        }
    }

    fn emit_cover(&self, path: PathBuf) {
        if let Some(f) = self.on_cover.borrow().as_ref() {
            f(path);
        }
    }

    // ── Navigacija ─────────────────────────────────────────────────────────

    /// Otvori folder; `select` = ime stavke koju treba izabrati (npr. folder iz
    /// kog smo izašli). Ako folder ne može da se pročita, ostaje se gde jesmo.
    pub fn navigate(self: &Rc<Self>, path: &Path, select: Option<&str>) {
        let items = match read_entries(path) {
            Ok(items) => items,
            Err(e) => {
                self.toast(&format!("Can't open “{}”: {}", display_name(path), short_io_error(&e)));
                return;
            }
        };

        let had_focus = self.list_has_focus() || self.search_entry.has_focus();
        self.leave_search_mode();
        *self.current_path.borrow_mut() = path.to_path_buf();
        for f in self.on_navigated.borrow().iter() {
            f(path);
        }
        self.set_items(&items);
        self.update_breadcrumb();
        self.start_monitor();

        self.selection.unselect_all();
        let target = select.and_then(|name| self.position_of(name));
        let focus = if had_focus { ListScrollFlags::FOCUS } else { ListScrollFlags::NONE };
        match target {
            Some(pos) => self.list_view.scroll_to(pos, ListScrollFlags::SELECT | focus, None),
            None if self.list_store.n_items() > 0 => self.list_view.scroll_to(0, focus, None),
            None => {}
        }
        self.update_actions();
    }

    /// Prikaži fajl u Files tabu: otvori njegov folder, izaberi ga i prebaci
    /// sidebar na Files tab
    #[allow(dead_code)]
    pub fn reveal(self: &Rc<Self>, file: &Path) {
        let Some(dir) = file.parent() else { return };
        let name = file.file_name().map(|n| n.to_string_lossy().to_string());
        if *self.current_path.borrow() == dir {
            if let Some(name) = name.as_deref() {
                self.reload();
                self.select_name(name);
            }
        } else {
            self.navigate(dir, name.as_deref());
        }
        if let Some(stack) = self.widget.ancestor(adw::ViewStack::static_type()).and_downcast::<adw::ViewStack>() {
            stack.set_visible_child_name("files");
        }
    }

    pub(crate) fn toast_message(&self, text: &str, long: bool) {
        if long {
            self.toast(text)
        } else {
            self.toast_short(text)
        }
    }

    pub fn go_up(self: &Rc<Self>) {
        let current = self.current_path.borrow().clone();
        if let Some(parent) = current.parent() {
            let came_from = current.file_name().map(|n| n.to_string_lossy().to_string());
            self.navigate(parent, came_from.as_deref());
        }
    }

    /// Ponovo učitaj trenutni folder, zadrži selekciju i poziciju scroll-a.
    /// Ako je folder u međuvremenu obrisan / odmontiran, pređi na prvi postojeći roditelj.
    pub fn reload(self: &Rc<Self>) {
        // Pretraga u toku: ponovi je (fajl obrisan / preimenovan / dodat).
        // (Upit se kopira pre `if let` — pozajmica u uslovu bi trajala kroz ceo blok,
        // a `run_search` upisuje upit: panic "RefCell already borrowed".)
        let query = self.search_query.borrow().clone();
        if let Some(q) = query {
            self.run_search(q);
            return;
        }
        let path = self.current_path.borrow().clone();
        let items = match read_entries(&path) {
            Ok(items) => items,
            Err(_) => {
                if let Some(existing) = path.ancestors().skip(1).find(|p| p.is_dir()) {
                    self.navigate(existing, None);
                }
                return;
            }
        };

        let selected: Vec<String> = self.selected_entries().iter().map(|e| e.full_path()).collect();
        self.apply_diff(&items);

        // Stavke koje su zamenjene (promenjena veličina) gube selekciju — vrati je
        for path in &selected {
            if let Some(pos) = self.position_of_path(Path::new(path)) {
                if !self.selection.is_selected(pos) {
                    self.selection.select_item(pos, false);
                }
            }
        }
        self.update_actions();
    }

    /// Uskladi listu sa novim sadržajem foldera izmenom samo onoga što se
    /// promenilo (fokus, selekcija i scroll ostaju — bez treptanja posle
    /// konverzije, paste-a ili brisanja).
    fn apply_diff(&self, new: &[FileEntry]) {
        use std::collections::HashMap;
        let index: HashMap<String, usize> = new.iter().enumerate().map(|(i, e)| (e.full_path(), i)).collect();

        let mut i = 0u32;
        let mut j = 0usize;
        while j < new.len() {
            if let Some(old) = self.entry_at(i) {
                let key = old.full_path();
                if key == new[j].full_path() {
                    if !same_entry(&old, &new[j]) {
                        self.list_store.splice(i, 1, &[new[j].clone()]);
                    }
                    i += 1;
                    j += 1;
                    continue;
                }
                match index.get(&key) {
                    // Nema ga više, ili je već obrađen — ukloni
                    None => {
                        self.list_store.remove(i);
                        continue;
                    }
                    Some(&k) if k < j => {
                        self.list_store.remove(i);
                        continue;
                    }
                    // Dolazi kasnije — nova stavka ide ispred
                    Some(_) => {}
                }
            }
            self.list_store.insert(i, &new[j]);
            i += 1;
            j += 1;
        }
        let n = self.list_store.n_items();
        if n > i {
            self.list_store.splice(i, n - i, &[] as &[glib::Object]);
        }
    }

    fn schedule_reload(self: &Rc<Self>) {
        let version = self.reload_version.get().wrapping_add(1);
        self.reload_version.set(version);
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(RELOAD_DEBOUNCE, move || {
            if let Some(b) = weak.upgrade() {
                if b.reload_version.get() == version {
                    b.reload();
                }
            }
        });
    }

    fn set_items(&self, items: &[FileEntry]) {
        let objects: Vec<glib::Object> = items.iter().map(|e| e.clone().upcast()).collect();
        self.list_store.splice(0, self.list_store.n_items(), &objects);
    }

    fn update_breadcrumb(&self) {
        let path = self.current_path.borrow();
        let display = match dirs::home_dir().and_then(|home| path.strip_prefix(&home).ok().map(PathBuf::from)) {
            Some(rel) if rel.as_os_str().is_empty() => "Home".to_string(),
            Some(rel) => format!("Home › {}", rel.display().to_string().replace('/', " › ")),
            None => path.display().to_string(),
        };
        self.breadcrumb.set_text(&display);
        self.breadcrumb.set_tooltip_text(Some(&path.display().to_string()));
    }

    /// Prati izmene u folderu (Nautilus, konverzija, ...) — osvežavanje sa debounce-om
    fn start_monitor(self: &Rc<Self>) {
        if let Some(old) = self.monitor.borrow_mut().take() {
            old.cancel();
        }
        let dir = gio::File::for_path(&*self.current_path.borrow());
        match dir.monitor_directory(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE) {
            Ok(monitor) => {
                let weak = Rc::downgrade(self);
                monitor.connect_changed(move |_, _, _, event| {
                    use gio::FileMonitorEvent as E;
                    if matches!(
                        event,
                        E::Created | E::Deleted | E::Renamed | E::MovedIn | E::MovedOut | E::ChangesDoneHint
                    ) {
                        if let Some(b) = weak.upgrade() {
                            b.schedule_reload();
                        }
                    }
                });
                *self.monitor.borrow_mut() = Some(monitor);
            }
            Err(e) => eprintln!("File monitor setup failed: {}", e),
        }
    }

    // ── Pretraga (kao Nautilus) ────────────────────────────────────────────
    //
    // Kucanje u exploreru otvara polje za pretragu umesto putanje i traži u
    // trenutnom folderu i svim podfolderima (ime sadrži sve reči upita, bez obzira
    // na velika slova i dijakritike). Rezultati u istoj listi, sa folderom ispod
    // imena; sve radnje (dvoklik, prevlačenje, meni) rade kao inače. Esc / prazan
    // upit / otvaranje foldera → nazad na folder.

    fn setup_search(self: &Rc<Self>) {
        // Slovo / broj u exploreru (bez Ctrl/Alt) → pretraga. Bubble faza: prečice
        // liste (Backspace, F2, Delete…) imaju prednost.
        let keys = gtk::EventControllerKey::new();
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, state| {
            let Some(b) = weak.upgrade() else { return glib::Propagation::Proceed };
            let mods = gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK | gdk::ModifierType::SUPER_MASK;
            if state.intersects(mods) {
                return glib::Propagation::Proceed;
            }
            let Some(ch) = key.to_unicode() else { return glib::Propagation::Proceed };
            if ch.is_control() || (ch == ' ' && !b.searching()) {
                return glib::Propagation::Proceed;
            }
            b.type_into_search(ch);
            glib::Propagation::Stop
        });
        self.widget.add_controller(keys);

        let weak = Rc::downgrade(self);
        self.search_entry.connect_search_changed(move |_| {
            if let Some(b) = weak.upgrade() {
                b.on_search_changed();
            }
        });
        let weak = Rc::downgrade(self);
        self.search_entry.connect_stop_search(move |_| {
            if let Some(b) = weak.upgrade() {
                b.end_search();
            }
        });
        // Enter / ↓ u polju → prvi rezultat.
        let weak = Rc::downgrade(self);
        self.search_entry.connect_activate(move |_| {
            if let Some(b) = weak.upgrade() {
                b.focus_first_result();
            }
        });
        let down = gtk::EventControllerKey::new();
        let weak = Rc::downgrade(self);
        down.connect_key_pressed(move |_, key, _, _| {
            if key == gdk::Key::Down {
                if let Some(b) = weak.upgrade() {
                    b.focus_first_result();
                    return glib::Propagation::Stop;
                }
            }
            glib::Propagation::Proceed
        });
        self.search_entry.add_controller(down);
    }

    /// Pretraga je otvorena (polje umesto putanje).
    fn searching(&self) -> bool {
        self.header_stack.visible_child_name().as_deref() == Some("search")
    }

    /// Znak otkucan u exploreru: otvori pretragu (ako nije) i dopiši ga.
    fn type_into_search(&self, ch: char) {
        if !self.searching() {
            let folder = display_name(&self.current_path.borrow());
            self.search_entry.set_placeholder_text(Some(&format!("Search in {folder}")));
            self.search_entry.set_text("");
            self.header_stack.set_visible_child_name("search");
        }
        let mut t = self.search_entry.text().to_string();
        t.push(ch);
        self.search_entry.grab_focus();
        self.search_entry.set_text(&t);
        self.search_entry.set_position(-1);
    }

    fn on_search_changed(self: &Rc<Self>) {
        if !self.searching() {
            return;
        }
        let q = self.search_entry.text().trim().to_string();
        if q.is_empty() {
            // Prazan upit: polje ostaje, prikazuje se folder.
            self.search_gen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.search_query.replace(None);
            self.search_status.set_text("");
            self.reload();
        } else {
            self.run_search(q);
        }
    }

    /// Esc: zatvori pretragu, vrati folder, fokus na listu.
    fn end_search(self: &Rc<Self>) {
        if !self.searching() {
            return;
        }
        let path = self.current_path.borrow().clone();
        self.navigate(&path, None);
        self.list_view.grab_focus();
    }

    /// Pretraga se zatvara bez učitavanja (navigacija sama učitava folder).
    fn leave_search_mode(&self) {
        self.search_gen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.search_query.replace(None);
        if self.searching() {
            // Prvo prebaci zaglavlje — `search-changed` od praznjenja se tada ignoriše.
            self.header_stack.set_visible_child_name("path");
            self.search_entry.set_text("");
            self.search_status.set_text("");
        }
    }

    /// Prvi rezultat izabran i fokus na listi (dalje ↑/↓/Enter rade u listi). Samo
    /// `scroll_to(FOCUS)` NE pomera fokus iz polja za pretragu — fokus je ostajao u
    /// polju, pa je svaki sledeći ↓ / Enter ponovo birao prvi rezultat.
    fn focus_first_result(&self) {
        if self.list_store.n_items() > 0 {
            self.list_view.scroll_to(0, ListScrollFlags::SELECT | ListScrollFlags::FOCUS, None);
            self.list_view.grab_focus();
        }
    }

    /// Pretraži trenutni folder i podfoldere u pozadini; rezultat zamenjuje listu.
    fn run_search(self: &Rc<Self>, query: String) {
        use std::sync::atomic::Ordering;
        let gen = self.search_gen.fetch_add(1, Ordering::SeqCst) + 1;
        self.search_query.replace(Some(query.clone()));
        self.search_status.set_text("Searching…");
        let root = self.current_path.borrow().clone();
        let current = self.search_gen.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let alive = || current.load(Ordering::SeqCst) == gen;
            let _ = tx.send(search_tree(&root, &query, &alive));
        });
        let weak = Rc::downgrade(self);
        glib::timeout_add_local(Duration::from_millis(40), move || match rx.try_recv() {
            Ok(result) => {
                if let Some(b) = weak.upgrade() {
                    if b.search_gen.load(Ordering::SeqCst) == gen {
                        b.show_results(result);
                    }
                }
                glib::ControlFlow::Break
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
            Err(_) => glib::ControlFlow::Break,
        });
    }

    fn show_results(&self, (hits, truncated): (Vec<SearchHit>, bool)) {
        let items: Vec<FileEntry> = hits
            .iter()
            .map(|h| {
                let e = FileEntry::new(
                    if h.is_dir { folder_icon(&h.path) } else { h.kind.icon_name() },
                    &h.name,
                    &h.path.to_string_lossy(),
                    &h.size.map(format_size).unwrap_or_default(),
                    h.is_dir,
                    h.kind,
                    h.dimmed,
                );
                e.set_location(&h.location);
                e
            })
            .collect();
        // Isti rezultati (ponovljena pretraga posle promene na disku) → lista se ne
        // dira: izbor, fokus i skrol ostaju.
        let same = items.len() as u32 == self.list_store.n_items()
            && items.iter().enumerate().all(|(i, e)| {
                self.entry_at(i as u32).is_some_and(|o| {
                    o.full_path() == e.full_path() && same_entry(&o, e) && o.location() == e.location()
                })
            });
        if !same {
            // Novi upit → vrh liste; ponovljena pretraga → izbor ostaje na istim fajlovima.
            let selected: Vec<String> = self.selected_entries().iter().map(|e| e.full_path()).collect();
            let had_focus = self.list_has_focus();
            self.set_items(&items);
            self.selection.unselect_all();
            let mut first_selected = None;
            for path in &selected {
                if let Some(pos) = self.position_of_path(Path::new(path)) {
                    self.selection.select_item(pos, false);
                    first_selected.get_or_insert(pos);
                }
            }
            let focus = if had_focus { ListScrollFlags::FOCUS } else { ListScrollFlags::NONE };
            match first_selected {
                Some(pos) => self.list_view.scroll_to(pos, focus, None),
                None if !items.is_empty() => self.list_view.scroll_to(0, focus, None),
                None => {}
            }
        }
        self.search_status.set_text(&match items.len() {
            0 => "No results".to_string(),
            1 => "1 result".to_string(),
            n if truncated => format!("{n}+ results"),
            n => format!("{n} results"),
        });
        self.update_actions();
    }

    // ── Selekcija ──────────────────────────────────────────────────────────

    fn entry_at(&self, pos: u32) -> Option<FileEntry> {
        self.list_store.item(pos).and_downcast::<FileEntry>()
    }

    fn selected_positions(&self) -> Vec<u32> {
        (0..self.list_store.n_items()).filter(|&i| self.selection.is_selected(i)).collect()
    }

    /// Izabrani fajlovi/folderi — ".." se ne računa
    fn selected_entries(&self) -> Vec<FileEntry> {
        self.selected_positions()
            .into_iter()
            .filter_map(|i| self.entry_at(i))
            .filter(|e| e.filename() != PARENT_NAME)
            .collect()
    }

    fn selected_paths(&self) -> Vec<PathBuf> {
        self.selected_entries().iter().map(|e| PathBuf::from(e.full_path())).collect()
    }

    /// Izabrane stavke koje mogu u listu: pesme, CUE i folderi (rekurzivno)
    fn selected_addable(&self) -> Vec<PathBuf> {
        self.selected_entries()
            .iter()
            .filter(|e| e.is_directory() || e.kind().is_addable())
            .map(|e| PathBuf::from(e.full_path()))
            .collect()
    }

    /// Tačno jedna izabrana stavka (uključujući ".." — za Open)
    fn single_selected(&self) -> Option<FileEntry> {
        match self.selected_positions().as_slice() {
            [pos] => self.entry_at(*pos),
            _ => None,
        }
    }

    fn position_of(&self, name: &str) -> Option<u32> {
        (0..self.list_store.n_items()).find(|&i| self.entry_at(i).is_some_and(|e| e.filename() == name))
    }

    fn position_of_path(&self, path: &Path) -> Option<u32> {
        (0..self.list_store.n_items()).find(|&i| self.entry_at(i).is_some_and(|e| Path::new(&e.full_path()) == path))
    }

    fn select_name(&self, name: &str) {
        if let Some(pos) = self.position_of(name) {
            self.list_view.scroll_to(pos, ListScrollFlags::SELECT, None);
        }
    }

    /// Izaberi tačno ove stavke (ostale poništi) i prikaži prvu
    fn select_names(&self, names: &[String], focus: bool) {
        let n = self.list_store.n_items();
        let selected = gtk::Bitset::new_empty();
        let mut first = None;
        for name in names {
            if let Some(pos) = self.position_of(name) {
                selected.add(pos);
                first = Some(first.map_or(pos, |f: u32| f.min(pos)));
            }
        }
        self.selection.set_selection(&selected, &gtk::Bitset::new_range(0, n));
        if let Some(pos) = first {
            let flags = if focus { ListScrollFlags::FOCUS } else { ListScrollFlags::NONE };
            self.list_view.scroll_to(pos, flags, None);
        }
    }

    fn list_has_focus(&self) -> bool {
        self.list_view
            .root()
            .and_then(|r| r.focus())
            .is_some_and(|w| w == *self.list_view.upcast_ref::<gtk::Widget>() || w.is_ancestor(&self.list_view))
    }

    /// Ponovo nacrtaj red (npr. "cut" stavka je prigušena)
    fn rebind_path(&self, path: &Path) {
        if let Some(pos) = self.position_of_path(path) {
            self.list_store.items_changed(pos, 1, 1);
        }
    }

    // ── Akcije ─────────────────────────────────────────────────────────────

    fn setup_actions(self: &Rc<Self>) {
        let add = |name: &str, f: fn(&Rc<FileBrowser>)| {
            let action = gio::SimpleAction::new(name, None);
            let weak = Rc::downgrade(self);
            action.connect_activate(move |_, _| {
                if let Some(b) = weak.upgrade() {
                    f(&b);
                }
            });
            self.actions.add_action(&action);
        };

        add("open", |b| {
            if let Some(entry) = b.single_selected() {
                b.open_entry(&entry);
            }
        });
        add("add-selected", |b| b.emit_add(b.selected_addable()));
        // Ctrl+Enter: izabrano ide u listu (folder = ceo album) umesto otvaranja.
        add("send-selected", |b| {
            let selected = b.selected_entries();
            match selected.as_slice() {
                [] => {}
                [one] => b.add_entry(one),
                _ => b.emit_add(b.selected_addable()),
            }
        });
        add("cut", |b| b.set_clipboard(ClipOp::Cut));
        add("copy", |b| b.set_clipboard(ClipOp::Copy));
        add("paste", |b| b.paste());
        add("rename", |b| b.rename_selected());
        add("new-folder", |b| b.new_folder());
        add("copy-path", |b| b.copy_path());
        add("show-in-files", |b| b.show_in_files());
        add("trash", |b| b.trash_selected());
        add("delete", |b| b.delete_selected_permanently());
        add("go-up", |b| {
            // Pretraga: Backspace u rezultatima briše poslednji znak upita.
            if b.searching() {
                let mut t = b.search_entry.text().to_string();
                t.pop();
                b.search_entry.grab_focus();
                b.search_entry.set_text(&t);
                b.search_entry.set_position(-1);
            } else {
                b.go_up();
            }
        });
        add("escape", |b| {
            if b.searching() {
                b.end_search();
            } else if b.selected_positions().len() > 1 {
                b.selection.unselect_all();
            } else {
                b.go_up();
            }
        });
        add("refresh", |b| b.reload());
        add("menu", |b| b.popup_menu_for_keyboard());

        self.widget.insert_action_group("fb", Some(&self.actions));

        let weak = Rc::downgrade(self);
        self.selection.connect_selection_changed(move |_, _, _| {
            if let Some(b) = weak.upgrade() {
                b.update_actions();
            }
        });
    }

    fn set_enabled(&self, name: &str, enabled: bool) {
        if let Some(action) = self.actions.lookup_action(name).and_downcast::<gio::SimpleAction>() {
            action.set_enabled(enabled);
        }
    }

    fn update_actions(&self) {
        let count = self.selected_entries().len();
        let openable = self.single_selected().as_ref().is_some_and(|e| open_label(e).is_some());

        self.set_enabled("open", openable);
        self.set_enabled("add-selected", !self.selected_addable().is_empty());
        for name in ["cut", "copy", "trash", "delete"] {
            self.set_enabled(name, count > 0);
        }
        self.set_enabled("rename", count == 1);
        self.set_enabled("paste", clipboard_has_files(&self.system_clipboard()));
        self.set_enabled("go-up", self.current_path.borrow().parent().is_some());
    }

    fn setup_shortcuts(self: &Rc<Self>) {
        let controller = gtk::ShortcutController::new();
        let bindings: &[(&str, &str)] = &[
            ("<Control>c", "fb.copy"),
            ("<Control>x", "fb.cut"),
            ("<Control>v", "fb.paste"),
            ("F2", "fb.rename"),
            ("<Control><Shift>n", "fb.new-folder"),
            ("<Control><Shift>c", "fb.copy-path"),
            ("Delete|KP_Delete", "fb.trash"),
            ("<Shift>Delete|<Shift>KP_Delete", "fb.delete"),
            ("BackSpace|<Alt>Up", "fb.go-up"),
            ("Escape", "fb.escape"),
            // ListView aktivira stavku samo na Enter BEZ modifikatora — Ctrl+Enter nikad
            // nije stizao do `ctrl_held()` u `setup_activation` (nije radio).
            ("<Control>Return|<Control>KP_Enter|<Control>ISO_Enter", "fb.send-selected"),
            ("F5|<Control>r", "fb.refresh"),
            ("Menu|<Shift>F10", "fb.menu"),
        ];
        for (trigger, action) in bindings {
            if let Some(trigger) = gtk::ShortcutTrigger::parse_string(trigger) {
                let shortcut = gtk::Shortcut::new(Some(trigger), Some(gtk::NamedAction::new(action)));
                controller.add_shortcut(shortcut);
            }
        }
        self.list_view.add_controller(controller);
    }

    /// Dvoklik / Enter. Na stavci višestruke selekcije → dodaj sve izabrane.
    fn setup_activation(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.list_view.connect_activate(move |_, position| {
            let Some(b) = weak.upgrade() else { return };
            let Some(entry) = b.entry_at(position) else { return };

            // Ctrl + dvoklik je već obrađen u handleru pritiska.
            if b.ctrl_added.take().is_some_and(|t| t.elapsed() < Duration::from_millis(600)) {
                return;
            }
            // Ctrl + Enter: pošalji u listu (folder = ceo album) umesto otvaranja.
            if b.ctrl_held() {
                if b.selection.is_selected(position) && b.selected_entries().len() > 1 {
                    b.emit_add(b.selected_addable());
                } else {
                    b.add_entry(&entry);
                }
                return;
            }

            // Dvoklik: selekcija zapamćena pri prvom pritisku
            if let Some(paths) = b.take_multi_press(Path::new(&entry.full_path())) {
                b.restore_selection(&paths);
                let addable = paths
                    .into_iter()
                    .filter(|p| p.is_dir() || FileKind::of(p).is_addable())
                    .collect();
                b.emit_add(addable);
                return;
            }
            // Enter: selekcija je netaknuta
            if b.selection.is_selected(position) && b.selected_entries().len() > 1 {
                b.emit_add(b.selected_addable());
            } else {
                b.open_entry(&entry);
            }
        });
    }

    /// Pritisak (bez Ctrl/Shift) na stavku višestruke selekcije — zapamti skup
    fn note_press(&self, pos: u32) {
        let multi = self.selection.is_selected(pos) && self.selected_entries().len() > 1;
        *self.multi_press.borrow_mut() = multi.then(|| (self.selected_paths(), Instant::now()));
    }

    /// Zapamćen skup, ako je svež i sadrži aktiviranu stavku
    fn take_multi_press(&self, activated: &Path) -> Option<Vec<PathBuf>> {
        let (paths, at) = self.multi_press.borrow_mut().take()?;
        let ms = gtk::Settings::default().map(|s| s.gtk_double_click_time()).unwrap_or(400);
        let fresh = at.elapsed() < Duration::from_millis(ms.max(0) as u64 + 200);
        (fresh && paths.iter().any(|p| p == activated)).then_some(paths)
    }

    /// Vrati selekciju koju je prvi klik dvoklika sveo na jednu stavku
    fn restore_selection(&self, paths: &[PathBuf]) {
        let selected = gtk::Bitset::new_empty();
        for p in paths {
            if let Some(pos) = self.position_of_path(p) {
                selected.add(pos);
            }
        }
        let n = self.list_store.n_items();
        self.selection.set_selection(&selected, &gtk::Bitset::new_range(0, n));
    }

    /// Da li je Ctrl trenutno pritisnut (za Ctrl + Enter).
    fn ctrl_held(&self) -> bool {
        self.list_view
            .display()
            .default_seat()
            .and_then(|seat| seat.keyboard())
            .is_some_and(|kb| kb.modifier_state().contains(gdk::ModifierType::CONTROL_MASK))
    }

    /// Ctrl + dvoklik / Ctrl + Enter: folder → ceo album u listu (umesto otvaranja);
    /// pesma / CUE → u listu; slika → omot.
    fn add_entry(self: &Rc<Self>, entry: &FileEntry) {
        if entry.filename() == PARENT_NAME {
            return;
        }
        let path = PathBuf::from(entry.full_path());
        if entry.is_directory() {
            self.emit_add(vec![path]);
        } else {
            self.open_entry(entry);
        }
    }

    /// Folder → otvori; pesma / CUE → dodaj u listu; slika → omot
    fn open_entry(self: &Rc<Self>, entry: &FileEntry) {
        let path = PathBuf::from(entry.full_path());

        if entry.filename() == PARENT_NAME {
            self.go_up();
            return;
        }
        if entry.is_directory() {
            self.navigate(&path, None);
            return;
        }
        match entry.kind() {
            FileKind::Audio | FileKind::Cue => self.emit_add(vec![path]),
            FileKind::Image => self.emit_cover(path),
            FileKind::Other => self.toast(&format!("“{}” can't be opened here", entry.filename())),
        }
    }

    // ── Clipboard (sistemski, kompatibilan sa Nautilusom) ─────────────────

    fn system_clipboard(&self) -> gdk::Clipboard {
        self.list_view.clipboard()
    }

    fn setup_system_clipboard(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.system_clipboard().connect_changed(move |cb| {
            let Some(b) = weak.upgrade() else { return };
            // Neko drugi je preuzeo clipboard — naše "cut" stavke više nisu isečene
            if !cb.is_local() {
                b.forget_clip();
            }
            b.update_actions();
        });
    }

    fn forget_clip(&self) {
        let old = self.clip.replace(None);
        for path in old.iter().flat_map(|c| c.paths.iter()) {
            self.rebind_path(path);
        }
    }

    fn set_clipboard(&self, op: ClipOp) {
        let paths = self.selected_paths();
        if paths.is_empty() {
            return;
        }

        self.forget_clip();
        if let Err(e) = self.system_clipboard().set_content(Some(&clipboard_provider(&paths, op))) {
            self.toast(&format!("Couldn't use the clipboard: {}", e));
            return;
        }
        *self.clip.borrow_mut() = Some(Clip { paths: paths.clone(), op });
        for path in &paths {
            self.rebind_path(path);
        }
        self.update_actions();

        let verb = if op == ClipOp::Copy { "Copied" } else { "Cut" };
        self.toast_short(&format!("{} {} — paste with Ctrl+V", verb, items_label(&paths)));
    }

    fn paste(self: &Rc<Self>) {
        // Naš sadržaj: bez čitanja clipboard-a. Tuđi (Nautilus...): async čitanje.
        let cb = self.system_clipboard();
        if cb.is_local() {
            if let Some(clip) = self.clip.borrow().clone() {
                self.paste_paths(clip.paths, clip.op);
                return;
            }
        }
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let content = read_clipboard_files(&cb).await;
            let Some(b) = weak.upgrade() else { return };
            match content {
                Some((paths, op)) if !paths.is_empty() => b.paste_paths(paths, op),
                _ => b.toast_short("Nothing to paste"),
            }
        });
    }

    fn paste_paths(self: &Rc<Self>, sources: Vec<PathBuf>, op: ClipOp) {
        let dest_dir = self.current_path.borrow().clone();

        // Kopiranje albuma traje — poruka dok traje, operacija u pozadini
        let progress = (op == ClipOp::Copy).then(|| {
            let t = adw::Toast::builder()
                .title(glib::markup_escape_text(&format!("Copying {}…", items_label(&sources))))
                .timeout(0)
                .build();
            self.toast_overlay.add_toast(t.clone());
            t
        });

        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let dir = dest_dir.clone();
            let results = gio::spawn_blocking(move || paste_items(&sources, &dir, op))
                .await
                .unwrap_or_else(|_| vec![PasteResult::Failed("items".into(), "operation panicked".into())]);

            if let Some(t) = progress {
                t.dismiss();
            }
            let Some(b) = weak.upgrade() else { return };

            let done: Vec<String> = results
                .iter()
                .filter_map(|r| if let PasteResult::Done(n) = r { Some(n.clone()) } else { None })
                .collect();
            let failed: Vec<(&String, &String)> = results
                .iter()
                .filter_map(|r| if let PasteResult::Failed(n, e) = r { Some((n, e)) } else { None })
                .collect();
            let skipped: Vec<(&String, &&str)> = results
                .iter()
                .filter_map(|r| if let PasteResult::Skipped(n, why) = r { Some((n, why)) } else { None })
                .collect();

            // Posle premeštanja clipboard je prazan (kao u Nautilusu)
            if op == ClipOp::Cut && !done.is_empty() {
                b.forget_clip();
                let _ = b.system_clipboard().set_content(None::<&gdk::ContentProvider>);
            }

            if *b.current_path.borrow() == dest_dir {
                b.reload();
                if !done.is_empty() {
                    b.select_names(&done, true);
                }
            }
            b.update_actions();

            let verb = if op == ClipOp::Copy { "copy" } else { "move" };
            if let Some((name, err)) = failed.first() {
                let more = if failed.len() > 1 { format!(" (and {} more)", failed.len() - 1) } else { String::new() };
                b.toast(&format!("Couldn't {} “{}”: {}{}", verb, name, err, more));
            } else if done.is_empty() {
                if let Some((name, why)) = skipped.first() {
                    b.toast_short(&format!("“{}” {}", name, why));
                }
            } else {
                let verb = if op == ClipOp::Copy { "Copied" } else { "Moved" };
                let what = if done.len() == 1 { format!("“{}”", done[0]) } else { format!("{} items", done.len()) };
                b.toast_short(&format!("{} {}", verb, what));
            }
        });
    }

    // ── Rename / New Folder ───────────────────────────────────────────────

    fn rename_selected(self: &Rc<Self>) {
        let entries = self.selected_entries();
        let [entry] = entries.as_slice() else { return };
        let old_path = PathBuf::from(entry.full_path());
        let old_name = entry.filename();
        let heading = if entry.is_directory() { "Rename Folder" } else { "Rename File" };

        let weak = Rc::downgrade(self);
        let initial = old_name.clone();
        self.name_dialog(heading, "Rename", &initial, !entry.is_directory(), Some(initial.clone()), move |new_name| {
            let Some(b) = weak.upgrade() else { return };
            let new_path = old_path.with_file_name(&new_name);
            // fs::rename bi tiho pregazio postojeći fajl — proveri još jednom
            if new_path.exists() && !same_file_case_change(&old_path, &new_path) {
                b.toast(&format!("“{}” already exists", new_name));
                return;
            }
            match fs::rename(&old_path, &new_path) {
                Ok(()) => {
                    if let Some(c) = b.clip.borrow_mut().as_mut() {
                        for p in c.paths.iter_mut().filter(|p| **p == old_path) {
                            *p = new_path.clone();
                        }
                    }
                    b.reload();
                    b.select_name(&new_name);
                }
                Err(e) => b.toast(&format!("Couldn't rename “{}”: {}", old_name, short_io_error(&e))),
            }
        });
    }

    fn new_folder(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.name_dialog("New Folder", "Create", "New Folder", false, None, move |name| {
            let Some(b) = weak.upgrade() else { return };
            let path = b.current_path.borrow().join(&name);
            match fs::create_dir(&path) {
                Ok(()) => {
                    b.reload();
                    b.select_name(&name);
                }
                Err(e) => b.toast(&format!("Couldn't create “{}”: {}", name, short_io_error(&e))),
            }
        });
    }

    /// Dijalog za unos imena. Dugme je onemogućeno dok ime nije ispravno;
    /// Enter u polju = potvrda. `current` = postojeće ime (rename) — isto ime
    /// nije greška, ali nema šta da se uradi.
    fn name_dialog(
        &self,
        heading: &str,
        ok_label: &str,
        initial: &str,
        select_stem: bool,
        current: Option<String>,
        on_ok: impl Fn(String) + 'static,
    ) {
        let dialog = adw::AlertDialog::new(Some(heading), None);

        let vbox = gtk::Box::new(gtk::Orientation::Vertical, 6);
        let entry = gtk::Entry::new();
        entry.set_text(initial);
        entry.set_activates_default(true);
        entry.set_width_chars(36);
        vbox.append(&entry);

        let error_label = Label::new(None);
        error_label.add_css_class("error");
        error_label.add_css_class("caption");
        error_label.set_wrap(true);
        error_label.set_visible(false);
        vbox.append(&error_label);

        dialog.set_extra_child(Some(&vbox));
        dialog.add_response("cancel", "Cancel");
        dialog.add_response("ok", ok_label);
        dialog.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("ok"));
        dialog.set_close_response("cancel");

        let dir = self.current_path.borrow().clone();
        let validate = {
            let dialog = dialog.clone();
            let error_label = error_label.clone();
            let current = current.clone();
            move |text: &str| {
                let (ok, error) = validate_name(text, current.as_deref(), &dir);
                dialog.set_response_enabled("ok", ok);
                error_label.set_visible(error.is_some());
                error_label.set_text(error.unwrap_or(""));
            }
        };
        validate(initial);
        entry.connect_changed(move |e| validate(&e.text()));

        let entry_for_response = entry.clone();
        dialog.connect_response(Some("ok"), move |_, _| on_ok(entry_for_response.text().to_string()));

        dialog.present(self.window.upgrade().as_ref());

        // Izaberi ime bez ekstenzije (select_region radi sa KARAKTERIMA, ne bajtovima)
        let stem_chars = if select_stem {
            Path::new(initial)
                .file_stem()
                .map(|s| s.to_string_lossy().chars().count() as i32)
                .unwrap_or(-1)
        } else {
            -1
        };
        glib::idle_add_local_once(move || {
            entry.grab_focus();
            entry.select_region(0, stem_chars);
        });
    }

    // ── Brisanje ───────────────────────────────────────────────────────────

    fn trash_selected(self: &Rc<Self>) {
        let paths = self.selected_paths();
        if paths.is_empty() {
            return;
        }
        let first_pos = self.selected_positions().first().copied();
        let weak = Rc::downgrade(self);

        glib::spawn_future_local(async move {
            let label = items_label(&paths);
            let results = gio::spawn_blocking(move || {
                paths
                    .iter()
                    .map(|p| {
                        gio::File::for_path(p)
                            .trash(gio::Cancellable::NONE)
                            .map_err(|e| (display_name(p), e.message().to_string()))
                    })
                    .collect::<Vec<_>>()
            })
            .await
            .unwrap_or_default();
            let Some(b) = weak.upgrade() else { return };

            let errors: Vec<_> = results.into_iter().filter_map(Result::err).collect();
            b.after_removal(first_pos);
            match errors.first() {
                None => b.toast_short(&format!("Moved {} to Trash", label)),
                Some((name, msg)) => b.toast(&format!(
                    "Couldn't move “{}” to Trash: {} — Shift+Delete deletes permanently",
                    name, msg
                )),
            }
        });
    }

    fn delete_selected_permanently(self: &Rc<Self>) {
        let entries = self.selected_entries();
        if entries.is_empty() {
            return;
        }
        let paths: Vec<PathBuf> = entries.iter().map(|e| PathBuf::from(e.full_path())).collect();
        let has_dir = entries.iter().any(|e| e.is_directory());
        let first_pos = self.selected_positions().first().copied();

        let body = match (entries.as_slice(), has_dir) {
            ([e], true) => format!("The folder “{}” and everything in it will be permanently deleted.", e.filename()),
            ([e], false) => format!("“{}” will be permanently deleted.", e.filename()),
            (_, true) => format!(
                "{} items, including folders and everything in them, will be permanently deleted.",
                entries.len()
            ),
            (_, false) => format!("{} items will be permanently deleted.", entries.len()),
        };
        let dialog = adw::AlertDialog::new(Some("Delete Permanently?"), Some(&body));
        dialog.add_response("cancel", "Cancel");
        dialog.add_response("delete", "Delete");
        dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
        // Fokus na Delete: Shift+Delete pa Enter briše; Escape odustaje
        dialog.set_default_response(Some("delete"));
        dialog.set_close_response("cancel");

        let weak = Rc::downgrade(self);
        dialog.connect_response(Some("delete"), move |_, _| {
            let paths = paths.clone();
            let weak = weak.clone();
            glib::spawn_future_local(async move {
                let label = items_label(&paths);
                let results = gio::spawn_blocking(move || {
                    paths
                        .iter()
                        .map(|p| {
                            let r = if fs::symlink_metadata(p).is_ok_and(|m| m.is_dir()) {
                                fs::remove_dir_all(p)
                            } else {
                                fs::remove_file(p)
                            };
                            r.map_err(|e| (display_name(p), short_io_error(&e)))
                        })
                        .collect::<Vec<_>>()
                })
                .await
                .unwrap_or_default();
                let Some(b) = weak.upgrade() else { return };

                let errors: Vec<_> = results.into_iter().filter_map(Result::err).collect();
                b.after_removal(first_pos);
                match errors.first() {
                    None => b.toast_short(&format!("Deleted {}", label)),
                    Some((name, msg)) => b.toast(&format!("Couldn't delete “{}”: {}", name, msg)),
                }
            });
        });
        dialog.present(self.window.upgrade().as_ref());
    }

    /// Posle brisanja izaberi susednu stavku (lakše brisanje više fajlova tastaturom)
    fn after_removal(self: &Rc<Self>, old_pos: Option<u32>) {
        let still_exists = self.clip.borrow().as_ref().is_some_and(|c| c.paths.iter().all(|p| p.exists()));
        if !still_exists {
            self.clip.replace(None);
        }
        self.reload();
        let n = self.list_store.n_items();
        if let (Some(pos), true) = (old_pos, n > 0) {
            let pos = pos.min(n - 1);
            self.list_view.scroll_to(pos, ListScrollFlags::SELECT | ListScrollFlags::FOCUS, None);
        }
        self.update_actions();
    }

    // ── Ostalo ─────────────────────────────────────────────────────────────

    fn copy_path(&self) {
        let mut paths = self.selected_paths();
        if paths.is_empty() {
            paths.push(self.current_path.borrow().clone());
        }
        let text = paths.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>().join("\n");
        self.system_clipboard().set_text(&text);
        self.toast_short(if paths.len() == 1 { "Path copied" } else { "Paths copied" });
    }

    fn show_in_files(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let on_done = move |result: Result<(), glib::Error>| {
            if let (Err(e), Some(b)) = (result, weak.upgrade()) {
                b.toast(&format!("Couldn't open the file manager: {}", e.message()));
            }
        };
        let window = self.window.upgrade();
        match self.selected_paths().first() {
            // Fajl ili folder: otvori roditelja i označi stavku
            Some(path) => {
                let launcher = gtk::FileLauncher::new(Some(&gio::File::for_path(path)));
                launcher.open_containing_folder(window.as_ref(), gio::Cancellable::NONE, on_done);
            }
            // Ništa izabrano: otvori trenutni folder
            None => {
                let launcher = gtk::FileLauncher::new(Some(&gio::File::for_path(&*self.current_path.borrow())));
                launcher.launch(window.as_ref(), gio::Cancellable::NONE, on_done);
            }
        }
    }

    // ── Kontekst meni ─────────────────────────────────────────────────────

    fn build_menu(&self) -> gio::Menu {
        fn item(menu: &gio::Menu, label: &str, action: &str, accel: Option<&str>) {
            let item = gio::MenuItem::new(Some(label), Some(action));
            if let Some(accel) = accel {
                item.set_attribute_value("accel", Some(&accel.to_variant()));
            }
            menu.append_item(&item);
        }

        let menu = gio::Menu::new();

        let count = self.selected_entries().len();
        let open = gio::Menu::new();
        if count > 1 {
            let n = self.selected_addable().len();
            if n > 0 {
                let label = format!("Add {} Item{} to List", n, if n == 1 { "" } else { "s" });
                item(&open, &label, "fb.add-selected", None);
            }
        } else if let Some(entry) = self.single_selected() {
            if let Some(label) = open_label(&entry) {
                item(&open, label, "fb.open", None);
            }
            // Folder: i otvaranje i dodavanje celog foldera
            if entry.is_directory() && entry.filename() != PARENT_NAME {
                item(&open, "Add Folder to List", "fb.add-selected", None);
            }
        }
        if open.n_items() > 0 {
            menu.append_section(None, &open);
        }

        let clipboard = gio::Menu::new();
        item(&clipboard, "Cut", "fb.cut", Some("<Control>x"));
        item(&clipboard, "Copy", "fb.copy", Some("<Control>c"));
        item(&clipboard, "Paste", "fb.paste", Some("<Control>v"));
        menu.append_section(None, &clipboard);

        let file = gio::Menu::new();
        item(&file, "Rename…", "fb.rename", Some("F2"));
        item(&file, "New Folder…", "fb.new-folder", Some("<Control><Shift>n"));
        menu.append_section(None, &file);

        let misc = gio::Menu::new();
        item(&misc, "Copy Path", "fb.copy-path", Some("<Control><Shift>c"));
        item(&misc, "Show in Files", "fb.show-in-files", None);
        menu.append_section(None, &misc);

        let delete = gio::Menu::new();
        let (trash, del) = if count > 1 {
            (format!("Move {} Items to Trash", count), format!("Delete {} Items Permanently…", count))
        } else {
            ("Move to Trash".to_string(), "Delete Permanently…".to_string())
        };
        item(&delete, &trash, "fb.trash", Some("Delete"));
        item(&delete, &del, "fb.delete", Some("<Shift>Delete"));
        menu.append_section(None, &delete);

        menu
    }

    /// Otvori kontekst meni na (x, y) u koordinatama ScrolledWindow-a.
    ///
    /// Popover se pravi iznova (sadržaj zavisi od selekcije), a `popup()` se
    /// poziva tek u sledećoj iteraciji petlje: odmah posle pravljenja stavke
    /// još nemaju CSS stil menija, GTK izmeri premalu visinu, popover se
    /// kasnije ne povećava i sadržaj se skroluje.
    fn popup_menu_at(&self, x: f64, y: f64) {
        self.update_actions();
        if let Some(old) = self.menu.take() {
            old.popdown();
            old.unparent();
        }

        let menu = PopoverMenu::from_model(Some(&self.build_menu()));
        menu.set_has_arrow(false);
        menu.set_halign(gtk::Align::Start);
        menu.set_parent(&self.widget);
        menu.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        let list_view = self.list_view.clone();
        let scroll = self.widget.clone();
        menu.connect_closed(move |m| {
            // Posle idle-a: akcija iz menija se izvršava posle "closed"
            let m = m.clone();
            let list_view = list_view.clone();
            let scroll = scroll.clone();
            glib::idle_add_local_once(move || {
                if m.parent().is_some() && !m.is_visible() {
                    m.unparent();
                }
                // GTK vraća fokus roditelju popover-a (ScrolledWindow) → okvir
                // oko vrha liste. Vrati ga listi, osim ako je akcija otvorila
                // dijalog (Rename, Delete…) koji je preuzeo fokus.
                let focus = list_view.root().and_then(|r| r.focus());
                if focus.is_none() || focus.as_ref() == Some(scroll.upcast_ref()) {
                    list_view.grab_focus();
                }
            });
        });

        let weak = menu.downgrade();
        glib::idle_add_local_once(move || {
            if let Some(m) = weak.upgrade() {
                if m.parent().is_some() {
                    m.popup();
                }
            }
        });
        *self.menu.borrow_mut() = Some(menu);
    }

    fn setup_context_menu(self: &Rc<Self>) {
        // Gesture reda (factory) prvo izabere kliknuti red i postavi `row_hit`;
        // ovde se samo otvara meni (ili poništava selekcija za klik u prazno).
        let gesture = gtk::GestureClick::new();
        gesture.set_button(gdk::BUTTON_SECONDARY);
        let weak = Rc::downgrade(self);
        gesture.connect_pressed(move |_, n_press, x, y| {
            let Some(b) = weak.upgrade() else { return };
            if n_press != 1 {
                return;
            }
            if !b.row_hit.replace(false) {
                b.selection.unselect_all();
            }
            let (x, y) = b.to_scroll_coords(x, y);
            b.popup_menu_at(x, y);
        });
        self.list_view.add_controller(gesture);

        // Long press (touch) = desni klik
        let long_press = gtk::GestureLongPress::new();
        long_press.set_touch_only(true);
        let weak = Rc::downgrade(self);
        long_press.connect_pressed(move |_, x, y| {
            let Some(b) = weak.upgrade() else { return };
            let (x, y) = b.to_scroll_coords(x, y);
            b.popup_menu_at(x, y);
        });
        self.list_view.add_controller(long_press);
    }

    fn to_scroll_coords(&self, x: f64, y: f64) -> (f64, f64) {
        self.list_view
            .compute_point(&self.widget, &gtk::graphene::Point::new(x as f32, y as f32))
            .map(|p| (p.x() as f64, p.y() as f64))
            .unwrap_or((x, y))
    }

    /// Menu taster / Shift+F10: meni ispod reda koji ima fokus
    fn popup_menu_for_keyboard(&self) {
        let focused_row = self.list_view.root().and_then(|r| r.focus()).and_then(|mut w| loop {
            match w.parent() {
                Some(p) if p == *self.list_view.upcast_ref::<gtk::Widget>() => break Some(w),
                Some(p) => w = p,
                None => break None,
            }
        });
        let (x, y) = focused_row
            .and_then(|row| row.compute_bounds(&self.widget))
            .map(|r| (r.x() as f64 + 32.0, (r.y() + r.height()) as f64))
            .unwrap_or((32.0, 32.0));
        self.popup_menu_at(x, y);
    }

    // ── Poruke ─────────────────────────────────────────────────────────────

    fn toast(&self, text: &str) {
        let toast = adw::Toast::builder().title(glib::markup_escape_text(text)).timeout(5).build();
        self.toast_overlay.add_toast(toast);
    }

    fn toast_short(&self, text: &str) {
        let toast = adw::Toast::builder().title(glib::markup_escape_text(text)).timeout(2).build();
        self.toast_overlay.add_toast(toast);
    }
}

// ── Factory ────────────────────────────────────────────────────────────────

fn build_factory(browser: Weak<FileBrowser>) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();

    let weak_setup = browser.clone();
    factory.connect_setup(move |_, obj| {
        let list_item = obj.downcast_ref::<gtk::ListItem>().unwrap();
        let Some(b) = weak_setup.upgrade() else { return };

        // Padding reda je na samom box-u (row ima padding 0), da klik, desni
        // klik i prevlačenje rade na celoj površini reda
        let hbox = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        hbox.set_margin_top(5);
        hbox.set_margin_bottom(5);
        hbox.set_margin_start(10);
        hbox.set_margin_end(8);

        let icon = gtk::Image::new();
        icon.add_css_class("accent");
        hbox.append(&icon);

        // Ime + (rezultat pretrage) folder u kome je stavka
        let name_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
        name_box.set_hexpand(true);
        name_box.set_valign(gtk::Align::Center);
        let name_label = Label::new(None);
        name_label.set_halign(gtk::Align::Start);
        name_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        name_box.append(&name_label);
        let location_label = Label::new(None);
        location_label.set_halign(gtk::Align::Start);
        location_label.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        location_label.add_css_class("dim-label");
        location_label.add_css_class("caption");
        location_label.set_visible(false);
        name_box.append(&location_label);
        hbox.append(&name_box);

        // ✓ = fajl je već u listi
        let mark = gtk::Image::from_icon_name("object-select-symbolic");
        mark.add_css_class("success");
        mark.set_tooltip_text(Some("In the list"));
        mark.set_visible(false);
        hbox.append(&mark);

        let size_label = Label::new(None);
        size_label.add_css_class("dim-label");
        size_label.add_css_class("numeric");
        size_label.set_width_chars(7);
        size_label.set_xalign(1.0);
        hbox.append(&size_label);

        list_item.set_child(Some(&hbox));
        b.rows.borrow_mut().push(RowRef { mark: mark.downgrade(), path: Rc::new(RefCell::new(PathBuf::new())) });

        // Levi pritisak: samo posmatra (ne claim-uje) — pamti višestruku
        // selekciju pre nego što je ListView svede na jednu stavku
        let press = gtk::GestureClick::new();
        press.set_button(gdk::BUTTON_PRIMARY);
        press.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak_item = list_item.downgrade();
        let weak_b = weak_setup.clone();
        press.connect_pressed(move |g, n_press, _, _| {
            let (Some(item), Some(b)) = (weak_item.upgrade(), weak_b.upgrade()) else { return };
            let mods = g.current_event_state();
            // Ctrl + dvoklik: folder ide u listu kao album (umesto otvaranja).
            if n_press == 2 && mods.contains(gdk::ModifierType::CONTROL_MASK) {
                let pos = item.position();
                if let Some(entry) = b.entry_at(pos) {
                    b.ctrl_added.set(Some(Instant::now()));
                    b.add_entry(&entry);
                }
                return;
            }
            if n_press != 1 {
                return;
            }
            if mods.intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::SHIFT_MASK) {
                b.multi_press.replace(None);
                return;
            }
            let pos = item.position();
            if pos != gtk::INVALID_LIST_POSITION {
                b.note_press(pos);
            }
        });
        hbox.add_controller(press);

        // Desni klik: red ispod kursora postaje selekcija — osim ako je već
        // deo selekcije (onda meni radi nad svim izabranim, kao u Nautilusu)
        let right_click = gtk::GestureClick::new();
        right_click.set_button(gdk::BUTTON_SECONDARY);
        let weak_item = list_item.downgrade();
        let weak_b = weak_setup.clone();
        right_click.connect_pressed(move |_, _, _, _| {
            let (Some(item), Some(b)) = (weak_item.upgrade(), weak_b.upgrade()) else { return };
            let pos = item.position();
            if pos != gtk::INVALID_LIST_POSITION {
                if !b.selection.is_selected(pos) {
                    b.selection.select_item(pos, true);
                }
                b.row_hit.set(true);
            }
        });
        hbox.add_controller(right_click);

        // Prevlačenje u glavni prozor: stavka ispod kursora, a ako je deo
        // selekcije, i sve ostale izabrane (pesme, CUE, folderi, slike) —
        // gio::File (jedna) + FileList (sve, i za Nautilus / bookmarks)
        let drag = gtk::DragSource::new();
        // COPY za glavni prozor, MOVE za spuštanje na bookmark (i Nautilus)
        drag.set_actions(gdk::DragAction::COPY | gdk::DragAction::MOVE);
        drag.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak_item = list_item.downgrade();
        let weak_b = weak_setup.clone();
        drag.connect_prepare(move |_, _, _| {
            let item = weak_item.upgrade()?;
            let b = weak_b.upgrade()?;
            let entry = item.item().and_downcast::<FileEntry>()?;
            if entry.filename() == PARENT_NAME || entry.full_path().is_empty() {
                return None;
            }
            let pos = item.position();
            if pos != gtk::INVALID_LIST_POSITION && !b.selection.is_selected(pos) {
                b.selection.select_item(pos, true);
            }
            let file = gio::File::for_path(entry.full_path());
            let mut files = vec![file.clone()];
            for i in (0..b.selection.n_items()).filter(|&i| i != pos && b.selection.is_selected(i)) {
                if let Some(e) = b.selection.item(i).and_downcast::<FileEntry>() {
                    if e.filename() != PARENT_NAME {
                        files.push(gio::File::for_path(e.full_path()));
                    }
                }
            }
            Some(gdk::ContentProvider::new_union(&[
                gdk::ContentProvider::for_value(&gdk::FileList::from_array(&files).to_value()),
                gdk::ContentProvider::for_value(&file.to_value()),
            ]))
        });
        hbox.add_controller(drag);
    });

    factory.connect_bind(move |_, obj| {
        let list_item = obj.downcast_ref::<gtk::ListItem>().unwrap();
        let Some(b) = browser.upgrade() else { return };
        let Some(entry) = list_item.item().and_downcast::<FileEntry>() else { return };
        let Some(hbox) = list_item.child().and_downcast::<gtk::Box>() else { return };
        let Some(icon) = hbox.first_child().and_downcast::<gtk::Image>() else { return };
        let Some(name_box) = icon.next_sibling().and_downcast::<gtk::Box>() else { return };
        let Some(name_label) = name_box.first_child().and_downcast::<Label>() else { return };
        let Some(location_label) = name_label.next_sibling().and_downcast::<Label>() else { return };
        let Some(mark) = name_box.next_sibling().and_downcast::<gtk::Image>() else { return };
        let Some(size_label) = mark.next_sibling().and_downcast::<Label>() else { return };

        let name = entry.filename();
        let size = entry.size_info();
        icon.set_icon_name(Some(&entry.icon_name()));
        name_label.set_text(&name);
        let location = entry.location();
        location_label.set_text(&location);
        location_label.set_visible(!location.is_empty());
        size_label.set_text(&size);
        // Folderi i ".." nemaju veličinu — ime zauzima celu širinu
        size_label.set_visible(!size.is_empty());

        let path = PathBuf::from(entry.full_path());
        mark.set_visible(!entry.is_directory() && b.loaded.borrow().contains(&path));
        for r in b.rows.borrow().iter() {
            if r.mark.upgrade().as_ref() == Some(&mark) {
                *r.path.borrow_mut() = if entry.is_directory() { PathBuf::new() } else { path.clone() };
            }
        }

        // Tooltip se uvek postavlja (red se reciklira)
        let tooltip = if name == PARENT_NAME {
            None
        } else if entry.is_directory() {
            Some(entry.full_path())
        } else {
            let hint = match entry.kind() {
                FileKind::Audio | FileKind::Cue => "Double-click to add to the list",
                FileKind::Image => "Double-click to use as cover",
                FileKind::Other => "",
            };
            Some(format!("{}\n{}\n\n{}", name, size, hint))
        };
        hbox.set_tooltip_text(tooltip.as_deref());

        let is_cut = b
            .clip
            .borrow()
            .as_ref()
            .is_some_and(|c| c.op == ClipOp::Cut && c.paths.contains(&path));
        if is_cut || entry.dimmed() {
            hbox.add_css_class("dim-label");
        } else {
            hbox.remove_css_class("dim-label");
        }
    });

    factory
}

// ── Clipboard formati ─────────────────────────────────────────────────────

/// Sadržaj za sistemski clipboard: GNOME format (copy/cut), GdkFileList,
/// text/uri-list i putanje kao običan tekst (paste u editor)
fn clipboard_provider(paths: &[PathBuf], op: ClipOp) -> gdk::ContentProvider {
    let files: Vec<gio::File> = paths.iter().map(gio::File::for_path).collect();
    let uris: Vec<String> = files.iter().map(|f| f.uri().to_string()).collect();
    let gnome = format!("{}\n{}", if op == ClipOp::Cut { "cut" } else { "copy" }, uris.join("\n"));
    let uri_list: String = uris.iter().map(|u| format!("{}\r\n", u)).collect();
    let text = paths.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>().join("\n");

    gdk::ContentProvider::new_union(&[
        gdk::ContentProvider::for_bytes(GNOME_COPIED_FILES, &glib::Bytes::from_owned(gnome.into_bytes())),
        gdk::ContentProvider::for_value(&gdk::FileList::from_array(&files).to_value()),
        gdk::ContentProvider::for_bytes("text/uri-list", &glib::Bytes::from_owned(uri_list.into_bytes())),
        gdk::ContentProvider::for_value(&text.to_value()),
    ])
}

fn clipboard_has_files(cb: &gdk::Clipboard) -> bool {
    let formats = cb.formats();
    formats.contain_mime_type(GNOME_COPIED_FILES)
        || formats.contain_mime_type("text/uri-list")
        || formats.contains_type(gdk::FileList::static_type())
}

/// Pročitaj fajlove iz tuđeg clipboard-a: GNOME format (zna i za Cut), pa FileList
async fn read_clipboard_files(cb: &gdk::Clipboard) -> Option<(Vec<PathBuf>, ClipOp)> {
    if cb.formats().contain_mime_type(GNOME_COPIED_FILES) {
        if let Ok((stream, _)) = cb.read_future(&[GNOME_COPIED_FILES], glib::Priority::DEFAULT).await {
            let out = gio::MemoryOutputStream::new_resizable();
            let flags = gio::OutputStreamSpliceFlags::CLOSE_SOURCE | gio::OutputStreamSpliceFlags::CLOSE_TARGET;
            if out.splice_future(&stream, flags, glib::Priority::DEFAULT).await.is_ok() {
                let bytes = out.steal_as_bytes();
                if let Some(parsed) = parse_gnome_copied_files(&String::from_utf8_lossy(&bytes)) {
                    return Some(parsed);
                }
            }
        }
    }
    let value = cb
        .read_value_future(gdk::FileList::static_type(), glib::Priority::DEFAULT)
        .await
        .ok()?;
    let list = value.get::<gdk::FileList>().ok()?;
    let paths: Vec<PathBuf> = list.files().iter().filter_map(|f| f.path()).collect();
    Some((paths, ClipOp::Copy))
}

/// "copy|cut\nfile:///…\nfile:///…" (stariji Nautilus ima i red
/// "x-special/nautilus-clipboard" na početku)
fn parse_gnome_copied_files(text: &str) -> Option<(Vec<PathBuf>, ClipOp)> {
    let mut lines = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && *l != "x-special/nautilus-clipboard");
    let op = match lines.next()? {
        "copy" => ClipOp::Copy,
        "cut" => ClipOp::Cut,
        _ => return None,
    };
    let paths: Vec<PathBuf> = lines.filter_map(|uri| gio::File::for_uri(uri).path()).collect();
    (!paths.is_empty()).then_some((paths, op))
}

/// Kopiraj / premesti sve izvore u `dest_dir` (u pozadinskom thread-u)
pub(crate) fn paste_items(sources: &[PathBuf], dest_dir: &Path, op: ClipOp) -> Vec<PasteResult> {
    sources
        .iter()
        .map(|src| {
            let name = display_name(src);
            if fs::symlink_metadata(src).is_err() {
                return PasteResult::Failed(name, "no longer exists".into());
            }
            if op == ClipOp::Cut && src.parent() == Some(dest_dir) {
                return PasteResult::Skipped(name, "is already in this folder");
            }
            if src.is_dir() && dest_dir.starts_with(src) {
                return PasteResult::Failed(name, "can't paste a folder into itself".into());
            }
            let dest = unique_destination(&dest_dir.join(src.file_name().unwrap_or_default()));
            let result = match op {
                ClipOp::Copy => copy_with_cleanup(src, &dest),
                ClipOp::Cut => move_path(src, &dest),
            };
            match result {
                Ok(()) => PasteResult::Done(display_name(&dest)),
                Err(e) => PasteResult::Failed(name, short_io_error(&e)),
            }
        })
        .collect()
}

/// “ime” za jednu stavku, "N items" za više
fn items_label(paths: &[PathBuf]) -> String {
    match paths {
        [one] => format!("“{}”", display_name(one)),
        many => format!("{} items", many.len()),
    }
}

// ── Pomoćne funkcije ───────────────────────────────────────────────────────

fn same_entry(a: &FileEntry, b: &FileEntry) -> bool {
    a.filename() == b.filename()
        && a.size_info() == b.size_info()
        && a.icon_name() == b.icon_name()
        && a.is_directory() == b.is_directory()
        && a.dimmed() == b.dimmed()
}

/// Tekst stavke "Open" u meniju — None kada stavka ne može da se otvori
fn open_label(entry: &FileEntry) -> Option<&'static str> {
    if entry.is_directory() {
        return Some("Open");
    }
    match entry.kind() {
        FileKind::Audio | FileKind::Cue => Some("Add to List"),
        FileKind::Image => Some("Use as Cover"),
        FileKind::Other => None,
    }
}

/// Rezultat pretrage (bez GObject-a — pravi se u pozadinskom thread-u).
#[derive(Debug, Clone)]
struct SearchHit {
    name: String,
    path: PathBuf,
    is_dir: bool,
    kind: FileKind,
    size: Option<u64>,
    dimmed: bool,
    /// Folder stavke u odnosu na `root` ("Album › CD1"); prazno = sam `root`.
    location: String,
}

/// Svi folderi i prikazivi fajlovi ispod `root` čije ime sadrži sve reči upita
/// (bez obzira na velika slova, dijakritike i interpunkciju — "balas novogod").
/// Skriveni se preskaču, symlink-ovani folderi se ne obilaze. Folderi prvo, pa po
/// folderu i imenu; najviše `SEARCH_MAX` (drugi element: ima ih još). `alive` =
/// pretraga još važi (inače prekid).
fn search_tree(root: &Path, query: &str, alive: &dyn Fn() -> bool) -> (Vec<SearchHit>, bool) {
    use crate::models::audio_file::fold_artist_name as fold;
    let words: Vec<String> = query.split_whitespace().map(fold).filter(|w| !w.is_empty()).collect();
    if words.is_empty() {
        return (Vec::new(), false);
    }
    let mut hits = Vec::new();
    let mut truncated = false;
    let mut stack = vec![root.to_path_buf()];
    'walk: while let Some(dir) = stack.pop() {
        if !alive() {
            return (Vec::new(), false);
        }
        let Ok(read) = fs::read_dir(&dir) else { continue };
        let location = dir
            .strip_prefix(root)
            .map(|r| r.iter().map(|c| c.to_string_lossy()).collect::<Vec<_>>().join(" › "))
            .unwrap_or_default();
        for entry in read.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            let full = entry.path();
            let Ok(ft) = entry.file_type() else { continue };
            let is_dir = ft.is_dir() || (ft.is_symlink() && full.is_dir());
            let kind = if is_dir { FileKind::Other } else { FileKind::of(&full) };
            if !is_dir && !kind.is_shown() {
                continue;
            }
            if ft.is_dir() {
                stack.push(full.clone());
            }
            let folded = fold(&name);
            if !words.iter().all(|w| folded.contains(w.as_str())) {
                continue;
            }
            if hits.len() >= SEARCH_MAX {
                truncated = true;
                break 'walk;
            }
            let size = (!is_dir).then(|| fs::metadata(&full).map(|m| m.len()).unwrap_or(0));
            let dimmed = dir.iter().chain(is_dir.then(|| full.file_name()).flatten())
                .any(|c| DIMMED_DIRS.contains(&c.to_string_lossy().as_ref()));
            hits.push(SearchHit { name, path: full, is_dir, kind, size, dimmed, location: location.clone() });
        }
    }
    hits.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| natural_cmp(&a.location, &b.location))
            .then_with(|| natural_cmp(&a.name, &b.name))
    });
    (hits, truncated)
}

fn read_entries(path: &Path) -> io::Result<Vec<FileEntry>> {
    let read = fs::read_dir(path)?;

    let mut dirs_found = Vec::new();
    let mut files = Vec::new();
    for entry in read.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let full = entry.path();
        // fs::metadata prati symlink-ove (DirEntry::metadata ne) — link ka
        // folderu se prikazuje kao folder
        let Ok(meta) = fs::metadata(&full).or_else(|_| entry.metadata()) else { continue };
        if meta.is_dir() {
            dirs_found.push((name, full));
        } else {
            let kind = FileKind::of(&full);
            if kind.is_shown() {
                files.push((name, full, meta.len(), kind));
            }
        }
    }
    dirs_found.sort_by(|a, b| natural_cmp(&a.0, &b.0).then_with(|| a.0.cmp(&b.0)));
    files.sort_by(|a, b| natural_cmp(&a.0, &b.0).then_with(|| a.0.cmp(&b.0)));

    let mut items = Vec::with_capacity(dirs_found.len() + files.len() + 1);
    if let Some(parent) = path.parent() {
        items.push(FileEntry::new(
            "go-up-symbolic",
            PARENT_NAME,
            &parent.to_string_lossy(),
            "",
            true,
            FileKind::Other,
            false,
        ));
    }
    for (name, full) in dirs_found {
        let dimmed = DIMMED_DIRS.contains(&name.as_str());
        items.push(FileEntry::new(
            folder_icon(&full),
            &name,
            &full.to_string_lossy(),
            "",
            true,
            FileKind::Other,
            dimmed,
        ));
    }
    for (name, full, len, kind) in files {
        items.push(FileEntry::new(
            kind.icon_name(),
            &name,
            &full.to_string_lossy(),
            &format_size(len),
            false,
            kind,
            false,
        ));
    }
    Ok(items)
}

fn folder_icon(path: &Path) -> &'static str {
    let is = |dir: Option<PathBuf>| dir.is_some_and(|d| d == path);
    if is(dirs::home_dir()) {
        "user-home-symbolic"
    } else if is(dirs::audio_dir()) {
        "folder-music-symbolic"
    } else if is(dirs::download_dir()) {
        "folder-download-symbolic"
    } else {
        "folder-symbolic"
    }
}

/// Prvo pokretanje: Music, pa Home
fn default_path() -> PathBuf {
    dirs::audio_dir()
        .filter(|p| p.is_dir())
        .or_else(|| dirs::home_dir().filter(|p| p.is_dir()))
        .unwrap_or_else(|| PathBuf::from("/"))
}

pub fn format_size(size: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let s = size as f64;
    if s >= GB {
        format!("{:.1} GB", s / GB)
    } else if s >= MB {
        format!("{:.1} MB", s / MB)
    } else if s >= KB {
        format!("{:.1} KB", s / KB)
    } else {
        format!("{} B", size)
    }
}

fn display_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| path.display().to_string())
}

/// io::Error bez "(os error N)" repa
fn short_io_error(e: &io::Error) -> String {
    let text = e.to_string();
    match text.find(" (os error") {
        Some(i) => text[..i].to_string(),
        None => text,
    }
}

/// (ime ispravno, poruka greške)
fn validate_name(name: &str, current: Option<&str>, dir: &Path) -> (bool, Option<&'static str>) {
    if name.is_empty() || Some(name) == current {
        return (false, None);
    }
    if name == "." || name == ".." {
        return (false, Some("This name is reserved"));
    }
    if name.contains('/') || name.contains('\0') {
        return (false, Some("Names can't contain “/”"));
    }
    if name.len() > 255 {
        return (false, Some("This name is too long"));
    }
    let target = dir.join(name);
    if target.exists() {
        // Promena samo velikih/malih slova na case-insensitive fajl sistemu
        let case_change = current.is_some_and(|c| c.to_lowercase() == name.to_lowercase())
            && same_file_case_change(&dir.join(current.unwrap()), &target);
        if !case_change {
            return (false, Some("A file or folder with this name already exists"));
        }
    }
    if name.starts_with('.') {
        return (true, Some("Names starting with “.” are hidden"));
    }
    (true, None)
}

/// Na case-insensitive FS "a.flac" → "A.flac" pokazuje na ISTI fajl
fn same_file_case_change(old: &Path, new: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (fs::metadata(old), fs::metadata(new)) {
        (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
        _ => false,
    }
}

/// "ime (1).flac", "ime (2).flac", ... (folderi: "Folder (1)")
fn unique_destination(path: &Path) -> PathBuf {
    if !path.exists() && fs::symlink_metadata(path).is_err() {
        return path.to_path_buf();
    }
    let parent = path.parent().unwrap_or(Path::new("/"));
    let is_dir = path.is_dir();
    let name = display_name(path);
    let (stem, ext) = match (is_dir, name.rfind('.')) {
        (false, Some(i)) if i > 0 => (name[..i].to_string(), name[i..].to_string()),
        _ => (name.clone(), String::new()),
    };
    (1..)
        .map(|n| parent.join(format!("{} ({}){}", stem, n, ext)))
        .find(|p| fs::symlink_metadata(p).is_err())
        .unwrap()
}

/// Kopija; ako ne uspe, ukloni nepotpun rezultat
fn copy_with_cleanup(src: &Path, dst: &Path) -> io::Result<()> {
    copy_recursive(src, dst).inspect_err(|_| {
        let _ = if dst.is_dir() { fs::remove_dir_all(dst) } else { fs::remove_file(dst) };
    })
}

fn copy_recursive(src: &Path, dst: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(src)?;
    if meta.file_type().is_symlink() {
        std::os::unix::fs::symlink(fs::read_link(src)?, dst)
    } else if meta.is_dir() {
        fs::create_dir(dst)?;
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            copy_recursive(&entry.path(), &dst.join(entry.file_name()))?;
        }
        Ok(())
    } else {
        fs::copy(src, dst).map(|_| ())
    }
}

/// Premeštanje; između različitih diskova (EXDEV) = kopija + brisanje izvora
fn move_path(src: &Path, dst: &Path) -> io::Result<()> {
    const EXDEV: i32 = 18;
    match fs::rename(src, dst) {
        Err(e) if e.raw_os_error() == Some(EXDEV) => {
            copy_with_cleanup(src, dst)?;
            if fs::symlink_metadata(src)?.is_dir() {
                fs::remove_dir_all(src)
            } else {
                fs::remove_file(src)
            }
        }
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("flacsmith-fb-{}-{}", tag, std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn unique_names() {
        let dir = tmp_dir("unique");
        fs::write(dir.join("a.flac"), b"x").unwrap();
        fs::write(dir.join("a (1).flac"), b"x").unwrap();
        fs::create_dir(dir.join("Album")).unwrap();
        assert_eq!(unique_destination(&dir.join("b.flac")), dir.join("b.flac"));
        assert_eq!(unique_destination(&dir.join("a.flac")), dir.join("a (2).flac"));
        assert_eq!(unique_destination(&dir.join("Album")), dir.join("Album (1)"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn copy_and_move_tree() {
        let dir = tmp_dir("copy");
        let src = dir.join("src");
        fs::create_dir_all(src.join("CD1")).unwrap();
        fs::write(src.join("CD1/01.flac"), b"1").unwrap();
        copy_with_cleanup(&src, &dir.join("copy")).unwrap();
        assert_eq!(fs::read(dir.join("copy/CD1/01.flac")).unwrap(), b"1");
        move_path(&dir.join("copy"), &dir.join("moved")).unwrap();
        assert!(!dir.join("copy").exists());
        assert!(dir.join("moved/CD1/01.flac").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn name_validation() {
        let dir = tmp_dir("validate");
        fs::write(dir.join("taken.flac"), b"x").unwrap();
        assert!(!validate_name("", None, &dir).0);
        assert!(!validate_name("..", None, &dir).0);
        assert!(!validate_name("a/b", None, &dir).0);
        assert!(!validate_name("taken.flac", Some("other.flac"), &dir).0);
        assert!(!validate_name("same.flac", Some("same.flac"), &dir).0);
        assert!(validate_name("new.flac", Some("old.flac"), &dir).0);
        assert!(validate_name("Đorđe – Čarobnjak.flac", None, &dir).0);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn search_finds_by_words_in_subfolders() {
        let root = tmp_dir("search");
        let album = root.join("Đorđe Balašević").join("1993 Novogodišnji koncert");
        fs::create_dir_all(album.join("CD1")).unwrap();
        fs::write(album.join("CD1").join("01 - Kad odem.flac"), b"x").unwrap();
        fs::write(album.join("notes.txt"), b"x").unwrap();
        fs::create_dir_all(root.join(".hidden").join("novogodisnji")).unwrap();
        let alive = || true;
        // Folder po rečima bez dijakritika; skriveni se ne vide.
        let (hits, more) = search_tree(&root, "novogodisnji KONCERT", &alive);
        assert!(!more);
        assert_eq!(hits.len(), 1);
        assert!(hits[0].is_dir);
        assert_eq!(hits[0].location, "Đorđe Balašević");
        // Fajl duboko ispod; .txt se ne prikazuje.
        let (hits, _) = search_tree(&root, "kad", &alive);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].location, "Đorđe Balašević › 1993 Novogodišnji koncert › CD1");
        assert!(search_tree(&root, "notes", &alive).0.is_empty());
        // Prekinuta pretraga ne vraća ništa.
        assert!(search_tree(&root, "kad", &|| false).0.is_empty());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn entries_filtered_and_sorted() {
        let dir = tmp_dir("entries");
        for f in ["10 - B.flac", "2 - A.flac", "rip.log", ".hidden.flac", "Album.cue", "cover.jpg"] {
            fs::write(dir.join(f), b"x").unwrap();
        }
        fs::create_dir(dir.join("Original")).unwrap();
        fs::create_dir(dir.join("CD1")).unwrap();
        let entries = read_entries(&dir).unwrap();
        let names: Vec<String> = entries.iter().map(|e| e.filename()).collect();
        assert_eq!(names, vec!["..", "CD1", "Original", "2 - A.flac", "10 - B.flac", "Album.cue", "cover.jpg"]);
        assert!(entries[2].dimmed() && !entries[1].dimmed());
        assert_eq!(entries[5].kind(), FileKind::Cue);
        assert_eq!(entries[6].kind(), FileKind::Image);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn gnome_clipboard_format() {
        let (paths, op) = parse_gnome_copied_files("cut\nfile:///tmp/a%20b.flac\nfile:///tmp/c.cue\n").unwrap();
        assert_eq!(op, ClipOp::Cut);
        assert_eq!(paths, vec![PathBuf::from("/tmp/a b.flac"), PathBuf::from("/tmp/c.cue")]);
        let (_, op) = parse_gnome_copied_files("x-special/nautilus-clipboard\ncopy\nfile:///x\n").unwrap();
        assert_eq!(op, ClipOp::Copy);
        assert!(parse_gnome_copied_files("hello world").is_none());
        assert!(parse_gnome_copied_files("copy\n").is_none());
    }

    #[test]
    fn paste_many() {
        let dir = tmp_dir("paste");
        let (src, dst) = (dir.join("src"), dir.join("dst"));
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&dst).unwrap();
        fs::write(src.join("a.flac"), b"a").unwrap();
        fs::write(src.join("b.flac"), b"b").unwrap();
        fs::write(dst.join("a.flac"), b"old").unwrap();
        let sources = vec![src.join("a.flac"), src.join("b.flac"), src.join("missing.flac")];

        let r = paste_items(&sources, &dst, ClipOp::Copy);
        assert!(matches!(&r[0], PasteResult::Done(n) if n == "a (1).flac"));
        assert!(matches!(&r[1], PasteResult::Done(n) if n == "b.flac"));
        assert!(matches!(&r[2], PasteResult::Failed(..)));
        assert_eq!(fs::read(dst.join("a.flac")).unwrap(), b"old");

        let r = paste_items(&sources[..2], &src, ClipOp::Cut);
        assert!(r.iter().all(|x| matches!(x, PasteResult::Skipped(..))));

        let r = paste_items(&[src.clone()], &src.join("x"), ClipOp::Copy);
        assert!(matches!(&r[0], PasteResult::Failed(..)));

        let moved = dir.join("moved");
        fs::create_dir(&moved).unwrap();
        let r = paste_items(&sources[..2], &moved, ClipOp::Cut);
        assert_eq!(r.iter().filter(|x| matches!(x, PasteResult::Done(_))).count(), 2);
        assert!(!src.join("a.flac").exists() && moved.join("b.flac").exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
