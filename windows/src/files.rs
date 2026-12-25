//! Files sidebar: folders, songs, CUE sheets and images + Bookmarks (as the Linux
//! version, sidebar/file_browser.rs and bookmarks.rs). The list, names and copying are
//! in flacsmith_core::browse; here are the view, selection, shortcuts and menu.
//!
//! | Action              | Shortcut                     |
//! |---------------------|------------------------------|
//! | Open / add          | Enter / double-click         |
//! | Add folder as album | Ctrl+Enter / Ctrl+double-click |
//! | Cut / Copy / Paste  | Ctrl+X / Ctrl+C / Ctrl+V     |
//! | Select all          | Ctrl+A                       |
//! | Rename              | F2                           |
//! | New Folder          | Ctrl+Shift+N                 |
//! | Copy Path           | Ctrl+Shift+C                 |
//! | Move to Recycle Bin | Delete                       |
//! | Delete permanently  | Shift+Delete (confirmed)     |
//! | Parent folder       | Backspace / Alt+Up           |
//! | Refresh             | F5 / Ctrl+R                  |
//!
//! Double-click: folder → open, song / CUE → add to the list, image → cover; on an
//! item of a multiple selection → add all selected. Items can be dragged to the album.

use crate::fluent::{Fluent, fluent, glyph, icon, s};
use crate::widgets::{Tip as _, card, menu_item};
use crate::{confirm, shell};
use gpui_kit::component::{
    Disableable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    input::{Input, InputEvent, InputState},
    menu::{ContextMenuExt as _, DropdownMenu as _},
    notification::Notification,
    scroll::ScrollableElement as _,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use flacsmith_core::browse::{self, ClipOp, FsEntry, PasteResult, SpecialFolder};
use flacsmith_core::file_types::FileKind;
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::{BTreeSet, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

actions!(
    files,
    [
        OpenSelected, GoUp, Refresh, Trash, DeletePermanently, Rename, NewFolder, CopyFiles, CutFiles, PasteFiles,
        SelectAll, CopyPath, SelectPrev, SelectNext, ClearSelection, SendSelected
    ]
);

const CONTEXT: &str = "FileList";
const PARENT_NAME: &str = "..";

pub fn bind_keys(cx: &mut App) {
    let ctx = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("enter", OpenSelected, ctx),
        KeyBinding::new("ctrl-enter", SendSelected, ctx),
        KeyBinding::new("backspace", GoUp, ctx),
        KeyBinding::new("alt-up", GoUp, ctx),
        KeyBinding::new("f5", Refresh, ctx),
        KeyBinding::new("ctrl-r", Refresh, ctx),
        KeyBinding::new("delete", Trash, ctx),
        KeyBinding::new("shift-delete", DeletePermanently, ctx),
        KeyBinding::new("f2", Rename, ctx),
        KeyBinding::new("ctrl-shift-n", NewFolder, ctx),
        KeyBinding::new("ctrl-c", CopyFiles, ctx),
        KeyBinding::new("ctrl-x", CutFiles, ctx),
        KeyBinding::new("ctrl-v", PasteFiles, ctx),
        KeyBinding::new("ctrl-a", SelectAll, ctx),
        KeyBinding::new("ctrl-shift-c", CopyPath, ctx),
        KeyBinding::new("up", SelectPrev, ctx),
        KeyBinding::new("down", SelectNext, ctx),
        KeyBinding::new("escape", ClearSelection, ctx),
    ]);
}

/// Files dragged from the sidebar (the album accepts them like files from Explorer)
#[derive(Clone)]
pub struct DraggedFiles {
    pub paths: Vec<PathBuf>,
}

struct DragPreview {
    label: SharedString,
}

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let f = fluent(cx).clone();
        div()
            .px(s(12.))
            .py(s(6.))
            .rounded(px(6.))
            .bg(f.card)
            .border_1()
            .border_color(f.stroke)
            .shadow_md()
            .text_sm()
            .font_family(crate::fluent::ui_font())
            .text_color(f.text1)
            .child(self.label.clone())
    }
}

/// The sidebar asks the window to add songs / folders or to use an image as the cover
pub enum FilesEvent {
    /// Songs, CUE sheets or folders (read recursively) for the list
    Add(Vec<PathBuf>),
    Cover(PathBuf),
}

impl EventEmitter<FilesEvent> for FilesView {}

