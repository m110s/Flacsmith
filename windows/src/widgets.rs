//! Small Fluent-style building blocks shared by the tabs.

use crate::fluent::{Fluent, glyph, s};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::rc::Rc;

/// Tooltip on an element with an id (like GTK `set_tooltip_text`)
pub trait Tip: Sized {
    fn tip(self, text: impl Into<SharedString>) -> Self;

    /// `None` → no tooltip
    fn tip_opt(self, text: Option<impl Into<SharedString>>) -> Self {
        match text {
            Some(t) => self.tip(t),
            None => self,
        }
    }
}

impl<E: StatefulInteractiveElement> Tip for E {
    fn tip(self, text: impl Into<SharedString>) -> Self {
        let text: SharedString = text.into();
        self.tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(text.clone()).build(window, cx))
    }
}

/// Button content in WinUI order: icon, then label.
pub fn icon_label(icon: Div, label: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(icon)
        .child(label.into())
}

/// Menu item with 14 px text and a taller row, like the menus in Windows 11.
///
/// gpui-component draws the item label with `text_sm` (0.875 rem = 12.25 px with rem 14)
/// and that can't be changed from outside; so the label is an element of its own
/// (`ElementItem`). Behaves like `PopupMenuItem::new`: `.action()` (shortcut on the right),
/// `.on_click()`, `.disabled()`, `.checked()`.
pub fn menu_item(label: impl Into<SharedString>) -> PopupMenuItem {
    let label: SharedString = label.into();
    let text = label.clone();
    PopupMenuItem::element(move |_, _| {
        div().text_size(s(14.)).py(s(4.)).whitespace_nowrap().child(text.clone())
    })
    .accessibility_label(label)
}

/// Menu row in the Windows 11 (Explorer) style: icon column on the left, label, shortcut
/// on the right in gray. `icon` = `None` leaves an empty place so the labels line up.
/// The shortcut is only a label — the keys work through the window's actions.
pub fn menu_row(icon: Option<char>, label: impl Into<SharedString>, shortcut: Option<&'static str>) -> PopupMenuItem {
    let label: SharedString = label.into();
    let text = label.clone();
    PopupMenuItem::element(move |_, cx| {
        let f = crate::fluent::fluent(cx);
        div()
            .flex_1()
            .flex()
            .items_center()
            .gap(s(12.))
            .py(s(4.))
            .text_size(s(14.))
            .whitespace_nowrap()
            .child(div().w(s(16.)).flex().justify_center().children(icon.map(|i| crate::fluent::glyph(i).text_color(f.text1))))
            .child(div().flex_1().child(text.clone()))
            .children(shortcut.map(|k| div().pl(s(24.)).text_size(s(12.)).text_color(f.text3).child(k)))
    })
    .accessibility_label(label)
}

