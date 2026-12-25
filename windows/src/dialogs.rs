//! Shared parts of the tool dialogs (Linux: dialogs.rs `tool_dialog` / `framed_page`):
//! same size for all (640 wide, as tall as the window allows), fixed groups on top,
//! the list in a card that fills the rest and scrolls inside, Cancel + one suggested
//! button at the bottom.

use crate::fluent::{Fluent, glyph_sized, icon, s};
use crate::widgets::{card, menu_item, row, row_title};
use gpui_kit::component::{
    Disableable as _,
    button::{Button, ButtonVariants as _},
    menu::DropdownMenu as _,
    scroll::ScrollableElement as _,
    switch::Switch,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::rc::Rc;

pub const DIALOG_WIDTH: f32 = 640.;

/// Opens an entity view as a tool dialog (the view draws everything, footer included)
pub fn open_tool<V: Render>(title: &'static str, width: f32, view: Entity<V>, window: &mut Window, cx: &mut App) {
    use gpui_kit::component::WindowExt as _;
    window.open_dialog(cx, move |dialog, _, cx| {
        let f = crate::fluent::fluent(cx).clone();
        let view = view.clone();
        dialog
            .bg(f.chrome_solid)
            .title(title)
            .w(px(width))
            // Enter belongs to the fields: it does not close the dialog
            .on_ok(|_, _, _| false)
            .content(move |content, _, _| content.child(view.clone()))
    });
}

/// Column of the dialog: as tall as the window allows
pub fn body(window: &Window) -> Div {
    div()
        .h(crate::album_view::dialog_height(window))
        .flex()
        .flex_col()
        .gap(s(18.))
        .font_family(crate::fluent::ui_font())
}

/// Group title (and a suffix, e.g. Select All)
pub fn group_title(title: impl Into<SharedString>, suffix: Option<AnyElement>) -> Div {
    div()
        .flex()
        .items_end()
        .gap(s(12.))
        .child(div().flex_1().font_weight(FontWeight::BOLD).child(title.into()))
        .when_some(suffix, |d, s| d.child(s))
}

/// Rows in a card with dividers (Adwaita boxed list)
pub fn rows_card(f: &Fluent, rows: Vec<AnyElement>) -> Div {
    let n = rows.len();
    card(f)
        .flex_none()
        .overflow_hidden()
        .children(rows.into_iter().enumerate().map(|(i, r)| div().when(i + 1 < n, |d| d.border_b_1().border_color(f.divider)).child(r)))
}

/// List card that fills the rest of the height and scrolls inside
pub fn list_card(f: &Fluent, id: &'static str, scroll: &ScrollHandle, rows: Vec<AnyElement>) -> Div {
    let n = rows.len();
    card(f).flex_1().min_h_0().overflow_hidden().child(
        div()
            .relative()
            .size_full()
            .child(
                div()
                    .id(id)
                    .size_full()
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .track_scroll(scroll)
                    .children(rows.into_iter().enumerate().map(|(i, r)| {
                        div().flex_none().when(i + 1 < n, |d| d.border_b_1().border_color(f.divider)).child(r)
                    })),
            )
            .vertical_scrollbar(scroll),
    )
}

/// Row with a switch (Adwaita SwitchRow)
pub fn switch_row(
    f: &Fluent,
    id: &'static str,
    title: &str,
    subtitle: Option<&str>,
    on: bool,
    toggle: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> AnyElement {
    row()
        .child(row_title(f, title, subtitle))
        .child(Switch::new(id).checked(on).on_click(move |on: &bool, window, cx| toggle(*on, window, cx)))
        .into_any_element()
}

/// Row with a drop-down choice (Adwaita ComboRow): value on the right, menu with ✓
pub fn choice_row(
    f: &Fluent,
    id: &'static str,
    title: &str,
    subtitle: Option<&str>,
    options: Vec<String>,
    selected: usize,
    pick: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let label = options.get(selected).cloned().unwrap_or_default();
    let pick = Rc::new(pick);
    row()
        .child(row_title(f, title, subtitle))
        .child(
            // Bordered like the WinUI ComboBox: it has to look like something to click
            Button::new(id)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(s(8.))
                        .max_w(s(320.))
                        .child(div().truncate().child(label))
                        .child(glyph_sized(icon::CHEVRON_DOWN, 10.)),
                )
                .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                    menu = menu.min_w(px(220.)).max_h(px(420.)).scrollable(true);
                    for (i, text) in options.iter().enumerate() {
                        let pick = pick.clone();
                        menu = menu.item(menu_item(text.clone()).checked(i == selected).on_click(move |_, window, cx| pick(i, window, cx)));
                    }
                    menu
                }),
        )
        .into_any_element()
}

/// Read-only row: small title, value under it (Adwaita `.property`)
pub fn property_row(f: &Fluent, title: &str, value: impl Into<SharedString>) -> AnyElement {
    row()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .py(s(6.))
                .flex()
                .flex_col()
                .child(div().text_xs().text_color(f.text2).child(title.to_string()))
                .child(div().truncate().child(value.into())),
        )
        .into_any_element()
}

/// Cancel + one suggested button, right-aligned
pub fn footer(
    ok_id: &'static str,
    cancel_label: &'static str,
    ok_label: impl Into<SharedString>,
    ok_enabled: bool,
    on_ok: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    use gpui_kit::component::WindowExt as _;
    div()
        .flex_none()
        .flex()
        .justify_end()
        .gap_2()
        .child(Button::new("tool-cancel").label(cancel_label).min_w(px(96.)).on_click(|_, window, cx| window.close_dialog(cx)))
        .child(Button::new(ok_id).primary().label(ok_label.into()).min_w(px(96.)).disabled(!ok_enabled).on_click(on_ok))
}