pub struct FilesView {
    cwd: PathBuf,
    /// ".." (when there is a parent) + the folder contents
    rows: Vec<FsEntry>,
    selected: BTreeSet<usize>,
    anchor: Option<usize>,
    error: Option<String>,
    scroll: UniformListScrollHandle,
    bookmark_scroll: ScrollHandle,
    focus: FocusHandle,
    clipboard: Option<(Vec<PathBuf>, ClipOp)>,
    bookmarks: Vec<(String, String)>,
    watcher: Option<RecommendedWatcher>,
    watch_rx: Option<mpsc::Receiver<()>>,
    /// Files in the album list (✓ in the row)
    loaded: HashSet<PathBuf>,
    /// The first click of a double-click on an item of a multiple selection reduces it
    /// to one item; the selection from before is kept here for the second click
    multi_press: Option<(BTreeSet<usize>, Instant)>,
}

impl FilesView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            cwd: browse::initial_path(),
            rows: Vec::new(),
            selected: BTreeSet::new(),
            anchor: None,
            error: None,
            scroll: UniformListScrollHandle::new(),
            bookmark_scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
            clipboard: None,
            bookmarks: browse::load_bookmarks(),
            watcher: None,
            watch_rx: None,
            loaded: HashSet::new(),
            multi_press: None,
        };
        this.reload(None);
        this.start_watcher();
        // Changes in the folder (Explorer, a finished conversion…) — refresh, debounced
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(400)).await;
                let alive = this
                    .update(cx, |this, cx| {
                        if this.poll_watcher() {
                            this.reload_keep_selection();
                            cx.notify();
                        }
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        })
        .detach();
        this
    }

    /// ✓ on the files that are in the album list
    pub fn set_loaded(&mut self, loaded: HashSet<PathBuf>, cx: &mut Context<Self>) {
        if loaded != self.loaded {
            self.loaded = loaded;
            cx.notify();
        }
    }

    // ── Folder ───────────────────────────────────────────────────────────────

    fn reload(&mut self, select: Option<&str>) {
        let mut rows = Vec::new();
        if let Some(parent) = self.cwd.parent() {
            rows.push(FsEntry {
                name: PARENT_NAME.into(),
                path: parent.to_path_buf(),
                is_dir: true,
                kind: FileKind::Other,
                size: 0,
            });
        }
        match browse::list_dir(&self.cwd) {
            Ok(entries) => {
                rows.extend(entries);
                self.error = None;
            }
            Err(e) => self.error = Some(format!("Can't open this folder: {}", e)),
        }
        self.rows = rows;
        self.selected.clear();
        self.anchor = None;
        if let Some(name) = select {
            if let Some(ix) = self.rows.iter().position(|r| r.name == name) {
                self.selected.insert(ix);
                self.anchor = Some(ix);
                self.scroll.scroll_to_item(ix, ScrollStrategy::Center);
            }
        }
    }

    /// After a change on disk: keep the selected items by name
    fn reload_keep_selection(&mut self) {
        let names: Vec<String> = self.selected.iter().filter_map(|&i| self.rows.get(i).map(|r| r.name.clone())).collect();
        self.reload(None);
        for (ix, row) in self.rows.iter().enumerate() {
            if names.contains(&row.name) {
                self.selected.insert(ix);
            }
        }
    }

    pub fn navigate(&mut self, path: PathBuf, select: Option<&str>, cx: &mut Context<Self>) {
        if !path.is_dir() {
            return;
        }
        self.cwd = path;
        self.reload(select);
        self.scroll.scroll_to_item(self.selected.first().copied().unwrap_or(0), ScrollStrategy::Top);
        self.start_watcher();
        cx.notify();
    }

    /// The folder shown (remembered on exit; start folder of Open Files / Open Folder)
    pub fn current_dir(&self) -> &Path {
        &self.cwd
    }

    fn go_up(&mut self, cx: &mut Context<Self>) {
        let Some(parent) = self.cwd.parent().map(Path::to_path_buf) else { return };
        let came_from = browse::display_name(&self.cwd);
        self.navigate(parent, Some(&came_from), cx);
    }

    fn start_watcher(&mut self) {
        self.watcher = None;
        self.watch_rx = None;
        let (tx, rx) = mpsc::channel::<()>();
        let watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            if let Ok(event) = res {
                use notify::EventKind::*;
                if matches!(event.kind, Create(_) | Remove(_) | Modify(_)) {
                    let _ = tx.send(());
                }
            }
        });
        if let Ok(mut w) = watcher {
            if w.watch(&self.cwd, RecursiveMode::NonRecursive).is_ok() {
                self.watcher = Some(w);
                self.watch_rx = Some(rx);
            }
        }
    }

    fn poll_watcher(&self) -> bool {
        let Some(rx) = &self.watch_rx else { return false };
        let mut changed = false;
        while rx.try_recv().is_ok() {
            changed = true;
        }
        changed
    }

    // ── Selection ─────────────────────────────────────────────────────────────

    /// Selected items without ".."
    fn selected_entries(&self) -> Vec<&FsEntry> {
        self.selected.iter().filter_map(|&i| self.rows.get(i)).filter(|r| r.name != PARENT_NAME).collect()
    }

    fn selected_paths(&self) -> Vec<PathBuf> {
        self.selected_entries().into_iter().map(|e| e.path.clone()).collect()
    }

    fn click_row(&mut self, ix: usize, e: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        let m = e.modifiers();
        if e.click_count() >= 2 {
            // Double-click on an item of a multiple selection → add all selected
            if let Some((set, at)) = self.multi_press.take() {
                if set.contains(&ix) && at.elapsed() < Duration::from_millis(700) {
                    self.selected = set;
                    self.anchor = Some(ix);
                    cx.notify();
                    self.send_selected(cx);
                    return;
                }
            }
            if m.control {
                self.send_row(ix, cx);
            } else {
                self.open_row(ix, cx);
            }
            return;
        }
        self.multi_press = (self.selected.len() > 1 && self.selected.contains(&ix) && !m.control && !m.shift)
            .then(|| (self.selected.clone(), Instant::now()));
        if m.shift {
            if let Some(anchor) = self.anchor {
                self.selected = (anchor.min(ix)..=anchor.max(ix)).collect();
                cx.notify();
                return;
            }
        }
        if m.control {
            if !self.selected.remove(&ix) {
                self.selected.insert(ix);
            }
        } else {
            self.selected.clear();
            self.selected.insert(ix);
        }
        self.anchor = Some(ix);
        cx.notify();
    }

    /// Right click: select the item unless it is already in the selection
    fn right_click_row(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        if !self.selected.contains(&ix) {
            self.selected.clear();
            self.selected.insert(ix);
            self.anchor = Some(ix);
        }
        cx.notify();
    }

    fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.rows.is_empty() {
            return;
        }
        let current = self.anchor.unwrap_or(0) as isize;
        let next = if self.anchor.is_none() { 0 } else { (current + delta).clamp(0, self.rows.len() as isize - 1) } as usize;
        self.selected.clear();
        self.selected.insert(next);
        self.anchor = Some(next);
        self.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn select_all(&mut self, cx: &mut Context<Self>) {
        self.selected = (0..self.rows.len()).filter(|&i| self.rows[i].name != PARENT_NAME).collect();
        cx.notify();
    }

    // ── Opening ────────────────────────────────────────────────────────────

    fn open_row(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(ix).cloned() else { return };
        if row.name == PARENT_NAME {
            self.go_up(cx);
        } else if row.is_dir {
            self.navigate(row.path, None, cx);
        } else {
            match row.kind {
                FileKind::Audio | FileKind::Cue => cx.emit(FilesEvent::Add(vec![row.path])),
                FileKind::Image => cx.emit(FilesEvent::Cover(row.path)),
                FileKind::Other => {}
            }
        }
    }

    /// Ctrl+double-click: a folder goes to the list as an album (instead of opening)
    fn send_row(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(ix).cloned() else { return };
        if row.name != PARENT_NAME && row.is_dir {
            cx.emit(FilesEvent::Add(vec![row.path]));
        } else {
            self.open_row(ix, cx);
        }
    }

    /// Ctrl+Enter: everything selected goes to the list (folders read recursively)
    fn send_selected(&mut self, cx: &mut Context<Self>) {
        let paths: Vec<PathBuf> = self
            .selected_entries()
            .into_iter()
            .filter(|e| e.is_dir || matches!(e.kind, FileKind::Audio | FileKind::Cue))
            .map(|e| e.path.clone())
            .collect();
        if !paths.is_empty() {
            cx.emit(FilesEvent::Add(paths));
        }
    }

    fn open_selected(&mut self, cx: &mut Context<Self>) {
        let entries = self.selected_entries();
        match entries.as_slice() {
            [] => {
                if let Some(&ix) = self.selected.first() {
                    self.open_row(ix, cx);
                }
            }
            [one] if one.is_dir => {
                let p = one.path.clone();
                self.navigate(p, None, cx);
            }
            [one] => {
                if let Some(ix) = self.rows.iter().position(|r| r.path == one.path) {
                    self.open_row(ix, cx);
                }
            }
            _ => self.send_selected(cx),
        }
    }

    // ── Operations ─────────────────────────────────────────────────────────

    fn copy(&mut self, op: ClipOp, window: &mut Window, cx: &mut Context<Self>) {
        let paths = self.selected_paths();
        if paths.is_empty() {
            return;
        }
        let what = items_label(&paths);
        self.clipboard = Some((paths, op));
        let verb = if op == ClipOp::Cut { "cut" } else { "copied" };
        crate::toast(Notification::info(format!("{} {} — paste with Ctrl+V", capitalize(&what), verb)), false, window, cx);
        cx.notify();
    }

    fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((sources, op)) = self.clipboard.clone() else { return };
        let dest = self.cwd.clone();
        cx.spawn_in(window, async move |this, cx| {
            let results = cx.background_spawn(async move { browse::paste_items(&sources, &dest, op) }).await;
            this.update_in(cx, |this, window, cx| {
                if op == ClipOp::Cut {
                    this.clipboard = None;
                }
                let done: Vec<String> = results
                    .iter()
                    .filter_map(|r| if let PasteResult::Done(n) = r { Some(n.clone()) } else { None })
                    .collect();
                let problems: Vec<String> = results
                    .iter()
                    .filter_map(|r| match r {
                        PasteResult::Failed(n, e) => Some(format!("“{}”: {}", n, e)),
                        PasteResult::Skipped(n, why) => Some(format!("“{}” {}", n, why)),
                        PasteResult::Done(_) => None,
                    })
                    .collect();
                this.reload(done.first().map(String::as_str));
                for (ix, row) in this.rows.iter().enumerate() {
                    if done.contains(&row.name) {
                        this.selected.insert(ix);
                    }
                }
                if !problems.is_empty() {
                    crate::toast(Notification::error(problems.join("\n")).title("Paste"), true, window, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn trash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = self.selected_paths();
        if paths.is_empty() {
            return;
        }
        let what = items_label(&paths);
        match shell::move_to_recycle_bin(&paths) {
            Ok(()) => crate::toast(Notification::info(format!("{} moved to the Recycle Bin", capitalize(&what))), false, window, cx),
            Err(e) => crate::toast(Notification::error(e), true, window, cx),
        }
        self.reload(None);
        cx.notify();
    }

    fn delete_permanently(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = self.selected_paths();
        if paths.is_empty() {
            return;
        }
        let what = items_label(&paths);
        let view = cx.weak_entity();
        confirm::open(
            window,
            cx,
            confirm::Confirm {
                title: format!("Permanently delete {}?", what).into(),
                description: "It will not go to the Recycle Bin. This can't be undone.".into(),
                ok_text: "Delete".into(),
                danger: true,
                default: confirm::Default::Cancel,
            },
            move |window, cx| {
                if let Err(e) = shell::delete_permanently(&paths) {
                    crate::toast(Notification::error(e), true, window, cx);
                }
                view.update(cx, |this, cx| {
                    this.reload(None);
                    cx.notify();
                })
                .ok();
            },
        );
    }

    fn copy_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = self.selected_paths();
        let text = if paths.is_empty() {
            self.cwd.display().to_string()
        } else {
            paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\n")
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        crate::toast(Notification::info("Path copied"), false, window, cx);
    }

    fn rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let entries = self.selected_entries();
        let [entry] = entries.as_slice() else { return };
        let (old_name, old_path) = (entry.name.clone(), entry.path.clone());
        let is_dir = entry.is_dir;
        let dir = self.cwd.clone();
        let view = cx.weak_entity();
        name_dialog(
            window,
            cx,
            if is_dir { "Rename Folder" } else { "Rename File" },
            "Rename",
            old_name.clone(),
            Some(old_name.clone()),
            dir.clone(),
            move |name, window, cx| {
                match std::fs::rename(&old_path, dir.join(&name)) {
                    Ok(()) => {
                        view.update(cx, |this, cx| {
                            this.reload(Some(&name));
                            cx.notify();
                        })
                        .ok();
                    }
                    Err(e) => crate::toast(Notification::error(format!("Could not rename: {}", e)), true, window, cx),
                }
            },
        );
    }

    fn new_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dir = self.cwd.clone();
        let view = cx.weak_entity();
        let suggested = browse::display_name(&browse::unique_destination(&dir.join("New Folder")));
        name_dialog(window, cx, "New Folder", "Create", suggested, None, dir.clone(), move |name, window, cx| {
            match std::fs::create_dir(dir.join(&name)) {
                Ok(()) => {
                    view.update(cx, |this, cx| {
                        this.reload(Some(&name));
                        cx.notify();
                    })
                    .ok();
                }
                Err(e) => crate::toast(Notification::error(format!("Could not create the folder: {}", e)), true, window, cx),
            }
        });
    }

    // ── Bookmarks ────────────────────────────────────────────────────────────

    fn add_bookmark(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let p = path.to_string_lossy().to_string();
        if self.bookmarks.iter().any(|(_, b)| *b == p) {
            crate::toast(Notification::info("This folder is already in Bookmarks"), false, window, cx);
            return;
        }
        self.bookmarks.insert(0, (browse::display_name(&path), p));
        browse::save_bookmarks(&self.bookmarks);
        cx.notify();
    }

    fn remove_bookmark(&mut self, ix: usize, cx: &mut Context<Self>) {
        if ix < self.bookmarks.len() {
            self.bookmarks.remove(ix);
            browse::save_bookmarks(&self.bookmarks);
            cx.notify();
        }
    }

    fn move_bookmark(&mut self, ix: usize, delta: isize, cx: &mut Context<Self>) {
        let to = ix as isize + delta;
        if to < 0 || to as usize >= self.bookmarks.len() {
            return;
        }
        let item = self.bookmarks.remove(ix);
        self.bookmarks.insert(to as usize, item);
        browse::save_bookmarks(&self.bookmarks);
        cx.notify();
    }

    // ── View ───────────────────────────────────────────────────────────────

    fn render_browser(&self, f: &Fluent, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.weak_entity();
        let drives_view = cx.weak_entity();
        // Linux: header_box margins 6 / 6 / 10 / 8, folder icon + breadcrumb (heading)
        let header = div()
            .flex()
            .items_center()
            .gap(s(8.))
            .mt(s(6.))
            .mb(s(6.))
            .ml(s(10.))
            .mr(s(8.))
            .h(s(34.))
            .child(glyph(folder_glyph(&self.cwd)).text_color(f.accent))
            .child(
                div()
                    .id("breadcrumb")
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::BOLD)
                    .child(browse::breadcrumb(&self.cwd))
                    .tip(self.cwd.display().to_string()),
            )
            .child(
                Button::new("drives")
                    .ghost()
                    .small()
                    .tooltip("Drives")
                    .child(glyph(icon::HARD_DRIVE))
                    .dropdown_menu(move |menu, _, _| {
                        let mut menu = menu.min_w(px(140.));
                        for d in shell::drives() {
                            let v = drives_view.clone();
                            let label = d.display().to_string();
                            menu = menu.item(menu_item(label).on_click(move |_, _, cx| {
                                let d = d.clone();
                                v.update(cx, |this, cx| this.navigate(d, None, cx)).ok();
                            }));
                        }
                        menu
                    }),
            );

        let count = self.rows.len();
        let body = if let Some(err) = &self.error {
            div().p(s(16.)).text_sm().text_color(f.text2).child(err.clone()).into_any_element()
        } else {
            let list = uniform_list(
                "file-list",
                count,
                cx.processor(move |this, range: Range<usize>, _window, cx| this.render_rows(range, cx)),
            )
            .track_scroll(&self.scroll)
            .size_full()
            .pb(s(6.));
            div().relative().size_full().child(list).vertical_scrollbar(&self.scroll).into_any_element()
        };

        let has_clip = self.clipboard.is_some();
        card(f)
            .id("file-browser")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &OpenSelected, _, cx| this.open_selected(cx)))
            .on_action(cx.listener(|this, _: &SendSelected, _, cx| this.send_selected(cx)))
            .on_action(cx.listener(|this, _: &GoUp, _, cx| this.go_up(cx)))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| {
                this.reload_keep_selection();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &Trash, w, cx| this.trash(w, cx)))
            .on_action(cx.listener(|this, _: &DeletePermanently, w, cx| this.delete_permanently(w, cx)))
            .on_action(cx.listener(|this, _: &Rename, w, cx| this.rename(w, cx)))
            .on_action(cx.listener(|this, _: &NewFolder, w, cx| this.new_folder(w, cx)))
            .on_action(cx.listener(|this, _: &CopyFiles, w, cx| this.copy(ClipOp::Copy, w, cx)))
            .on_action(cx.listener(|this, _: &CutFiles, w, cx| this.copy(ClipOp::Cut, w, cx)))
            .on_action(cx.listener(|this, _: &PasteFiles, w, cx| this.paste(w, cx)))
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| this.select_all(cx)))
            .on_action(cx.listener(|this, _: &CopyPath, w, cx| this.copy_path(w, cx)))
            .on_action(cx.listener(|this, _: &SelectPrev, _, cx| this.move_selection(-1, cx)))
            .on_action(cx.listener(|this, _: &SelectNext, _, cx| this.move_selection(1, cx)))
            .on_action(cx.listener(|this, _: &ClearSelection, _, cx| {
                if this.selected.len() > 1 {
                    let keep = this.anchor;
                    this.selected.clear();
                    this.selected.extend(keep);
                } else {
                    this.go_up(cx);
                }
                cx.notify();
            }))
            .child(header)
            .child(div().flex_1().min_h_0().child(body))
            .context_menu(move |menu, _, cx| {
                let Some(this) = view.upgrade() else { return menu };
                let t = this.read(cx);
                let entries = t.selected_entries();
                let n = entries.len();
                let one = (n == 1).then(|| entries[0].clone());
                let open_label = match &one {
                    Some(e) if e.is_dir => Some("Open"),
                    Some(e) => match e.kind {
                        FileKind::Audio | FileKind::Cue => Some("Add to List"),
                        FileKind::Image => Some("Use as Cover"),
                        FileKind::Other => None,
                    },
                    None => None,
                };
                let can_send = entries.iter().any(|e| e.is_dir || matches!(e.kind, FileKind::Audio | FileKind::Cue));
                let send_label = match &one {
                    Some(e) if e.is_dir => Some("Add Folder to List"),
                    None if n > 1 && can_send => Some("Add Selected to List"),
                    _ => None,
                };
                let item = |label: &str, enabled: bool, f: fn(&mut FilesView, &mut Window, &mut Context<FilesView>)| {
                    let v = view.clone();
                    menu_item(label.to_string()).disabled(!enabled).on_click(move |_, window, cx| {
                        v.update(cx, |this, cx| f(this, window, cx)).ok();
                    })
                };
                let cwd = t.cwd.clone();
                let target = one.as_ref().filter(|e| e.is_dir).map(|e| e.path.clone()).unwrap_or(cwd.clone());
                let reveal = one.as_ref().map(|e| e.path.clone()).unwrap_or(cwd);
                let (v_bm, v_reveal) = (view.clone(), view.clone());
                let _ = v_reveal;
                let mut menu = menu.min_w(px(220.));
                if let Some(label) = open_label {
                    menu = menu.item(item(label, true, |t, _, cx| t.open_selected(cx)));
                }
                if let Some(label) = send_label {
                    menu = menu.item(item(label, true, |t, _, cx| t.send_selected(cx)));
                }
                if open_label.is_some() || send_label.is_some() {
                    menu = menu.separator();
                }
                menu.item(item("Cut", n > 0, |t, w, cx| t.copy(ClipOp::Cut, w, cx)))
                    .item(item("Copy", n > 0, |t, w, cx| t.copy(ClipOp::Copy, w, cx)))
                    .item(item("Paste", has_clip, |t, w, cx| t.paste(w, cx)))
                    .separator()
                    .item(item("Rename…", n == 1, |t, w, cx| t.rename(w, cx)))
                    .item(item("Copy Path", true, |t, w, cx| t.copy_path(w, cx)))
                    .item(item("New Folder…", true, |t, w, cx| t.new_folder(w, cx)))
                    .item(menu_item("Add to Bookmarks").on_click(move |_, window, cx| {
                        let target = target.clone();
                        v_bm.update(cx, |this, cx| this.add_bookmark(target, window, cx)).ok();
                    }))
                    .item(menu_item("Show in Explorer").on_click(move |_, _, _| shell::show_in_explorer(&reveal)))
                    .separator()
                    .item(item("Move to Recycle Bin", n > 0, |t, w, cx| t.trash(w, cx)))
                    .item(item("Delete Permanently…", n > 0, |t, w, cx| t.delete_permanently(w, cx)))
                    .separator()
                    .item(item("Refresh", true, |t, _, cx| {
                        t.reload_keep_selection();
                        cx.notify();
                    }))
            })
    }

    fn render_rows(&self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let f = fluent(cx).clone();
        let cut: Vec<PathBuf> = match &self.clipboard {
            Some((paths, ClipOp::Cut)) => paths.clone(),
            _ => Vec::new(),
        };
        range
            .filter_map(|ix| self.rows.get(ix).map(|r| (ix, r)))
            .map(|(ix, row)| {
                let selected = self.selected.contains(&ix);
                let is_parent = row.name == PARENT_NAME;
                let loaded = self.loaded.contains(&row.path);
                // Linux: Original/ and Converted/ are dimmed
                let dimmed = row.is_dir && (row.name == "Original" || row.name == "Converted");
                let glyph_char = if is_parent {
                    icon::UP
                } else if row.is_dir {
                    folder_glyph(&row.path)
                } else {
                    kind_glyph(row.kind)
                };
                // Drags the whole selection when the row is part of it, otherwise just the row
                let drag_paths: Vec<PathBuf> = if selected {
                    self.selected_paths()
                } else {
                    vec![row.path.clone()]
                };
                let drag_label: SharedString = match drag_paths.as_slice() {
                    [one] => browse::display_name(one).into(),
                    many => format!("{} items", many.len()).into(),
                };
                let draggable = !is_parent;
                // Linux: name (ellipsized in the row), for a file also the size; ".." has no tooltip
                let tip = if is_parent {
                    None
                } else if row.is_dir {
                    Some(row.name.clone())
                } else {
                    Some(format!("{}\n\nSize: {}", row.name, browse::format_size(row.size)))
                };
                div()
                    .id(("file-row", ix))
                    .tip_opt(tip)
                    .w_full()
                    .px(s(6.))
                    .child(
                        div()
                            .h(s(28.))
                            .px(s(6.))
                            .flex()
                            .items_center()
                            .gap(s(8.))
                            .rounded(px(6.))
                            .when(selected, |d| d.bg(f.accent.opacity(if f.dark { 0.22 } else { 0.15 })))
                            .when(!selected, |d| d.hover(|s| s.bg(f.subtle_hover)))
                            .when(cut.contains(&row.path) || dimmed, |d| d.opacity(0.5))
                            .child(glyph(glyph_char).text_color(f.accent))
                            .child(div().flex_1().min_w_0().truncate().child(row.name.clone()))
                            .when(loaded, |d| d.child(glyph(icon::CHECK_MARK).flex_none().text_color(f.success)))
                            .when(!row.is_dir, |d| {
                                d.child(div().flex_none().text_sm().text_color(f.text2).child(browse::format_size(row.size)))
                            }),
                    )
                    .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| this.click_row(ix, e, window, cx)))
                    .on_mouse_down(MouseButton::Right, cx.listener(move |this, _, window, cx| this.right_click_row(ix, window, cx)))
                    .when(draggable, |d| {
                        d.on_drag(DraggedFiles { paths: drag_paths }, move |_, _, _, cx| {
                            let label = drag_label.clone();
                            cx.new(|_| DragPreview { label })
                        })
                    })
                    .into_any_element()
            })
            .collect()
    }

    fn render_bookmarks(&self, f: &Fluent, cx: &mut Context<Self>) -> impl IntoElement {
        let cwd = self.cwd.to_string_lossy().to_string();
        // Linux: header margins 6 / 6 / 8 / 8, star + "Bookmarks" + round "+" button
        let header = div()
            .flex()
            .items_center()
            .gap(s(8.))
            .mt(s(6.))
            .mb(s(6.))
            .mx(s(8.))
            .h(s(34.))
            .child(glyph(icon::STAR).mr(s(4.)).text_color(f.accent))
            .child(div().flex_1().font_weight(FontWeight::BOLD).child("Bookmarks"))
            .child(
                Button::new("add-bookmark")
                    .ghost()
                    .small()
                    .tooltip("Bookmark this folder")
                    .child(glyph(icon::ADD))
                    .on_click(cx.listener(|this, _, window, cx| {
                        let p = this.cwd.clone();
                        this.add_bookmark(p, window, cx);
                    })),
            );

        let count = self.bookmarks.len();
        let rows = self.bookmarks.iter().enumerate().map(|(ix, (name, path))| {
            let p = PathBuf::from(path);
            let current = *path == cwd;
            let view = cx.weak_entity();
            let open_path = p.clone();
            div()
                .id(("bookmark", ix))
                // flex_none: more bookmarks scroll instead of squeezing the rows
                .flex_none()
                .mx(s(6.))
                .px(s(10.))
                .h(s(44.))
                .flex()
                .items_center()
                .gap(s(12.))
                .rounded(px(6.))
                .cursor_pointer()
                .when(current, |d| d.bg(f.accent.opacity(if f.dark { 0.22 } else { 0.15 })))
                .when(!current, |d| d.hover(|s| s.bg(f.subtle_hover)))
                .child(glyph(folder_glyph(&p)).text_color(f.accent))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().line_height(s(19.)).truncate().child(name.clone()))
                        .child(div().text_xs().line_height(s(16.)).text_color(f.text2).truncate().child(path.clone())),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.navigate(open_path.clone(), None, cx)))
                .context_menu(move |menu, _, _| {
                    let (v1, v2, v3) = (view.clone(), view.clone(), view.clone());
                    menu.item(menu_item("Move Up").disabled(ix == 0).on_click(move |_, _, cx| {
                        v1.update(cx, |this, cx| this.move_bookmark(ix, -1, cx)).ok();
                    }))
                    .item(menu_item("Move Down").disabled(ix + 1 >= count).on_click(move |_, _, cx| {
                        v2.update(cx, |this, cx| this.move_bookmark(ix, 1, cx)).ok();
                    }))
                    .separator()
                    .item(menu_item("Remove").on_click(move |_, _, cx| {
                        v3.update(cx, |this, cx| this.remove_bookmark(ix, cx)).ok();
                    }))
                })
        });

        // Linux: the list is 200 px high (bookmarks.sidebar.set_height_request), the rest
        // scrolls — the card does not grow with the number of bookmarks
        card(f)
            .id("bookmarks")
            .flex_none()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(header)
            .child(
                div()
                    .relative()
                    .h(s(200.))
                    .child(
                        div()
                            .id("bookmark-rows")
                            .size_full()
                            .flex()
                            .flex_col()
                            .pb(s(8.))
                            .overflow_y_scroll()
                            .track_scroll(&self.bookmark_scroll)
                            .children(rows),
                    )
                    .vertical_scrollbar(&self.bookmark_scroll),
            )
    }
}