/// Top row of a menu with icon buttons (like Windows 11 Explorer: cut, copy…).
/// A click on a button runs the action, and the row, as a menu item, closes the menu.
pub fn menu_quick_row(buttons: Vec<(char, &'static str, Rc<dyn Fn(&mut Window, &mut App)>)>) -> PopupMenuItem {
    PopupMenuItem::element(move |_, cx| {
        let f = crate::fluent::fluent(cx).clone();
        div().flex_1().flex().items_center().justify_between().py(s(2.)).children(buttons.iter().enumerate().map(|(ix, (icon, tip, run))| {
            let run = run.clone();
            let hover = f.subtle_hover;
            div()
                .id(("menu-quick", ix))
                .size(s(36.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.))
                .hover(move |d| d.bg(hover))
                .tip(*tip)
                .on_click(move |_, window, cx| run(window, cx))
                .child(crate::fluent::glyph(*icon).text_color(f.text1))
        }))
    })
    .accessibility_label("Quick actions")
}

/// Card (like Adwaita .card in the Linux version: radius 12 px, 1 px border).
pub fn card(f: &Fluent) -> Div {
    div()
        .rounded(px(12.))
        .border_1()
        .border_color(f.stroke)
        .bg(f.card)
}

pub fn vsep(f: &Fluent) -> Div {
    div().flex_none().w(px(1.)).h(s(20.)).mx_1().bg(f.stroke)
}

/// Segmented control: one option selected, the selection marked by a filled
/// segment with an accent pill.
pub fn segmented(
    id: impl Into<SharedString>,
    f: &Fluent,
    options: &[&str],
    selected: usize,
    on_select: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> Div {
    let id: SharedString = id.into();
    let on_select = Rc::new(on_select);
    div()
        .flex()
        .flex_none()
        .p(px(2.))
        .gap(px(2.))
        .rounded(px(5.))
        .border_1()
        .border_color(f.stroke)
        .bg(f.subtle_pressed)
        .children(options.iter().enumerate().map(|(ix, label)| {
            let on_select = on_select.clone();
            let is_sel = ix == selected;
            div()
                .id(SharedString::from(format!("{id}-{ix}")))
                .relative()
                .h(s(28.))
                .px_3()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.))
                .cursor_pointer()
                .text_sm()
                .text_color(if is_sel { f.text1 } else { f.text2 })
                .when(is_sel, |d| d.bg(f.card).border_1().border_color(f.stroke))
                .when(!is_sel, |d| d.hover(|s| s.bg(f.subtle_hover)))
                .child(label.to_string())
                .when(is_sel, |d| {
                    d.child(
                        div()
                            .absolute()
                            .bottom(px(1.))
                            .left_0()
                            .right_0()
                            .flex()
                            .justify_center()
                            .child(div().flex_1().mx(px(4.)).h(px(3.)).rounded_full().bg(f.accent)),
                    )
                })
                .on_click(move |_, window, cx| on_select(ix, window, cx))
        }))
}

/// WinUI settings card: icon, title and description, control on the right.
pub fn setting_row(
    f: &Fluent,
    icon: char,
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    control: impl IntoElement,
) -> Div {
    card(f)
        .flex()
        .items_center()
        .gap_4()
        .px_4()
        .py_3()
        .min_h(s(64.))
        .child(glyph(icon).text_color(f.text1))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(div().text_sm().child(title.into()))
                .child(div().text_xs().text_color(f.text2).child(description.into())),
        )
        .child(control)
}

pub fn section_title(text: impl Into<SharedString>) -> Div {
    div().pt_3().pb_1().text_sm().font_weight(FontWeight::SEMIBOLD).child(text.into())
}

/// WinUI: how long the pill of the selected item stretches (ComboBoxItemScaleAnimationDuration)
const PILL_DURATION: std::time::Duration = std::time::Duration::from_millis(167);

/// Accent pill under the selected item (WinUI SelectorBarItemPill): 3 px tall,
/// stretches from 4 to 16 px when selected (ScaleX 1 → 4, KeySpline 0,0,0,1).
/// `key` differs for every choice → the animation starts again when the choice changes.
fn selection_pill(f: &Fluent, key: String) -> impl IntoElement {
    div()
        .absolute()
        .bottom(px(2.))
        .left_0()
        .right_0()
        .flex()
        .justify_center()
        .child(
            div().h(px(3.)).rounded_full().bg(f.accent).with_animation(
                ElementId::Name(key.into()),
                Animation::new(PILL_DURATION).with_easing(ease_out_quint()),
                |d, delta| d.w(s(4. + 12. * delta)),
            ),
        )
}

