//! picker — a tiny saudade demo that shows focus cycling across multiple
//! focusable widgets. The window holds a list and two buttons; Tab and
//! Shift+Tab move focus between them, Enter / Space activate the focused
//! button, and the list's own keyboard handlers work whenever it has focus.
//!
//! The list allows multi-selection: Ctrl/Cmd+click toggles an ingredient and
//! Shift+click (or Shift+Arrow) selects a range. Clicking (or activating) "OK"
//! pops a confirmation dialog listing every picked item; "Cancel" pops a
//! "Cancelled" dialog. Dismissing either dialog closes the window.

use std::cell::RefCell;
use std::rc::Rc;

use saudade::{
    App, Button, Checkbox, Column, Container, Dialog, Label, List, ListItem, Rect, TextInput,
    Theme, Widget, WindowConfig,
};

const WINDOW_W: i32 = 280;
const WINDOW_H: i32 = 296;

fn main() {
    let (config, root) = window();
    App::new(config, root).with_theme(Theme::windows_31()).run();
}

/// The window and the widget tree inside it, kept apart from `main` so
/// `examples/screenshots.rs` can render the same window offscreen.
pub fn window() -> (WindowConfig, impl Widget) {
    let items = vec![
        ListItem::new("Anchovy"),
        ListItem::new("Basil"),
        ListItem::new("Capers"),
        ListItem::new("Dill"),
        ListItem::new("Endive"),
        ListItem::new("Fennel"),
        ListItem::new("Garlic"),
    ];
    let mut list = List::new(Rect::new(16, 32, 248, 130))
        .with_items(items)
        .with_multi_select(true);
    list.set_selected(Some(0));
    let list = Rc::new(RefCell::new(list));

    let name = Rc::new(RefCell::new(
        TextInput::new(Rect::new(72, 168, 192, 22)).with_text("Anonymous"),
    ));

    let favorite = Rc::new(RefCell::new(Checkbox::new(
        Rect::new(16, 200, 200, 16),
        "Add to favorites",
    )));

    // The dialog is shared between OK and Cancel. Either one pops it; the
    // shared on_dismiss closes the window when the user clicks the OK
    // inside the dialog (or presses Enter / Escape).
    let dialog = Rc::new(RefCell::new(Dialog::new().on_dismiss(|cx| cx.close())));

    let ok = Button::new(Rect::new(96, 236, 80, 24), "OK")
        .default(true)
        .on_click({
            let list = list.clone();
            let favorite = favorite.clone();
            let name = name.clone();
            let dialog = dialog.clone();
            move |_, cx| {
                let picks: Vec<String> = {
                    let l = list.borrow();
                    l.selected_indices()
                        .iter()
                        .filter_map(|&i| l.items().get(i).map(|x| x.label.clone()))
                        .collect()
                };
                let starred = favorite.borrow().is_checked();
                let who = name.borrow().text();
                let who = if who.trim().is_empty() {
                    "Anonymous".to_string()
                } else {
                    who
                };
                let body = if picks.is_empty() {
                    format!("{} picked nothing.", who)
                } else {
                    let picked = picks.join("\n");
                    if starred {
                        format!("{} picked:\n\n{}\n\nSaved to favorites.", who, picked)
                    } else {
                        format!("{} picked:\n\n{}", who, picked)
                    }
                };
                dialog.borrow_mut().show_info("Confirmed", body);
                cx.request_paint();
            }
        });

    let cancel = Button::new(Rect::new(184, 236, 80, 24), "Cancel").on_click({
        let dialog = dialog.clone();
        move |_, cx| {
            dialog
                .borrow_mut()
                .show_info("Cancelled", "No selection was saved.");
            cx.request_paint();
        }
    });

    let content = Container::new(WINDOW_W, WINDOW_H)
        .add(Label::new(
            Rect::new(16, 12, WINDOW_W - 32, 16),
            "Pick ingredients (Ctrl/Shift+click):",
        ))
        .add(list.clone())
        .add(Label::new(Rect::new(16, 172, 60, 16), "Name:"))
        .add(name.clone())
        .add(favorite.clone())
        .add(ok)
        .add(cancel);

    // Column wraps the fixed-size content as its only fill child and adds
    // the dialog as a floating overlay, so the dialog can sit on top of
    // everything else and the runtime can host it in its own top-level
    // window via PopupRequest.
    let root = Column::new().add_fill(content).add_overlay(dialog.clone());

    (WindowConfig::new("Picker", WINDOW_W, WINDOW_H), root)
}