impl Render for FilesView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let f = fluent(cx).clone();
        // Linux: list card (margins 12 / 12, bottom 6) and Bookmarks (top 6, bottom 12)
        div()
            .size_full()
            .flex()
            .flex_col()
            .px(s(12.))
            .pb(s(12.))
            .gap(s(12.))
            .child(self.render_browser(&f, cx))
            .child(self.render_bookmarks(&f, cx))
    }
}

/// Name dialog (Rename / New Folder): the name is checked while typing, Enter confirms
#[allow(clippy::too_many_arguments)]
fn name_dialog(
    window: &mut Window,
    cx: &mut App,
    title: &'static str,
    ok_text: &'static str,
    initial: String,
    current: Option<String>,
    dir: PathBuf,
    on_ok: impl Fn(String, &mut Window, &mut App) + 'static,
) {
    let input = cx.new(|cx| InputState::new(window, cx).default_value(initial.clone()));
    let on_ok = std::rc::Rc::new(on_ok);
    let submit = {
        let (input, dir, current, on_ok) = (input.downgrade(), dir.clone(), current.clone(), on_ok.clone());
        std::rc::Rc::new(move |window: &mut Window, cx: &mut App| {
            let Some(input) = input.upgrade() else { return };
            let name = input.read(cx).value().trim().to_string();
            if browse::validate_name(&name, current.as_deref(), &dir).0 {
                window.close_dialog(cx);
                on_ok(name, window, cx);
            }
        })
    };
    {
        let submit = submit.clone();
        window.subscribe(&input, cx, move |_, e: &InputEvent, window, cx| {
            match e {
                InputEvent::PressEnter { .. } => submit(window, cx),
                // The error message and the button follow the name while typing
                InputEvent::Change => window.refresh(),
                _ => {}
            }
        })
        .detach();
    }
    let stem_len = match (current.is_some(), initial.rfind('.')) {
        (true, Some(i)) if i > 0 => i,
        _ => initial.len(),
    };
    let field = input.clone();
    // The dialog remembers the focus from before and gives it back to the list when
    // it closes, so the field is focused only after open_dialog
    window.open_dialog(cx, move |dialog, _, cx| {
        let f = fluent(cx).clone();
        let name = input.read(cx).value().trim().to_string();
        let (ok, message) = browse::validate_name(&name, current.as_deref(), &dir);
        let submit = submit.clone();
        dialog
            .bg(f.card)
            .title(title)
            .w(px(420.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(Input::new(&input))
                    .child(
                        div()
                            .h(s(18.))
                            .text_xs()
                            .text_color(if ok { f.text2 } else { f.critical })
                            .when_some(message, |d, m| d.child(m)),
                    ),
            )
            .footer(
                div()
                    .w_full()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(Button::new("name-cancel").label("Cancel").min_w(px(96.)).on_click(|_, window, cx| window.close_dialog(cx)))
                    .child(
                        Button::new("name-ok")
                            .primary()
                            .label(ok_text)
                            .min_w(px(96.))
                            .disabled(!ok)
                            .on_click(move |_, window, cx| submit(window, cx)),
                    ),
            )
    });
    // Select the name without the extension (as Explorer / Nautilus)
    field.update(cx, |state, cx| {
        state.focus(window, cx);
        state.set_selections(vec![(0..stem_len, false)], cx);
    });
}

fn folder_glyph(path: &Path) -> char {
    match browse::special_folder(path) {
        SpecialFolder::Home => icon::HOME,
        SpecialFolder::Videos => icon::VIDEO,
        SpecialFolder::Downloads => icon::DOWNLOAD,
        SpecialFolder::Music => icon::AUDIO,
        SpecialFolder::Other => icon::FOLDER,
    }
}

fn kind_glyph(kind: FileKind) -> char {
    match kind {
        FileKind::Audio => icon::AUDIO,
        FileKind::Cue => icon::DISC,
        FileKind::Image => icon::PICTURE,
        FileKind::Other => icon::DOCUMENT,
    }
}

/// “name” for one item, "N items" for more
fn items_label(paths: &[PathBuf]) -> String {
    match paths {
        [one] => format!("“{}”", browse::display_name(one)),
        many => format!("{} items", many.len()),
    }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(first) => first.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}