/// Top of a dialog with pages (Preferences): the title and the tabs as folders on one
/// surface that slowly darkens from the dialog's own color at the top to the line under
/// the tabs, so the strip has no upper edge. The selected tab has the dialog's color, a
/// border on top and the sides and no line below, so it opens into the page; accent pill
/// under its label. For dialogs on `chrome_solid` with `.pt(px(0.))` and no `.title()`,
/// edge to edge (the dialog adds only its ✕).
pub fn dialog_tabs(
    id: impl Into<SharedString>,
    f: &Fluent,
    title: &str,
    items: &[(char, &str)],
    selected: usize,
    on_select: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> Div {
    let id: SharedString = id.into();
    let on_select = Rc::new(on_select);
    let strip = f.chrome_solid.blend(black().opacity(if f.dark { 0.25 } else { 0.055 }));
    // Dark theme: `stroke` is darker than the background and can't be seen
    let line = if f.dark { white().opacity(0.12) } else { black().opacity(0.12) };
    let hover = f.subtle_hover;
    let tabs = div()
        .relative()
        .w_full()
        .h(s(46.))
        .pt(s(6.))
        .px(s(12.))
        .flex()
        // The line under the strip; the selected tab is drawn over it
        .child(div().absolute().left_0().right_0().bottom_0().h(px(1.)).bg(line))
        .children(items.iter().enumerate().map(|(ix, (ch, label))| {
            let on_select = on_select.clone();
            let is_sel = ix == selected;
            div()
                .id(SharedString::from(format!("{id}-{ix}")))
                .relative()
                .flex_1()
                .h_full()
                .px(s(12.))
                .flex()
                .items_center()
                .justify_center()
                .gap(s(8.))
                .rounded_t(px(8.))
                .cursor_pointer()
                .map(|d| {
                    if is_sel {
                        d.bg(f.chrome_solid)
                            .border_t_1()
                            .border_l_1()
                            .border_r_1()
                            .border_color(line)
                            .text_color(f.text1)
                            .font_weight(FontWeight::SEMIBOLD)
                    } else {
                        d.text_color(f.text2).hover(move |st| st.bg(hover).text_color(f.text1))
                    }
                })
                .child(glyph(*ch))
                .child(label.to_string())
                .when(is_sel, |d| d.child(selection_pill(f, format!("{id}-pill-{ix}"))))
                .on_click(move |_, window, cx| on_select(ix, window, cx))
        }));
    div()
        .w_full()
        .flex_none()
        // The dialog's inner corners (radius 8, border 1)
        .rounded_t(px(7.))
        .bg(linear_gradient(180., linear_color_stop(f.chrome_solid, 0.1), linear_color_stop(strip, 1.)))
        .child(
            div()
                .px(px(16.))
                .pt(px(16.))
                .pb(px(8.))
                .text_base()
                .line_height(relative(1.25))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.to_string()),
        )
        .child(tabs)
}

/// Folder-style tabs — like the tabs in Windows 11 Notepad / Terminal / Edge: inactive
/// tabs are on a slightly darker strip, the active one has a border on top and the
/// sides, a rounded top and no bottom line → it is "open" towards the content below.
/// The line under the strip goes over the whole width. The active tab's background is
/// the same as the content (transparent over Mica), so the line is not covered but
/// drawn only under the inactive parts.
pub fn tab_switcher(
    id: impl Into<SharedString>,
    f: &Fluent,
    items: &[(char, &str)],
    selected: usize,
    on_select: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> Div {
    let id: SharedString = id.into();
    let on_select = Rc::new(on_select);
    let shade = f.subtle_hover;
    // Dark theme: `stroke` is darker than the background and can't be seen — a light line there
    let line = if f.dark { hsla(0., 0., 1., 0.10) } else { f.stroke };
    let edge = |w: f32| div().w(s(w)).flex_none().h_full().bg(shade).border_b_1().border_color(line);
    div()
        .w_full()
        .h(s(44.))
        .flex()
        .child(edge(12.))
        .children(items.iter().enumerate().map(|(ix, (ch, label))| {
            let on_select = on_select.clone();
            let is_sel = ix == selected;
            div()
                .id(SharedString::from(format!("{id}-{ix}")))
                .flex_1()
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .gap(s(8.))
                .cursor_pointer()
                .map(|d| {
                    if is_sel {
                        d.pt(s(4.))
                            .rounded_t(px(8.))
                            .border_t_1()
                            .border_l_1()
                            .border_r_1()
                            .border_color(line)
                            .text_color(f.text1)
                            .font_weight(FontWeight::SEMIBOLD)
                    } else {
                        d.pt(s(4.))
                            .bg(shade)
                            .border_b_1()
                            .border_color(line)
                            .text_color(f.text2)
                            .hover(|st| st.text_color(f.text1).bg(f.subtle_hover.opacity(2.)))
                    }
                })
                .child(glyph(*ch).text_color(f.accent))
                .child(label.to_string())
                .on_click(move |_, window, cx| on_select(ix, window, cx))
        }))
        .child(edge(12.))
}

/// One choice of a few values (Light / Auto / Dark) as a
/// WinUI (Community Toolkit) Segmented, stretched to the full width.
pub fn toggle_group(
    id: impl Into<SharedString>,
    f: &Fluent,
    labels: &[&str],
    selected: usize,
    on_select: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> Div {
    segmented_with(id.into(), f, labels, |ix| ix == selected, on_select)
}

/// Segmented: gray background with a border; the selected item = card + accent pill
fn segmented_with(
    id: SharedString,
    f: &Fluent,
    labels: &[&str],
    is_on: impl Fn(usize) -> bool,
    on_click: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> Div {
    let on_click = Rc::new(on_click);
    div()
        .w_full()
        .flex()
        .p(px(2.))
        .gap(px(2.))
        .rounded(px(5.))
        .border_1()
        .border_color(f.stroke)
        .bg(f.subtle_pressed)
        .children(labels.iter().enumerate().map(|(ix, label)| {
            let on_click = on_click.clone();
            let is_sel = is_on(ix);
            div()
                .id(SharedString::from(format!("{id}-{ix}")))
                .relative()
                .flex_1()
                .h(s(32.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.))
                .cursor_pointer()
                .text_color(if is_sel { f.text1 } else { f.text2 })
                .when(is_sel, |d| d.bg(f.card).border_1().border_color(f.stroke))
                .when(!is_sel, |d| d.hover(|st| st.bg(f.subtle_hover)))
                .child(label.to_string())
                .when(is_sel, |d| d.child(selection_pill(f, format!("{id}-pill-{ix}"))))
                .on_click(move |_, window, cx| on_click(ix, window, cx))
        }))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ActionKind {
    /// Adwaita "suggested-action": puna accent boja
    Suggested,
    /// Adwaita "destructive-action": crvena
    Destructive,
}

/// Large button at the bottom of a panel: 250×40
pub fn action_button(
    id: impl Into<ElementId>,
    f: &Fluent,
    kind: ActionKind,
    label: impl Into<SharedString>,
    disabled: bool,
) -> Stateful<Div> {
    let (bg, fg, hover) = match kind {
        ActionKind::Suggested => (f.accent, f.on_accent, f.accent.opacity(0.88)),
        ActionKind::Destructive => (f.critical.opacity(0.16), f.critical, f.critical.opacity(0.24)),
    };
    div()
        .id(id.into())
        .w(s(250.))
        .h(s(40.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(8.))
        .bg(bg)
        .text_color(fg)
        .font_weight(FontWeight::BOLD)
        .child(label.into())
        .when(disabled, |d| d.opacity(0.45))
        .when(!disabled, |d| d.cursor_pointer().hover(move |s| s.bg(hover)))
}

/// Preferences / dialog row height (Adwaita ActionRow)
pub const ROW_HEIGHT: f32 = 55.;

/// Group with a title (and an optional description / suffix), rows in a card
pub fn group(
    f: &Fluent,
    title: &str,
    description: Option<&str>,
    suffix: Option<AnyElement>,
    rows: Vec<AnyElement>,
    in_card: bool,
) -> Div {
    let count = rows.len();
    let header = div()
        .flex()
        .items_end()
        .gap(s(12.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(s(2.))
                .child(div().font_weight(FontWeight::BOLD).child(title.to_string()))
                .when_some(description, |d, text| d.child(div().text_sm().text_color(f.text2).child(text.to_string()))),
        )
        .when_some(suffix, |d, s| d.child(s));
    let body = if in_card {
        card(f)
            .overflow_hidden()
            .children(rows.into_iter().enumerate().map(|(i, r)| {
                div().when(i + 1 < count, |d| d.border_b_1().border_color(f.divider)).child(r)
            }))
            .into_any_element()
    } else {
        div().flex().flex_col().children(rows).into_any_element()
    };
    div().flex().flex_col().gap(s(12.)).child(header).child(body)
}

pub fn row() -> Div {
    div().min_h(s(ROW_HEIGHT)).pl(s(12.)).pr(s(8.)).flex().items_center().gap(s(12.))
}

pub fn row_title(f: &Fluent, title: &str, subtitle: Option<&str>) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .py(s(6.))
        .flex()
        .flex_col()
        .child(div().child(title.to_string()))
        .when_some(subtitle, |d, sub| d.child(div().text_xs().text_color(f.text2).child(sub.to_string())))
}

/// One cell: icon, title, value (Linux: ActionRow with a prefix)
pub struct Cell {
    pub icon: char,
    pub title: &'static str,
    pub value: String,
    pub tooltip: Option<String>,
}

pub fn cell(icon: char, title: &'static str, value: impl Into<String>) -> Cell {
    Cell { icon, title, value: value.into(), tooltip: None }
}

/// Card with rows of N cells each (Linux: ActionRows side by side)
pub fn pairs<const N: usize>(f: &Fluent, rows: Vec<[Cell; N]>) -> Div {
    let count = rows.len();
    card(f)
        .overflow_hidden()
        .children(rows.into_iter().enumerate().map(|(i, row)| pair_row(f, row).when(i + 1 < count, |d| d.border_b_1().border_color(f.divider))))
}

/// One row of cells (icon, title, value) without a card around it
pub fn pair_row<const N: usize>(f: &Fluent, row: [Cell; N]) -> Div {
    div().flex().children(row.into_iter().enumerate().map(|(j, c)| {
        div()
            .id(SharedString::from(format!("cell-{}-{}", c.title, j)))
            .flex_1()
            .min_w_0()
            .px(s(12.))
            .py(s(9.))
            .flex()
            .items_center()
            .gap(s(12.))
            .when_some(c.tooltip.clone(), |d, t| d.tip(t))
            .child(glyph(c.icon).text_color(f.accent))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().truncate().child(c.title))
                    .child(div().text_xs().text_color(f.text2).truncate().child(c.value)),
            )
    }))
}

/// Trajanje GtkRevealer SlideDown animacije (Linux: sort / filter / clipboard 300 ms)
pub const REVEAL_DURATION: std::time::Duration = std::time::Duration::from_millis(300);

/// State of a "revealer" (GtkRevealer SlideDown): the content slides down and pushes
/// what is below it. The content height is measured while drawing, then the height of
/// the outer frame is animated from 0 to full (and back when closing).
#[derive(Default)]
pub struct Reveal {
    open: bool,
    changed: Option<std::time::Instant>,
    anim: u64,
    height: Rc<std::cell::Cell<f32>>,
}

impl Reveal {
    /// Follow the wanted state (called from render); returns whether it changed
    pub fn sync(&mut self, open: bool) -> bool {
        if self.open == open {
            return false;
        }
        self.open = open;
        self.changed = Some(std::time::Instant::now());
        self.anim += 1;
        true
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Open, or still closing
    pub fn visible(&self) -> bool {
        self.open || self.changed.is_some_and(|t| t.elapsed() < REVEAL_DURATION)
    }

    /// `content` is built only while visible
    pub fn render(&self, id: &'static str, content: impl FnOnce() -> AnyElement) -> AnyElement {
        if !self.visible() {
            return div().into_any_element();
        }
        let open = self.open;
        let animating = self.changed.is_some_and(|t| t.elapsed() < REVEAL_DURATION);
        let measured = self.height.clone();
        let height = self.height.clone();
        let inner = div()
            .flex_none()
            .flex()
            .flex_col()
            .overflow_hidden()
            .justify_end()
            .on_children_prepainted(move |bounds, _, _| {
                if let Some(b) = bounds.first() {
                    measured.set(f32::from(b.size.height));
                }
            })
            .child(div().flex_none().child(content()));
        if !animating && open {
            return inner.into_any_element();
        }
        // GtkRevealer: ease-out-cubic both ways
        let animation = Animation::new(REVEAL_DURATION).with_easing(|t: f32| 1. - (1. - t).powi(3));
        inner
            .with_animation(ElementId::NamedInteger(id.into(), self.anim), animation, move |d, delta| {
                let progress = if open { delta } else { 1. - delta };
                d.h(px(height.get() * progress))
            })
            .into_any_element()
    }
}

/// Text field with a thin accent border when focused (instead of the thick focus ring
/// of GPUI Kit)
pub fn text_input(
    state: &Entity<gpui_kit::component::input::InputState>,
    f: &Fluent,
    window: &Window,
    cx: &App,
) -> gpui_kit::component::input::Input {
    let focused = state.read(cx).focus_handle(cx).is_focused(window);
    gpui_kit::component::input::Input::new(state)
        .focus_bordered(false)
        .when(focused, |i| i.border_color(f.accent))
}

// ── Menus with a shadow (Windows 11) ───────────────────────────────────────────

/// Menu shadow like a Windows 11 flyout (CSS ~ `0 8px 16px`; blur sigma here = half the
/// CSS value). GPUI Kit menus have only a thin 2–3 px shadow; this one goes under it and
/// lifts the menu off the window.
pub fn menu_shadow(f: &Fluent) -> Vec<BoxShadow> {
    let (wide, near) = if f.dark { (0.5, 0.3) } else { (0.2, 0.1) };
    vec![
        BoxShadow::new(px(0.), px(8.), hsla(0., 0., 0., wide)).blur_radius(px(8.)),
        BoxShadow::new(px(0.), px(2.), hsla(0., 0., 0., near)).blur_radius(px(2.)),
    ]
}

/// Menu corner radius (GPUI Kit: `theme.radius`, at most 8 px) — the shadow has to follow the edge
pub fn menu_radius(cx: &App) -> Pixels {
    use gpui_kit::component::ActiveTheme as _;
    cx.theme().radius.min(px(8.))
}

/// Drop-down menu (like `dropdown_menu_with_anchor`) with the [`menu_shadow`] shadow.
/// Same behaviour: the menu is built when opened and closes after a click on an item.
pub fn shadow_dropdown(
    id: impl Into<SharedString>,
    anchor: Anchor,
    trigger: gpui_kit::component::button::Button,
    f: &Fluent,
    window: &mut Window,
    cx: &mut App,
    builder: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
) -> gpui_kit::component::popover::Popover {
    let id: SharedString = id.into();
    let builder = Rc::new(builder);
    let menu_state = window.use_keyed_state(SharedString::from(format!("{id}-menu")), cx, |_, _| None::<Entity<PopupMenu>>);
    gpui_kit::component::popover::Popover::new(id)
        .appearance(false)
        .overlay_closable(false)
        .trigger(trigger)
        .anchor(anchor)
        .rounded(menu_radius(cx))
        .shadow(menu_shadow(f))
        .content(move |_, window, cx| {
            if let Some(menu) = menu_state.read(cx).clone() {
                return menu;
            }
            let builder = builder.clone();
            let menu = PopupMenu::build(window, cx, move |menu, window, cx| builder(menu, window, cx));
            menu.focus_handle(cx).focus(window, cx);
            // Weak: the menu lives in menu_state, a strong reference would make a cycle
            let popover = cx.entity().downgrade();
            let state = menu_state.downgrade();
            window
                .subscribe(&menu, cx, move |_, _: &DismissEvent, window, cx| {
                    if let Some(popover) = popover.upgrade() {
                        popover.update(cx, |p, cx| p.dismiss(window, cx));
                    }
                    let _ = state.update(cx, |s, _| *s = None);
                })
                .detach();
            menu_state.update(cx, |s, _| *s = Some(menu.clone()));
            menu
        })
}
